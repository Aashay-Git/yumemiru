//! Hidden games in the settings window: the PIN, and showing them once it was typed.

use super::*;
use crate::hidden::is_code;

/// What happens once the PIN is right.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    Show,
    /// Open the history of this one.
    History(String),
    /// Choose another PIN.
    Change,
}

/// The box that asks for a PIN.
#[derive(Clone, Debug)]
pub struct Ask {
    /// A new one: typed twice.
    new: bool,
    first: Option<String>,
    then: Then,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Show {
    #[default]
    All,
    Shown,
    Hidden,
}

/// Short ones are found by trying. None at all is allowed: the games are still out of sight.
const LEAST: usize = 4;

impl Win {
    /// Every game that may be shown now: its program and what its files are called.
    pub(super) fn shown_games(&self) -> Vec<(String, String)> {
        let b = &self.view.book;
        let hidden = b.private.games.iter().filter(|_| self.unlocked).map(|h| &h.exe);
        b.games.iter().chain(hidden).filter_map(|e| Some((e.clone(), b.name(e)?))).collect()
    }

    pub(super) fn title(&self, name: &str) -> String {
        // By its full name, once its cover was looked up.
        let b = &self.view.book;
        let full = self.covers.iter().find(|c| b.name(c.0).as_deref() == Some(name)).map(|c| c.1.title.clone());
        full.unwrap_or_else(|| b.title(name))
    }

    pub(super) fn may_show(&self, name: &str) -> bool {
        self.unlocked || !is_code(name)
    }

    pub(super) fn ask_pin(&mut self, then: Then) {
        let new = !self.view.book.private.has_pin();
        self.cover(Over::Pin(Ask { new, first: None, then }));
    }

    pub(super) fn open_hidden(&mut self) {
        (self.tab, self.at) = (Tab::Hidden, 0.0);
        self.open = games::open_windows();
    }

    /// Every game, to hide some and bring others back.
    pub(super) fn hidden_page(&mut self, r: &Rect, y: f32) -> f32 {
        let y = self.heading(r, y, "Hidden games", "Hidden games are only shown after the PIN, until this window is closed. They're translated like any other, and what's saved for them is kept under a name that says nothing. Point at a game to hide it or to show it again. A right click has everything else.");
        let mut x = r.x0;
        for (s, label, w) in [(Show::All, "All", 64.0), (Show::Shown, "Shown", 84.0), (Show::Hidden, "Hidden", 88.0)] {
            if self.ui.button(label, &Rect::new(x, y, x + w, y + 32.0), label, self.show == s) {
                self.show = s;
            }
            x += w + 8.0;
        }
        if self.ui.link("lock", &Rect::new(r.x1 - 84.0, y, r.x1, y + 32.0), "Lock again") {
            self.lock_again();
            return y;
        }
        if self.ui.link("new pin", &Rect::new(r.x1 - 222.0, y, r.x1 - 92.0, y + 32.0), "Change the PIN") {
            self.cover(Over::Pin(Ask { new: true, first: None, then: Then::Change }));
        }
        let (c, n) = self.card(r, y + 44.0, "Backup of all hidden games", "Their names, your own words, history and saved translations in one file, for a backup or another PC. Anyone who has the file can read it, and it says which games they are. Importing only adds, and only to games that are hidden here.", 236.0);
        let m = (c.y0 + c.y1) / 2.0;
        let some = !self.view.book.private.games.is_empty();
        if some && self.ui.button("secrets out", &Rect::new(c.x1 - 220.0, m - 16.0, c.x1 - 116.0, m + 16.0), "Export…", false) {
            self.acts.push(Act::SecretsOut);
        }
        if self.ui.button("secrets in", &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Import…", false) {
            self.acts.push(Act::SecretsIn);
        }
        let b = &self.view.book;
        let shown = b.games.iter().filter(|_| self.show != Show::Hidden).cloned();
        let hidden = b.private.games.iter().filter(|_| self.show != Show::Shown).map(|h| h.exe.clone());
        let list: Vec<String> = shown.chain(hidden).collect();
        self.shelf(r, n + 10.0, &list, true)
    }

