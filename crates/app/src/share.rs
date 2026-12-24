//! Names and translations as a file, for a backup or another PC. What's saved is locked to this Windows account, so a copy of
//! the folder can't be read elsewhere. This file can, by anyone.

use crate::{clock, files, hidden, log, saved};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use yumemiru_core::glossary::{entries, merged};
use yumemiru_core::store::Line;

/// No file is larger than this, so that a wrong one doesn't fill the memory.
const LARGEST: u64 = 1 << 30;

#[derive(Serialize, Deserialize, Default)]
struct File {
    /// The version of this kind of file.
    yumemiru: u32,
    games: Vec<Game>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Game {
    /// As its files are called. Empty for a hidden game that was exported by itself.
    name: String,
    /// It was hidden, so it only goes into a game that's hidden here too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
    shown_as: String,
    note: String,
    names: String,
    own_words: Vec<(String, String)>,
    history: Vec<(String, String, String)>,
    translations: Vec<(String, i64, i64, String, String)>,
}

/// What came in.
#[derive(Default, Debug, PartialEq)]
pub struct Got {
    games: usize,
    names: usize,
    /// Names the player had written differently here. Those stay.
    kept: usize,
    lines: usize,
    /// Hidden games in the file that aren't among the hidden ones here.
    left_out: usize,
}

impl Got {
    pub fn text(&self) -> String {
        let n = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        let hidden = match self.left_out {
            0 => String::new(),
            1 => " One hidden game was left out. To add it, import on the page of the hidden games. If it isn't hidden here yet, hide it first.".into(),
            n => format!(" {n} hidden games were left out. To add them, import on the page of the hidden games. Those that aren't hidden here yet have to be hidden first."),
        };
        if self.names + self.lines + self.kept == 0 {
            let s = if self.games == 0 && self.left_out > 0 { "Nothing was added." } else { "Everything in the file is already here." };
            return s.to_string() + &hidden;
        }
        let new: Vec<String> = [(self.names, "name"), (self.lines, "line")].iter().filter(|x| x.0 > 0).map(|x| n(x.0, x.1)).collect();
        let mut s = if new.is_empty() { "Nothing new was added".into() } else { format!("Added {}", new.join(" and ")) };
        if self.games > 1 && !new.is_empty() {
            s += &format!(" in {} games", self.games);
        }
        s += ".";
        if self.kept > 0 {
            s += &format!(
                " {} of yours {} different in the file and stayed as {}.",
                n(self.kept, "name"),
                if self.kept == 1 { "was" } else { "were" },
                if self.kept == 1 { "it was" } else { "they were" }
            );
        }
        s + &hidden
    }
}

/// The file could say anything, and this becomes part of a path.
pub fn fits(name: &str) -> bool {
    let first = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device =
        matches!(&first[..], "CON" | "PRN" | "AUX" | "NUL") || first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT"));
    !name.is_empty()
        && name.chars().count() < 150
        && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && !name.starts_with([' ', '.'])
        && !name.ends_with([' ', '.'])
        && !device
        && !hidden::is_code(name)
}

/// Everything about a game, and how many lines of it can't be read any more.
fn one(root: &Path, game: &str) -> Result<(Game, usize), String> {
    let about = saved::about_file(root, game);
    // `read_about` says nothing about one that's there but can't be read.
    saved::names_if_any(&about).map_err(|e| saved::trouble(&about, &e))?;
    let a = saved::read_about(root, game);
    let p = saved::names_file(root, game);
    let secret = hidden::is_code(game);
    let mut lost = 0;
    let mut g = Game {
        name: if secret { String::new() } else { game.into() },
        hidden: secret,
        shown_as: a.name,
        note: a.note,
        names: saved::names_if_any(&p).map_err(|e| saved::trouble(&p, &e))?.unwrap_or_default(),
        ..Default::default()
    };
    if saved::lines(root, game).exists() {
        let s = saved::open_whole(root, game).map_err(|e| e.to_string())?;
        let (own, a) = s.all_own().map_err(|e| e.to_string())?;
        let (history, b) = s.whole_history().map_err(|e| e.to_string())?;
        let (lines, c) = s.lines().map_err(|e| e.to_string())?;
        lost = a + b + c;
        g.own_words = own;
        g.history = history.into_iter().map(|l| (clock::written(l.at), l.jp, l.en)).collect();
        g.translations = lines.into_iter().map(|l| (l.jp, l.kind, l.terms, l.model, l.en)).collect();
    }
    Ok((g, lost))
}

/// What to tell the player when lines are missing in a file that was written.
pub fn left_out(lost: usize) -> Option<String> {
    match lost {
        0 => None,
        1 => Some("The file was written, but one saved line can't be read any more and isn't in it.".into()),
        n => Some(format!("The file was written, but {n} saved lines can't be read any more and aren't in it.")),
    }
}

/// Everything about one game, or about all that aren't hidden. Says how many lines are missing because they can't be read
/// any more.
pub fn write(root: &Path, game: Option<&str>, to: &Path) -> Result<usize, String> {
    let mut names: Vec<String> = match game {
        Some(g) => vec![g.into()],
        None => {
            let all =
                std::fs::read_dir(root.join("data/games")).and_then(|d| d.collect::<Result<Vec<_>, _>>()).map_err(|e| e.to_string())?;
            let all = all.iter().map(|e| e.file_name().to_string_lossy().into_owned());
            all.filter_map(|f| [".sqlite", ".names.txt", ".about.txt"].iter().find_map(|end| f.strip_suffix(end)).map(str::to_string))
                .filter(|g| fits(g))
                .collect()
        }
    };
    names.sort();
    names.dedup();
    save(names.iter().map(|g| one(root, g)).collect::<Result<_, _>>()?, to, LARGEST)
}

/// A hidden game: the name of its program, and what its files are called.
pub type Secret = (String, String);

/// Everything about all hidden games.
pub fn write_hidden(root: &Path, all: &[Secret], to: &Path) -> Result<usize, String> {
    let named = |(name, code): &Secret| one(root, code).map(|(g, lost)| (Game { name: name.clone(), ..g }, lost));
    save(all.iter().map(named).collect::<Result<_, String>>()?, to, LARGEST)
}

fn save(all: Vec<(Game, usize)>, to: &Path, most: u64) -> Result<usize, String> {
    let lost = all.iter().map(|g| g.1).sum();
    let games = all.into_iter().map(|g| g.0).collect();
    let s = serde_json::to_string_pretty(&File { yumemiru: 1, games }).map_err(|e| e.to_string())?;
    if s.len() as u64 > most {
        return Err("It would be so large that it couldn't be imported again. Export the games one at a time.".into());
    }
    files::write_out(to, s.as_bytes()).map_err(|e| e.to_string())?;
    Ok(lost)
}

fn load(from: &Path) -> Result<String, String> {
    if std::fs::metadata(from).map_err(|e| e.to_string())?.len() > LARGEST {
        return Err("It's too large to be from YumeMiru.".into());
    }
    let b = std::fs::read(from).map_err(|e| e.to_string())?;
    // UTF-16 that doesn't say so looks like text with a zero after every letter.
    let s = files::text(&b).filter(|s| !s.contains('\0'));
    s.ok_or("YumeMiru can't read the letters in this file. Open it in Notepad, save it with the encoding UTF-8, and try again.".into())
}

fn parse(s: &str) -> Result<File, String> {
    match serde_json::from_str::<File>(s) {
        Ok(f) if f.yumemiru == 1 => Ok(f),
        Ok(f) if f.yumemiru > 1 => Err("It was made with a newer YumeMiru. Update this one first.".into()),
        _ => Err("It isn't a file that YumeMiru exported, or it's damaged.".into()),
    }
}

/// What an entry in a file belongs to here, if that's a hidden game.
fn code<'a>(secret: &'a [Secret], g: &Game) -> Option<&'a str> {
    secret.iter().find(|s| s.0.eq_ignore_ascii_case(&g.name)).map(|s| s.1.as_str())
}

