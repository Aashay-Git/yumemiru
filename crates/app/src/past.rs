//! The history page of the settings window: read, search, correct and export the lines of a game.

use super::*;
use std::collections::HashSet;
use yumemiru_core::store::{Said, NEW_SITTING};
use yumemiru_core::text::key;

/// The room for what can be done with a line.
const SIDE: f32 = 116.0;
/// How many lines are laid out at once. More on request.
const SOME: usize = 500;

#[derive(Default)]
pub struct Past {
    /// Which game the lines are of, oldest first.
    game: Option<String>,
    lines: Vec<Said>,
    /// Another program has the file, so nobody knows what's in it.
    held: bool,
    /// The newest one's number when they were read.
    newest: i64,
    /// Those with English by the player.
    fixed: HashSet<i64>,
    /// The ones to show, newest first, and how high each is at this width.
    shown: Vec<usize>,
    heights: Vec<f32>,
    laid: (f32, String, usize),
    most: usize,
    pub find: String,
}

/// The lines that contain all of these words, in either language.
fn matching(lines: &[Said], find: &str) -> Vec<usize> {
    let words: Vec<String> = find.to_lowercase().split_whitespace().map(str::to_string).collect();
    let hit = |s: &Said| {
        let en = s.en.to_lowercase();
        words.iter().all(|w| en.contains(w.as_str()) || s.jp.contains(w.as_str()))
    };
    (0..lines.len()).rev().filter(|&i| hit(&lines[i])).collect()
}

impl Win {
    pub(super) fn read_past(&mut self) {
        let Some(g) = self.scope.clone().filter(|g| saved::lines(&self.view.root, g).exists()) else {
            self.past = Past { find: std::mem::take(&mut self.past.find), ..Default::default() };
            return;
        };
        let same = self.past.game.as_ref() == Some(&g);
        let Ok(s) = saved::open(&self.view.root, &g) else {
            // What's there of the same game can stay. The lines of another one can't.
            if !same {
                self.past = Past { game: Some(g), held: true, find: std::mem::take(&mut self.past.find), ..Default::default() };
            }
            return;
        };
        let p = &mut self.past;
        p.lines = s.history();
        let own: HashSet<String> = s.own().into_iter().map(|o| key(&o.0)).collect();
        p.fixed =
            if own.is_empty() { HashSet::new() } else { p.lines.iter().filter(|l| own.contains(&key(&l.jp))).map(|l| l.id).collect() };
        (p.newest, p.held) = (s.newest(), false);
        if !same {
            p.most = SOME;
        }
        p.game = Some(g);
        p.laid.0 = 0.0;
    }

    /// Has the game said more since? Only looked at while the newest lines are in view.
    pub(super) fn past_moved_on(&self) -> bool {
        self.tab == Tab::History
            && self.at < 40.0
            && self.field.is_none()
            && self.scope.as_ref().is_some_and(|g| {
                saved::lines(&self.view.root, g).exists() && saved::open(&self.view.root, g).is_ok_and(|s| s.newest() != self.past.newest)
            })
    }

