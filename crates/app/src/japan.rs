//! Starts a game in Japanese locale, as if this PC were in Japan, with Locale Emulator (`runtime/locale-emulator`). Some older games show
//! nonsense instead of Japanese without it, or don't start at all. It only works for 32-bit programs, and it goes into the
//! game, so it's only used where the player asked for it, and never next to an anti-cheat.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

const PARTS: [&str; 4] = ["LEProc.exe", "LECommonLibrary.dll", "LoaderDll.dll", "LocaleEmulator.dll"];
/// Its own updater goes online each time a game is started. It needs to know which version this is.
const UPDATER: [&str; 2] = ["LEUpdater.exe", "LEVersion.xml"];
const PROFILE: &str = "7a0c1c52-5e0e-4f6b-9d57-2f1f6f0a9b11";

fn folder(root: &Path) -> PathBuf {
    root.join("runtime/locale-emulator")
}

/// YumeMiru starts a copy of the parts it needs. So the player can unpack all of Locale Emulator there, and its own settings
/// and updater stay as they are.
const COPY: &str = "for-yumemiru";

/// Where the player put it: right there, or still in the folder that was in the zip.
fn unpacked(root: &Path) -> Option<PathBuf> {
    with(root, &PARTS)
}

/// One of its files isn't in the zip: its installer writes it when it's opened. Says so if only that one is missing.
pub fn unfinished(root: &Path) -> Option<&'static str> {
    (unpacked(root).is_none() && with(root, &[PARTS[0], PARTS[2], PARTS[3]]).is_some()).then_some(
        "One file is still missing: open LEInstaller.exe in runtime\\locale-emulator once and close it again. It writes the file, and you don't have to install anything.",
    )
}

fn with(root: &Path, files: &[&str]) -> Option<PathBuf> {
    let whole = |d: &PathBuf| files.iter().all(|f| d.join(f).is_file());
    let top = folder(root);
    let inside = || std::fs::read_dir(&top).ok()?.flatten().filter(|e| e.file_name() != COPY).map(|e| e.path()).find(whole);
    Some(top.clone()).filter(whole).or_else(inside)
}

/// Its updater, if the player left it there.
pub fn updater(root: &Path) -> Option<PathBuf> {
    unpacked(root).map(|d| d.join(UPDATER[0])).filter(|f| f.is_file())
}

/// Bring our copy up to date. A file that's the same is left alone, since a running game may be using it.
fn copy(root: &Path, updates: bool) -> std::io::Result<PathBuf> {
    let from = unpacked(root).ok_or(std::io::ErrorKind::NotFound)?;
    let to = folder(root).join(COPY);
    std::fs::create_dir_all(&to)?;
    for f in UPDATER.iter().filter(|_| !updates) {
        match std::fs::remove_file(to.join(f)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    for f in PARTS.iter().chain(UPDATER.iter().filter(|f| updates && from.join(f).is_file())) {
        let new = std::fs::read(from.join(f))?;
        if std::fs::read(to.join(f)).ok().as_ref() != Some(&new) {
            std::fs::write(to.join(f), new)?;
        }
    }
    Ok(to)
}

#[derive(Debug, PartialEq)]
enum Made {
    For32,
    For64,
    /// Locale Emulator starts these, but nothing changes for them.
    DotNet,
}

/// What kind of program a file is. `None` if it isn't one.
fn made(exe: &Path) -> Option<Made> {
    let mut b = Vec::new();
    std::fs::File::open(exe).ok()?.take(4096).read_to_end(&mut b).ok()?;
    let n = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let pe = n(60)? as usize;
    if !b.starts_with(b"MZ") || b.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    // 0x14c is a 32-bit Intel program. The place of the .NET part stands 232 behind the start in one of those.
    Some(if n(pe + 4)? & 0xffff != 0x14c {
        Made::For64
    } else if n(pe + 232).is_some_and(|v| v != 0) {
        Made::DotNet
    } else {
        Made::For32
    })
}

/// Whether the choice is worth showing for a game: it could be started this way, or only that one file is missing.
pub fn offered(root: &Path, exe: &str) -> bool {
    let why = obstacle(root, exe);
    why.is_none() || why == unfinished(root) && !crate::offer::guarded(exe) && made(Path::new(exe)) == Some(Made::For32)
}

/// Why a game can't be started this way, if it can't.
pub fn obstacle(root: &Path, exe: &str) -> Option<&'static str> {
    if let Some(why) = unfinished(root) {
        return Some(why);
    }
    if unpacked(root).is_none() {
        return Some("The files for the Japanese locale aren't there. They belong in runtime\\locale-emulator.");
    }
    if crate::offer::guarded(exe) {
        return Some("This game has an anti-cheat, which could take the Japanese locale for a cheat.");
    }
    match made(Path::new(exe)) {
        Some(Made::For32) => None,
        Some(Made::DotNet) => Some("This game is a .NET program. The Japanese locale does nothing for those."),
        Some(Made::For64) => Some("This is a 64-bit game. The Japanese locale only works for older, 32-bit ones."),
        None => Some("The program of this game isn't where it was."),
    }
}

fn profile() -> String {
    let set = [
        ("Parameter", ""),
        ("Location", "ja-JP"),
        ("Timezone", "Tokyo Standard Time"),
        ("RunAsAdmin", "false"),
        ("RedirectRegistry", "true"),
        ("IsAdvancedRedirection", "false"),
        ("RunWithSuspend", "false"),
    ];
    let set: String = set.iter().map(|(k, v)| format!("      <{k}>{v}</{k}>\r\n")).collect();
    format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<LEConfig>\r\n  <Profiles>\r\n    <Profile Name=\"YumeMiru\" Guid=\"{PROFILE}\" MainMenu=\"false\">\r\n{set}    </Profile>\r\n  </Profiles>\r\n</LEConfig>\r\n")
}

