//! Games that are only shown after a PIN. What's saved for them is kept like for any other game, but under a code name, and
//! the list itself is a locked file. This keeps them from people who look at YumeMiru or at its folder.

use crate::{covers, files, log, saved, vault};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use toml::Table;
use yumemiru_core::store::Lock;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Hidden {
    pub exe: String,
    /// What its files are called.
    pub code: String,
}

/// What `data/private.bin` holds.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Private {
    /// Scrambled, and what it was scrambled with.
    pin: String,
    salt: String,
    pub games: Vec<Hidden>,
    /// Their own settings, by code name.
    pub settings: Table,
    /// Names whose files go as soon as nothing uses them any more. That can be after the next start.
    pub leaving: Vec<String>,
}

const CODE: &str = "hidden-";

/// Is this a code name, not the name of a program?
pub fn is_code(name: &str) -> bool {
    name.strip_prefix(CODE).is_some_and(|c| c.len() == 8 && c.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn file(root: &Path) -> PathBuf {
    root.join("data/private.bin")
}

fn letters(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

impl Private {
    /// `Err` is for the player, and then nothing was changed.
    pub fn load(root: &Path) -> Result<Private, String> {
        Self::with(root, &*vault::lock())
    }

    /// A list from another PC or account is put aside. It comes back together with its key.
    fn with(root: &Path, lock: &dyn Lock) -> Result<Private, String> {
        let p = file(root);
        let read = |p: &Path| files::read(p).map_err(|e| files::held(p, e));
        let opened = |b: &[u8]| -> Option<Private> { serde_json::from_str(&lock.show(b)?).ok() };
        let here = read(&p)?;
        if let Some(l) = here.as_deref().and_then(opened) {
            return Ok(l);
        }
        let mut mine = None;
        for old in files::others(&p, "private.old") {
            if let Some(l) = read(&old)?.as_deref().and_then(opened) {
                mine = Some((old, l));
                break;
            }
        }
        if here.is_some() {
            log!("the list of hidden games can't be opened on this Windows account");
            files::rename(&p, &files::aside(&p))?;
        }
        let Some((old, l)) = mine else { return Ok(Private::default()) };
        files::rename(&old, &p)?;
        Ok(l)
    }

    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        let p = file(root);
        if *self == Private::default() {
            return if p.exists() { std::fs::remove_file(p) } else { Ok(()) };
        }
        let s = serde_json::to_string(self).map_err(std::io::Error::other)?;
        files::write(&p, &vault::lock().hide(&s))
    }

    pub fn has_pin(&self) -> bool {
        !self.pin.is_empty()
    }

    pub fn set_pin(&mut self, pin: &str) {
        self.salt = letters(&vault::random_bytes::<16>());
        self.pin = letters(&vault::scramble(pin, &self.salt));
    }

    pub fn fits(&self, pin: &str) -> bool {
        self.has_pin() && letters(&vault::scramble(pin, &self.salt)) == self.pin
    }

    pub fn code_of(&self, exe: &str) -> Option<&str> {
        self.games.iter().find(|g| g.exe.eq_ignore_ascii_case(exe)).map(|g| g.code.as_str())
    }

    pub fn exe_of(&self, code: &str) -> Option<&str> {
        self.games.iter().find(|g| g.code == code).map(|g| g.exe.as_str())
    }

    pub fn new_code() -> String {
        format!("{CODE}{}", letters(&vault::random_bytes::<4>()))
    }
}

/// The names, the note and the cover of a game. The cover may still be where earlier versions kept it.
fn small(root: &Path, game: &str) -> [PathBuf; 4] {
    [saved::names_file(root, game), saved::about_file(root, game), covers::own(root, game), covers::plain(root, game)]
}

/// Whether there's such a file. When Windows can't say, there is one.
fn there(p: &Path) -> bool {
    p.try_exists().unwrap_or(true)
}

/// Give everything that's saved for a game another name. A file that's in use is copied. The old one is then emptied,
/// and the caller has to delete it when it's free. After an error everything is still there under the old name.
pub fn rename(root: &Path, from: &str, to: &str) -> Result<(), String> {
    if there(&saved::lines(root, to)) || small(root, to).iter().any(|p| there(p)) || !saved::damaged(root, to).is_empty() {
        return Err(format!(
            "There are already saved files of a game called {to}, in YumeMiru's folder data\\games. Move those somewhere else first."
        ));
    }
    let _one = saved::hold_names();
    let mut made = vec![];
    let r = copy_small(root, from, to, &mut made).and_then(|_| {
        move_lines(root, from, to).map_err(|e| {
            log!("couldn't rename saved files: {e}");
            "The saved files of this game couldn't be moved. Close the game and try again.".to_string()
        })
    });
    if r.is_err() {
        let _ = move_damaged(root, to, from);
    }
    // Only now is all of it under the new name.
    for p in if r.is_ok() { small(root, from).to_vec() } else { made } {
        let _ = std::fs::remove_file(p);
    }
    r
}

/// The copies are listed in `made`, so that they can go again if something else fails.
fn copy_small(root: &Path, from: &str, to: &str, made: &mut Vec<PathBuf>) -> Result<(), String> {
    let [names, about, cover, plain] = small(root, from);
    let [new_names, new_about, new_cover, _] = small(root, to);
    // All of them may be locked under one of the names and not under the other.
    for (a, b) in [(names, new_names), (about, new_about)] {
        let Some(s) = saved::names_if_any(&a).map_err(|e| saved::trouble(&a, &e))? else { continue };
        saved::write_names(&b, &s).map_err(|e| saved::trouble(&b, &e))?;
        made.push(b);
    }
    if let Some(cover) = [cover, plain].into_iter().find(|p| there(p)) {
        covers::read(&cover).and_then(|c| covers::write(&new_cover, &c)).map_err(|e| saved::trouble(&cover, &e))?;
        made.push(new_cover);
    }
    Ok(())
}

/// What was put aside because it couldn't be read.
fn move_damaged(root: &Path, from: &str, to: &str) -> Result<(), String> {
    for p in saved::damaged(root, from) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().replacen(from, to, 1);
        std::fs::rename(&p, p.with_file_name(name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn move_lines(root: &Path, from: &str, to: &str) -> Result<(), String> {
    let (a, b) = (saved::lines(root, from), saved::lines(root, to));
    if there(&a) {
        // Puts everything into the one file first.
        drop(saved::open(root, from).map_err(|e| e.to_string())?);
    }
    move_damaged(root, from, to)?;
    if there(&a) {
        let whole = std::fs::metadata(saved::beside(&a, "-wal")).map_or(true, |m| m.len() == 0);
        if whole && std::fs::rename(&a, &b).is_ok() {
            for end in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(saved::beside(&a, end));
            }
        } else {
            let s = saved::open(root, from).map_err(|e| e.to_string())?;
            if let Err(e) = s.copy_to(&b) {
                let _ = std::fs::remove_file(&b);
                return Err(e.to_string());
            }
            if let Err(e) = s.clear_all() {
                log!("couldn't empty the old file: {e}");
            }
        }
    }
    Ok(())
}

/// Everything saved for a game goes, its names too. Says whether nothing is left.
pub fn erase(root: &Path, game: &str) -> bool {
    let _one = saved::hold_names();
    let l = saved::lines(root, game);
    let small = small(root, game);
    for p in small.iter().chain([&l]).chain(&saved::damaged(root, game)) {
        let _ = std::fs::remove_file(p);
    }
    if there(&l) {
        return false;
    }
    for end in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(saved::beside(&l, end));
    }
    !small.iter().any(|p| there(p)) && saved::damaged(root, game).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use yumemiru_core::layout::Kind;

    #[test]
    fn a_hidden_game_leaves_no_name_and_comes_back_whole() {
        let d = std::env::temp_dir().join(format!("yumemiru-hidden-{}", std::process::id()));
        std::fs::create_dir_all(d.join("data/games")).unwrap();
        let s = saved::open(&d, "My Game").unwrap();
        s.put("夢", Kind::Prose, 0, "m", "Dream").unwrap();
        s.say("夢", "Dream").unwrap();
        // Still open, as while the game runs: it's copied, and the old file has nothing in it any more.
        rename(&d, "My Game", "hidden-00000001").unwrap();
        assert_eq!(saved::open(&d, "hidden-00000001").unwrap().history()[0].en, "Dream");
        assert!(s.history().is_empty() && !erase(&d, "My Game"));
        drop(s);
        assert!(erase(&d, "My Game"));
        rename(&d, "hidden-00000001", "My Game").unwrap();
        std::fs::write(saved::names_file(&d, "My Game"), "ミナ = Mina\n").unwrap();
        let about = saved::About { name: "My Game, mine".into(), note: "夏の日\nstopped at the shrine".into() };
        saved::write_about(&d, "My Game", &about).unwrap();
        std::fs::write(covers::own(&d, "My Game"), "a picture of My Game").unwrap();
        assert_eq!(saved::read_about(&d, "My Game"), about);
        let code = Private::new_code();
        assert!(is_code(&code) && !is_code("hidden-object game"));
        rename(&d, "My Game", &code).unwrap();
        let mut p = Private::default();
        p.set_pin("2580");
        p.games.push(Hidden { exe: "D:\\My Game\\a.exe".into(), code: code.clone() });
        p.save(&d).unwrap();
        for f in std::fs::read_dir(d.join("data")).unwrap().chain(std::fs::read_dir(d.join("data/games")).unwrap()).flatten() {
            assert!(!f.file_name().to_string_lossy().contains("My Game"));
            if f.path().is_file() {
                let b = String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).to_string();
                assert!(!b.contains("Mina") && !b.contains("shrine") && !b.contains("Dream") && !b.contains("My Game"), "{:?}", f.path());
            }
        }
        let q = Private::load(&d).unwrap();
        assert_eq!(q, p);
        assert!(q.fits("2580") && !q.fits("2581") && !q.fits(""));
        assert_eq!(saved::open(&d, &code).unwrap().history()[0].en, "Dream");
        assert_eq!(saved::read_about(&d, &code), about);
        assert_eq!(covers::read(&covers::own(&d, &code)).unwrap(), b"a picture of My Game");
        rename(&d, &code, "My Game").unwrap();
        assert_eq!(saved::read_about(&d, "My Game"), about);
        assert_eq!(std::fs::read(covers::own(&d, "My Game")).unwrap(), b"a picture of My Game");
        assert_eq!(std::fs::read_to_string(d.join("data/games/My Game.names.txt")).unwrap(), "ミナ = Mina\n");
        assert_eq!(saved::open(&d, "My Game").unwrap().history().len(), 1);
        rename(&d, "My Game", &code).unwrap();
        erase(&d, &code);
        assert_eq!(std::fs::read_dir(d.join("data/games")).unwrap().count(), 0);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_game_keeps_all_its_files_when_one_cant_be_moved() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("yumemiru-half-hidden-{}", std::process::id()));
        std::fs::create_dir_all(d.join("data/games")).unwrap();
        let code = "hidden-00000001";
        saved::open(&d, "a").unwrap().say("夢", "Dream").unwrap();
        saved::write_about(&d, "a", &saved::About { name: "Mine".into(), note: String::new() }).unwrap();
        std::fs::write(covers::own(&d, "a"), "picture").unwrap();
        let names = saved::names_file(&d, "a");
        let whole = |game: &str| {
            assert_eq!(saved::open(&d, game).unwrap().history().len(), 1);
            assert_eq!(saved::read_about(&d, game).name, "Mine");
            assert_eq!(covers::read(&covers::own(&d, game)).unwrap(), b"picture");
        };
        let only = |game: &str| {
            std::fs::read_dir(d.join("data/games")).unwrap().flatten().all(|f| f.file_name().to_string_lossy().starts_with(game))
        };
        // A list that can't be read.
        std::fs::write(&names, b"\xFF\xFE\x22").unwrap();
        assert!(rename(&d, "a", code).unwrap_err().contains("a.names.txt"));
        assert_eq!(std::fs::read(&names).unwrap(), b"\xFF\xFE\x22");
        whole("a");
        assert!(only("a."));
        // A picture and saved lines that another program holds.
        std::fs::write(&names, "夢 = Dream\n").unwrap();
        for p in [covers::own(&d, "a"), saved::lines(&d, "a")] {
            let h = std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap();
            assert!(rename(&d, "a", code).is_err());
            drop(h);
            whole("a");
            assert!(only("a.") && names.exists());
        }
        rename(&d, "a", code).unwrap();
        whole(code);
        assert!(only(code));
        // Another game of the same name has come meanwhile, with nothing but a note, a cover or names.
        for p in small(&d, "a") {
            std::fs::write(&p, "other").unwrap();
            assert!(rename(&d, code, "a").unwrap_err().contains("called a,"));
            assert_eq!(std::fs::read(&p).unwrap(), b"other");
            std::fs::remove_file(p).unwrap();
        }
        // The picture as an earlier version kept it.
        std::fs::remove_file(covers::own(&d, code)).unwrap();
        std::fs::write(covers::plain(&d, code), "picture").unwrap();
        rename(&d, code, "a").unwrap();
        whole("a");
        assert!(only("a."));
        assert_eq!(saved::read_names(&names).unwrap(), "夢 = Dream\n");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_hidden_games_of_an_account_come_back_with_its_key() {
        let d = std::env::temp_dir().join(format!("yumemiru-private-{}", std::process::id()));
        std::fs::create_dir_all(d.join("data")).unwrap();
        let mut p = Private::default();
        p.set_pin("2580");
        p.save(&d).unwrap();
        // Another account can't open it, and makes a list of its own.
        let other = vault::other(1);
        assert_eq!(Private::with(&d, &other), Ok(Private::default()));
        let theirs = Private { salt: "theirs".into(), ..Default::default() };
        std::fs::write(file(&d), other.hide(&serde_json::to_string(&theirs).unwrap())).unwrap();
        assert_eq!(Private::load(&d).as_ref(), Ok(&p));
        assert_eq!(Private::load(&d).as_ref(), Ok(&p));
        assert_eq!(Private::with(&d, &other), Ok(theirs));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_list_that_another_program_holds_stays() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("yumemiru-private-held-{}", std::process::id()));
        std::fs::create_dir_all(d.join("data")).unwrap();
        let mut p = Private::default();
        p.set_pin("2580");
        p.save(&d).unwrap();
        let h = std::fs::OpenOptions::new().read(true).share_mode(0).open(file(&d)).unwrap();
        assert!(Private::load(&d).unwrap_err().contains("private.bin"));
        drop(h);
        assert_eq!(Private::load(&d), Ok(p));
        std::fs::remove_dir_all(d).unwrap();
    }
}