/// The game in the file that belongs to this one. Its program may be called something else on another PC. What was hidden
/// there, or is hidden here, doesn't go into one that isn't.
fn chosen(f: File, game: &str, secret: &[Secret]) -> Result<Game, String> {
    let mine = |g: &Game| g.name == game || code(secret, g) == Some(game);
    let n = f.games.iter().position(mine).or((f.games.len() == 1).then_some(0));
    let g = n.and_then(|n| f.games.into_iter().nth(n)).ok_or("This game isn't in the file.")?;
    if !hidden::is_code(game) && (g.hidden || code(secret, &g).is_some()) {
        return Err("What's in the file is of a hidden game. Hide the game here first, then import it there.".into());
    }
    Ok(g)
}

fn take_names(root: &Path, game: &str, new: &str, got: &mut Got) -> Result<(), String> {
    let p = saved::names_file(root, game);
    saved::change_names(&p, |now| {
        let (s, added, kept) = merged(now.unwrap_or_default(), new);
        got.kept += kept;
        got.names += added;
        (added > 0).then_some(s)
    })
    .map_err(|e| saved::trouble(&p, &e))
}

/// Add what's in here to what there is. Nothing the player has is replaced.
fn take(root: &Path, game: &str, g: Game, got: &mut Got) -> Result<(), String> {
    let wrong = |e: Box<dyn std::error::Error + Send + Sync>| e.to_string();
    take_names(root, game, &g.names, got)?;
    let mut a = saved::read_about(root, game);
    if a.name.is_empty() && !g.shown_as.is_empty() || a.note.is_empty() && !g.note.is_empty() {
        a.name = if a.name.is_empty() { g.shown_as } else { a.name };
        a.note = if a.note.is_empty() { g.note } else { a.note };
        saved::write_about(root, game, &a).map_err(|e| e.to_string())?;
    }
    if !(g.own_words.is_empty() && g.history.is_empty() && g.translations.is_empty()) {
        let mut s = saved::open(root, game).map_err(wrong)?;
        let there: HashSet<(String, String, String)> = s.history().into_iter().map(|l| (clock::written(l.at), l.jp, l.en)).collect();
        let new: Vec<_> = g
            .history
            .into_iter()
            .filter(|l| !there.contains(l))
            .map(|(at, jp, en)| (clock::read(&at).unwrap_or_else(clock::now), jp, en))
            .collect();
        let lines: Vec<Line> = g.translations.into_iter().map(|(jp, kind, terms, model, en)| Line { jp, kind, terms, model, en }).collect();
        let before = s.count();
        s.say_all(&new).map_err(|e| e.to_string())?;
        s.add(&lines, &g.own_words).map_err(|e| e.to_string())?;
        got.lines += (s.count() - before).max(new.len() as i64) as usize;
    }
    got.games += 1;
    Ok(())
}