    pub(super) fn past(&mut self, r: &Rect, y: f32) -> f32 {
        let p = self.ui.pal;
        let y = self.heading(r, y, "History", "The lines you've read, newest first. Both languages can be selected and copied. Correct lets you write the English better, and your words are used from then on. Only your Windows account can read these files.");
        let Some(g) = self.scope.clone() else {
            let mut y = self.section(r, y, "Each game has its own history");
            let mut games: Vec<String> = self.shown_games().into_iter().map(|g| g.1).collect();
            games.sort_by_key(|g| Some(g) != self.view.game.as_ref());
            for g in games {
                let kept = self.kept.iter().find(|k| k.0 == g).map(|k| days_ago(k.2));
                let (c, n) = self.card(r, y, &self.title(&g), kept.as_deref().unwrap_or("Nothing yet."), 110.0);
                let m = (c.y0 + c.y1) / 2.0;
                if self.ui.button(&format!("past {g}"), &Rect::new(c.x1 - 90.0, m - 16.0, c.x1, m + 16.0), "Open", false) {
                    (self.scope, self.at) = (Some(g), 0.0);
                    self.read_past();
                }
                y = n;
            }
            return y;
        };
        if self.past.game.as_ref() != Some(&g) {
            self.read_past();
        }
        if self.past.lines.is_empty() {
            self.ui.text(
                &Rect::new(r.x0, y, r.x1, y + 60.0),
                if self.past.held {
                    "This history can't be opened right now. Another program may be using its file. Open this page again in a moment."
                } else {
                    "Nothing yet. Lines show up here while you play. With incognito on, nothing is kept."
                },
                ink(14.0, p.dim).wrap(),
            );
            return y + 60.0;
        }
        let search = Rect::new(r.x0, y, r.x1 - 208.0, y + 36.0);
        let find = if self.field.as_ref().is_some_and(|f| f.0 == Field::Find) { self.typed() } else { self.past.find.clone() };
        if self.cell(&search, &Field::Find, &find, "Search in Japanese or English", false) {
            self.type_in(Field::Find, &inset(&search, 10.0, 8.0), &find);
        }
        if self.ui.button("past out", &Rect::new(r.x1 - 198.0, y + 2.0, r.x1 - 104.0, y + 34.0), "Export…", false) {
            self.acts.push(Act::Export(Some(g.clone())));
        }
        if self.ui.button("past gone", &Rect::new(r.x1 - 94.0, y + 2.0, r.x1, y + 34.0), "Delete", false) {
            self.over = Over::Ask {
                title: format!("Delete the history of {}?", self.title(&g)),
                text: "The lines you've read are removed from this PC. This can't be undone.".into(),
                yes: "Delete it",
                no: "Keep it",
                act: Act::ClearHistory(g.clone()),
            };
        }
        let mut y = y + 50.0;
        let w = r.w() - 32.0;
        if (self.past.laid.0, &self.past.laid.1, self.past.laid.2) != (w, &find, self.past.most) {
            let mut v = matching(&self.past.lines, &find);
            v.truncate(self.past.most);
            self.past.heights = v
                .iter()
                .map(|&i| {
                    let l = &self.past.lines[i];
                    self.ui.measure(&l.jp, ink(13.5, p.dim).wrap(), w - SIDE).1.max(20.0)
                        + self.ui.measure(&l.en, ink(14.5, p.text).wrap(), w - SIDE).1.max(20.0)
                        + 26.0
                })
                .collect();
            (self.past.shown, self.past.laid) = (v, (w, find.clone(), self.past.most));
        }
        if self.past.shown.is_empty() {
            self.ui.text(&Rect::new(r.x0, y, r.x1, y + 40.0), "No line with that.", ink(14.0, p.dim));
            return y + 40.0;
        }
        let floor = r.y1;
        let mut before: Option<i64> = None;
        for n in 0..self.past.shown.len() {
            let i = self.past.shown[n];
            let at = self.past.lines[i].at;
            // Lines of one sitting are together under its date, the date of their first line.
            if before.is_none_or(|b| b - at > NEW_SITTING) {
                if y > -40.0 && y < floor {
                    let first = self.past.lines[..=i]
                        .iter()
                        .rev()
                        .zip(self.past.lines[..i].iter().rev().map(Some).chain([None]))
                        .find(|(l, older)| older.is_none_or(|o| l.at - o.at > NEW_SITTING))
                        .map_or(at, |x| x.0.at);
                    self.section(r, y, &crate::clock::day(first));
                }
                y += 38.0;
            }
            before = Some(at);
            let h = self.past.heights[n];
            let b = Rect::new(r.x0, y, r.x1, y + h);
            y += h + 6.0;
            if b.y1 < 0.0 || b.y0 > floor {
                continue;
            }
            self.past_line(&b, i, &g);
        }
        if self.past.shown.len() == self.past.most {
            if self.ui.button("past more", &Rect::new(r.x0, y + 6.0, r.x1, y + 42.0), "Show older lines", false) {
                self.past.most += 2 * SOME;
            }
            y += 48.0;
        }
        y
    }