    pub(super) fn lock_again(&mut self) {
        self.unlocked = false;
        if self.tab == Tab::Hidden {
            (self.tab, self.at) = (Tab::Set(Page::General), 0.0);
        }
        if self.scope.as_ref().is_some_and(|s| is_code(s)) {
            self.scope = None;
        }
        self.past = Default::default();
        self.covers.clear();
        self.ui.forget_pictures();
    }

    pub(super) fn pin_box(&mut self, all: &Rect, a: Ask) {
        let p = self.ui.pal;
        let none = self.view.book.private.fits("");
        let (title, text) = match (&a.new, &a.first) {
            (true, None) => ("Choose a PIN", "At least 4 letters or digits. Or leave it empty and press Enter: then Enter opens this page, and so it does for anybody else. Hidden games are only shown here after it's typed. They're still translated when you start them. What's saved for them stays, under a name that says nothing."),
            (true, Some(_)) => ("The same PIN again", "To be sure there's no slip in it."),
            _ if none => ("Hidden games", "There's no PIN. Press Enter to open them."),
            _ => ("Your PIN", ""),
        };
        let h = if text.is_empty() { 0.0 } else { self.ui.measure(text, ink(13.0, p.dim).wrap(), 332.0).1 + 10.0 };
        let b = self.dialog(all, 380.0, 190.0 + h);
        self.ui.text(&Rect::new(b.x0, b.y0, b.x1, b.y0 + 28.0), title, ink(16.0, p.text).bold());
        self.ui.text(&Rect::new(b.x0, b.y0 + 34.0, b.x1, b.y0 + 40.0 + h), text, ink(13.0, p.dim).wrap());
        let f = Rect::new(b.x0, b.y0 + 38.0 + h, b.x1, b.y0 + 74.0 + h);
        self.ui.fill(&f, 6.0, p.back, 1.0);
        self.ui.frame(&f, 6.0, p.accent);
        if self.field.is_none() {
            self.type_in(Field::Pin, &inset(&f, 10.0, 8.0), "");
        }
        let note = self.key_note.clone();
        self.ui.text(&Rect::new(b.x0, f.y1 + 4.0, b.x1, f.y1 + 26.0), &note, ink(12.5, p.warn));
        if !a.new && !none && self.ui.link("forgot pin", &Rect::new(b.x0 - 6.0, b.y1 - 32.0, b.x0 + 100.0, b.y1 - 4.0), "Forgot it?") {
            self.uncover();
            self.over = Over::Ask {
                title: "Erase all hidden games?".into(),
                text: "Without the PIN they can't be shown again. Erasing takes them off the list and deletes their history, saved translations, corrections, names and settings from YumeMiru. The games themselves and their save files stay. This can't be undone.".into(),
                yes: "Erase them",
                no: "Keep them",
                act: Act::ResetHidden,
            };
            return;
        }
        if self.ui.button("pin back", &Rect::new(b.x1 - 194.0, b.y1 - 36.0, b.x1 - 102.0, b.y1), "Go back", false) {
            self.uncover();
        } else if self.ui.button("pin ok", &Rect::new(b.x1 - 92.0, b.y1 - 36.0, b.x1, b.y1), "OK", true) {
            self.pin_typed();
        }
    }

    /// Enter or OK in the PIN box.
    pub(super) fn pin_typed(&mut self) {
        let Over::Pin(mut a) = self.over.clone() else { return };
        let pin = self.typed().trim().to_string();
        self.finish(false);
        self.key_note = match (a.new, &a.first) {
            (true, None) if !pin.is_empty() && pin.chars().count() < LEAST => {
                format!("At least {LEAST} letters or digits, or none at all.")
            }
            (true, None) if !pin.is_empty() => {
                a.first = Some(pin);
                self.over = Over::Pin(a);
                String::new()
            }
            (true, Some(f)) if *f != pin => {
                a.first = None;
                self.over = Over::Pin(a);
                "That wasn't the same. Choose it again.".into()
            }
            (false, _) if !self.view.book.private.fits(&pin) => "That's not it.".into(),
            (new, _) => {
                if new {
                    self.acts.push(Act::SetPin(pin));
                }
                self.uncover();
                self.unlocked = true;
                match a.then {
                    Then::Show => self.open_hidden(),
                    Then::Change => {}
                    Then::History(g) => {
                        (self.scope, self.tab, self.at) = (Some(g), Tab::History, 0.0);
                        self.read_past();
                    }
                }
                String::new()
            }
        };
    }
}
