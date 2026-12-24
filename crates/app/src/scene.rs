//! What is on the game screen right now, shared between the reader, the translator and the overlay.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use yumemiru_core::change::Grid;
use yumemiru_core::layout::Para;
use yumemiru_core::paint::Patch;
use yumemiru_core::picture::Rect;
use yumemiru_core::romaji::Said;
use yumemiru_core::turn::Turn;

pub const WM_REDRAW: u32 = WM_APP + 1;

pub struct Item {
    pub id: u64,
    pub para: Para,
    /// Tilted text: how to get from the straightened copy, where all of this item's places are, to the screen.
    pub turn: Option<Turn>,
    pub patch: Option<Patch>,
    /// English for each unit, filled in as it arrives.
    pub en: Vec<Option<String>>,
    /// The Japanese spelled out, when the player wants it above the English.
    /// With the Japanese it's of.
    pub romaji: Option<(String, String)>,
    /// The same phrase by phrase, for learning, with the Japanese and the lines it's of.
    pub said: Option<(String, Vec<usize>, Vec<Said>)>,
    /// Words in another colour than the rest, in Japanese. `None` until it was looked at.
    pub marked: Option<Vec<(String, [u8; 3])>>,
    /// The English words for them, as far as it's clear which they are. `None` until they were looked for.
    pub tints: Option<Vec<(String, [u8; 3])>>,
    /// The unit being translated right now, and its text so far.
    pub part: Option<(usize, String)>,
    pub since: Instant,
    /// For each unit: it has stopped changing, so it can be translated.
    pub ready: Vec<bool>,
    /// The patch was made while the text stood still. One made while it faded in has the wrong colour and misses parts.
    pub settled: bool,
    pub hidden: bool,
    /// When its text vanished with nothing new in its place. Blinking text comes back, and then so does its English.
    pub gone: Option<Instant>,
    /// The plain box the text sits in, if any. English stays inside it.
    pub panel: Option<Rect>,
    /// Up to here nothing is at the right of the text.
    pub empty_to: f32,
    /// The window of the game around a word, as far as its straight lines show. Only looked for in menus.
    pub frame: Rect,
    /// The player asked for a rescan: don't use the saved translation.
    pub again: bool,
    /// What the screen looked like when the patch was made, and when that was.
    pub patched: Option<(Arc<Grid>, Instant)>,
}

impl Item {
    pub fn new(para: Para) -> Item {
        let n = para.units.len();
        Item {
            id: 0,
            para,
            turn: None,
            patch: None,
            en: vec![None; n],
            romaji: None,
            said: None,
            marked: None,
            tints: None,
            part: None,
            since: Instant::now(),
            ready: vec![true; n],
            settled: true,
            hidden: false,
            gone: None,
            panel: None,
            empty_to: 0.0,
            frame: Rect::new(0.0, 0.0, 1e5, 1e5),
            again: false,
            patched: None,
        }
    }

    /// The English to draw, or `None` to leave the Japanese showing.
    pub fn english(&self) -> Option<String> {
        let mut out = String::new();
        for (i, e) in self.en.iter().enumerate() {
            let t = match (e, &self.part) {
                (Some(e), _) => e.as_str(),
                (None, Some((n, p))) if *n == i && !p.is_empty() => p.as_str(),
                _ if !out.is_empty() => "…",
                _ => return None,
            };
            if t.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(t);
            if e.is_none() {
                break;
            }
        }
        (!out.trim().is_empty()).then_some(out)
    }
    pub fn done(&self) -> bool {
        self.en.iter().all(Option::is_some)
    }
}

#[derive(Default)]
pub struct Scene {
    pub items: Vec<Item>,
    /// The game that all of this belongs to, by the name of its files. `None` in tests, where there's only one.
    pub of: Option<String>,
    /// Goes up with every game that's opened, and the number the newest picture was taken at.
    pub visit: u64,
    pub seen: u64,
    /// Where paragraphs are that will follow once a hard line in them has been read.
    pub settling: Vec<Rect>,
    /// The game's own letters and numbers that aren't Japanese, such as MP or a date. Learning mode keeps off them.
    pub others: Vec<Rect>,
    /// A key was pressed: words with space for only one show the English instead of the romaji in learning mode, and the
    /// small line above the English comes or goes otherwise.
    pub swapped: bool,
    pub w: usize,
    pub h: usize,
    /// Visible game area inside any fullscreen pillarboxes.
    pub content: Rect,
}

