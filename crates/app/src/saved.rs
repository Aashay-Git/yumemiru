//! What YumeMiru keeps on this PC about the games: how much there is, making room, and taking back what was saved
//! since a game was opened (for incognito).

use crate::{clock, covers, files, hidden, journal, log, vault};
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use yumemiru_core::glossary::{entries, with_entry};
use yumemiru_core::store::{self, from_text, Before, Store};

/// There's no room left, so nothing new is saved until there is.
static FULL: AtomicBool = AtomicBool::new(false);

pub fn full() -> bool {
    FULL.load(Ordering::Relaxed)
}

/// One file, or a database with the two that Windows shows next to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: PathBuf,
    /// Whose it is. Records are about every game that was played that day.
    pub game: Option<String>,
    pub size: u64,
    pub time: SystemTime,
}

/// Older versions kept the history in a text file.
const OLD_HISTORY: &str = ".history.txt";
const LINES: &str = ".sqlite";

/// Where the translations and the history of a game are.
pub fn lines(root: &Path, game: &str) -> PathBuf {
    root.join(format!("data/games/{game}{LINES}"))
}

/// The names list of a game. It's normal text, except for a hidden game.
pub fn names_file(root: &Path, game: &str) -> PathBuf {
    root.join(format!("data/games/{game}.names.{}", if hidden::is_code(game) { "bin" } else { "txt" }))
}

/// Files that end like this are locked.
pub fn locked(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "bin")
}

pub fn read_names(p: &Path) -> std::io::Result<String> {
    let b = std::fs::read(p)?;
    if locked(p) { vault::lock().show(&b) } else { files::text(&b) }.ok_or(ErrorKind::InvalidData.into())
}

/// The same, and nothing when there's no such file. Any other error means that there's something that can't be read.
pub fn names_if_any(p: &Path) -> std::io::Result<Option<String>> {
    match read_names(p) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        r => r.map(Some),
    }
}

pub fn write_names(p: &Path, s: &str) -> std::io::Result<()> {
    files::write(p, &if locked(p) { vault::lock().hide(s) } else { s.into() })
}

/// The window and the translator both write names. While one has this, the other waits. Nothing else is asked for meanwhile.
pub fn hold_names() -> MutexGuard<'static, ()> {
    static NAMES: Mutex<()> = Mutex::new(());
    NAMES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Does another program have the files of this game, so that they can't be used right now? This looks only once. Opening the
/// database itself would try for seconds.
pub fn held(root: &Path, game: &str) -> bool {
    let no = |p: &Path, write| match std::fs::OpenOptions::new().read(true).write(write).open(p) {
        Ok(_) => false,
        Err(e) => e.kind() != ErrorKind::NotFound,
    };
    let l = lines(root, game);
    no(&names_file(root, game), false) || ["", "-wal", "-shm"].iter().any(|end| no(&beside(&l, end), true))
}

