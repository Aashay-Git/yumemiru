//! Translates what's on screen: saved translations first, then the model. Newest screen wins.

use crate::engine::{Answer, Engine};
use crate::journal;
use crate::log;
use crate::readings;
use crate::saved;
use crate::scene::{Item, Scene, Shared};
use crate::settings::{Above, Endings, NameOrder, Output, Settings};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use yumemiru_core::glossary::{guess_line, with_entry, Glossary};
use yumemiru_core::layout::Kind;
use yumemiru_core::picture::Rect;
use yumemiru_core::prompt::{chatty, numbered, tidy, Ask, Style, DROP_ENDINGS, KEEP_ENDINGS};
use yumemiru_core::script::Script;
use yumemiru_core::store::Store;
use yumemiru_core::turn::Turn;
use yumemiru_core::{menu, romaji, text};

/// An unfinished sentence has to stay put this long before it's worth translating.
const SETTLE: Duration = Duration::from_millis(600);

/// Text waits this long for what stands above it, so a page is translated from top to bottom.
const HOLD: Duration = Duration::from_millis(1200);

/// So many lines of the story are kept ready.
const AHEAD: usize = 5;

const BEFORE: &str = "# Save the file and restart YumeMiru to use your changes.";
const NOW: &str = "# YumeMiru adds the speakers it meets. To change a name, change the English right after the = and save.\n# The game picks it up straight away.";

/// The names over lines of speech: short labels sitting right above a story line. Much larger ones are headlines. Gives the place in the
/// list, and which line it's for.
fn tags(items: &[Item]) -> Vec<(usize, u64)> {
    // Something short that's said counts as a line too.
    let said = |i: &Item| i.para.kind == Kind::Prose || text::is_said(&i.para.units[0]);
    let story = items.iter().filter(|i| said(i) && i.gone.is_none());
    let mut v: Vec<(usize, u64)> = story
        // On a tilted page it's rather a title, unless somebody is clearly speaking.
        .filter(|i| i.turn.is_none() || i.para.units[0].starts_with(['「', '『', '（', '(']))
        .filter_map(|it| {
            let (r, h) = (it.para.rect, it.para.line_h());
            items
                .iter()
                .position(|n| {
                    let q = &n.para.rect;
                    n.gone.is_none()
                        && n.id != it.id
                        && n.turn == it.turn
                        && n.para.kind == Kind::Label
                        && !text::is_said(&n.para.units[0])
                        && n.para.units[0].chars().count() <= 10
                        && n.para.line_h() < 1.6 * h
                        && r.y0 - q.y1 > -0.5 * h
                        && r.y0 - q.y1 < 2.5 * h
                        && q.x0 < r.x1
                        && q.x1 > r.x0 - 4.0 * h
                })
                .map(|n| (n, it.id))
        })
        .collect();
    v.sort();
    v.dedup_by_key(|t| t.0);
    v
}

/// Where a paragraph is: in its own page, how that page is tilted, and since when.
type Place = (Rect, Option<Turn>, Duration);

/// Is `a` read before `b`? True when it stands above it in the same column.
fn above(a: &Place, b: &Place) -> bool {
    let flat = |p: &Place| p.1.map_or(p.0, |t| t.on_screen(&p.0));
    let (a, b) = if a.1 == b.1 { (a.0, b.0) } else { (flat(a), flat(b)) };
    let shared = a.x1.min(b.x1) - a.x0.max(b.x0);
    a.y0 + 2.0 < b.y0 && shared > 0.3 * a.w().min(b.w())
}

/// The answer to one line, tidied. An answer that was cut off is as bad as none: it would be kept as if that were all.
fn usable(src: &str, a: &Answer) -> Option<String> {
    tidy(src, &a.text).filter(|_| a.whole)
}

/// The answers in a numbered list. When it was cut off, its last line is only half there.
fn finished(a: &Answer, n: usize) -> Vec<Option<String>> {
    let whole = if a.whole { a.text.len() } else { a.text.rfind('\n').unwrap_or(0) };
    numbered(&a.text[..whole], n)
}

/// Which paragraph to translate now. `unsure` ones aren't finished being read, and what's below waits for them a little.
/// The error is how long to wait when it's nobody's turn yet.
fn turn_of(sure: &[Place], unsure: &[Place]) -> Result<usize, Option<Duration>> {
    let mut wait: Option<Duration> = None;
    let mut best: Option<usize> = None;
    for (i, p) in sure.iter().enumerate() {
        if sure.iter().any(|q| above(q, p)) {
            continue;
        }
        if p.2 < HOLD && unsure.iter().any(|q| above(q, p)) {
            wait = Some(wait.unwrap_or(HOLD).min(HOLD - p.2).min(Duration::from_millis(150)));
            continue;
        }
        // Side by side: the left one first.
        if best.is_none_or(|b| p.0.x1 < sure[b].0.x0) {
            best = Some(i);
        }
    }
    best.ok_or(wait)
}

/// Is this a question that repeats what stands on its own elsewhere on the screen?
fn repeats(question: &str, jp: &str) -> bool {
    question.ends_with(['？', '?']) && question.chars().count() <= 30 && jp != question && text::has_word(question, jp)
}

/// A question often covers the thing it asks about, so labels are remembered for a moment.
const RECENT: Duration = Duration::from_secs(5);

pub struct Brain {
    pub style: Style,
    /// Saved with each translation: the model, and how the player wanted it.
    pub model: String,
    /// Only spell the Japanese out.
    romaji: bool,
    wish: String,
    keep_endings: bool,
    /// Full names with the family name first, or last.
    family_first: Option<bool>,
    /// The saved translations. None in incognito: then everything stays in memory.
    store: Option<Store>,
    /// What can't be saved, in incognito or when there's no room. It's gone when the game closes.
    loose: Store,
    glossary: Glossary,
    /// The names list, when it was last changed, and the names this session has put in it.
    names_file: std::path::PathBuf,
    /// The game this is about, and whether it has a history.
    game: String,
    history: bool,
    names_time: Option<SystemTime>,
    listed: Vec<String>,
    /// Labels that were just on screen: Japanese, English, when last seen.
    recent: Vec<(String, String, Instant)>,
    /// Speakers the model has been asked about as names, not as buttons.
    named: Vec<String>,
    /// The newest lines in the saved history: what was said, and their numbers.
    told: VecDeque<(String, i64)>,
    /// Lines the player wrote English for.
    own: Vec<(String, String)>,
    context: VecDeque<(String, String)>,
    /// Names of speakers seen this session: Japanese, English, over how many lines, and the last of those. Keeps a name the same in every line.
    speakers: Vec<(String, String, u32, u64)>,
    /// The same for foreign names that are only said. The last one is the line it was in.
    heard: Vec<(String, String, u32, String)>,
    readings: Vec<Reading>,
    /// The story in the game's files, where the last line stands in it, and lines the translator had no good answer for.
    script: Option<Arc<Script>>,
    at: Option<usize>,
    skipped: Vec<String>,
}

/// How a word is read, as the game itself wrote over it: くろえこはる over 黒江心晴.
struct Reading {
    word: String,
    kana: String,
    /// The same in English letters: kuroekoharu.
    letters: String,
    /// Not what a dictionary would say. Mostly names.
    odd: bool,
    /// Family name and given name, once a translation has shown where one ends.
    cut: Option<(String, String)>,
}

