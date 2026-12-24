//! What's saved for one game, in one file: translations, so nothing is translated twice, and the lines that were read.

use crate::layout::Kind;
use crate::text::key;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

/// Makes text or a picture unreadable for everyone else, and readable again.
pub trait Lock: Send + Sync {
    fn hide_bytes(&self, b: &[u8]) -> Vec<u8>;
    /// `None` when it can't be opened, as on another PC.
    fn show_bytes(&self, b: &[u8]) -> Option<Vec<u8>>;
    fn hide(&self, s: &str) -> Vec<u8> {
        self.hide_bytes(s.as_bytes())
    }
    fn show(&self, b: &[u8]) -> Option<String> {
        String::from_utf8(self.show_bytes(b)?).ok()
    }
    /// The same text always gives the same mark, but the mark doesn't give the text.
    fn mark(&self, s: &str) -> Vec<u8>;
}

/// No lock, for what never leaves the memory.
pub struct Open;

impl Lock for Open {
    fn hide_bytes(&self, b: &[u8]) -> Vec<u8> {
        b.to_vec()
    }
    fn show_bytes(&self, b: &[u8]) -> Option<Vec<u8>> {
        Some(b.to_vec())
    }
    fn mark(&self, s: &str) -> Vec<u8> {
        s.as_bytes().to_vec()
    }
}

pub struct Store {
    db: Connection,
    lock: Arc<dyn Lock>,
}

/// A line the player has read. `at` is in seconds since 1970.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub id: i64,
    pub at: i64,
    pub jp: String,
    pub en: String,
}

/// A saved translation with everything it depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub jp: String,
    pub kind: i64,
    pub terms: i64,
    pub model: String,
    pub en: String,
}

/// What there was at some moment, to take back everything after it.
pub struct Before {
    /// Every line in the history: its number and its time. A number alone can come back after the history was deleted.
    said: HashSet<(i64, i64)>,
    /// The lines the player had corrected, as they were.
    corrected: Vec<Corrected>,
    own: Vec<Own>,
}

/// The player's own words for a line, still locked.
struct Own {
    src: Vec<u8>,
    jp: Vec<u8>,
    en: Vec<u8>,
    at: i64,
}

struct Corrected {
    id: i64,
    /// The mark of the player's words for it, if they're still there.
    own: Option<Vec<u8>>,
    en: Vec<u8>,
    was: Option<Vec<u8>>,
}

pub type R<T> = rusqlite::Result<T>;

/// Is the file itself broken? Not when it's only in use, may not be opened, or the disk is full.
pub fn damaged(e: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    matches!(e.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase))
}

/// A gap this long in the history is a new day of playing.
pub const NEW_SITTING: i64 = 3600;