    fn past_line(&mut self, b: &Rect, i: usize, g: &str) {
        let p = self.ui.pal;
        let l = self.past.lines[i].clone();
        let editing = self.field.as_ref().is_some_and(|f| f.0 == Field::Line(l.id));
        self.ui.fill(b, 8.0, p.card, 1.0);
        let t = Rect::new(b.x0 + 16.0, b.y0 + 10.0, b.x1 - 16.0 - SIDE, b.y1);
        let h = self.ui.measure(&l.jp, ink(13.5, p.dim).wrap(), t.w()).1.max(20.0);
        self.readable(&format!("jp {}", l.id), &Rect::new(t.x0, t.y0, t.x1, t.y0 + h + 1.0), &l.jp, ink(13.5, p.dim).wrap());
        let en = Rect::new(t.x0, t.y0 + h + 4.0, t.x1, b.y1 - 8.0);
        if editing {
            self.ui.frame(&Rect::new(en.x0 - 8.0, en.y0 - 4.0, b.x1 - 8.0, en.y0 + 27.0), 6.0, p.accent);
            return;
        }
        self.readable(&format!("en {}", l.id), &en, &l.en, ink(14.5, p.text).wrap());
        let row = |y: f32, x0: f32, x1: f32| Rect::new(b.x1 - x0, y - 3.0, b.x1 - x1, y + 23.0);
        let fixed = self.past.fixed.contains(&l.id);
        if !self.ui.over(b) {
            if fixed {
                self.ui.text(&row(en.y0, 98.0, 8.0), "Your words", ink(11.5, p.dim).centre());
            }
            return;
        }
        if self.ui.link(&format!("copy {}", l.id), &row(t.y0, 72.0, 8.0), "Copy") {
            self.acts.push(Act::Copy(g.into(), format!("{}\r\n{}", l.jp, l.en)));
        }
        if fixed && self.ui.link(&format!("undo {}", l.id), &row(t.y0, 126.0, 74.0), "Undo") {
            self.acts.push(Act::Unfix(g.into(), l.jp.clone()));
        }
        if self.ui.link(&format!("correct {}", l.id), &row(en.y0, 72.0, 8.0), "Correct") {
            self.type_in(Field::Line(l.id), &Rect::new(en.x0, en.y0, b.x1 - 16.0, en.y0 + 22.0), &l.en);
        }
    }

    pub(super) fn write_line(&mut self, id: i64, en: &str) {
        let en = en.trim();
        let (Some(g), Some(l)) = (self.past.game.clone(), self.past.lines.iter().find(|l| l.id == id)) else { return };
        if !en.is_empty() && en != l.en {
            self.acts.push(Act::Fix(g, l.jp.clone(), en.into()));
        }
    }
}

/// Ask where to put a history, or all records, as normal text.
pub(super) fn export(game: Option<String>) {
    let Some((root, title)) = WIN.with(|w| w.borrow().as_ref().map(|w| (w.view.root.clone(), game.as_ref().map(|g| w.title(g))))) else {
        return;
    };
    let name = match (&game, title) {
        (Some(g), Some(t)) => file_name(g, &t, "history"),
        _ => "YumeMiru records.txt".into(),
    };
    let Some(p) = ask_file(Some(&name), w!("Export as normal text, which anyone can read"), w!("Text"), w!("*.txt")) else { return };
    let r = saved::as_text(&root, game.as_deref()).and_then(|(s, lost)| Ok(crate::files::write_out(&p, s.as_bytes()).map(|_| lost)?));
    exported(r);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_looks_at_both_languages() {
        let s = |id, jp: &str, en: &str| Said { id, at: 0, jp: jp.into(), en: en.into() };
        let v = [s(1, "健太は寝た", "Kenta slept."), s(2, "リナも寝た", "Rina slept too."), s(3, "朝だ", "It's morning.")];
        assert_eq!(matching(&v, "slept"), [1, 0]);
        assert_eq!(matching(&v, "寝た kenta"), [0]);
        assert_eq!(matching(&v, " "), [2, 1, 0]);
        assert!(matching(&v, "night").is_empty());
    }
}
