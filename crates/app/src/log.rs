//! A plain text log in `data/log.txt`, started fresh each time. It stays on this PC.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::*;

static OUT: OnceLock<(Mutex<File>, Instant)> = OnceLock::new();
/// What the log begins with.
static START: OnceLock<String> = OnceLock::new();
const MOST: u64 = 4 << 20;

/// Whether what the translator is asked and answers may be written down in the journal. The player decides, for each game.
pub static RECORDS: AtomicBool = AtomicBool::new(false);
/// Started with `--records`, for finding mistakes: then the journal isn't locked, and this log has the game's text too.
pub static PLAIN: AtomicBool = AtomicBool::new(false);

fn with_words() -> bool {
    RECORDS.load(Ordering::Relaxed) && PLAIN.load(Ordering::Relaxed)
}

/// Text from the game, for the log.
pub fn words(s: &str) -> &str {
    if with_words() {
        s
    } else {
        "(not recorded)"
    }
}

pub fn open(root: &Path) {
    let _ = std::fs::create_dir_all(root.join("data"));
    let p = root.join("data/log.txt");
    let _ = std::fs::rename(&p, root.join("data/log.old.txt"));
    if let Ok(f) = File::create(p) {
        let _ = OUT.set((Mutex::new(f), Instant::now()));
        write(START.get_or_init(|| start(root)).clone());
    }
}

/// Windows' own number for its version, like "26100.4652".
fn windows_build() -> String {
    let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let get = |name: PCWSTR, kind, to: *mut std::ffi::c_void, mut size: u32| unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key, name, kind, None, Some(to), Some(&mut size)).is_ok()
    };
    let (mut build, mut patch) = ([0u16; 32], 0u32);
    if !get(w!("CurrentBuildNumber"), RRF_RT_REG_SZ, build.as_mut_ptr() as _, size_of_val(&build) as u32) {
        return "unknown".into();
    }
    get(w!("UBR"), RRF_RT_REG_DWORD, &mut patch as *mut _ as _, 4);
    format!("{}.{patch}", String::from_utf16_lossy(&build).trim_end_matches('\0'))
}

/// What a report about YumeMiru needs even when no game was opened. Only names of its own files, no folders.
fn start(root: &Path) -> String {
    let m = crate::parts::missing(root, false);
    let plain = |part: &String| part.split(" or ").map(|p| p.rsplit('\\').next().unwrap_or(p)).collect::<Vec<_>>().join(" or ");
    let missing: Vec<String> = m.needed.iter().chain(&m.helpful).map(plain).collect();
    let missing = if missing.is_empty() { "nothing".into() } else { missing.join(", ") };
    format!("YumeMiru {}, Windows build {}, missing: {missing}", env!("CARGO_PKG_VERSION"), windows_build())
}

/// Also after a thread has panicked while it was writing.
fn hold(f: &Mutex<File>) -> MutexGuard<'_, File> {
    f.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on a panic leaves its place in the log. There's no console to see it on.
pub fn note_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let place = p.location().map_or(String::new(), |l| format!("{}:{}", l.file(), l.line()));
        let said = match (p.payload().downcast_ref::<&str>(), p.payload().downcast_ref::<String>()) {
            // Written in the code like this, so there's nothing of a game in it.
            (Some(s), _) => s,
            (_, Some(s)) if with_words() => s.as_str(),
            (_, Some(s)) => harmless(s),
            _ => "",
        };
        if let Some(out) = OUT.get() {
            last_words(out, &format!("panic at {place}: {said}"));
        }
        usual(p);
    }));
}

/// The start of a panic's message, up to where a text could be quoted: that may be from the game.
fn harmless(s: &str) -> &str {
    const RESULT: &str = "called `Result::unwrap()` on an `Err` value";
    if s.starts_with(RESULT) {
        return RESULT;
    }
    let end = s.find(|c: char| "'\"`".contains(c) || !c.is_ascii() || c.is_control()).unwrap_or(s.len());
    let s = &s[..end];
    s.split_once(": ").map_or(s, |x| x.0)
}

/// Like `write`, but it never waits for long: the thread that panics may be the one that's writing.
fn last_words((f, t): &(Mutex<File>, Instant), s: &str) {
    for _ in 0..10 {
        let mut f = match f.try_lock() {
            Ok(f) => f,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
        };
        let _ = writeln!(f, "{:9.2} {s}", t.elapsed().as_secs_f32());
        return;
    }
}