impl Store {
    pub fn open(path: &Path, lock: Arc<dyn Lock>) -> R<Self> {
        Self::setup(Connection::open(path)?, lock)
    }
    pub fn in_memory() -> R<Self> {
        Self::setup(Connection::open_in_memory()?, Arc::new(Open))
    }
    fn setup(mut db: Connection, lock: Arc<dyn Lock>) -> R<Self> {
        db.busy_timeout(std::time::Duration::from_secs(2))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-512;
             CREATE TABLE IF NOT EXISTS saved(src BLOB, kind INTEGER, terms INTEGER, model TEXT, en BLOB NOT NULL,
                at INTEGER DEFAULT (unixepoch()), PRIMARY KEY(src, kind, terms, model)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS said(id INTEGER PRIMARY KEY, at INTEGER DEFAULT (unixepoch()), jp BLOB NOT NULL, en BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS own(src BLOB PRIMARY KEY, jp BLOB NOT NULL, en BLOB NOT NULL, at INTEGER DEFAULT (unixepoch())) WITHOUT ROWID;",
        )?;
        // The English from before the player wrote something better.
        if !db.prepare("SELECT * FROM said")?.column_names().any(|c| c == "was") {
            db.execute_batch("ALTER TABLE said ADD COLUMN was BLOB")?;
        }
        // The Japanese itself, which older files don't have. The mark can't be turned back into it, and it's needed to take a line elsewhere.
        if !db.prepare("SELECT * FROM saved")?.column_names().any(|c| c == "jp") {
            db.execute_batch("ALTER TABLE saved ADD COLUMN jp BLOB")?;
        }
        Self::lock_old(&mut db, &*lock)?;
        Ok(Self { db, lock })
    }

    /// Older versions saved the translations in plain text.
    fn lock_old(db: &mut Connection, lock: &dyn Lock) -> R<()> {
        if db.query_row("SELECT count(*) FROM sqlite_master WHERE name='line'", [], |r| r.get::<_, i64>(0))? == 0 {
            return Ok(());
        }
        let t = db.transaction()?;
        {
            let mut from = t.prepare("SELECT src, kind, terms, model, en, at FROM line")?;
            let mut to = t.prepare("INSERT OR REPLACE INTO saved(src, kind, terms, model, en, at) VALUES(?1, ?2, ?3, ?4, ?5, ?6)")?;
            let mut rows = from.query([])?;
            while let Some(r) = rows.next()? {
                let (src, en): (String, String) = (r.get(0)?, r.get(4)?);
                to.execute(params![
                    lock.mark(&src),
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    lock.hide(&en),
                    r.get::<_, i64>(5)?
                ])?;
            }
        }
        t.execute_batch("PRAGMA secure_delete=ON; DROP TABLE line;")?;
        t.commit()?;
        // So that nothing readable stays behind in the file.
        db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
    }

    pub fn get(&self, src: &str, kind: Kind, terms: i64, model: &str) -> Option<String> {
        self.db
            .prepare_cached("SELECT en FROM saved WHERE src=?1 AND kind=?2 AND terms=?3 AND model=?4")
            .and_then(|mut s| {
                s.query_row(params![self.lock.mark(&key(src)), kind as i64, terms, model], |r| r.get::<_, Vec<u8>>(0)).optional()
            })
            .ok()
            .flatten()
            .and_then(|b| self.lock.show(&b))
            .map(|en| crate::prompt::right_day(src, en))
    }

    pub fn put(&self, src: &str, kind: Kind, terms: i64, model: &str, en: &str) -> R<()> {
        self.db
            .prepare_cached("INSERT OR REPLACE INTO saved(src, kind, terms, model, en, jp) VALUES(?1, ?2, ?3, ?4, ?5, ?6)")?
            .execute(params![self.lock.mark(&key(src)), kind as i64, terms, model, self.lock.hide(en), self.lock.hide(src)])?;
        Ok(())
    }

    /// Every saved translation, and how many can't be opened. Older versions didn't save the Japanese. Those lines are only
    /// here when it's in the history.
    pub fn lines(&self) -> R<(Vec<Line>, usize)> {
        let read: HashMap<Vec<u8>, String> = self.whole_history()?.0.into_iter().map(|l| (self.lock.mark(&key(&l.jp)), l.jp)).collect();
        let (mut all, mut lost) = (Vec::new(), 0);
        let mut s = self.db.prepare("SELECT src, jp, kind, terms, model, en FROM saved ORDER BY at")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            let (src, jp, en): (Vec<u8>, Option<Vec<u8>>, Vec<u8>) = (r.get(0)?, r.get(1)?, r.get(5)?);
            let old = jp.is_none();
            let jp = jp.and_then(|b| self.lock.show(&b)).or_else(|| read.get(&src).cloned());
            match (jp, self.lock.show(&en)) {
                (Some(jp), Some(en)) => all.push(Line { jp, kind: r.get(2)?, terms: r.get(3)?, model: r.get(4)?, en }),
                (None, Some(_)) if old => {}
                _ => lost += 1,
            }
        }
        Ok((all, lost))
    }

    /// Bring over translations and the player's own words from somewhere else. What's here already stays.
    pub fn add(&mut self, lines: &[Line], own: &[(String, String)]) -> R<()> {
        let t = self.db.transaction()?;
        for l in lines {
            t.prepare_cached("INSERT OR IGNORE INTO saved(src, kind, terms, model, en, jp) VALUES(?1, ?2, ?3, ?4, ?5, ?6)")?
                .execute(params![self.lock.mark(&key(&l.jp)), l.kind, l.terms, l.model, self.lock.hide(&l.en), self.lock.hide(&l.jp)])?;
        }
        for (jp, en) in own {
            t.prepare_cached("INSERT OR IGNORE INTO own(src, jp, en) VALUES(?1, ?2, ?3)")?.execute(params![
                self.lock.mark(&key(jp)),
                self.lock.hide(jp),
                self.lock.hide(en)
            ])?;
        }
        t.commit()
    }