/// A virus scanner or a backup is done after a moment.
pub fn wait_for(root: &Path, game: &str) {
    let t = Instant::now();
    while held(root, game) && t.elapsed() < files::PATIENCE {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Change a names list. `change` gets what's in it, or `None` when there isn't one yet, and gives what to write, if
/// anything. A list that's there but can't be read is an error, and stays as it is.
pub fn change_names(p: &Path, change: impl FnOnce(Option<&str>) -> Option<String>) -> std::io::Result<()> {
    let _one = hold_names();
    let Some(s) = change(names_if_any(p)?.as_deref()) else { return Ok(()) };
    std::fs::create_dir_all(p.parent().unwrap_or(p))?;
    write_names(p, &s)
}

/// Why a names list, or a name and note, couldn't be read or written, for the player.
pub fn trouble(p: &Path, e: &Error) -> String {
    let file = p.file_name().unwrap_or_default().to_string_lossy();
    match e.kind() {
        ErrorKind::InvalidData if locked(p) => "The names, the note or the picture of this hidden game can't be read any more. They were left as they are.".into(),
        ErrorKind::InvalidData => format!("YumeMiru can't read {file} in its folder data\\games, so it was left as it is. Open it in Notepad and save it with the encoding UTF-8."),
        _ => format!("YumeMiru can't use {file} right now. Another program may have it open. Try again in a moment."),
    }
}

/// What the player wrote about a game: their own name for it, and a note.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub name: String,
    pub note: String,
}

/// The name is in the first line. For a hidden game it's locked, like its names list.
pub fn about_file(root: &Path, game: &str) -> PathBuf {
    root.join(format!("data/games/{game}.about.{}", if hidden::is_code(game) { "bin" } else { "txt" }))
}

pub fn read_about(root: &Path, game: &str) -> About {
    let s = read_names(&about_file(root, game)).unwrap_or_default().replace("\r\n", "\n");
    let (name, note) = s.split_once('\n').unwrap_or((&s, ""));
    About { name: name.trim().into(), note: note.trim_end().into() }
}

pub fn write_about(root: &Path, game: &str, a: &About) -> std::io::Result<()> {
    let p = about_file(root, game);
    // Never over something that can't be read.
    names_if_any(&p)?;
    if *a == About::default() {
        return if p.exists() { std::fs::remove_file(p) } else { Ok(()) };
    }
    std::fs::create_dir_all(p.parent().unwrap_or(root))?;
    write_names(&p, &format!("{}\n{}\n", a.name.replace('\n', " "), a.note))
}

/// Games whose file was found damaged, until the player is told.
static DAMAGED: Mutex<Vec<String>> = Mutex::new(vec![]);

/// Was the file of this game damaged? Says so once.
pub fn was_damaged(game: &str) -> bool {
    let mut d = DAMAGED.lock().unwrap();
    let n = d.len();
    d.retain(|g| g != game);
    d.len() < n
}

/// The damaged files of a game that were put aside.
pub fn damaged(root: &Path, game: &str) -> Vec<PathBuf> {
    let start = format!("{game}{LINES}.damaged");
    let all = std::fs::read_dir(root.join("data/games")).into_iter().flatten().flatten().map(|e| e.path());
    all.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&start))).collect()
}

/// A damaged file is never deleted: maybe something in it can be saved. It gets a name that isn't taken, and a new one is
/// begun. Anything else that goes wrong leaves the file where it is.
pub fn open(root: &Path, game: &str) -> Result<Store, Box<dyn std::error::Error + Send + Sync>> {
    let p = lines(root, game);
    std::fs::create_dir_all(p.parent().unwrap_or(root))?;
    match Store::open(&p, vault::lock()) {
        Err(e) if store::damaged(&e) => {
            let to = (1..).map(|n| beside(&p, &format!(".damaged{n}"))).find(|t| !t.try_exists().unwrap_or(true)).unwrap();
            std::fs::rename(&p, &to)?;
            for end in ["-wal", "-shm"] {
                let _ = std::fs::rename(beside(&p, end), beside(&to, end));
            }
            log!("the saved translations of a game were damaged ({e}); they were put aside, and new ones begun");
            DAMAGED.lock().unwrap().push(game.into());
            Ok(Store::open(&p, vault::lock())?)
        }
        r => Ok(r?),
    }
}

/// To take everything out of it. A file that turns out to be damaged is an error then, not a new and empty one.
pub fn open_whole(root: &Path, game: &str) -> Result<Store, Box<dyn std::error::Error + Send + Sync>> {
    let s = open(root, game)?;
    if DAMAGED.lock().unwrap().iter().any(|g| g == game) {
        return Err("The saved translations of a game are damaged. The damaged file was kept in YumeMiru's folder data\\games, and new ones were begun.".into());
    }
    Ok(s)
}

/// A history as normal text, or all records, and how many lines of it can't be read any more.
pub fn as_text(root: &Path, game: Option<&str>) -> Result<(String, usize), Box<dyn std::error::Error + Send + Sync>> {
    let Some(g) = game else {
        let mut all: Vec<PathBuf> = files(root).into_iter().filter(|f| f.game.is_none()).map(|f| f.path).collect();
        all.sort();
        let (mut text, mut lost) = (String::new(), 0);
        for p in &all {
            let (s, n) = journal::read(p)?;
            text += &s;
            lost += n;
        }
        return Ok((text, lost));
    };
    let (all, lost) = open_whole(root, g)?.whole_history()?;
    Ok((store::as_text(&all, clock::written), lost))
}

