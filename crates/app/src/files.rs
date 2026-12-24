//! Reading and writing the small files that can't be made again, like the settings, without losing one.

use std::fs::File;
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};

/// How long another program may hold a file.
pub const PATIENCE: Duration = Duration::from_secs(2);

/// `None` only when there really is no such file. What can't be read for another reason is still there, and must not be
/// replaced.
pub fn read(p: &Path) -> Result<Option<Vec<u8>>> {
    let t = Instant::now();
    loop {
        match std::fs::read(p) {
            Ok(b) => return Ok(Some(b)),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) if t.elapsed() > PATIENCE => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Text that people wrote, whichever way their editor saved it. `None` when it's none of these: then it must not be
/// written again, or what couldn't be read is lost.
pub fn text(b: &[u8]) -> Option<String> {
    let wide = |b: &[u8], one: fn([u8; 2]) -> u16| {
        let v: Vec<u16> = b.chunks_exact(2).map(|c| one([c[0], c[1]])).collect();
        String::from_utf16(&v).ok().filter(|_| b.len() % 2 == 0)
    };
    match b {
        [0xEF, 0xBB, 0xBF, b @ ..] => return String::from_utf8(b.into()).ok(),
        [0xFF, 0xFE, b @ ..] => return wide(b, u16::from_le_bytes),
        [0xFE, 0xFF, b @ ..] => return wide(b, u16::from_be_bytes),
        _ => {}
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return Some(s.into());
    }
    // UTF-8 with one broken letter can look like Shift-JIS too, but it would come out as nonsense.
    if String::from_utf8_lossy(b).chars().any(|c| ('\u{3040}'..='\u{9fff}').contains(&c)) {
        return None;
    }
    let mut v = vec![0; b.len()];
    let n = unsafe { MultiByteToWideChar(932, MB_ERR_INVALID_CHARS, b, Some(&mut v)) };
    (n > 0).then(|| String::from_utf16(&v[..n as usize]).ok()).flatten()
}

/// Another name for a file. `Err` is for the player.
pub fn rename(from: &Path, to: &Path) -> std::result::Result<(), String> {
    std::fs::rename(from, to).map_err(|e| held(from, e))
}

/// What to tell the player when a file can't be read or moved.
pub fn held(p: &Path, e: std::io::Error) -> String {
    crate::log!("{}: {e}", p.display());
    format!(
        "YumeMiru can't open this file:\n{}\n\nAnother program may be using it, like a virus scanner or a backup. Nothing was changed. Wait a moment, then start YumeMiru again.",
        p.display()
    )
}

/// The whole file or nothing: when it fails, or the power goes, what was there before is still there.
pub fn write(p: &Path, b: &[u8]) -> Result<()> {
    let new = p.with_extension("new");
    let r = File::create(&new).and_then(|mut f| f.write_all(b).and_then(|_| f.sync_all())).and_then(|_| std::fs::rename(&new, p));
    if r.is_err() {
        let _ = std::fs::remove_file(new);
    }
    r
}

/// The same for a file somewhere else, that the player chose. Nothing beside it is touched.
pub fn write_out(p: &Path, b: &[u8]) -> Result<()> {
    let beside = |n: u32| {
        let mut s = p.as_os_str().to_owned();
        s.push(format!(".new{n}"));
        PathBuf::from(s)
    };
    let new = (1..).map(beside).find(|p| !p.try_exists().unwrap_or(true)).unwrap();
    let r = File::create_new(&new).and_then(|mut f| f.write_all(b).and_then(|_| f.sync_all())).and_then(|_| std::fs::rename(&new, p));
    if r.is_err() {
        let _ = std::fs::remove_file(new);
    }
    r
}

/// A name that isn't taken yet, to put a file aside: `key.old.bin`, then `key.old2.bin`.
pub fn aside(p: &Path) -> PathBuf {
    let part = |s: Option<&std::ffi::OsStr>| s.unwrap_or_default().to_string_lossy().into_owned();
    let (name, end) = (part(p.file_stem()), part(p.extension()));
    let one = |n: u32| p.with_file_name(format!("{name}.old{}.{end}", if n > 1 { n.to_string() } else { String::new() }));
    (1..).map(one).find(|p| !p.try_exists().unwrap_or(true)).unwrap()
}

/// The other files like this one whose names begin with `start`, in the order of their names.
pub fn others(p: &Path, start: &str) -> Vec<PathBuf> {
    let dir = std::fs::read_dir(p.parent().unwrap_or(p));
    let mut v: Vec<PathBuf> = dir.into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.retain(|f| f != p && f.extension() == p.extension() && f.file_name().is_some_and(|n| n.to_string_lossy().starts_with(start)));
    v.sort();
    v
}

/// A folder for one test. It goes when the test ends, also when that fails.
#[cfg(test)]
pub struct Temp(PathBuf);

#[cfg(test)]
impl Temp {
    pub fn new(name: &str) -> Temp {
        let d = std::env::temp_dir().join(format!("yumemiru-{name}-{}", std::process::id()));
        std::fs::create_dir_all(d.join("data/games")).unwrap();
        Temp(d)
    }
}

#[cfg(test)]
impl std::ops::Deref for Temp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn a_file_that_cant_be_replaced_stays_as_it_was() {
        let d = Temp::new("write-out");
        let p = d.join("backup.yumemiru");
        std::fs::write(d.join("backup.yumemiru.new1"), "mine").unwrap();
        write_out(&p, b"one").unwrap();
        write_out(&p, b"two").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&p).unwrap();
        assert!(write_out(&p, b"three").is_err());
        drop(held);
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert_eq!(std::fs::read(d.join("backup.yumemiru.new1")).unwrap(), b"mine");
        assert_eq!(std::fs::read_dir(&*d).unwrap().filter(|e| e.as_ref().unwrap().path().is_file()).count(), 2);
    }

    #[test]
    fn a_file_that_is_held_for_a_moment_is_not_missing() {
        let d = std::env::temp_dir().join(format!("yumemiru-files-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a.bin");
        assert!(read(&p).unwrap().is_none());
        write(&p, b"one").unwrap();
        let hold = || std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        let h = hold();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(h);
        });
        assert_eq!(read(&p).unwrap().as_deref(), Some(&b"one"[..]));
        t.join().unwrap();
        let h = hold();
        assert!(read(&p).is_err());
        assert!(write(&p, b"two").is_err());
        drop(h);
        assert_eq!(std::fs::read(&p).unwrap(), b"one");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "nothing half-written is left");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn text_from_any_editor_is_read_but_never_guessed() {
        let s = "リナ = Rina\r\n夢見 = Yumemi\r\n";
        let wide = |mark: [u8; 2], two: fn(u16) -> [u8; 2]| [mark.to_vec(), s.encode_utf16().flat_map(two).collect()].concat();
        let jis = [&[0x83, 0x8A, 0x83, 0x69][..], b" = Rina\r\n", &[0x96, 0xB2, 0x8C, 0xA9], b" = Yumemi\r\n"].concat();
        for b in [
            s.as_bytes().to_vec(),
            format!("\u{feff}{s}").into(),
            wide([0xFF, 0xFE], u16::to_le_bytes),
            wide([0xFE, 0xFF], u16::to_be_bytes),
            jis,
        ] {
            assert_eq!(text(&b).as_deref(), Some(s));
        }
        assert_eq!(text(b"").as_deref(), Some(""));
        let mut broken = s.as_bytes().to_vec();
        broken[1] = b'x';
        assert_eq!(text(&broken), None);
        assert_eq!(text(b"Caf\xE9 = Caf\xE9\n"), None);
        assert_eq!(text(&[0xFF, 0xFE, 0x41]), None);
    }

    #[test]
    fn what_is_put_aside_never_replaces_anything() {
        let d = std::env::temp_dir().join(format!("yumemiru-aside-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("key.bin");
        let mut names = vec![];
        for n in 0..3 {
            std::fs::write(&p, n.to_string()).unwrap();
            let to = aside(&p);
            std::fs::rename(&p, &to).unwrap();
            names.push(to.file_name().unwrap().to_string_lossy().into_owned());
        }
        assert_eq!(names, ["key.old.bin", "key.old2.bin", "key.old3.bin"]);
        std::fs::write(d.join("private.bin"), "").unwrap();
        assert_eq!(others(&p, "key").len(), 3);
        std::fs::remove_dir_all(d).unwrap();
    }
}