    /// The player's own English for a line. It's used from now on, whatever the model says.
    pub fn fix(&self, src: &str, en: &str) -> R<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO own(src, jp, en) VALUES(?1, ?2, ?3)",
            params![self.lock.mark(&key(src)), self.lock.hide(src), self.lock.hide(en)],
        )?;
        // The history says the same from now on.
        for l in self.history().iter().filter(|l| key(&l.jp) == key(src)) {
            self.db.execute("UPDATE said SET was=ifnull(was, en) WHERE id=?1", [l.id])?;
            self.resay(l.id, &l.jp, en)?;
        }
        Ok(())
    }

    /// Every line the player wrote English for. There are never many.
    pub fn own(&self) -> Vec<(String, String)> {
        self.all_own().unwrap_or_default().0
    }

    /// The same, and how many can't be opened.
    pub fn all_own(&self) -> R<(Vec<(String, String)>, usize)> {
        let (mut all, mut lost) = (Vec::new(), 0);
        let mut s = self.db.prepare("SELECT jp, en FROM own ORDER BY at")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            match (self.lock.show(&r.get::<_, Vec<u8>>(0)?), self.lock.show(&r.get::<_, Vec<u8>>(1)?)) {
                (Some(jp), Some(en)) => all.push((jp, en)),
                _ => lost += 1,
            }
        }
        Ok((all, lost))
    }

    /// Let the translator have this line back. The history says what it said before.
    pub fn unfix(&self, src: &str) -> R<()> {
        self.db.execute("DELETE FROM own WHERE src=?1", [self.lock.mark(&key(src))])?;
        for l in self.history().iter().filter(|l| key(&l.jp) == key(src)) {
            self.db.execute("UPDATE said SET en=was, was=NULL WHERE id=?1 AND was IS NOT NULL", [l.id])?;
        }
        Ok(())
    }

    /// Write down a line that was read. Gives its number.
    pub fn say(&self, jp: &str, en: &str) -> R<i64> {
        self.db.prepare_cached("INSERT INTO said(jp, en) VALUES(?1, ?2)")?.execute(params![self.lock.hide(jp), self.lock.hide(en)])?;
        Ok(self.db.last_insert_rowid())
    }

    /// Bring over a history from somewhere else.
    pub fn say_all(&mut self, lines: &[(i64, String, String)]) -> R<()> {
        let t = self.db.transaction()?;
        for (at, jp, en) in lines {
            t.prepare_cached("INSERT INTO said(at, jp, en) VALUES(?1, ?2, ?3)")?.execute(params![
                at,
                self.lock.hide(jp),
                self.lock.hide(en)
            ])?;
        }
        t.commit()
    }

    /// Other words for a line in the history.
    pub fn resay(&self, id: i64, jp: &str, en: &str) -> R<()> {
        self.db.execute("UPDATE said SET jp=?2, en=?3 WHERE id=?1", params![id, self.lock.hide(jp), self.lock.hide(en)]).map(drop)
    }

    /// The history, oldest first, as far as it can be read.
    pub fn history(&self) -> Vec<Said> {
        self.whole_history().unwrap_or_default().0
    }

    /// The same, and how many lines can't be opened any more. Those are left out.
    pub fn whole_history(&self) -> R<(Vec<Said>, usize)> {
        let (mut all, mut lost) = (Vec::new(), 0);
        let mut s = self.db.prepare("SELECT id, ifnull(at, 0), jp, en FROM said ORDER BY at, id")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            match (self.lock.show(&r.get::<_, Vec<u8>>(2)?), self.lock.show(&r.get::<_, Vec<u8>>(3)?)) {
                (Some(jp), Some(en)) => all.push(Said { id: r.get(0)?, at: r.get(1)?, jp, en }),
                _ => lost += 1,
            }
        }
        Ok((all, lost))
    }

    /// The number of the newest line in the history, or 0.
    pub fn newest(&self) -> i64 {
        self.db.query_row("SELECT ifnull(max(id), 0) FROM said", [], |r| r.get(0)).unwrap_or(0)
    }

    /// Everything in a new file, also while this one is in use.
    pub fn copy_to(&self, p: &Path) -> R<()> {
        self.db.execute("VACUUM INTO ?1", [p.to_string_lossy()]).map(drop)
    }

    fn wipe(&self, what: &str) -> R<()> {
        self.db.execute_batch(&format!("PRAGMA secure_delete=ON; {what}; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);"))
    }

    /// Forget the translations, so that nothing of them is left in the file either. What the player wrote stays.
    pub fn clear(&self) -> R<()> {
        self.wipe("DELETE FROM saved")
    }

    /// The same with what the player wrote.
    pub fn clear_all(&self) -> R<()> {
        self.wipe("DELETE FROM saved; DELETE FROM said; DELETE FROM own")
    }

    pub fn clear_history(&self) -> R<()> {
        self.wipe("DELETE FROM said")
    }

    /// What's here now, for `back_to`.
    pub fn now(&self) -> R<Before> {
        let own: Vec<Own> = self
            .db
            .prepare("SELECT src, jp, en, ifnull(at, 0) FROM own")?
            .query_map([], |r| Ok(Own { src: r.get(0)?, jp: r.get(1)?, en: r.get(2)?, at: r.get(3)? }))?
            .collect::<R<_>>()?;
        let of: HashMap<i64, Vec<u8>> = if own.is_empty() {
            HashMap::new()
        } else {
            let marks: HashSet<&Vec<u8>> = own.iter().map(|o| &o.src).collect();
            self.history().into_iter().map(|l| (l.id, self.lock.mark(&key(&l.jp)))).filter(|l| marks.contains(&l.1)).collect()
        };
        let (mut said, mut corrected) = (HashSet::new(), Vec::new());
        let mut s = self.db.prepare("SELECT id, ifnull(at, 0), en, was FROM said")?;
        let mut rows = s.query([])?;
        while let Some(r) = rows.next()? {
            let (id, was) = (r.get(0)?, r.get::<_, Option<Vec<u8>>>(3)?);
            said.insert((id, r.get(1)?));
            let own = of.get(&id).cloned();
            if own.is_some() || was.is_some() {
                corrected.push(Corrected { id, own, en: r.get(2)?, was });
            }
        }
        Ok(Before { said, corrected, own })
    }

    /// Forget every line in the history that's new since then, and the translations saved from this moment on (seconds
    /// since 1970). Corrections that are new go, and those that were changed are again what they were, in the history too.
    /// What was deleted meanwhile stays deleted.
    pub fn back_to(&self, b: &Before, t: i64) -> R<()> {
        self.db.execute_batch("PRAGMA secure_delete=ON")?;
        let tx = self.db.unchecked_transaction()?;
        self.db.execute("DELETE FROM saved WHERE at >= ?1", [t])?;
        let said: Vec<(i64, i64)> =
            self.db.prepare("SELECT id, ifnull(at, 0) FROM said")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<R<_>>()?;
        for l in said.iter().filter(|l| !b.said.contains(l)) {
            self.db.prepare_cached("DELETE FROM said WHERE id=?1")?.execute([l.0])?;
        }
        let own: HashSet<Vec<u8>> = self.db.prepare("SELECT src FROM own")?.query_map([], |r| r.get(0))?.collect::<R<_>>()?;
        // A line that wasn't corrected before says what the translator said.
        let known: HashSet<i64> = b.corrected.iter().map(|c| c.id).collect();
        let changed: Vec<i64> =
            self.db.prepare("SELECT id FROM said WHERE was IS NOT NULL")?.query_map([], |r| r.get(0))?.collect::<R<_>>()?;
        for id in changed.iter().filter(|id| !known.contains(id)) {
            self.db.execute("UPDATE said SET en=was, was=NULL WHERE id=?1", [id])?;
        }
        for c in b.corrected.iter().filter(|c| c.own.as_ref().is_none_or(|o| own.contains(o))) {
            self.db.execute("UPDATE said SET en=?2, was=?3 WHERE id=?1", params![c.id, c.en, c.was])?;
        }
        self.db.execute("DELETE FROM own", [])?;
        for o in b.own.iter().filter(|o| own.contains(&o.src)) {
            self.db.execute("INSERT INTO own(src, jp, en, at) VALUES(?1, ?2, ?3, ?4)", params![o.src, o.jp, o.en, o.at])?;
        }
        tx.commit()?;
        self.db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
    }

    pub fn count(&self) -> i64 {
        self.db.query_row("SELECT count(*) FROM saved", [], |r| r.get(0)).unwrap_or(0)
    }
}