/// Lock what earlier versions kept in plain text. The plain files go once everything in them is in its new place.
pub fn lock_old(root: &Path) {
    covers::lock_old(root);
    let mut n = 0;
    for f in files(root) {
        let r = match (&f.game, f.path.to_string_lossy().ends_with(OLD_HISTORY)) {
            (None, _) if f.path.extension().is_some_and(|e| e == "jsonl") && !log::PLAIN.load(Ordering::Relaxed) => {
                journal::lock_old(&f.path).map_err(Into::into)
            }
            (Some(g), true) => take_over(root, g, &f.path),
            // Opening it is enough.
            (Some(g), false) => open(root, g).map(|s| {
                n -= 1;
                drop(s)
            }),
            _ => continue,
        };
        match r {
            Ok(()) => n += 1,
            Err(e) => log!("couldn't lock an old saved file: {e}"),
        }
    }
    if n > 0 {
        log!("locked {n} saved files from an earlier version");
    }
}

fn take_over(root: &Path, game: &str, old: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let when = std::fs::metadata(old)?.modified()?.duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let all = from_text(&String::from_utf8_lossy(&std::fs::read(old)?), clock::read, when);
    let mut s = open(root, game)?;
    let before = s.history().len();
    s.say_all(&all)?;
    if s.history().len() != before + all.len() {
        return Err("a history couldn't be read back".into());
    }
    std::fs::remove_file(old)?;
    Ok(())
}

pub fn beside(p: &Path, end: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(end);
    s.into()
}

/// Everything that grows. The names lists aren't counted: they're tiny, and the player's own work.
pub fn files(root: &Path) -> Vec<Saved> {
    let look = |d: &str| std::fs::read_dir(root.join(d)).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let one = |path: PathBuf, game: Option<String>| {
        let all = [path.clone(), beside(&path, "-wal"), beside(&path, "-shm")];
        let m: Vec<_> = all.iter().filter_map(|p| std::fs::metadata(p).ok()).collect();
        let time = m.iter().filter_map(|m| m.modified().ok()).max().unwrap_or(UNIX_EPOCH);
        Saved { path, game, size: m.iter().map(|m| m.len()).sum(), time }
    };
    let mut v = Vec::new();
    for p in look("data/games") {
        let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        if let Some(g) = n.strip_suffix(OLD_HISTORY).or(n.strip_suffix(LINES)) {
            let g = g.to_string();
            v.push(one(p, Some(g)));
        }
    }
    v.extend(look("data/journal").into_iter().filter(|p| journal::is_one(p)).map(|p| one(p, None)));
    v
}

pub fn remove(p: &Path) {
    // While it's open the other two belong to it.
    if let Err(e) = std::fs::remove_file(p) {
        log!("couldn't delete a saved file yet: {e}");
        return;
    }
    for end in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(beside(p, end));
    }
}

/// Delete what's saved about a game, also what was put aside because it was damaged. Its names stay. While the game is open
/// its file is in use and can only be emptied.
pub fn clear(root: &Path, game: &str, playing: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let l = lines(root, game);
    let r = match l.try_exists() {
        Ok(false) => Ok(()),
        _ if playing => open(root, game).and_then(|s| Ok(s.clear_all()?)),
        _ => {
            remove(&l);
            Ok(())
        }
    };
    // Last, since opening the file can find that it's damaged.
    damaged(root, game).iter().for_each(|p| remove(p));
    // The player needn't be told of a file that's gone.
    was_damaged(game);
    r
}

/// Which files to delete, oldest first, until there's room again and a little to spare.
fn too_many(files: &[Saved], limit: u64, in_use: impl Fn(&Saved) -> bool) -> Vec<PathBuf> {
    let mut left: u64 = files.iter().map(|f| f.size).sum();
    if left < limit {
        return vec![];
    }
    let mut old: Vec<&Saved> = files.iter().filter(|f| f.size > 0 && !in_use(f)).collect();
    old.sort_by_key(|f| f.time);
    let mut out = Vec::new();
    for f in old {
        if left <= limit / 10 * 9 {
            break;
        }
        left -= f.size;
        out.push(f.path.clone());
    }
    out
}

/// The question about room comes back after this long, or as soon as a game is opened.
pub const ASK_AGAIN: Duration = Duration::from_secs(2 * 3600);