impl Scene {
    pub fn is_of(&self, game: &str) -> bool {
        self.of.as_deref().is_none_or(|g| g == game)
    }
    /// Was another game opened since the newest picture was taken? Then nothing that's read in it belongs here.
    pub fn outdated(&self) -> bool {
        self.seen != self.visit
    }
    /// From here on only pictures of the game that's open now are looked at.
    pub fn catch_up(&mut self) {
        self.seen = self.visit;
    }
}

pub struct Shared {
    /// Story lines in the order they were translated, with the original.
    pub history: Mutex<Vec<(String, String)>>,
    /// How far back the history panel is scrolled, in entries. Negative when it's closed.
    pub history_at: AtomicIsize,
    /// The newest picture of the game, kept only when replaying a recording.
    pub picture: Mutex<Option<yumemiru_core::picture::Picture>>,
    pub scene: Mutex<Scene>,
    pub news: Condvar,
    /// A short message for the corner of the game, such as "Warming up".
    pub note: Mutex<String>,
    /// A message that goes away by itself, such as "Paused", and when it was shown.
    pub flash: Mutex<Option<(String, Instant)>>,
    pub main_window: AtomicIsize,
    pub target: AtomicIsize,
    pub visible: AtomicBool,
    pub hidden: AtomicBool,
    pub paused: AtomicBool,
    /// The settings as they are for the game being played, and which game that is.
    settings: RwLock<(Option<String>, Arc<crate::settings::Settings>)>,
    /// The engines are loaded, or should be.
    pub awake: AtomicBool,
    pub engine_loaded: AtomicBool,
    /// Whether the lighter translator is the one in use. `None` until one was needed.
    pub light: Mutex<Option<bool>>,
    pub deep_scan: AtomicBool,
    pub quit: AtomicBool,
    /// What the player had chosen when the translator was last given something to do.
    pub mode: Mutex<Option<crate::settings::Mode>>,
    /// New text seems to be on its way.
    pub wake: AtomicBool,
    /// Goes up with every new line of the story and everything the translator had to do.
    pub worked: AtomicU32,
    /// Games whose files were given another name just now: from what, to what. The translating thread moves what it knows.
    pub renamed: Mutex<Vec<(String, String)>>,
    /// Lines the player has just written better English for. The translator picks them up.
    pub fixed: Mutex<Vec<(String, String)>>,
    /// Which game's files are read for its story, and the story once it's found.
    pub script: Mutex<(Option<String>, Option<Arc<yumemiru_core::script::Script>>)>,
    /// How long the last lines took, for the Advanced page.
    pub speeds: Mutex<std::collections::VecDeque<f32>>,
    /// The settings window wants to see the game, to mark areas on it.
    pub want_picture: AtomicBool,
    /// The saved files are full, and the player should be asked what to do.
    pub ask_room: AtomicBool,
    /// Lines in a row that took far too long, as when a 3D game keeps the graphics card busy.
    pub slow: AtomicU32,
    pub next_id: AtomicU64,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            history: Mutex::default(),
            history_at: AtomicIsize::new(-1),
            picture: Mutex::default(),
            scene: Mutex::default(),
            news: Condvar::new(),
            note: Mutex::default(),
            flash: Mutex::default(),
            main_window: AtomicIsize::new(0),
            target: AtomicIsize::new(0),
            visible: AtomicBool::new(false),
            hidden: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            engine_loaded: AtomicBool::new(false),
            light: Mutex::new(None),
            settings: Default::default(),
            awake: AtomicBool::new(false),
            deep_scan: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            mode: Mutex::default(),
            wake: AtomicBool::new(false),
            worked: AtomicU32::new(0),
            fixed: Mutex::default(),
            renamed: Mutex::default(),
            script: Mutex::default(),
            speeds: Mutex::default(),
            want_picture: AtomicBool::new(false),
            ask_room: AtomicBool::new(false),
            slow: AtomicU32::new(0),
            next_id: AtomicU64::new(0),
        }
    }
}