/// The history as people read it: a line for each time of playing, then the Japanese with its English below.
pub fn as_text(v: &[Said], day: impl Fn(i64) -> String) -> String {
    let mut out = String::new();
    let mut last = i64::MIN;
    for s in v {
        if s.at.saturating_sub(last) > NEW_SITTING {
            out += &format!("──────── {} ────────\r\n\r\n", day(s.at));
        }
        last = s.at;
        out += &format!("{}\r\n{}\r\n\r\n", s.jp, s.en);
    }
    out
}

/// A history in plain text, as older versions kept it. `time` turns "2026-05-14 05.34" into seconds since 1970.
pub fn from_text(s: &str, time: impl Fn(&str) -> Option<i64>, otherwise: i64) -> Vec<(i64, String, String)> {
    let s = s.replace("\r\n", "\n");
    let mut at = otherwise;
    let mut out = Vec::new();
    for b in s.split("\n\n") {
        let b = b.trim_matches('\n');
        if let Some(d) = b.strip_prefix("────────").and_then(|b| b.strip_suffix("────────")) {
            at = time(d.trim()).unwrap_or(at);
        } else if let Some((jp, en)) = b.split_once('\n') {
            out.push((at, jp.to_string(), en.replace('\n', " ")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_per_kind_terms_and_model() {
        let s = Store::in_memory().unwrap();
        s.put("はい", Kind::Label, 0, "a", "Yes").unwrap();
        assert_eq!(s.get("はい", Kind::Label, 0, "a").as_deref(), Some("Yes"));
        assert_eq!(s.get("はい", Kind::Prose, 0, "a"), None);
        assert_eq!(s.get("はい", Kind::Label, 1, "a"), None);
        assert_eq!(s.get("はい", Kind::Label, 0, "b"), None);
        assert_eq!(s.count(), 1);
        s.put("昭和60年　初夏", Kind::Prose, 0, "a", "Early summer, 1985").unwrap();
        assert!(s.get("昭和60年、初夏", Kind::Prose, 0, "a").is_some());
    }

    #[test]
    fn old_lines_are_found_through_the_history() {
        let s = Store::in_memory().unwrap();
        s.put("はい。", Kind::Prose, 3, "a", "Yes.").unwrap();
        s.put("開始", Kind::Label, 0, "a", "Start").unwrap();
        s.db.execute("UPDATE saved SET jp=NULL", []).unwrap();
        assert!(s.lines().unwrap().0.is_empty());
        s.say("はい。", "Yes.").unwrap();
        assert_eq!(
            s.lines().unwrap().0,
            [Line { jp: "はい。".into(), kind: Kind::Prose as i64, terms: 3, model: "a".into(), en: "Yes.".into() }]
        );
    }

    /// Every letter one further along.
    struct Shift;
    impl Lock for Shift {
        fn hide_bytes(&self, b: &[u8]) -> Vec<u8> {
            b.iter().map(|b| b.wrapping_add(1)).collect()
        }
        fn show_bytes(&self, b: &[u8]) -> Option<Vec<u8>> {
            Some(b.iter().map(|b| b.wrapping_sub(1)).collect())
        }
        fn mark(&self, s: &str) -> Vec<u8> {
            self.hide(s)
        }
    }

    #[test]
    fn an_old_file_is_locked_and_still_works() {
        let p = std::env::temp_dir().join(format!("yumemiru-store-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&p);
        Connection::open(&p).unwrap().execute_batch("CREATE TABLE line(src TEXT, kind INTEGER, terms INTEGER, model TEXT, en TEXT NOT NULL, fixed INTEGER DEFAULT 0, at INTEGER DEFAULT 5, PRIMARY KEY(src, kind, terms, model)) WITHOUT ROWID; INSERT INTO line(src, kind, terms, model, en) VALUES('SECRETJP', 1, 0, 'a', 'Secret English');").unwrap();
        let s = Store::open(&p, Arc::new(Shift)).unwrap();
        assert_eq!(s.get("SECRETJP", Kind::Prose, 0, "a").as_deref(), Some("Secret English"));
        s.say("SECRETJP", "Secret English").unwrap();
        assert_eq!(s.history()[0].en, "Secret English");
        drop(s);
        let raw = std::fs::read(&p).unwrap();
        assert!(!raw.windows(8).any(|w| w == b"Secret E" || w == b"SECRETJP"));
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    fn what_the_player_wrote_wins_and_stays() {
        let s = Store::in_memory().unwrap();
        s.put("はい。", Kind::Prose, 0, "a", "Yes.").unwrap();
        s.say("はい。", "Yes.").unwrap();
        s.fix("はい。", "Yep.").unwrap();
        assert_eq!(s.history()[0].en, "Yep.");
        s.clear().unwrap();
        assert_eq!(s.own(), [("はい。".to_string(), "Yep.".to_string())]);
        s.fix("はい。", "Yup.").unwrap();
        s.unfix("はい。").unwrap();
        assert!(s.own().is_empty());
        assert_eq!(s.history()[0].en, "Yes.");
    }

    #[test]
    fn a_history_goes_to_text_and_back() {
        let v = [
            Said { id: 1, at: 100, jp: "一".into(), en: "One".into() },
            Said { id: 2, at: 200, jp: "二".into(), en: "Two".into() },
            Said { id: 3, at: 90000, jp: "三".into(), en: "Three".into() },
        ];
        let t = as_text(&v, |t| t.to_string());
        assert_eq!(t.matches("────────\r\n").count(), 2);
        let back = from_text(&t, |d| d.parse().ok(), 0);
        assert_eq!(back, [(100, "一".into(), "One".into()), (100, "二".into(), "Two".into()), (90000, "三".into(), "Three".into())]);
    }
}