/// Keep to the limit. Says whether it has just become full.
pub fn make_room(root: &Path, limit_mb: u32, delete_oldest: bool, game: Option<&str>) -> bool {
    let limit = (limit_mb as u64) << 20;
    let sum = || files(root).iter().map(|f| f.size).sum::<u64>();
    if limit == 0 {
        FULL.store(false, Ordering::Relaxed);
        return false;
    }
    if delete_oldest {
        let now = journal::current();
        for p in too_many(&files(root), limit, |f| f.game.as_deref().is_some_and(|g| Some(g) == game) || Some(&f.path) == now.as_ref()) {
            remove(&p);
            log!("deleted an old saved file to make room");
        }
    }
    let full = sum() >= limit;
    let before = FULL.swap(full, Ordering::Relaxed);
    if full != before {
        log!("{}", if full { "the saved files are full" } else { "there's room for saved files again" });
    }
    full && !before
}

/// How long a game can be gone and still count as the same session.
const AWAY: Duration = Duration::from_secs(20);

/// The saved lines of a game at the start of a session.
enum Lines {
    /// There was no file yet.
    New,
    Known(Before),
    /// There was one, but it couldn't be opened. Then nobody knows what's new in it, and nothing is taken back.
    Unknown,
}

impl Lines {
    fn look(root: &Path, game: &str) -> Lines {
        if matches!(lines(root, game).try_exists(), Ok(false)) {
            return Lines::New;
        }
        if held(root, game) {
            log!("couldn't look at what's saved: another program has it");
            return Lines::Unknown;
        }
        open(root, game).and_then(|s| Ok(s.now()?)).map_or_else(
            |e| {
                log!("couldn't look at what's saved: {e}");
                Lines::Unknown
            },
            Lines::Known,
        )
    }
}

/// The names in a list, or `None` when there isn't one.
fn listed(p: &Path) -> std::io::Result<Option<Vec<String>>> {
    Ok(names_if_any(p)?.map(|s| entries(&s).into_iter().map(|e| e.0).collect()))
}

/// What was there when a game was opened, so that everything after it can be taken back.
pub struct Session {
    dir: PathBuf,
    names_at: PathBuf,
    game: String,
    window: isize,
    seen: Instant,
    began: i64,
    lines: Lines,
    /// The names in the list, or `None` when there wasn't one yet. An error when it couldn't be read.
    names: std::io::Result<Option<Vec<String>>>,
    journal: journal::Mark,
    /// Whether incognito is on for this game, as far as this session knows. Once it's switched on, `forget` has to follow.
    pub incognito: bool,
}

impl Session {
    pub fn start(root: &Path, game: &str, window: isize, incognito: bool) -> Session {
        let lines = Lines::look(root, game);
        let dir = root.join("data/games");
        let names = listed(&names_file(root, game));
        Session {
            began: clock::now(),
            lines,
            names,
            journal: journal::mark(),
            game: game.into(),
            window,
            seen: Instant::now(),
            names_at: names_file(root, game),
            dir,
            incognito,
        }
    }

    /// The game's files are called something else from now on.
    pub fn rename(&mut self, root: &Path, game: &str) {
        self.game = game.into();
        self.names_at = names_file(root, game);
    }

    /// Before something is saved for the first time: what couldn't be opened at the start may be free now.
    pub fn look_again(&mut self, root: &Path) {
        if matches!(self.lines, Lines::Unknown) {
            (self.lines, self.began) = (Lines::look(root, &self.game), clock::now());
        }
        if self.names.is_err() {
            self.names = listed(&self.names_at);
        }
    }

    /// Is this still the same session? A new window soon after the old one is the same game restarting.
    pub fn goes_on(&mut self, window: isize) -> bool {
        let same = window == 0 || window == self.window || self.seen.elapsed() < AWAY;
        if same && window != 0 {
            (self.window, self.seen) = (window, Instant::now());
        }
        same
    }

