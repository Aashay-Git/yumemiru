//! A full record of what the translation model was asked and what it said, one JSON line each, in `data/journal`.
//! It's there to find out why a translation went wrong. It stays on this PC, and only the newest files are kept.
//! The files are locked (see `vault.rs`): four bytes for the length of each record, then the record.

use serde_json::json;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use windows::Win32::System::SystemInformation::GetLocalTime;
use yumemiru_core::prompt::Ask;

static OUT: OnceLock<Mutex<Out>> = OnceLock::new();
static NOW: OnceLock<PathBuf> = OnceLock::new();
static FOLDER: OnceLock<PathBuf> = OnceLock::new();
const KEEP: usize = 30;
const MOST: u64 = 20 << 20;

/// The file being written now.
struct Out {
    file: File,
    long: u64,
    /// How long it was after each time that something was cut off.
    cuts: Vec<u64>,
}

/// A place in the records, to go back to.
#[derive(Clone, Copy, Default)]
pub struct Mark {
    long: u64,
    /// How often something had been cut off by then.
    cuts: usize,
}

impl Out {
    fn new(file: File) -> Out {
        Out { file, long: 0, cuts: vec![] }
    }

    fn mark(&self) -> Mark {
        Mark { long: self.long, cuts: self.cuts.len() }
    }

    fn add(&mut self, b: &[u8]) {
        self.long += b.len() as u64;
        let _ = self.file.write_all(b);
    }

    /// When the records were deleted since then, everything in the file is newer than the mark.
    fn back_to(&mut self, m: Mark) {
        use std::io::{Seek, SeekFrom};
        let n = self.cuts[m.cuts..].iter().fold(m.long, |n, c| n.min(*c));
        if self.long > n {
            let _ = self.file.set_len(n);
            let _ = self.file.seek(SeekFrom::Start(n));
            self.long = n;
        }
        self.cuts.push(n);
    }
}

/// What the locked files end with. Plain ones end with `jsonl`.
pub const LOCKED: &str = "records";

pub fn is_one(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == LOCKED || e == "jsonl")
}

fn locked(l: &str) -> Vec<u8> {
    let b = crate::vault::lock().hide(l);
    [&(b.len() as u32).to_le_bytes()[..], &b].concat()
}

/// The records in a file, one on each line, and how many can't be read any more.
pub fn read(p: &Path) -> std::io::Result<(String, usize)> {
    let raw = std::fs::read(p)?;
    if p.extension().is_some_and(|e| e == "jsonl") {
        return Ok((String::from_utf8_lossy(&raw).into_owned(), 0));
    }
    let (lock, mut b, mut out, mut lost) = (crate::vault::lock(), &raw[..], String::new(), 0);
    while let Some((n, rest)) = b.split_first_chunk::<4>() {
        let n = u32::from_le_bytes(*n) as usize;
        let Some(one) = rest.get(..n) else { break };
        if let Some(s) = lock.show(one) {
            out += &s;
            out.push('\n');
        } else {
            lost += 1;
        }
        b = &rest[n..];
    }
    Ok((out, lost))
}

/// Lock a file that was written in plain text by an earlier version.
pub fn lock_old(p: &Path) -> std::io::Result<()> {
    let all: Vec<u8> = std::fs::read_to_string(p)?.lines().filter(|l| !l.is_empty()).flat_map(locked).collect();
    std::fs::write(p.with_extension(LOCKED), all)?;
    std::fs::remove_file(p)
}

pub fn clock() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}.{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

pub fn open(root: &Path) {
    let d = root.join("data/journal");
    let _ = std::fs::create_dir_all(&d);
    let mut old: Vec<_> = std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_one(p)).collect();
    old.sort();
    for p in old.iter().rev().skip(KEEP - 1) {
        let _ = std::fs::remove_file(p);
    }
    let _ = FOLDER.set(d);
}

/// The file being written now.
pub fn current() -> Option<PathBuf> {
    NOW.get().cloned()
}

/// Where it ends now.
pub fn mark() -> Mark {
    OUT.get().map_or(Mark::default(), |o| o.lock().unwrap().mark())
}

/// Take out everything that was written since then.
pub fn back_to(m: Mark) {
    if let Some(o) = OUT.get() {
        o.lock().unwrap().back_to(m);
    }
}

/// Delete all records. The one being written now is emptied and stays, or the next ones would go nowhere.
pub fn clear() {
    back_to(Mark::default());
    if let Some(d) = FOLDER.get() {
        empty(d, current().as_deref());
    }
}

fn empty(folder: &Path, but: Option<&Path>) {
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| Some(f.as_path()) != but) {
        let _ = std::fs::remove_file(f);
    }
}

/// `why` says what happened to the answer: shown, off screen, given up, unusable, warm-up.
pub fn write(kind: &str, source: &str, a: &Ask, answer: &str, why: &str, secs: f32) {
    // The file is only made once there's something to write.
    if !crate::log::RECORDS.load(Ordering::Relaxed) || crate::saved::full() {
        return;
    }
    if let (None, Some(d)) = (OUT.get(), FOLDER.get()) {
        let end = if crate::log::PLAIN.load(Ordering::Relaxed) { "jsonl" } else { LOCKED };
        let p = d.join(format!("{}.{end}", &clock()[..19]));
        if let Ok(f) = File::create(&p) {
            let _ = NOW.set(p);
            let _ = OUT.set(Mutex::new(Out::new(f)));
        }
    }
    let Some(o) = OUT.get() else { return };
    let mut o = o.lock().unwrap();
    if o.long > MOST {
        return;
    }
    let prompt: Vec<_> = a.messages.iter().map(|(r, c)| json!([r, c])).collect();
    let l = json!({"at": clock(), "kind": kind, "source": source, "answer": answer, "result": why, "seconds": (secs * 100.0).round() / 100.0, "prompt": prompt}).to_string();
    let b = if crate::log::PLAIN.load(Ordering::Relaxed) { format!("{l}\n").into_bytes() } else { locked(&l) };
    o.add(&b);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    #[test]
    fn a_session_is_cut_out_also_after_the_records_were_deleted() {
        let d = Temp::new("records-cut");
        let p = d.join("1.records");
        let mut o = Out::new(File::create(&p).unwrap());
        let file = || std::fs::read_to_string(&p).unwrap();
        o.add(b"before ");
        let m = o.mark();
        o.add(b"session ");
        o.back_to(m);
        assert_eq!(file(), "before ");
        // Deleted while the session goes on, which then writes less or more than there was before it.
        for new in ["s", "a long session "] {
            o.add(b"before ");
            let m = o.mark();
            o.add(b"session ");
            o.back_to(Mark::default());
            o.add(new.as_bytes());
            o.back_to(m);
            assert_eq!(file(), "");
        }
        // Another game's session began earlier and was cut out first.
        o.add(b"before ");
        let first = o.mark();
        o.add(b"first ");
        let second = o.mark();
        o.back_to(first);
        o.add(b"second, with more in it ");
        o.back_to(second);
        assert_eq!(file(), "before ");
        o.add(b"after");
        assert_eq!(file(), "before after");
    }

    #[test]
    fn the_file_being_written_survives_deleting_the_records() {
        let d = std::env::temp_dir().join(format!("yumemiru-journal-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (old, now) = (d.join("1.records"), d.join("2.records"));
        std::fs::write(&old, "old").unwrap();
        let mut f = File::create(&now).unwrap();
        empty(&d, Some(&now));
        f.write_all(b"new").unwrap();
        assert!(!old.exists());
        assert_eq!(std::fs::read(&now).unwrap(), b"new");
        drop(f);
        empty(&d, None);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
