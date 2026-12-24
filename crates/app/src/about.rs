//! The player's own name for a game, and a note about it. Both are only for the player: the game, its folder and what's
//! saved for it keep their names.

use super::*;
use crate::saved::About;

/// The box is open for this program. What's typed is kept here until it's saved.
#[derive(Default)]
pub struct Draft {
    exe: String,
    now: About,
}

/// How a game is shown in the library.
#[derive(Clone)]
pub struct Shown {
    pub title: String,
    /// Its name without the player's own.
    usual: String,
    pub note: String,
    pub look: covers::Look,
}

/// Text boxes want both signs at the end of a line, and a pasted line may have either.
fn lines(s: &str, end: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n").replace('\n', end)
}

impl Win {
    pub(super) fn shown(&mut self, exe: &str, name: &str) -> Shown {
        if let Some(s) = self.covers.get(exe) {
            return s.clone();
        }
        let (usual, look) = covers::find(&self.view.root, exe, name);
        let a = saved::read_about(&self.view.root, name);
        let s = Shown { title: if a.name.is_empty() { usual.clone() } else { a.name }, usual, note: a.note, look };
        self.covers.insert(exe.into(), s.clone());
        s
    }

    pub(super) fn open_about(&mut self, exe: &str, name: &str) {
        self.cover(Over::About);
        self.draft = Draft { exe: exe.into(), now: saved::read_about(&self.view.root, name) };
    }

    /// A text box was closed: remember what's in it.
    pub(super) fn typed_about(&mut self, note: bool, text: &str) {
        let text = lines(text, "\n").trim().to_string();
        if note {
            self.draft.now.note = text;
        } else {
            self.draft.now.name = text;
        }
    }

    pub(super) fn about_box(&mut self, all: &Rect) {
        let p = self.ui.pal;
        let exe = self.draft.exe.clone();
        let Some(g) = self.view.book.name(&exe) else { return self.uncover() };
        let usual = self.shown(&exe, &g).usual;
        let b = self.dialog(all, 480.0, 390.0);
        let label = |w: &mut Win, y: f32, s: &str| w.ui.text(&Rect::new(b.x0, y, b.x1, y + 20.0), s, ink(12.5, p.dim));
        self.ui.text(&Rect::new(b.x0, b.y0, b.x1, b.y0 + 28.0), "Name and note", ink(16.0, p.text).bold());
        label(self, b.y0 + 38.0, "The name YumeMiru shows. Leave it empty for the usual one.");
        let f = Rect::new(b.x0, b.y0 + 62.0, b.x1, b.y0 + 98.0);
        let name = self.draft.now.name.clone();
        if self.cell(&f, &Field::GameName, &name, &usual, false) {
            self.type_in(Field::GameName, &inset(&f, 10.0, 8.0), &name);
        }
        label(self, b.y0 + 112.0, "A note, for example its Japanese name or where you stopped");
        let f = Rect::new(b.x0, b.y0 + 136.0, b.x1, b.y1 - 50.0);
        let on = self.field.as_ref().is_some_and(|x| x.0 == Field::Note);
        let (over, clicked) = self.ui.click("note", &f);
        self.ui.fill(&f, 6.0, if on || !over { p.back } else { p.hover }, 1.0);
        self.ui.frame(&f, 6.0, if on { p.accent } else { p.line });
        if !on {
            let note = self.draft.now.note.clone();
            let t = inset(&f, 11.0, 8.0);
            self.ui.push_clip(&t);
            let i = ink(14.0, if note.is_empty() { p.dim } else { p.text }).wrap();
            self.ui.text(&t, if note.is_empty() { "Nothing yet. Click to write." } else { &note }, i);
            self.ui.pop_clip();
            if clicked {
                self.type_in(Field::Note, &inset(&f, 10.0, 8.0), &lines(&note, "\r\n"));
            }
        }
        if self.ui.button("about back", &Rect::new(b.x1 - 194.0, b.y1 - 36.0, b.x1 - 102.0, b.y1), "Go back", false) {
            self.uncover();
        } else if self.ui.button("about ok", &Rect::new(b.x1 - 92.0, b.y1 - 36.0, b.x1, b.y1), "Save", true) {
            self.finish(true);
            if let Err(e) = saved::write_about(&self.view.root, &g, &self.draft.now) {
                crate::log!("couldn't save a game's name and note: {e}");
                self.over = Over::Ask {
                    title: "That couldn't be saved".into(),
                    text: saved::trouble(&saved::about_file(&self.view.root, &g), &e),
                    yes: "OK",
                    no: "Close",
                    act: Act::Nothing,
                };
                return;
            }
            self.covers.remove(&exe);
            self.uncover();
        }
    }
}