pub fn write(s: String) {
    if let Some((f, t)) = OUT.get() {
        let mut f = hold(f);
        if f.metadata().is_ok_and(|m| m.len() < MOST) {
            let _ = writeln!(f, "{:9.2} {s}", t.elapsed().as_secs_f32());
        }
    }
}

/// Empty the log.
pub fn restart() {
    if let Some((f, _)) = OUT.get() {
        use std::io::{Seek, SeekFrom};
        let mut f = hold(f);
        let _ = f.set_len(0);
        let _ = f.seek(SeekFrom::Start(0));
    }
    START.get().into_iter().for_each(|s| write(s.clone()));
}

/// Take a name out of this log and the one of the time before.
pub fn forget(root: &Path, name: &str) {
    let other = "(a hidden game)";
    if let Some((f, _)) = OUT.get() {
        use std::io::{Seek, SeekFrom};
        let mut f = hold(f);
        if let Ok(s) = std::fs::read(root.join("data/log.txt")) {
            let _ = f.set_len(0);
            let _ = f.seek(SeekFrom::Start(0));
            let _ = f.write_all(String::from_utf8_lossy(&s).replace(name, other).as_bytes());
        }
    }
    let old = root.join("data/log.old.txt");
    if let Ok(s) = std::fs::read(&old) {
        let _ = std::fs::write(old, String::from_utf8_lossy(&s).replace(name, other));
    }
}

/// Empty it, and delete the log of the time before.
pub fn clear(root: &Path) {
    restart();
    let _ = std::fs::remove_file(root.join("data/log.old.txt"));
}

#[macro_export]
macro_rules! log {
    ($($a:tt)*) => { $crate::log::write(format!($($a)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_while_writing_neither_hangs_nor_ends_the_log() {
        let p = std::env::temp_dir().join(format!("yumemiru-log-{}.txt", std::process::id()));
        let out = (Mutex::new(File::create(&p).unwrap()), Instant::now());
        let writing = || {
            let _f = hold(&out.0);
            // The hook runs here, while this thread still has the file.
            last_words(&out, "nobody can write this");
            panic!("while writing");
        };
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(writing)).is_err());
        last_words(&out, "one");
        let _ = writeln!(hold(&out.0), "two");
        let s = std::fs::read_to_string(&p).unwrap();
        assert!(s.contains("one\ntwo") && !s.contains("nobody"), "{s}");
        drop(out);
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn the_log_begins_with_what_a_report_needs() {
        let s = start(&std::env::temp_dir().join("yumemiru-not-made"));
        assert!(s.starts_with(&format!("YumeMiru {}, Windows build ", env!("CARGO_PKG_VERSION"))), "{s}");
        let build = windows_build();
        assert!(build.split('.').next().unwrap().parse::<u32>().is_ok_and(|n| n >= 10240), "{build}");
        assert!(s.contains("llama-server.exe") && s.contains(".gguf or "), "{s}");
        assert!(!s.contains(['\\', '/', '\0']) && !s.contains("yumemiru-not-made"), "{s}");
    }

    #[test]
    fn a_real_panic_over_a_text_doesnt_give_it_away() {
        let name = std::hint::black_box("レオン and Mina".to_string());
        let result = |s: &String| Err::<String, _>(s.clone());
        let said = |f: &dyn Fn()| *std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_err().downcast::<String>().unwrap();
        for m in [said(&|| drop(name[1..].to_string())), said(&|| drop(result(&name).unwrap()))] {
            assert!(m.contains('レ'), "{m}");
            let h = harmless(&m);
            assert!(h.len() > 10 && h.is_ascii() && !h.contains("Mina"), "{h}");
        }
    }

    #[test]
    fn a_message_ends_before_anything_it_quotes() {
        assert_eq!(
            harmless("byte index 1 is not a char boundary; it is inside 'レ' (bytes 0..3)"),
            "byte index 1 is not a char boundary; it is inside "
        );
        assert_eq!(harmless("byte index 9 is out of bounds of `Mina`"), "byte index 9 is out of bounds of ");
        assert_eq!(harmless("a list with a line: Mina"), "a list with a line");
        assert_eq!(
            harmless("range end index 5 out of range for slice of length 3"),
            "range end index 5 out of range for slice of length 3"
        );
    }
}