enum Job {
    /// The text, and whether the player asked for a new translation of it.
    Prose(String, bool),
    Labels(Vec<String>),
    /// The name over a line of speech.
    Name(String),
    /// A whole sentence on a button.
    Said(String),
    Wait(Duration),
}

fn changed_at(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Brain {
    pub fn open(root: &Path, game: &str, style: Style, set: &Settings) -> Result<Brain, Box<dyn std::error::Error + Send + Sync>> {
        let private = set.incognito;
        let g = saved::names_file(root, game);
        if private {
            // Nothing is written, not even an empty list.
        } else {
            if saved::held(root, game) {
                return Err("another program has them open".into());
            }
            saved::change_names(&g, |s| match s {
                None => Some(format!("# Names and terms for this game, one per line, like this:\n# 月見沢 = Tsukimizawa\n{NOW}\n")),
                Some(s) => s.contains(BEFORE).then(|| s.replace(BEFORE, NOW)),
            })?;
        }
        let time = changed_at(&g);
        let names = saved::read_names(&g);
        // A list that can't be read now is read later, see `reread_names`.
        let names_time = time.filter(|_| names.is_ok());
        let names = names.or_else(|e| if private { Ok(String::new()) } else { Err(e) })?;
        let mut model = match style {
            Style::Sugoi => "sugoi-14b-ultra-iq3m".to_string(),
            Style::Hy => "hy-mt3-7b-heresy-q4km".into(),
            // By its file, since nothing else is known about it.
            Style::Other => format!("own:{}", Path::new(&set.own_model).file_name().unwrap_or_default().to_string_lossy()),
        };
        let wish = match set.endings {
            Endings::Natural => "",
            Endings::Keep => KEEP_ENDINGS,
            Endings::Drop => DROP_ENDINGS,
        };
        if set.endings != Endings::Natural {
            model += if set.endings == Endings::Keep { "+keep" } else { "+drop" };
        }
        let own = set.instruction.trim();
        if !own.is_empty() {
            // Other instructions make other translations, so they're kept apart.
            model += &format!("+{:x}", Glossary::parse(&format!("a = {own}")).stamp("a"));
        }
        let wish = [wish, own].join(" ").trim().to_string();
        let family_first = (set.name_order != NameOrder::Natural && readings::there()).then_some(set.name_order == NameOrder::FamilyFirst);
        let romaji = set.output == Output::Romaji && readings::there();
        let mut b = Brain {
            style,
            model,
            romaji,
            wish,
            keep_endings: set.endings == Endings::Keep,
            family_first,
            told: VecDeque::new(),
            own: vec![],
            store: if private { None } else { Some(saved::open(root, game)?) },
            loose: Store::in_memory()?,
            glossary: Glossary::parse(&names),
            names_time,
            names_file: g,
            game: game.into(),
            history: set.history,
            listed: vec![],
            recent: vec![],
            named: vec![],
            context: VecDeque::new(),
            speakers: vec![],
            heard: vec![],
            readings: vec![],
            script: None,
            at: None,
            skipped: vec![],
        };
        b.own = b.store.as_ref().map_or(vec![], Store::own);
        match &b.store {
            Some(s) => log!("game '{game}': {} saved translations, {} names", s.count(), b.glossary.len()),
            None => log!("incognito: nothing is saved"),
        }
        Ok(b)
    }

    /// Are translations and lines saved, not only remembered until the game closes?
    pub fn saves(&self) -> bool {
        self.store.is_some()
    }

    /// The game's files couldn't be opened at first, and now they are, by `b`. The story so far isn't forgotten over that.
    pub fn take_files(&mut self, b: Brain, sh: &Shared) {
        (self.store, self.own, self.names_time) = (b.store, b.own, None);
        self.reread_names(sh);
    }

    /// The line as it sounds. Names in the names list are spelled as the player wants them.
    fn spelled(&self, src: &str) -> String {
        romaji::line(&readings::words(src, &self.glossary.used_in(src)))
    }

    /// Full names in the order the player likes.
    fn ordered(&self, en: &str, names: &[(String, String, String)]) -> String {
        self.family_first.map_or_else(|| en.to_string(), |f| romaji::order(en, names, f))
    }

    fn full_names(&self, src: &str) -> Vec<(String, String, String)> {
        if self.family_first.is_none() {
            return vec![];
        }
        // One that's in the names list stays as it's written there.
        let own = self.glossary.used_in(src);
        romaji::full_names(&readings::words(src, &[])).into_iter().filter(|n| !own.iter().any(|o| o.0.contains(&n.0))).collect()
    }

    fn known(&self, src: &str, kind: Kind, again: bool) -> Option<String> {
        if self.romaji {
            return Some(self.spelled(src));
        }
        if let Some(e) = self.own_words(src) {
            return Some(e);
        }
        if let Some(e) = self.glossary.exact(src) {
            return Some(e.into());
        }
        if kind == Kind::Label {
            if let Some(e) = self.glossary.nearly(src) {
                return Some(e.into());
            }
            if let Some(e) = menu::english(src) {
                return Some(e.into());
            }
        }
        if let (true, Some(t)) = (self.keep_endings, romaji::title(src)) {
            return Some(t);
        }
        if text::too_short(src) {
            // One loose letter. Asking the model only gets a made-up answer, so leave the Japanese.
            return Some(String::new());
        }
        if again {
            return None;
        }
        if let (Kind::Label, Some(e)) = (kind, self.misread_speaker(src)) {
            return Some(e);
        }
        let (terms, m) = (self.glossary.stamp(src), &self.model[..]);
        // The loose one has the newest.
        let en = self.loose.get(src, kind, terms, m).or_else(|| self.store.as_ref()?.get(src, kind, terms, m)).or_else(|| {
            // Translated early from the game's files, and now read a little differently.
            let l = self.script.as_ref().filter(|_| kind == Kind::Prose)?.nearly(src, self.at?)?;
            let terms = self.glossary.stamp(l);
            self.loose.get(l, kind, terms, m).or_else(|| self.store.as_ref()?.get(l, kind, terms, m))
        })?;
        Some(self.ordered(&en, &self.full_names(src)))
    }

    /// What the player wrote for this line, also when it's read a little differently this time.
    fn own_words(&self, src: &str) -> Option<String> {
        if self.own.is_empty() {
            return None;
        }
        let (k, long) = (text::key(src), src.chars().count() >= 8);
        let near = |a: &str| long && text::distance(&text::key(a), &k) <= 0.12 && !text::digits_differ(a, src);
        self.own.iter().find(|o| text::key(&o.0) == k).or_else(|| self.own.iter().find(|o| near(&o.0))).map(|o| o.1.clone())
    }

    /// レオンコ for レオン: a letter too many or too few in a name that has been seen before.
    fn misread_speaker(&self, src: &str) -> Option<String> {
        let n = src.chars().count();
        let near = |a: &str| {
            a.chars().count().abs_diff(n) == 1
                && n.max(a.chars().count()) >= 4
                && (a.starts_with(src) || src.starts_with(a) || a.ends_with(src) || src.ends_with(a))
        };
        // A drawing before the name reads as a letter or two: レーマリアンヌ.
        let drawn = |a: &str| {
            a.chars().count() >= 4 && src.strip_suffix(a).is_some_and(|x| x.chars().count() == 2 && !x.chars().any(text::is_kanji))
        };
        if let Some(s) = self.speakers.iter().find(|s| self.named.contains(&s.0) && drawn(&s.0)) {
            return Some(s.1.clone());
        }
        self.speakers.iter().find(|s| (s.2 >= 3 || self.named.contains(&s.0) && src.starts_with(&s.0)) && near(&s.0)).map(|s| s.1.clone())
    }

    /// Notice who is speaking. A name seen a few times goes into the names list, where the player can change it.
    fn meet_speakers(&mut self, sh: &Shared) {
        let Some(s) = self.scene(sh) else { return };
        for (i, line) in tags(&s.items) {
            let (jp, Some(en)) = (&s.items[i].para.units[0], &s.items[i].en[0]) else { continue };
            if en.is_empty() || menu::english(jp).is_some() {
                continue;
            }
            match self.speakers.iter_mut().find(|x| x.0 == *jp) {
                // The same line again says nothing new.
                Some(x) if x.3 == line => x.1 = en.clone(),
                Some(x) => (x.1, x.2, x.3) = (en.clone(), x.2 + 1, line),
                None => self.speakers.push((jp.clone(), en.clone(), 1, line)),
            }
        }
        drop(s);
        let new: Vec<(String, String)> = self
            .speakers
            .iter()
            .filter(|x| x.2 >= 3 && self.named.contains(&x.0) && !self.listed.contains(&x.0) && self.glossary.exact(&x.0).is_none())
            .map(|x| (x.0.clone(), x.1.clone()))
            .collect();
        self.list(new);
    }

    /// The game writes over a word how it's read.
    fn learn_readings(&mut self, sh: &Shared) {
        let mut new = Vec::new();
        for o in sh.scene.lock().unwrap().items.iter().filter(|i| i.ready.iter().all(|r| *r)).flat_map(|i| &i.para.over) {
            if o.word.is_empty() || self.readings.iter().chain(&new).any(|r| r.word == o.word) {
                continue;
            }
            let usual = |s: &str| -> String { readings::words(s, &[]).iter().map(|w| romaji::hiragana(&w.reading)).collect() };
            // Windows doesn't know where a rare full name is cut, so try all places.
            let cuts = o.word.char_indices().map(|(i, _)| (usual(&o.word[..i]), usual(&o.word[i..])));
            let far = |c: &(String, String)| text::distance(&format!("{}{}", c.0, c.1), &romaji::hiragana(&o.kana));
            let Some(best) = cuts.min_by(|a, b| far(a).total_cmp(&far(b))) else { continue };
            // An ordinary word with its ordinary reading needs no help, and the model would only spell it out.
            let odd = far(&best) > 0.25;
            let kana = romaji::mend_furigana(&o.kana, &format!("{}{}", best.0, best.1));
            let letters = romaji::letters(&kana);
            let family = romaji::letters(&best.0);
            let cut =
                letters.strip_prefix(&family).filter(|r| !family.is_empty() && !r.is_empty()).map(|r| (family.clone(), r.to_string()));
            log!("reading {}: {}{}", log::words(&o.word), log::words(&letters), if odd { "" } else { " (as usual)" });
            new.push(Reading { word: o.word.clone(), kana, letters, odd, cut });
        }
        if !new.is_empty() {
            self.readings.extend(new);
            self.respell();
        }
    }

    /// What the model has to know about readings in this line.
    fn told_readings(&self, src: &str) -> String {
        let one = |r: &Reading| match &r.cut {
            Some((a, b)) => format!(" {} is read {} {}.", r.word, romaji::capital(a), romaji::capital(b)),
            _ => format!(" {} is read {}.", r.word, if self.style == Style::Hy { &r.kana } else { &r.letters }),
        };
        self.readings.iter().filter(|r| r.odd && src.contains(&r.word)).map(one).collect()
    }

    /// How the game itself says this name is read. 心晴 may only have been shown as a part of 黒江心晴.
    fn reading_of(&self, jp: &str) -> Option<String> {
        self.readings
            .iter()
            .find_map(|r| {
                let (first, last) = r.cut.as_ref().map_or((None, None), |c| (Some(&c.0), Some(&c.1)));
                match () {
                    _ if r.word == jp => Some(&r.letters),
                    _ if r.word.ends_with(jp) => last,
                    _ if r.word.starts_with(jp) => first,
                    _ => None,
                }
            })
            .map(|s| romaji::capital(s))
    }

    /// The game's own reading of a name beats any guess of the model, but not what the player wrote.
    fn respell(&mut self) {
        let guesses = self.glossary.guesses().map(|g| (g.0.clone(), g.1.clone()));
        let known: Vec<(String, String)> = self
            .speakers
            .iter()
            .filter(|s| self.glossary.exact(&s.0).is_none())
            .map(|s| (s.0.clone(), s.1.clone()))
            .chain(guesses)
            .collect();
        for (jp, was) in known {
            // Only names: 店員 stays a shop clerk.
            let Some(en) = self.reading_of(&jp).filter(|en| romaji::looks_romaji(&was) && *en != was) else { continue };
            if self.store.is_some() {
                let r = saved::change_names(&self.names_file, |s| Some(with_entry(s?, &jp, Some(&en))));
                if let Err(e) = r {
                    log!("couldn't change the names list: {e}");
                }
                self.listed.push(jp);
            }
        }
    }

    /// Put names in the names list, where the player can change them.
    fn list(&mut self, new: Vec<(String, String)>) {
        if self.store.is_none() {
            return;
        }
        for (jp, en) in new {
            let r = saved::change_names(&self.names_file, |s| {
                // The player's last line may have no line end.
                let s = s?;
                let gap = if s.is_empty() || s.ends_with('\n') { "" } else { "\n" };
                Some(format!("{s}{gap}{}", guess_line(&jp, &en)))
            });
            if let Err(e) = r {
                log!("couldn't add to the names list: {e}");
            }
            self.listed.push(jp);
        }
    }

    /// Use the names list as soon as it's saved, and translate again what a changed name appears in.
    fn reread_names(&mut self, sh: &Shared) {
        let t = changed_at(&self.names_file);
        if t == self.names_time {
            return;
        }
        // It may be in the middle of being saved. Then the next look will do.
        let Ok(s) = saved::read_names(&self.names_file) else { return };
        self.names_time = t;
        let new = Glossary::parse(&s);
        let changed = new.changed(&self.glossary);
        self.glossary = new;
        if changed.is_empty() {
            return;
        }
        log!("names list changed: {} names", changed.len());
        let hit = |s: &str| changed.iter().any(|c| s.contains(c.as_str()));
        // Earlier lines with the old name would pull the model back to it.
        self.context.retain(|c| !hit(&c.0));
        self.speakers.retain(|x| !hit(&x.0));
        self.heard.retain(|x| !hit(&x.0));
        let mut s = sh.scene.lock().unwrap();
        for it in &mut s.items {
            for (u, e) in it.para.units.iter().zip(&mut it.en) {
                if hit(u) {
                    *e = None;
                }
            }
        }
        drop(s);
        sh.redraw();
    }

    /// The names in a line. For a question, also what it repeats from elsewhere on the screen: "Is Captain okay?" makes
    /// no sense to the model unless it knows that Captain is what was typed in above.
    fn names_for(&self, src: &str) -> Vec<(String, String)> {
        let mut v = self.names_in(src);
        for (jp, en, _) in self.recent.iter().filter(|r| r.2.elapsed() < RECENT && repeats(src, &r.0)) {
            if !v.iter().any(|n| n.0 == *jp) {
                v.push((jp.clone(), en.clone()));
            }
        }
        if self.keep_endings {
            // What the player wrote in the names list wins.
            v.extend(
                romaji::titles_in(src)
                    .into_iter()
                    .filter(|t| !self.glossary.used_in(src).iter().any(|n| n.0.contains(&t.0) || t.0.contains(&n.0))),
            );
        }
        v
    }

    fn names_in(&self, src: &str) -> Vec<(String, String)> {
        let mut v = self.glossary.used_in(src);
        for (jp, en, n, _) in &self.speakers {
            if (*n >= 2 || self.named.contains(jp))
                && jp.chars().count() >= 2
                && src.contains(jp.as_str())
                && !v.iter().any(|x| x.0.contains(jp.as_str()) || jp.contains(&x.0))
            {
                v.push((jp.clone(), en.clone()));
            }
        }
        let said = romaji::foreign_words(src);
        let kanji = |s: &str| s.chars().any(text::is_kanji);
        let heard = self
            .heard
            .iter()
            .filter(|h| if kanji(&h.0) { src.contains(&h.0) } else { said.contains(&h.0) })
            .map(|h| (h.0.clone(), h.1.clone()));
        // One letter alone is only a name where someone is called by it: 桜 is also a tree.
        let short = self.called(src).into_iter().filter(|n| n.0.chars().count() == 1);
        for (jp, en) in heard.chain(short).collect::<Vec<_>>() {
            if !v.iter().any(|x| x.0.contains(jp.as_str()) || jp.contains(&x.0)) {
                v.push((jp.clone(), en.clone()));
            }
        }
        v
    }

    fn keep(&mut self, src: &str, kind: Kind, en: &str) {
        let (terms, m) = (self.glossary.stamp(src), &self.model[..]);
        let file = self.store.as_ref().filter(|_| !saved::full());
        let mut r = file.map_or(Ok(()), |s| s.put(src, kind, terms, m, en));
        if file.is_none() || self.loose.get(src, kind, terms, m).is_some() {
            r = r.and(self.loose.put(src, kind, terms, m, en));
        }
        if let Err(e) = r {
            log!("couldn't save a translation: {e}");
        }
    }

    /// For the records. While a line is finished, another game can be opened that has its own rule about them.
    fn record(&self, sh: &Shared, kind: &str, source: &str, a: &Ask, answer: &str, why: &str, secs: f32) {
        if sh.set_of(Some(&self.game)).is_some() {
            journal::write(kind, source, a, answer, why, secs);
        }
    }

    /// Add a line to the history, unless it's there already.
    fn tell(&mut self, sh: &Shared, src: &str, en: &str) {
        let mut h = sh.history.lock().unwrap();
        let k = text::key(src);
        // While this line was translated, another game may have been opened. Its list isn't the place for it.
        if sh.set_of(Some(&self.game)).is_none() {
            drop(h);
            if !self.told.iter().any(|t| text::key(&t.0) == k) {
                self.write_down(src, en);
            }
            return;
        }
        if let Some(old) = h.iter_mut().rev().take(40).find(|(s, _)| text::key(s) == k) {
            // Translated again on request: the newer one replaces it.
            old.1 = en.into();
            drop(h);
            self.retell(src, src, en);
            return;
        }
        // The same line with a stray mark read into it.
        let misread = |a: &str| a.chars().count() > 7 && (text::same_but_misread(a, src) || text::same_but_misread(src, a));
        if let Some(old) = h.iter_mut().rev().take(3).find(|(s, _)| misread(s)) {
            old.1 = en.into();
            let was = old.0.clone();
            drop(h);
            self.retell(&was, &was, en);
            return;
        }
        h.push((src.into(), en.into()));
        if h.len() > 3000 {
            h.drain(..500);
        }
        drop(h);
        // Not the setting of a game that was opened while this line was translated.
        self.history = sh.set_of(Some(&self.game)).map_or(self.history, |s| s.history);
        self.write_down(src, en);
    }

    /// Add a line to the saved history of this game.
    fn write_down(&mut self, src: &str, en: &str) {
        let Some(s) = self.store.as_ref().filter(|_| self.history && !saved::full()) else { return };
        match s.say(src, en) {
            Ok(n) => {
                self.told.push_back((src.into(), n));
                if self.told.len() > 60 {
                    self.told.pop_front();
                }
            }
            Err(e) => log!("couldn't add to the history: {e}"),
        }
    }

    /// Other English for a line that's in the saved history already.
    fn retell(&self, was: &str, src: &str, en: &str) {
        let k = text::key(was);
        if let (Some(s), Some(n)) = (&self.store, self.told.iter().rev().find(|t| text::key(&t.0) == k)) {
            let _ = s.resay(n.1, src, en);
        }
    }

    /// Lines the player wrote better English for, on the history page.
    fn take_fixes(&mut self, sh: &Shared) {
        let new = std::mem::take(&mut *sh.fixed.lock().unwrap());
        if !new.is_empty() {
            self.own = self.store.as_ref().map_or(vec![], Store::own);
        }
        for (src, en) in new.into_iter().filter(|n| !n.1.is_empty()) {
            let k = text::key(&src);
            for c in self.context.iter_mut().filter(|c| text::key(&c.0) == k) {
                c.1 = en.clone();
            }
            for h in sh.history.lock().unwrap().iter_mut().filter(|h| text::key(&h.0) == k) {
                h.1 = en.clone();
            }
            self.set(sh, &src, Kind::Prose, &en);
            self.set(sh, &src, Kind::Label, &en);
        }
    }

    /// The names in a line that Windows knows how to read, unless the game or the player says something else.
    fn called(&self, src: &str) -> Vec<(String, String)> {
        if !romaji::is_called(src) || !readings::there() {
            return vec![];
        }
        romaji::called(&readings::words(src, &[]))
            .into_iter()
            .filter(|n| self.glossary.exact(&n.0).is_none())
            .map(|(jp, en)| {
                let en = self.reading_of(&jp).unwrap_or(en);
                (jp, en)
            })
            .collect()
    }

    /// Remember who is called by name in this line, also for lines that say the name alone.
    fn meet_called(&mut self, src: &str) {
        for (jp, en) in self.called(src).into_iter().filter(|n| n.0.chars().count() > 1) {
            if self.speakers.iter().any(|s| s.0 == jp) {
                continue;
            }
            match self.heard.iter_mut().find(|h| h.0 == jp) {
                Some(h) if h.3 == src => {}
                Some(h) => (h.2, h.3) = (h.2 + 1, src.into()),
                None => {
                    log!("called: {} = {}", log::words(&jp), log::words(&en));
                    self.heard.push((jp, en, 1, src.into()));
                }
            }
        }
    }

    /// Keep to one spelling of a foreign name that's only ever said, never shown over the text.
    fn overhear(&mut self, src: &str, en: &str) {
        for (jp, en) in romaji::names_heard(src, en) {
            if self.glossary.used_in(&jp).iter().any(|n| n.0 == jp) || self.speakers.iter().any(|s| s.0 == jp) {
                continue;
            }
            match self.heard.iter_mut().find(|h| h.0 == jp) {
                Some(h) if h.3 == src => {}
                Some(h) => (h.2, h.3) = (h.2 + 1, src.into()),
                None => self.heard.push((jp, en, 1, src.into())),
            }
        }
        let often: Vec<_> =
            self.heard.iter().filter(|h| h.2 >= 3 && !self.listed.contains(&h.0)).map(|h| (h.0.clone(), h.1.clone())).collect();
        self.list(often);
    }

    /// Follow the story in the game's files.
    fn follow(&mut self, src: &str) {
        let Some(i) = self.script.as_ref().and_then(|s| s.find(src, self.at)) else { return };
        // うん。 is said all over the story, so it can't tell where in it this is.
        if src.chars().count() >= 8 || self.at.is_some_and(|a| (a..a + 60).contains(&i)) {
            self.at = Some(i);
        }
    }

    /// Translate one of the next lines of the story while there's nothing else to do. Says whether there was one.
    fn ahead(&mut self, e: &Engine, sh: &Shared) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let (Some(script), Some(at)) = (self.script.clone(), self.at) else { return Ok(false) };
        // With the lines between as they'll be by then, it's the same question as when the line is on the screen.
        let mut c: Vec<(String, String)> = self.context.iter().cloned().collect();
        for src in script.after(at).take(AHEAD) {
            if self.skipped.iter().any(|s| s == src) {
                continue;
            }
            if let Some(en) = self.known(src, Kind::Prose, false) {
                c.push((src.into(), en));
                continue;
            }
            self.meet_called(src);
            let (names, full, t) = (self.names_for(src), self.full_names(src), Instant::now());
            let ask =
                self.style.prose(src, &c, &names, format!("{}{}", self.wish, self.told_readings(src)).trim(), &self.glossary.people());
            let got = e.translate(&ask, |so_far| {
                // The player may be there already.
                let (shown, waiting) = self.show_part(sh, src, so_far, &full);
                (shown || !waiting) && sh.wants()
            })?;
            let Some(a) = got else { return Ok(true) };
            let good = usable(src, &a);
            self.record(sh, "ahead", src, &ask, &a.text, if good.is_some() { "used" } else { "unusable" }, t.elapsed().as_secs_f32());
            sh.pace(t.elapsed().as_secs_f32(), a.text.len());
            match good {
                Some(en) => {
                    log!("ahead {:.2}s: {} => {}", t.elapsed().as_secs_f32(), log::words(src), log::words(&en));
                    self.keep(src, Kind::Prose, &en);
                }
                None => self.skipped.push(src.into()),
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// Show as much of a line as there is, if it's on the screen. Says whether it is, and whether anything there has no
    /// English yet.
    fn show_part(&self, sh: &Shared, src: &str, so_far: &str, full: &[(String, String, String)]) -> (bool, bool) {
        let k = text::key(src);
        // Something else may be waiting in the other game.
        let Some(mut s) = self.scene(sh) else { return (false, true) };
        let mut shown = false;
        for it in s.items.iter_mut().filter(|i| i.para.kind == Kind::Prose) {
            if let Some(i) = it.para.units.iter().position(|u| text::key(u) == k) {
                shown = true;
                // Odd answers are mostly to very short lines. Check those before showing anything.
                it.part = if text::japanese_count(src) < 5 || chatty(src, so_far) {
                    None
                } else {
                    Some((i, self.ordered(so_far, full).trim().trim_start_matches(['"', '“']).to_string()))
                };
            }
        }
        let waiting = s.items.iter().any(|i| !i.done());
        drop(s);
        if shown {
            sh.redraw();
        }
        (shown, waiting)
    }

    /// Says whether the line is new to the story.
    fn remember(&mut self, src: &str, en: &str) -> bool {
        self.overhear(src, en);
        self.follow(src);
        if let Some(old) = self.context.iter_mut().rev().take(20).find(|(s, _)| s == src) {
            old.1 = en.into();
            return false;
        }
        self.context.push_back((src.into(), en.into()));
        // Let it grow, then cut it back in one go. Between cuts the engine can reuse the earlier lines it has already read.
        let size: usize = self.context.iter().map(|(a, b)| a.chars().count() + b.len() / 3).sum();
        if self.context.len() > 14 || size > 900 {
            while self.context.len() > 7
                || (self.context.len() > 1 && self.context.iter().map(|(a, b)| a.chars().count() + b.len() / 3).sum::<usize>() > 450)
            {
                self.context.pop_front();
            }
        }
        true
    }

    /// Fill in everything already known. Cheap, so it runs for every new screen.
    pub fn fill(&mut self, sh: &Shared) -> bool {
        let script = sh.script.lock().unwrap().1.clone();
        if script.as_ref().map(Arc::as_ptr) != self.script.as_ref().map(Arc::as_ptr) {
            (self.script, self.at) = (script, None);
        }
        let set = sh.set();
        let learn = set.output == Output::Learn && readings::there();
        let Some(mut s) = self.scene(sh) else { return false };
        let above = set.above_now(s.swapped) == Above::Romaji && set.output == Output::English && readings::there();
        let (mut any, mut read) = (false, Vec::new());
        for it in &mut s.items {
            if above && it.para.kind == Kind::Prose && it.ready.iter().all(|r| *r) {
                let jp = it.para.text();
                if it.romaji.as_ref().is_none_or(|r| r.0 != jp) {
                    it.romaji = Some((jp.clone(), self.spelled(&jp)));
                    any = true;
                }
            }
            if learn && it.ready.iter().all(|r| *r) {
                let (jp, starts) = (it.para.text(), it.para.starts());
                if it.said.as_ref().is_none_or(|r| r.0 != jp || r.1 != starts) {
                    let v = romaji::phrases(&jp, &readings::words(&jp, &self.glossary.used_in(&jp)), &starts);
                    it.said = Some((jp, starts, v));
                    any = true;
                }
            }
            let age = it.since.elapsed();
            for ((u, e), ready) in it.para.units.iter().zip(&mut it.en).zip(&it.ready) {
                // Spelling needs no model, but a line that's still being typed can wait.
                if self.romaji && (!ready || !text::ends_sentence(u) && age < SETTLE) {
                    continue;
                }
                if e.is_none() {
                    *e = self.known(u, it.para.kind, it.again);
                    any |= e.is_some();
                    if let (Some(e), Kind::Prose, false) = (&e, it.para.kind, e.as_deref() == Some("")) {
                        read.push((u.clone(), e.clone()));
                    }
                }
            }
        }
        self.recent.retain(|r| r.2.elapsed() < RECENT);
        for i in s.items.iter().filter(|i| i.para.kind == Kind::Label && i.gone.is_none() && !i.hidden) {
            let Some(en) = i.en[0].as_ref().filter(|e| !e.is_empty()) else { continue };
            match self.recent.iter_mut().find(|r| r.0 == i.para.units[0]) {
                Some(r) => (r.1, r.2) = (en.clone(), Instant::now()),
                None => self.recent.push((i.para.units[0].clone(), en.clone(), Instant::now())),
            }
        }
        drop(s);
        for (a, b) in &read {
            // As it stands in the game's files, or a line that's still being typed would count twice.
            let story = self.script.as_ref().zip(self.at).and_then(|(s, at)| s.nearly(a, at)).map(str::to_string);
            let a = story.as_ref().unwrap_or(a);
            log!("known 0.00s: {} => {}", log::words(a), log::words(b));
            // The story goes on with known lines too, and the translator has to go over them before the next new one.
            if !self.romaji && self.remember(a, b) {
                sh.worked.fetch_add(1, Ordering::Relaxed);
            }
            self.tell(sh, a, b);
        }
        any
    }

    fn next(&self, sh: &Shared) -> Job {
        // How long a line has to stand still, on top of the usual. The player may change it at any time.
        let patience = Duration::from_millis(sh.set().patience as u64);
        let Some(s) = self.scene(sh) else { return Job::Wait(Duration::from_millis(50)) };
        let mut soon: Option<Duration> = None;
        // Names first: it takes a moment, once for each speaker, and the lines can then use them.
        let tags = tags(&s.items);
        let is_name = |i: &Item| menu::english(&i.para.units[0]).is_none() && !text::is_said(&i.para.units[0]);
        for it in tags.iter().map(|t| &s.items[t.0]).filter(|i| !i.hidden && i.ready[0] && is_name(i)) {
            let jp = &it.para.units[0];
            // Earlier it may have been translated as if it were a button.
            if it.en[0].is_none()
                || !self.named.contains(jp)
                    && self.glossary.exact(jp).is_none()
                    && self.misread_speaker(jp).is_none()
                    && it.en[0].as_deref() != Some("")
            {
                return Job::Name(jp.clone());
            }
        }
        let (mut sure, mut unsure, mut jobs) = (Vec::new(), Vec::new(), Vec::new());
        unsure.extend(s.settling.iter().map(|r| (*r, None, Duration::ZERO)));
        for it in s.items.iter().filter(|i| i.para.kind == Kind::Prose && i.gone.is_none()) {
            let place = (it.para.rect, it.turn, it.since.elapsed());
            for ((u, e), ready) in it.para.units.iter().zip(&it.en).zip(&it.ready) {
                if e.is_some() || it.hidden {
                    continue;
                }
                if !ready {
                    soon = Some(soon.unwrap_or(SETTLE).min(Duration::from_millis(150)));
                    unsure.push(place);
                    continue;
                }
                let age = it.since.elapsed();
                let wait = patience + if text::ends_sentence(u) { Duration::ZERO } else { SETTLE };
                if age < wait {
                    soon = Some(soon.unwrap_or(SETTLE).min(wait - age));
                    unsure.push(place);
                    continue;
                }
                sure.push(place);
                jobs.push((it, u));
                break;
            }
        }
        match turn_of(&sure, &unsure) {
            Ok(n) => {
                let (it, u) = jobs[n];
                let first: Vec<String> = s
                    .items
                    .iter()
                    .filter(|i| {
                        i.para.kind == Kind::Label
                            && i.gone.is_none()
                            && !i.hidden
                            && i.en[0].is_none()
                            && i.ready[0]
                            && repeats(u, &i.para.units[0])
                    })
                    .map(|i| i.para.units[0].clone())
                    .collect();
                if !first.is_empty() {
                    return Job::Labels(first);
                }
                return Job::Prose(u.clone(), it.again);
            }
            Err(Some(d)) => soon = Some(soon.unwrap_or(d).min(d)),
            Err(None) => {}
        }
        let mut labels: Vec<String> = Vec::new();
        let mut said = None;
        let story = s.items.iter().any(|i| i.para.kind == Kind::Prose && i.gone.is_none());
        for it in s.items.iter().filter(|i| i.para.kind == Kind::Label && i.en[0].is_none() && !i.hidden) {
            // Next to story text, something short may be a sentence that's still being typed.
            let age = it.since.elapsed();
            if !it.ready[0] || (story && age < SETTLE) {
                soon = Some(soon.unwrap_or(SETTLE).min(SETTLE.saturating_sub(age).max(Duration::from_millis(150))));
                continue;
            }
            if text::is_said(&it.para.units[0]) {
                said.get_or_insert_with(|| it.para.units[0].clone());
                continue;
            }
            if !labels.contains(&it.para.units[0]) && labels.len() < 12 {
                labels.push(it.para.units[0].clone());
            }
        }
        if !labels.is_empty() {
            return Job::Labels(labels);
        }
        if let Some(q) = said {
            return Job::Said(q);
        }
        Job::Wait(soon.unwrap_or(Duration::from_secs(1)))
    }

    /// What's on the screen, as long as it's this game's. Another one may have been opened a moment ago.
    fn scene<'a>(&self, sh: &'a Shared) -> Option<MutexGuard<'a, Scene>> {
        Some(sh.scene.lock().unwrap()).filter(|s| s.is_of(&self.game))
    }

    fn set(&self, sh: &Shared, src: &str, kind: Kind, en: &str) {
        let src_key = text::key(src);
        let Some(mut s) = self.scene(sh) else { return };
        for it in s.items.iter_mut().filter(|i| i.para.kind == kind) {
            for i in 0..it.en.len() {
                if text::key(&it.para.units[i]) == src_key {
                    it.en[i] = Some(en.into());
                }
            }
            if it.part.as_ref().is_some_and(|(n, _)| it.en[*n].is_some()) {
                it.part = None;
            }
        }
        drop(s);
        sh.redraw();
    }

    fn prose(&mut self, e: &Engine, sh: &Shared, src: &str, again: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.meet_speakers(sh);
        self.meet_called(src);
        let names = self.names_for(src);
        let full = self.full_names(src);
        let t = Instant::now();
        let mut first = None;
        for attempt in 0..2 {
            // If the first answer is unusable, ask again without the earlier lines, which are the usual cause.
            let c: Vec<_> = if attempt == 0 { self.context.iter().cloned().collect() } else { vec![] };
            let wish = format!("{}{}", self.wish, self.told_readings(src));
            let mut ask = self.style.prose(src, &c, &names, wish.trim(), &self.glossary.people());
            if again {
                // The player didn't like the last answer. A little freedom gives a different one.
                ask.temperature = 0.4;
            }
            let (began, mut heard) = (Instant::now(), String::new());
            let got = e.translate(&ask, |so_far| {
                first.get_or_insert_with(|| t.elapsed());
                heard.clear();
                heard.push_str(so_far);
                let (shown, waiting) = self.show_part(sh, src, so_far, &full);
                // Gone from the screen: finish it anyway for later, unless something new is waiting.
                sh.still_slow(began.elapsed().as_secs_f32(), so_far.len());
                (shown || !waiting) && sh.wants()
            })?;
            let secs = began.elapsed().as_secs_f32();
            let Some(a) = got else {
                self.record(sh, "prose", src, &ask, &heard, "given up, no longer on screen", secs);
                return Ok(());
            };
            let good = usable(src, &a);
            self.record(sh, "prose", src, &ask, &a.text, if good.is_some() { "used" } else { "unusable" }, secs);
            if let Some(en) = good {
                log!(
                    "prose {:.2}s (first {:.2}s): {} => {}",
                    t.elapsed().as_secs_f32(),
                    first.unwrap_or_default().as_secs_f32(),
                    log::words(src),
                    log::words(&en)
                );
                sh.pace(secs, en.len());
                sh.took(t.elapsed().as_secs_f32());
                self.keep(src, Kind::Prose, &en);
                let mut cut = false;
                for r in self.readings.iter_mut().filter(|r| r.cut.is_none() && src.contains(&r.word)) {
                    r.cut = romaji::halves(&r.letters, &en).map(|(a, b)| (a.into(), b.into()));
                    cut |= r.cut.is_some();
                }
                if cut {
                    self.respell();
                }
                let en = self.ordered(&en, &full);
                self.remember(src, &en);
                self.tell(sh, src, &en);
                self.set(sh, src, Kind::Prose, &en);
                return Ok(());
            }
            log!("unusable answer for {}: {}{}", log::words(src), log::words(&a.text), if a.whole { "" } else { " (cut off)" });
        }
        // Leave the Japanese rather than show nonsense.
        self.set(sh, src, Kind::Prose, "");
        Ok(())
    }

    fn labels(&mut self, e: &Engine, sh: &Shared, items: &[String]) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let names = self.glossary.used_in(&items.join("\n"));
        let t = Instant::now();
        let mut shown = 0;
        let ask = self.style.labels(items, &names);
        let Some(a) = e.translate(&ask, |so_far| {
            // Show each finished line straight away.
            let whole = so_far.rfind('\n').map_or("", |i| &so_far[..i]);
            let got = numbered(whole, items.len());
            let n = got.iter().flatten().count();
            if n > shown && n < items.len() {
                for (j, en) in items.iter().zip(&got) {
                    if let Some(en) = en.as_deref().and_then(|x| tidy(j, x)) {
                        self.set(sh, j, Kind::Label, &en);
                    }
                }
                shown = n;
            }
            sh.still_slow(t.elapsed().as_secs_f32(), so_far.len());
            sh.wants()
        })?
        else {
            return Ok(());
        };
        self.record(sh, "labels", &items.join(" / "), &ask, &a.text, "used", t.elapsed().as_secs_f32());
        sh.pace(t.elapsed().as_secs_f32(), a.text.len());
        let got = finished(&a, items.len());
        // When it was cut off, those it didn't get to are asked again in the next round. There are fewer each time.
        let reached = if a.whole { items.len() } else { got.iter().rposition(Option::is_some).map_or(items.len(), |n| n + 1) };
        for (j, en) in items.iter().zip(got).take(reached) {
            let en = en.and_then(|x| tidy(j, &x));
            log!("label {:.2}s: {} => {}", t.elapsed().as_secs_f32(), log::words(j), log::words(en.as_deref().unwrap_or("(none)")));
            match en {
                Some(en) => {
                    self.keep(j, Kind::Label, &en);
                    self.set(sh, j, Kind::Label, &en);
                }
                None => self.set(sh, j, Kind::Label, ""),
            }
        }
        Ok(())
    }

    fn name(&mut self, e: &Engine, sh: &Shared, jp: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let t = Instant::now();
        let en = match romaji::name(jp) {
            Some(en) => Some(en),
            None => {
                let ask = self.style.name(jp);
                let Some(a) = e.translate(&ask, |_| sh.wants())? else { return Ok(()) };
                self.record(sh, "name", jp, &ask, &a.text, "used", t.elapsed().as_secs_f32());
                // More than a few words is an explanation, not a name.
                usable(jp, &a).filter(|a| a.split(' ').count() <= 5).map(|a| romaji::unbent(jp, a.trim_end_matches('.')))
            }
        };
        // The translator says that it's a name. How it's read, the game itself or Windows knows better.
        let usual = || romaji::called(&readings::words(&format!("{jp}さん"), &[])).pop().filter(|n| n.0 == jp).map(|n| n.1);
        let en = en.map(|en| if romaji::looks_romaji(&en) { self.reading_of(jp).or_else(usual).unwrap_or(en) } else { en });
        log!("name {:.2}s: {} => {}", t.elapsed().as_secs_f32(), log::words(jp), log::words(en.as_deref().unwrap_or("(none)")));
        self.named.push(jp.into());
        if let Some(en) = en {
            self.keep(jp, Kind::Label, &en);
            self.set(sh, jp, Kind::Label, &en);
            return Ok(());
        }
        // An answer from the button prompt is better than nothing.
        self.labels(e, sh, &[jp.to_string()])
    }

    fn said(&mut self, e: &Engine, sh: &Shared, src: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.meet_speakers(sh);
        self.meet_called(src);
        let t = Instant::now();
        let context: Vec<_> = self.context.iter().cloned().collect();
        let ask = self.style.prose(src, &context, &self.names_for(src), &self.wish, &self.glossary.people());
        let Some(a) = e.translate(&ask, |_| sh.wants())? else { return Ok(()) };
        let en = usable(src, &a);
        self.record(sh, "said", src, &ask, &a.text, if en.is_some() { "used" } else { "unusable" }, t.elapsed().as_secs_f32());
        log!("said {:.2}s: {} => {}", t.elapsed().as_secs_f32(), log::words(src), log::words(en.as_deref().unwrap_or("(none)")));
        let Some(en) = en else { return self.labels(e, sh, &[src.to_string()]) };
        self.keep(src, Kind::Label, &en);
        self.set(sh, src, Kind::Label, &self.ordered(&en, &self.full_names(src)));
        Ok(())
    }

    /// Find the English for words in another colour. Gives back one that has to be translated by itself first.
    fn colour_words(&mut self, sh: &Shared) -> Option<String> {
        let mut s = self.scene(sh)?;
        let mut new = false;
        for it in s.items.iter_mut().filter(|i| i.tints.is_none() && i.done() && i.gone.is_none()) {
            let Some(marked) = it.marked.as_ref() else { continue };
            let line = it.english().unwrap_or_default();
            let mut tints = Vec::new();
            for (jp, c) in marked.iter().filter(|_| !self.romaji) {
                let Some(en) = self.known(jp, Kind::Label, false) else { return Some(jp.clone()) };
                tints.extend(text::word_in(&line, &en).map(|w| (w, *c)));
            }
            new |= !tints.is_empty();
            it.tints = Some(tints);
        }
        drop(s);
        if new {
            sh.redraw();
        }
        None
    }

    pub fn has_work(&self, sh: &Shared) -> bool {
        matches!(self.next(sh), Job::Prose(..) | Job::Labels(_) | Job::Name(_) | Job::Said(..))
    }

    /// Do one piece of work, or wait for some. Returns `true` when the model ran.
    pub fn step(&mut self, e: &Engine, sh: &Arc<Shared>) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        if self.scene(sh).is_none() {
            std::thread::sleep(Duration::from_millis(20));
            return Ok(false);
        }
        self.learn_readings(sh);
        self.reread_names(sh);
        self.take_fixes(sh);
        if self.fill(sh) {
            sh.redraw();
            return Ok(false);
        }
        let job = self.next(sh);
        if !matches!(job, Job::Wait(_)) {
            sh.worked.fetch_add(1, Ordering::Relaxed);
        }
        match job {
            Job::Prose(s, again) => {
                self.prose(e, sh, &s, again)?;
                Ok(true)
            }
            Job::Labels(v) => {
                self.labels(e, sh, &v)?;
                Ok(true)
            }
            Job::Name(n) => {
                self.name(e, sh, &n)?;
                Ok(true)
            }
            Job::Said(q) => {
                self.said(e, sh, &q)?;
                Ok(true)
            }
            Job::Wait(d) => {
                if let Some(w) = self.colour_words(sh) {
                    self.labels(e, sh, std::slice::from_ref(&w))?;
                    if self.known(&w, Kind::Label, false).is_none() {
                        // No usable answer: don't ask again.
                        self.loose.put(&w, Kind::Label, self.glossary.stamp(&w), &self.model, "")?;
                    }
                    return Ok(true);
                }
                if self.idle(sh) && !sh.paused.load(Ordering::Relaxed) && self.ahead(e, sh)? {
                    return Ok(true);
                }
                let s = sh.scene.lock().unwrap();
                drop(sh.news.wait_timeout(s, d).unwrap());
                if sh.wake.swap(false, Ordering::Relaxed) && self.idle(sh) && !sh.paused.load(Ordering::Relaxed) {
                    // New text is being typed out. Wake the graphics card and go over the earlier lines now,
                    // so the translation starts sooner.
                    // Laptop cards take a second or two of work to reach full speed, hence the throwaway words.
                    let mut a = self.style.prose("……。", self.context.make_contiguous(), &[], "", &self.glossary.people());
                    (a.max_tokens, a.ignore_end) = (48, true);
                    e.translate(&a, |_| self.idle(sh) && sh.wants())?;
                }
                Ok(false)
            }
        }
    }

    pub fn idle(&self, sh: &Shared) -> bool {
        sh.scene.lock().unwrap().items.iter().all(|i| i.done())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    fn place(x: f32, y: f32, age_ms: u64) -> Place {
        (Rect::new(x, y, x + 300.0, y + 60.0), None, Duration::from_millis(age_ms))
    }

    #[test]
    fn half_an_answer_is_not_kept() {
        let a = |text: &str, whole| Answer { text: text.into(), whole };
        assert_eq!(usable("朝早くに起きた。", &a("I got up early.", true)).as_deref(), Some("I got up early."));
        assert_eq!(usable("朝早くに起きた。", &a("I got up", false)), None);
        let list = "1. Start\n2. Load\n3. Sett";
        let got = |whole| finished(&a(list, whole), 3).into_iter().flatten().collect::<Vec<_>>();
        assert_eq!(got(true), ["Start", "Load", "Sett"]);
        assert_eq!(got(false), ["Start", "Load"]);
        assert_eq!(finished(&a("1. Sta", false), 1), [None]);
    }

    #[test]
    fn a_page_is_translated_from_top_to_bottom() {
        // Kept paragraphs end up at the end of the list, so the list's order says nothing.
        let (first, second, last) = (place(40.0, 100.0, 50), place(40.0, 200.0, 50), place(40.0, 300.0, 50));
        assert_eq!(turn_of(&[last, second, first], &[]), Ok(2));
        assert_eq!(turn_of(&[last, second], &[]), Ok(1));
    }

    #[test]
    fn a_paragraph_waits_for_the_one_above_but_not_forever() {
        let above = place(40.0, 100.0, 0);
        assert!(matches!(turn_of(&[place(40.0, 300.0, 100)], &[above]), Err(Some(_))));
        assert_eq!(turn_of(&[place(40.0, 300.0, 1300)], &[above]), Ok(0));
        // What's still being typed below doesn't hold up what's above it.
        assert_eq!(turn_of(&[above], &[place(40.0, 300.0, 0)]), Ok(0));
    }

    #[test]
    fn a_longer_wait_counts_at_once() {
        let r = Rect::new(20.0, 20.0, 320.0, 50.0);
        let para = yumemiru_core::layout::Para {
            rect: r,
            lines: vec![r],
            kind: Kind::Prose,
            units: vec!["朝だ。".into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        let (sh, d) = (Shared::default(), std::env::temp_dir().join("yumemiru-not-made"));
        let set = |patience| Arc::new(Settings { patience, incognito: true, ..Default::default() });
        let b = Brain::open(&d, "a", Style::Sugoi, &set(0)).unwrap();
        sh.scene.lock().unwrap().items.push(Item::new(para));
        sh.use_settings(Some("a"), set(0));
        assert!(b.has_work(&sh));
        sh.use_settings(Some("a"), set(3000));
        assert!(!b.has_work(&sh));
    }

    #[test]
    fn files_that_were_held_at_first_are_used_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let (d, sh) = (Temp::new("held-names"), Shared::default());
        let names = saved::names_file(&d, "a");
        std::fs::write(&names, "リナ = Rina\n").unwrap();
        let set = |incognito| Settings { incognito, ..Default::default() };
        let hold = || std::fs::OpenOptions::new().read(true).share_mode(0).open(&names).unwrap();
        let h = hold();
        assert!(Brain::open(&d, "a", Style::Sugoi, &set(false)).is_err());
        let mut b = Brain::open(&d, "a", Style::Sugoi, &set(true)).unwrap();
        b.reread_names(&sh);
        assert_eq!(b.glossary.exact("リナ"), None);
        drop(h);
        // The names come by themselves.
        b.reread_names(&sh);
        assert_eq!(b.glossary.exact("リナ"), Some("Rina"));
        b.remember("朝だ。", "It's morning.");
        b.take_files(Brain::open(&d, "a", Style::Sugoi, &set(false)).unwrap(), &sh);
        assert!(b.saves() && b.glossary.exact("リナ").is_some());
        assert_eq!(b.context, [("朝だ。".to_string(), "It's morning.".to_string())]);
    }

    #[test]
    fn a_late_line_stays_out_of_the_next_game() {
        let d = std::env::temp_dir().join(format!("yumemiru-late-{}", std::process::id()));
        let (sh, set) = (Shared::default(), Arc::new(Settings::default()));
        let mut a = Brain::open(&d, "a", Style::Sugoi, &set).unwrap();
        sh.use_settings(Some("a"), set.clone());
        a.tell(&sh, "朝だ。", "It's morning.");
        sh.history_at.store(0, Ordering::Relaxed);
        // B is opened while A still translates a line.
        sh.use_settings(Some("b"), set);
        sh.new_game("b");
        a.tell(&sh, "雨だ。", "It's raining.");
        a.tell(&sh, "雨だ。", "It's raining.");
        assert!(sh.history.lock().unwrap().is_empty());
        assert_eq!(sh.history_at.load(Ordering::Relaxed), -1);
        // Its own history has it.
        let kept: Vec<String> = a.store.as_ref().unwrap().history().into_iter().map(|l| l.en).collect();
        assert_eq!(kept, ["It's morning.", "It's raining."]);
        drop(a);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_left_column_comes_first() {
        let (left, left_below, right) = (place(40.0, 120.0, 50), place(40.0, 300.0, 50), place(500.0, 100.0, 50));
        assert_eq!(turn_of(&[right, left_below, left], &[]), Ok(2));
        assert_eq!(turn_of(&[right, left_below], &[]), Ok(1));
        assert_eq!(turn_of(&[right], &[]), Ok(0));
    }

    #[test]
    fn a_tilted_page_goes_by_its_own_lines() {
        let t = Some(Turn::over(-12.0, &Rect::new(0.0, 0.0, 1000.0, 600.0)));
        let at = |x: f32, y: f32| (Rect::new(x, y, x + 500.0, y + 40.0), t, Duration::from_millis(50));
        assert_eq!(turn_of(&[at(60.0, 300.0), at(60.0, 200.0)], &[]), Ok(1));
    }
}