/// Bring a file in: into this game, or into every game it's about. `secret` are all hidden games here, and nothing of them
/// may show up in the open. They're only added to when they're shown (`unlocked`).
pub fn read(root: &Path, game: Option<&str>, secret: &[Secret], unlocked: bool, from: &Path) -> Result<Got, String> {
    let f = parse(&load(from)?)?;
    let mut got = Got::default();
    if let Some(g) = game {
        take(root, g, chosen(f, g, secret)?, &mut got)?;
    } else {
        for g in f.games.into_iter().filter(|g| fits(&g.name)) {
            match code(secret, &g) {
                Some(c) if unlocked => take(root, c, g, &mut got)?,
                Some(_) => got.left_out += 1,
                None if g.hidden => got.left_out += 1,
                None => {
                    let name = g.name.clone();
                    take(root, &name, g, &mut got)?;
                }
            }
        }
        if got.games + got.left_out == 0 {
            return Err("There's no game in it that can be used here. Open the game in YumeMiru, and import it there.".into());
        }
    }
    log!("imported {} names and {} lines for {} games", got.names, got.lines, got.games);
    Ok(got)
}

/// Only the names, one per line, to give to someone else.
pub fn write_names(root: &Path, game: &str, to: &Path) -> Result<(), String> {
    let p = saved::names_file(root, game);
    let s = saved::names_if_any(&p).map_err(|e| saved::trouble(&p, &e))?.unwrap_or_default();
    files::write_out(to, s.as_bytes()).map_err(|e| e.to_string())
}