    /// Take back what was saved since the game was opened. What was there before stays. Nothing may have the files open.
    pub fn forget(&self) {
        let ok = |r: std::io::Result<()>| {
            if let Err(e) = r {
                log!("couldn't take back what was saved: {e}");
            }
        };
        let at = |end: &str| self.dir.join(format!("{}{end}", self.game));
        let l = at(LINES);
        match &self.lines {
            Lines::New if l.exists() => remove(&l),
            Lines::Known(b) if l.exists() => {
                if let Err(e) = Store::open(&l, vault::lock()).and_then(|s| s.back_to(b, self.began)) {
                    log!("couldn't take back the saved translations: {e}");
                }
            }
            Lines::Unknown => log!("the saved translations stay as they are: they couldn't be opened when the game was"),
            _ => {}
        }
        // Names that the player typed stay. Those that YumeMiru added by itself go.
        let n = self.names_at.clone();
        let one = hold_names();
        if let (Ok(before), Ok(s)) = (&self.names, read_names(&n)) {
            let old = before.clone().unwrap_or_default();
            let (added, own): (Vec<_>, Vec<_>) = entries(&s).into_iter().filter(|e| !old.contains(&e.0)).partition(|e| e.2);
            if before.is_none() && own.is_empty() {
                ok(std::fs::remove_file(&n));
            } else if !added.is_empty() {
                ok(write_names(&n, &added.iter().fold(s, |s, e| with_entry(&s, &e.0, None))));
            }
        }
        drop(one);
        journal::back_to(self.journal);
        log::restart();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;
    use yumemiru_core::glossary::guess_line;
    use yumemiru_core::layout::Kind;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yumemiru-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("data/games")).unwrap();
        d
    }

    #[test]
    fn the_oldest_files_go_first_but_never_the_ones_in_use() {
        let f = |n: &str, size, t| Saved { path: n.into(), game: Some(n.into()), size, time: UNIX_EPOCH + Duration::from_secs(t) };
        let v = [f("new", 40, 30), f("old", 30, 10), f("middle", 30, 20), f("playing", 30, 1)];
        let gone = |limit| too_many(&v, limit, |f| f.path == Path::new("playing"));
        assert!(gone(131).is_empty());
        assert_eq!(gone(120), [PathBuf::from("old")]);
        assert_eq!(gone(100), [PathBuf::from("old"), "middle".into()]);
        assert_eq!(gone(10).len(), 3);
    }

    #[test]
    fn only_this_session_is_taken_back() {
        let d = folder("session");
        let g = |n: &str| d.join("data/games").join(n);
        std::fs::write(g("a.names.txt"), "夢 = Dream\n").unwrap();
        let st = open(&d, "a").unwrap();
        st.put("はい", Kind::Prose, 0, "m", "Yes").unwrap();
        st.say("はい", "Yes").unwrap();
        drop(st);
        let mut s = Session::start(&d, "a", 1, false);
        // The clock of the database counts in whole seconds.
        s.began += 2;
        std::thread::sleep(Duration::from_millis(2100));
        std::fs::write(g("a.names.txt"), format!("夢 = Dream\n{}海 = Sea\n", guess_line("レオン", "Leon"))).unwrap();
        let st = open(&d, "a").unwrap();
        st.put("いいえ", Kind::Prose, 0, "m", "No").unwrap();
        st.say("いいえ", "No").unwrap();
        drop(st);
        s.forget();
        assert_eq!(std::fs::read_to_string(g("a.names.txt")).unwrap(), "夢 = Dream\n海 = Sea\n");
        let t = open(&d, "a").unwrap();
        assert_eq!(t.history().len(), 1);
        assert_eq!((t.count(), t.get("はい", Kind::Prose, 0, "m").as_deref()), (1, Some("Yes")));
        drop(t);
        // A game that was never played before leaves nothing at all.
        let s = Session::start(&d, "b", 1, false);
        std::fs::write(g("b.names.txt"), guess_line("レオン", "Leon")).unwrap();
        drop(open(&d, "b").unwrap());
        s.forget();
        let left: Vec<_> = files(&d).into_iter().filter(|f| f.game.as_deref() == Some("b")).collect();
        assert!(left.is_empty() && !g("b.names.txt").exists(), "{left:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn history(d: &Path) -> Vec<String> {
        open(d, "a").unwrap().history().into_iter().map(|l| l.en).collect()
    }

    #[test]
    fn lines_go_also_when_the_history_was_deleted_meanwhile() {
        let d = folder("numbers");
        let mut st = open(&d, "a").unwrap();
        // The clock was wrong once, and this line is from the future.
        st.say_all(&[(5, "一".into(), "One".into()), (clock::now() + 9999, "二".into(), "Two".into())]).unwrap();
        let s = Session::start(&d, "a", 1, false);
        st.say("三", "Three").unwrap();
        st.say_all(&[(5, "四".into(), "Four".into())]).unwrap();
        s.forget();
        assert_eq!(history(&d), ["One", "Two"]);
        st.clear_history().unwrap();
        // The numbers begin again at 1.
        st.say("三", "Three").unwrap();
        st.say_all(&[(6, "四".into(), "Four".into())]).unwrap();
        s.forget();
        assert!(history(&d).is_empty());
        drop(st);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn corrections_from_an_earlier_day_come_back() {
        let d = folder("corrections");
        let st = open(&d, "a").unwrap();
        for (jp, en) in [("はい", "Yes"), ("いいえ", "No"), ("夢", "Dream"), ("海", "Sea")] {
            st.say(jp, en).unwrap();
        }
        st.fix("はい", "Yep").unwrap();
        st.fix("海", "Ocean").unwrap();
        // Said with the player's own words from the start.
        st.say("はい", "Yep").unwrap();
        let s = Session::start(&d, "a", 1, false);
        st.fix("はい", "Yup").unwrap();
        st.fix("いいえ", "Nope").unwrap();
        st.fix("新", "New").unwrap();
        st.unfix("海").unwrap();
        s.forget();
        assert_eq!(history(&d), ["Yep", "No", "Dream", "Sea", "Yep"]);
        assert_eq!(st.own(), [("はい".to_string(), "Yep".to_string())], "one that was taken away stays away");
        // The translator's words are still behind them.
        st.unfix("はい").unwrap();
        assert_eq!(history(&d), ["Yes", "No", "Dream", "Sea", "Yep"]);
        drop(st);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn nothing_is_taken_back_from_a_file_that_couldnt_be_opened() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = folder("unopened");
        open(&d, "a").unwrap().say("夢", "Dream").unwrap();
        let names = names_file(&d, "a");
        std::fs::write(&names, guess_line("レオン", "Leon")).unwrap();
        let hold = |p| std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap();
        let h = (hold(lines(&d, "a")), hold(names.clone()));
        let mut s = Session::start(&d, "a", 1, false);
        drop(h);
        s.forget();
        assert_eq!(history(&d), ["Dream"]);
        assert_eq!(entries(&read_names(&names).unwrap()).len(), 1);
        // It's free before the first line is saved: from here on there's something to go back to.
        s.look_again(&d);
        open(&d, "a").unwrap().say("海", "Sea").unwrap();
        s.look_again(&d);
        s.forget();
        assert_eq!(history(&d), ["Dream"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn deleting_what_is_saved_takes_damaged_files_too() {
        let d = Temp::new("clear-all");
        for playing in [false, true] {
            // One of another game with a name like it, which stays.
            for game in ["gone", "gone.b"] {
                open(&d, game).unwrap().say("夢", "Dream").unwrap();
                std::fs::write(beside(&lines(&d, game), ".damaged1"), "Dream").unwrap();
            }
            std::fs::write(names_file(&d, "gone"), "夢 = Dream\n").unwrap();
            let used = playing.then(|| open(&d, "gone").unwrap());
            clear(&d, "gone", playing).unwrap();
            assert!(damaged(&d, "gone").is_empty() && names_file(&d, "gone").exists());
            assert_eq!(lines(&d, "gone").exists(), playing);
            assert!(used.is_none_or(|s| s.history().is_empty()));
            assert!(damaged(&d, "gone.b").len() == 1 && lines(&d, "gone.b").exists());
        }
        // It's found damaged only now.
        std::fs::write(lines(&d, "gone"), "no database ".repeat(100)).unwrap();
        clear(&d, "gone", true).unwrap();
        assert!(damaged(&d, "gone").is_empty() && !was_damaged("gone"));
        std::fs::remove_file(lines(&d, "gone")).unwrap();
        std::fs::write(beside(&lines(&d, "gone"), ".damaged1"), "Dream").unwrap();
        clear(&d, "gone", false).unwrap();
        assert!(damaged(&d, "gone").is_empty());
    }

    #[test]
    fn a_game_waits_a_moment_for_files_that_are_held() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = Temp::new("moment");
        assert!(!held(&d, "a"), "there are no files yet");
        std::fs::write(names_file(&d, "a"), "夢 = Dream\n").unwrap();
        let store = open(&d, "a").unwrap();
        assert!(!held(&d, "a"), "YumeMiru itself may have them open");
        drop(store);
        for p in [names_file(&d, "a"), lines(&d, "a")] {
            let h = std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap();
            assert!(held(&d, "a"));
            std::thread::scope(|s| {
                s.spawn(move || {
                    std::thread::sleep(Duration::from_millis(300));
                    drop(h);
                });
                let t = Instant::now();
                wait_for(&d, "a");
                assert!(!held(&d, "a") || t.elapsed() >= files::PATIENCE);
            });
        }
    }

    #[test]
    fn a_damaged_file_is_put_aside_and_a_new_one_begun() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = folder("damaged");
        let p = lines(&d, "a");
        for n in 1..3 {
            std::fs::write(&p, format!("this is no database at all, number {n}").repeat(200)).unwrap();
            open(&d, "a").unwrap().say("夢", "Dream").unwrap();
            assert_eq!(history(&d), ["Dream"]);
            assert_eq!(damaged(&d, "a").len(), n);
        }
        assert!(was_damaged("a") && !was_damaged("a"));
        assert_eq!(files(&d).len(), 1, "it doesn't count as a game of its own");
        // One that's only in use, or may not be written, stays where it is.
        let h = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(open(&d, "a").is_err());
        drop(h);
        assert_eq!((history(&d), damaged(&d, "a").len()), (vec!["Dream".to_string()], 2));
        // It belongs to the game, whatever that's called.
        hidden::rename(&d, "a", "hidden-00000001").unwrap();
        assert_eq!((damaged(&d, "a").len(), damaged(&d, "hidden-00000001").len()), (0, 2));
        assert!(hidden::erase(&d, "hidden-00000001"));
        assert_eq!(std::fs::read_dir(d.join("data/games")).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_names_list_that_cant_be_read_is_never_written_over() {
        let d = folder("unread");
        let p = names_file(&d, "a");
        change_names(&p, |s| s.map(|s| format!("{s}!"))).unwrap();
        assert!(!p.exists(), "whoever only changes a list doesn't begin one");
        for bad in [&b"\xE5\xA4\xA2 = Dream\n\xE6 = ?\n"[..], b"\xFF\xFE\x22"] {
            std::fs::write(&p, bad).unwrap();
            let e = change_names(&p, |_| panic!("it can't be read")).unwrap_err();
            assert!(trouble(&p, &e).contains("a.names.txt"));
            assert_eq!(std::fs::read(&p).unwrap(), bad);
        }
        let about = about_file(&d, "a");
        std::fs::write(&about, b"\xFF\xFE\x22").unwrap();
        assert!(write_about(&d, "a", &About::default()).is_err() && about.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn two_threads_can_add_names_at_once() {
        let d = folder("both");
        let p = names_file(&d, "a");
        std::thread::scope(|s| {
            for t in 0..4 {
                let p = &p;
                s.spawn(move || {
                    for n in 0..10 {
                        change_names(p, |s| Some(with_entry(s.unwrap_or_default(), &format!("名{t}の{n}"), Some("Name")))).unwrap();
                    }
                });
            }
        });
        assert_eq!(entries(&read_names(&p).unwrap()).len(), 40);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn old_files_are_locked_and_nothing_is_lost() {
        let d = folder("old");
        let g = d.join("data/games/a.history.txt");
        std::fs::write(&g, "──────── 2026-05-20 10.00 ────────\r\n\r\nはい\r\nYes\r\n\r\nいいえ\r\nNo\r\n\r\n").unwrap();
        std::fs::create_dir_all(d.join("data/journal")).unwrap();
        std::fs::write(d.join("data/journal/1.jsonl"), "{\"a\":1}\n{\"b\":2}\n").unwrap();
        lock_old(&d);
        assert!(!g.exists() && !d.join("data/journal/1.jsonl").exists());
        let h = open(&d, "a").unwrap().history();
        assert_eq!((h.len(), h[1].en.as_str(), clock::written(h[0].at).as_str()), (2, "No", "2026-05-20 10:00"));
        assert_eq!(journal::read(&d.join("data/journal/1.records")).unwrap(), ("{\"a\":1}\n{\"b\":2}\n".into(), 0));
        lock_old(&d);
        assert_eq!(open(&d, "a").unwrap().history().len(), 2, "a second time changes nothing");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_restart_of_the_game_is_the_same_session() {
        let mut s = Session::start(Path::new("nowhere"), "a", 5, false);
        assert!(s.goes_on(5) && s.goes_on(0) && s.goes_on(6));
        s.seen = Instant::now() - Duration::from_secs(60);
        assert!(s.goes_on(6), "back from another window");
        s.seen = Instant::now() - Duration::from_secs(60);
        assert!(!s.goes_on(7));
    }
}