impl Shared {
    pub fn set(&self) -> Arc<crate::settings::Settings> {
        self.settings.read().unwrap().1.clone()
    }
    pub fn use_settings(&self, game: Option<&str>, set: Arc<crate::settings::Settings>) {
        *self.settings.write().unwrap() = (game.map(str::to_string), set);
    }
    /// Another game was opened, and its settings are in use. The lines so far are of the one before.
    pub fn new_game(&self, game: &str) {
        let mut s = self.scene.lock().unwrap();
        (s.items, s.settling, s.others) = Default::default();
        (s.of, s.visit) = (Some(game.into()), s.visit + 1);
        drop(s);
        self.history.lock().unwrap().clear();
        self.history_at.store(-1, Ordering::Relaxed);
    }
    /// The settings, if they're the ones of this game. When another one is opened its settings come a moment before its name.
    pub fn set_of(&self, game: Option<&str>) -> Option<Arc<crate::settings::Settings>> {
        let s = self.settings.read().unwrap();
        (game.is_none() || s.0.as_deref() == game).then(|| s.1.clone())
    }
    /// Is incognito on for this game? Not when the settings are those of another one by now.
    pub fn incognito(&self, game: &str) -> bool {
        self.set_of(Some(game)).is_some_and(|s| s.incognito)
    }
    /// False when the answer being written isn't needed any more: YumeMiru closes or was paused, or another mode was chosen.
    pub fn wants(&self) -> bool {
        !self.stopping() && !self.paused.load(Ordering::Relaxed) && self.mode.lock().unwrap().is_none_or(|m| m == self.set().runs())
    }
    /// Counts slow answers in a row.
    pub fn pace(&self, secs: f32, letters: usize) {
        let n = match slowness(secs, letters) {
            0 => 0,
            n => self.slow.load(Ordering::Relaxed) + n,
        };
        self.slow.store(n, Ordering::Relaxed);
    }
    /// An answer that's still being written can already be too slow.
    pub fn still_slow(&self, secs: f32, letters: usize) {
        self.slow.fetch_max(slowness(secs, letters), Ordering::Relaxed);
    }
    /// A line took this many seconds.
    pub fn took(&self, secs: f32) {
        let mut v = self.speeds.lock().unwrap();
        v.push_back(secs);
        if v.len() > 50 {
            v.pop_front();
        }
    }
    pub fn redraw(&self) {
        let w = self.main_window.load(Ordering::Relaxed);
        if w != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(w as _)), WM_REDRAW, WPARAM(0), LPARAM(0));
            }
        }
    }
    pub fn say(&self, s: &str) {
        *self.note.lock().unwrap() = s.into();
        self.redraw();
    }
    /// Take back what was said, unless something else has been said since.
    pub fn unsay(&self, s: &str) {
        let mut note = self.note.lock().unwrap();
        if *note == s {
            note.clear();
            drop(note);
            self.redraw();
        }
    }
    pub fn flash(&self, s: &str) {
        *self.flash.lock().unwrap() = Some((s.into(), Instant::now()));
        self.redraw();
    }
    /// Something that takes longer to read, and that mustn't be missed.
    pub fn warn(&self, s: &str) {
        *self.flash.lock().unwrap() = Some((s.into(), Instant::now() + Duration::from_secs(8)));
        self.redraw();
    }
    pub fn stopping(&self) -> bool {
        self.quit.load(Ordering::Relaxed)
    }
}

/// About 50 letters a second is normal. Next to a heavy 3D game it can be 8, and one long wait says as much as several
/// short ones.
pub fn slowness(secs: f32, letters: usize) -> u32 {
    if secs > 3.0 && (letters as f32) < 15.0 * secs {
        (secs / 2.5) as u32
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_very_slow_answer_counts_as_several() {
        assert_eq!(slowness(1.2, 60), 0);
        assert_eq!(slowness(6.0, 300), 0);
        assert_eq!(slowness(3.2, 24), 1);
        assert_eq!(slowness(5.96, 23), 2);
        assert!(slowness(29.0, 90) > 4);
    }

    #[test]
    fn settings_are_never_taken_for_those_of_another_game() {
        let sh = Shared::default();
        let set = |incognito| Arc::new(crate::settings::Settings { incognito, ..Default::default() });
        assert!(sh.set_of(None).is_some());
        sh.use_settings(Some("a"), set(false));
        assert!(!sh.set_of(Some("a")).unwrap().incognito);
        // B is being opened: its settings are there already, but the name is still the one of A.
        sh.use_settings(Some("b"), set(true));
        assert!(sh.set_of(Some("a")).is_none());
        assert!(sh.set_of(Some("b")).unwrap().incognito);
        // The player changes something for the open game.
        sh.use_settings(Some("b"), set(false));
        assert!(!sh.set_of(Some("b")).unwrap().incognito);
    }
}