/// Names from such a list, or out of a whole export.
pub fn read_names(root: &Path, game: &str, secret: &[Secret], from: &Path) -> Result<Got, String> {
    let s = load(from)?;
    let new = if s.trim_start().starts_with('{') { chosen(parse(&s)?, game, secret)?.names } else { s };
    if entries(&new).is_empty() {
        return Err("There are no names in it. Each needs a line like this: リナ = Rina".into());
    }
    let mut got = Got::default();
    take_names(root, game, &new, &mut got)?;
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;
    use yumemiru_core::layout::Kind;
    use yumemiru_core::store::Store;

    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("yumemiru-share-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("data/games")).unwrap();
        d
    }

    #[test]
    fn a_game_goes_to_another_pc_and_nothing_there_is_lost() {
        let (a, b) = (folder("a"), folder("b"));
        let file = a.join("out.yumemiru");
        std::fs::write(saved::names_file(&a, "My Game"), "リナ = Rina (she)\n健太 = Kenta\n海 = Sea\n").unwrap();
        saved::write_about(&a, "My Game", &saved::About { name: "夏の日".into(), note: "stopped at\nthe shrine".into() }).unwrap();
        let s = saved::open(&a, "My Game").unwrap();
        s.put("はい。", Kind::Prose, 7, "m", "Yes.").unwrap();
        s.put("開始", Kind::Label, 0, "m", "Start").unwrap();
        s.say("はい。", "Yes.").unwrap();
        s.fix("いいえ。", "Nope.").unwrap();
        drop(s);
        std::fs::write(saved::names_file(&a, "hidden-00000001").with_extension("txt"), "").unwrap();
        write(&a, None, &file).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("hidden-"));

        std::fs::write(saved::names_file(&b, "My Game"), "健太 = Ken\n").unwrap();
        let got = read(&b, None, &[], true, &file).unwrap();
        assert_eq!(got, Got { games: 1, names: 2, kept: 1, lines: 2, left_out: 0 });
        assert_eq!(std::fs::read_to_string(saved::names_file(&b, "My Game")).unwrap(), "健太 = Ken\nリナ = Rina (she)\n海 = Sea\n");
        assert_eq!(saved::read_about(&b, "My Game").note, "stopped at\nthe shrine");
        let s = saved::open(&b, "My Game").unwrap();
        assert_eq!(s.get("はい。", Kind::Prose, 7, "m").as_deref(), Some("Yes."));
        assert_eq!(s.get("開始", Kind::Label, 0, "m").as_deref(), Some("Start"));
        assert_eq!((s.history().len(), s.own()), (1, vec![("いいえ。".to_string(), "Nope.".to_string())]));
        drop(s);
        // A second time adds nothing.
        assert_eq!(read(&b, None, &[], true, &file).unwrap(), Got { games: 1, names: 0, kept: 1, lines: 0, left_out: 0 });
        // Into a game whose program has another name.
        assert_eq!(read(&b, Some("game_v2"), &[], true, &file).unwrap().names, 3);
        assert_eq!(read_names(&b, "third", &[], &file).unwrap().names, 3);
        assert_eq!(read_names(&b, "third", &[], &file).unwrap().text(), "Everything in the file is already here.");
        assert_eq!(got.text(), "Added 2 names and 2 lines. 1 name of yours was different in the file and stayed as it was.");
        for d in [a, b] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn hidden_games_go_together_and_stay_hidden() {
        let (a, b) = (Temp::new("share-secret-a"), Temp::new("share-secret-b"));
        let secret = |code: &str| [("Quiet Game".to_string(), code.to_string())];
        saved::write_names(&saved::names_file(&a, "hidden-00000001"), "リナ = Rina\n").unwrap();
        let file = a.join("all.yumemiru");
        write_hidden(&a, &secret("hidden-00000001"), &file).unwrap();
        // It isn't hidden over there yet.
        let got = read(&b, None, &[], true, &file).unwrap();
        assert_eq!(got, Got { left_out: 1, ..Got::default() });
        assert!(got.text().starts_with("Nothing was added. One hidden game was left out."));
        assert!(!saved::names_file(&b, "Quiet Game").exists());
        let got = read(&b, None, &secret("hidden-0000000b"), true, &file).unwrap();
        assert_eq!((got.names, got.text().as_str()), (1, "Added 1 name."));
        assert!(saved::read_names(&saved::names_file(&b, "hidden-0000000b")).unwrap().contains("Rina"));
        assert!(!saved::names_file(&b, "Quiet Game").exists());
    }

    #[test]
    fn nothing_of_a_hidden_game_comes_into_the_open() {
        let (a, b) = (Temp::new("share-open-a"), Temp::new("share-open-b"));
        let secret = [("Quiet Game".to_string(), "hidden-0000000b".to_string())];
        let list = |g: &str| saved::names_file(&b, g);
        for (what, game) in [("alone", "hidden-00000001"), ("before", "Quiet Game")] {
            saved::write_names(&saved::names_file(&a, game), "リナ = Rina\n").unwrap();
            // Exported by itself while it was hidden, or before that.
            let file = a.join(what);
            write(&a, Some(game), &file).unwrap();
            // A game that isn't hidden was chosen for it.
            for into in ["Quiet Game", "Other"] {
                assert!(read(&b, Some(into), &secret, true, &file).unwrap_err().contains("hidden game"), "{what} {into}");
                assert!(read_names(&b, into, &secret, &file).is_err() && !list(into).exists());
            }
        }
        // Without the PIN nothing is added to it either.
        let got = read(&b, None, &secret, false, &a.join("before")).unwrap();
        assert_eq!(got, Got { left_out: 1, ..Got::default() });
        assert!(!list("Quiet Game").exists() && !list("hidden-0000000b").exists());
        assert_eq!(read(&b, Some("hidden-0000000b"), &secret, true, &a.join("alone")).unwrap().names, 1);
    }

    struct OtherKey;
    impl yumemiru_core::store::Lock for OtherKey {
        fn mark(&self, s: &str) -> Vec<u8> {
            s.into()
        }
        fn hide_bytes(&self, _: &[u8]) -> Vec<u8> {
            vec![9; 60]
        }
        fn show_bytes(&self, _: &[u8]) -> Option<Vec<u8>> {
            None
        }
    }

    #[test]
    fn a_backup_says_what_is_missing() {
        let d = Temp::new("share-lost");
        let s = saved::open(&d, "a").unwrap();
        s.say("朝だ。", "It's morning.").unwrap();
        s.put("はい", Kind::Label, 0, "m", "Yes").unwrap();
        drop(s);
        let file = d.join("a.yumemiru");
        assert_eq!(write(&d, None, &file), Ok(0));
        // Two lines that were locked with another key.
        let s = Store::open(&saved::lines(&d, "a"), std::sync::Arc::new(OtherKey)).unwrap();
        s.say("雨だ。", "It's raining.").unwrap();
        s.put("いいえ", Kind::Label, 0, "m", "No").unwrap();
        drop(s);
        assert_eq!(write(&d, None, &file), Ok(2));
        assert!(left_out(0).is_none() && left_out(2).unwrap().contains("2 saved lines"));
        // One that isn't a database any more. The backup from before stays.
        let before = std::fs::read(&file).unwrap();
        std::fs::write(saved::lines(&d, "a"), [7u8; 5000]).unwrap();
        assert!(write(&d, Some("a"), &file).unwrap_err().contains("damaged"));
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert!(save(vec![], &file, 5).unwrap_err().contains("so large"));
    }

    #[test]
    fn a_names_list_from_any_editor_comes_in_right_or_not_at_all() {
        let d = Temp::new("share-editors");
        let f = d.join("names.txt");
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let jis = [&[0x83, 0x8A, 0x83, 0x69][..], b" = Rina\r\n"].concat();
        for (n, b) in [jis, wide("\u{feff}リナ = Rina\r\n"), "\u{feff}リナ = Rina\r\n".into()].iter().enumerate() {
            let game = n.to_string();
            std::fs::write(&f, b).unwrap();
            assert_eq!(read_names(&d, &game, &[], &f).unwrap().names, 1);
            assert_eq!(entries(&saved::read_names(&saved::names_file(&d, &game)).unwrap()), [("リナ".into(), "Rina".into(), false)]);
        }
        // Another kind of letters, one letter broken, and UTF-16 that doesn't say so.
        for b in [b"Caf\xE9 = Caf\xE9\n".to_vec(), b"\xE5\xA4\xA2 = Dream\n\xE6 = ?\n".to_vec(), wide("夢 = Dream\n")] {
            std::fs::write(&f, b).unwrap();
            assert!(read_names(&d, "bad", &[], &f).unwrap_err().contains("UTF-8"));
        }
        assert!(!saved::names_file(&d, "bad").exists());
    }

    #[test]
    fn only_files_of_ours_and_only_into_our_folder() {
        for bad in ["", "..", "../x", "a\\b", "C:x", "hidden-00000001", "con", "NUL.txt", " a", "a.", "a\nb"] {
            assert!(!fits(bad), "{bad:?}");
        }
        assert!(fits("SomeGame.ver1.87 - Game") && fits("魔女の家") && fits("Concert"));
        let d = folder("bad");
        let f = d.join("x");
        for (s, says) in [
            ("hello", "isn't a file"),
            ("{\"yumemiru\":2,\"games\":[]}", "newer"),
            ("{\"yumemiru\":1,\"games\":[{\"name\":\"../../x\",\"names\":\"a = b\"}]}", "no game in it"),
        ] {
            std::fs::write(&f, s).unwrap();
            assert!(read(&d, None, &[], true, &f).unwrap_err().contains(says), "{s}");
        }
        std::fs::write(&f, "hello").unwrap();
        assert!(read_names(&d, "g", &[], &f).is_err());
        std::fs::write(&f, "\u{feff}夢 = Dream\r\n").unwrap();
        assert_eq!(read_names(&d, "g", &[], &f).unwrap().names, 1);
        assert_eq!(std::fs::read_dir(d.join("data/games")).unwrap().count(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }
}