/// With `updates`, Locale Emulator also looks for a newer version of itself, and that goes online.
pub fn start(root: &Path, exe: &str, updates: bool) -> Result<(), String> {
    if let Some(why) = obstacle(root, exe) {
        return Err(format!("{why} To start the game normally, switch off \"Start in Japanese locale\" in its settings."));
    }
    let failed = |e: std::io::Error| format!("The game couldn't be started in Japanese locale. {e}");
    let dir = copy(root, updates).map_err(failed)?;
    let file = dir.join("LEConfig.xml");
    if std::fs::read_to_string(&file).ok() != Some(profile()) {
        std::fs::write(&file, profile()).map_err(failed)?;
    }
    let mut c = std::process::Command::new(dir.join("LEProc.exe"));
    // Its settings for a game may lie next to the game. `-runas` takes ours instead.
    c.args(["-runas", PROFILE]).raw_arg(format!("\"{exe}\""));
    c.current_dir(Path::new(exe).parent().unwrap_or(&dir)).spawn().map(drop).map_err(failed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn programs_know_their_size() {
        // This test itself is a 64-bit program, and a text isn't one at all.
        assert_eq!(super::made(&std::env::current_exe().unwrap()), Some(super::Made::For64));
        assert_eq!(super::made(std::path::Path::new("Cargo.toml")), None);
        let old = std::path::Path::new(r"C:\Windows\SysWOW64\cmd.exe");
        assert!(!old.is_file() || super::made(old) == Some(super::Made::For32));
    }

    #[test]
    fn all_of_locale_emulator_can_be_unpacked_there() {
        let d = crate::files::Temp::new("japan");
        assert!(super::unpacked(&d).is_none() && super::copy(&d, false).is_err());
        let there = super::folder(&d).join("Locale.Emulator.9");
        std::fs::create_dir_all(&there).unwrap();
        for f in super::PARTS.iter().chain(&super::UPDATER).chain(&["LEConfig.xml"]) {
            std::fs::write(there.join(f), f).unwrap();
        }
        // As it is in the zip.
        std::fs::remove_file(there.join(super::PARTS[1])).unwrap();
        assert!(super::unpacked(&d).is_none() && super::unfinished(&d).is_some());
        std::fs::write(there.join(super::PARTS[1]), super::PARTS[1]).unwrap();
        assert!(super::unfinished(&d).is_none());
        assert_eq!(super::updater(&d), Some(there.join("LEUpdater.exe")));
        let names = |updates| {
            let mut v: Vec<_> = std::fs::read_dir(super::copy(&d, updates).unwrap()).unwrap().map(|e| e.unwrap().file_name()).collect();
            v.sort();
            v
        };
        let without = names(false);
        assert_eq!(without.len(), 4);
        assert!(!without.iter().any(|n| n == "LEUpdater.exe"));
        assert!(names(true).iter().any(|n| n == "LEUpdater.exe"));
        // Switched off again.
        assert_eq!(names(false), without);
        assert!(there.join("LEUpdater.exe").is_file(), "the player's own files stay");
        // The copy itself isn't taken for what the player put there.
        std::fs::remove_dir_all(&there).unwrap();
        assert!(super::unpacked(&d).is_none());
    }

    /// Starts the program named in YUME_JAPAN, for trying it by hand: `cargo test -- --ignored in_japanese_locale`.
    #[test]
    #[ignore]
    fn in_japanese_locale() {
        let root = std::env::var("YUME_ROOT").unwrap();
        super::start(root.as_ref(), &std::env::var("YUME_JAPAN").unwrap(), false).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(4));
    }
}
