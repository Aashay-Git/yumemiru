//! The advanced page: live memory and speed, areas to leave alone, and settings as a file.

use super::*;
use crate::meters::{self, All, Use};
use crate::settings::{areas, areas_text, Mode, Output};

#[derive(Default)]
pub struct Bench {
    all: All,
    /// How long the last lines took.
    speeds: Vec<f32>,
    /// A game's window is there.
    open: bool,
    /// The game as it looked when the areas were opened.
    game: Option<(usize, usize)>,
    from: Option<(f32, f32)>,
}

fn gb(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.1} GB", n as f64 / (1u64 << 30) as f64)
    } else {
        format!("{} MB", n >> 20)
    }
}

fn uses(u: &Use) -> String {
    if u.graphics > 50 << 20 {
        format!("{} of graphics memory, {} of normal memory", gb(u.graphics), gb(u.memory))
    } else {
        format!("{} of memory", gb(u.memory))
    }
}

impl Win {
    /// Called a few times a second while the page is open.
    pub(super) fn measure_now(&mut self) {
        self.bench.all = meters::look();
        self.bench.open = with_app(|a| a.target.is_some()).unwrap_or(false);
        self.bench.speeds = with_app(|a| a.sh.speeds.lock().unwrap().iter().copied().collect()).unwrap_or_default();
    }

    /// What's working at this moment, and why it's that one.
    pub(super) fn live(&mut self, r: &Rect, y: f32) -> f32 {
        let y = self.section(r, y, "Right now");
        let a = self.bench.all.clone();
        let g = self.view.game.clone().filter(|_| self.bench.open);
        let s = self.view.book.settings(g.as_deref());
        let speed = match self.bench.speeds.last() {
            None => ("No lines yet".to_string(), String::new()),
            Some(last) => {
                let mut v = self.bench.speeds.clone();
                v.sort_by(f32::total_cmp);
                (
                    format!("The last line took {last:.1} seconds"),
                    format!("Usually {:.1}, at worst {:.1}, over the last {}.", v[v.len() / 2], v[v.len() - 1], v.len()),
                )
            }
        };
        let game = match &g {
            None => ("None is open".to_string(), String::new()),
            Some(g) => (if self.may_show(g) { self.title(g) } else { "A hidden game".into() }, String::new()),
        };
        let wanted = s.runs() == Mode::GameFirst;
        let light = with_app(|a| *a.sh.light.lock().unwrap()).flatten().filter(|_| g.is_some()).unwrap_or(wanted);
        let own = g.as_deref().is_some_and(|g| self.view.book.changed("mode", Some(g)));
        let yours = crate::parts::own_model(&s).filter(|_| !light);
        let why = match s.mode {
            _ if yours.is_some() => "The model you chose, in place of the best translator.".to_string(),
            _ if light != wanted => "The other one isn't there, or doesn't fit on this graphics card.".to_string(),
            Mode::Auto => "Auto: best quality, until a game needs the graphics card itself.".to_string(),
            Mode::AutoLight => "Auto: this game needs the graphics card itself.".into(),
            _ => format!("You chose this for {}.", if own { "this game" } else { "all games" }),
        };
        let asleep = if s.output == Output::Romaji {
            "Romaji needs no translator."
        } else if self.view.paused {
            "Not loaded while YumeMiru is paused."
        } else if g.is_none() {
            "Not loaded until a game is open."
        } else {
            "Not loaded. It wakes up with the next new text."
        };
        let on = |u: &Use| if u.chip.is_empty() { format!("{}.", uses(u)) } else { format!("{}, on the {}.", uses(u), u.chip) };
        let kind = match &yours {
            Some(f) => format!("Your own: {}", f.file_stem().unwrap_or_default().to_string_lossy()),
            None if light => "Lighter: Hy-MT3 7B heresy".into(),
            None => "Best quality: Sugoi 14B Ultra".into(),
        };
        let rows = [
            ("Game", game),
            ("Translator", (kind, format!("{why} {}", a.translator.as_ref().map_or(asleep.to_string(), on)))),
            (
                "Careful reader",
                if s.strong_reader {
                    (
                        "PaddleOCR-VL, trained on manga".to_string(),
                        a.reader.as_ref().map_or("Not loaded. It comes and goes with the translator.".to_string(), on),
                    )
                } else {
                    ("Switched off".to_string(), "Under Translation.".to_string())
                },
            ),
            (
                "Quick readers",
                ("meikiocr and PP-OCRv5 together".to_string(), "Always there, inside YumeMiru, on the processor.".to_string()),
            ),
            ("Speed", speed),
            ("YumeMiru itself", (format!("Version {}", env!("CARGO_PKG_VERSION")), format!("{}.", uses(&a.app)))),
        ];
        let p = self.ui.pal;
        let x = r.x0 + 150.0;
        let mut at = y + 10.0;
        let tall: Vec<f32> = rows
            .iter()
            .map(|w| if w.1 .1.is_empty() { 30.0 } else { 34.0 + self.ui.measure(&w.1 .1, ink(12.5, p.dim).wrap(), r.x1 - 14.0 - x).1 })
            .collect();
        let end = y + 20.0 + tall.iter().sum::<f32>();
        self.ui.fill(&Rect::new(r.x0, y, r.x1, end), 10.0, p.card, 1.0);
        for ((name, (what, more)), h) in rows.iter().zip(tall) {
            self.ui.text(&Rect::new(r.x0 + 16.0, at, x, at + 24.0), name, ink(13.5, p.text).bold());
            self.ui.text(&Rect::new(x, at, r.x1 - 14.0, at + 24.0), what, ink(13.5, p.text));
            self.ui.text(&Rect::new(x, at + 23.0, r.x1 - 14.0, at + h), more, ink(12.5, p.dim).wrap());
            at += h;
        }
        end + 8.0
    }

    pub(super) fn settings_files(&mut self, r: &Rect, y: f32) -> f32 {
        let y = self.section(r, y, "Settings as a file");
        let (c, n) = self.card(
            r,
            y,
            "Keep or share your settings",
            "Saves all settings, looks and the list of games to a file, or takes them from one. Hidden games are left out.",
            236.0,
        );
        let m = (c.y0 + c.y1) / 2.0;
        if self.ui.button("settings out", &Rect::new(c.x1 - 220.0, m - 16.0, c.x1 - 116.0, m + 16.0), "Save as…", false) {
            self.acts.push(Act::SettingsOut);
        }
        if self.ui.button("settings in", &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Load…", false) {
            self.over = Over::Ask { title: "Load settings from a file?".into(), text: "They take the place of all your settings now, also those of single games. Save yours first if you may want them back. Nothing changes until you've chosen a file.".into(), yes: "Choose a file", no: "Keep mine", act: Act::SettingsIn };
        }
        n
    }

    pub(super) fn open_areas(&mut self) {
        self.bench.game = None;
        self.bench.from = None;
        with_app(|a| {
            *a.sh.picture.lock().unwrap() = None;
            a.sh.want_picture.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        self.cover(Over::Areas);
    }

    /// The picture arrives from the reading thread a moment later.
    pub(super) fn take_picture(&mut self) {
        if self.bench.game.is_some() || !matches!(self.over, Over::Areas) {
            return;
        }
        let Some(Some(p)) = with_app(|a| a.sh.picture.lock().unwrap().take()) else { return };
        let k = (720.0 * self.dpi / 96.0 / p.w as f32).min(410.0 * self.dpi / 96.0 / p.h as f32).min(1.0);
        let (w, h) = (((p.w as f32 * k) as usize).max(1), ((p.h as f32 * k) as usize).max(1));
        self.ui.keep_picture("areas", &p.resized(w, h));
        self.bench.game = Some((w, h));
    }

    pub(super) fn areas_box(&mut self, all: &Rect) {
        let p = self.ui.pal;
        let Some(g) = self.scope.clone() else {
            self.uncover();
            return;
        };
        let k = 96.0 / self.dpi;
        let (w, h) = self.bench.game.map_or((560.0, 90.0), |(w, h)| (w as f32 * k, h as f32 * k));
        let b = self.dialog(all, w.max(420.0) + 48.0, h + 150.0);
        self.ui.text(&Rect::new(b.x0, b.y0, b.x1, b.y0 + 26.0), "Areas to leave alone", ink(16.0, p.text).bold());
        let now = self.view.book.value("ignore", Some(&g));
        let mut list = areas(now.as_str().unwrap_or_default());
        let mut changed = false;
        let text = if self.bench.game.is_some() {
            "Draw a box with the mouse over what shouldn't be translated. Click a box to take it away."
        } else {
            "Waiting for a picture of the game. Start it, and leave it visible behind this window."
        };
        self.ui.text(&Rect::new(b.x0, b.y0 + 28.0, b.x1, b.y0 + 50.0), text, ink(13.0, p.dim));
        let at = Rect::new(b.x0, b.y0 + 56.0, b.x0 + w, b.y0 + 56.0 + h);
        if self.bench.game.is_some() {
            self.ui.kept_picture("areas", &at, 4.0);
            let i = self.ui.input;
            let here = |r: &Rect| Rect::new(at.x0 + r.x0 * w, at.y0 + r.y0 * h, at.x0 + r.x1 * w, at.y0 + r.y1 * h);
            let inside_at = (i.at.0.clamp(at.x0, at.x1), i.at.1.clamp(at.y0, at.y1));
            for r in &list {
                let q = here(r);
                self.ui.fill(&q, 2.0, p.warn, if inside(&q, i.at) { 0.6 } else { 0.4 });
                self.ui.frame(&q, 2.0, p.warn);
            }
            if i.pressed && inside(&at, i.at) {
                self.bench.from = Some(i.at);
            }
            if let Some(f) = self.bench.from {
                let q = Rect::new(f.0.min(inside_at.0), f.1.min(inside_at.1), f.0.max(inside_at.0), f.1.max(inside_at.1));
                self.ui.fill(&q, 2.0, p.accent, 0.35);
                self.ui.frame(&q, 2.0, p.accent);
                if i.released {
                    self.bench.from = None;
                    if q.w() > 8.0 && q.h() > 8.0 {
                        list.push(Rect::new((q.x0 - at.x0) / w, (q.y0 - at.y0) / h, (q.x1 - at.x0) / w, (q.y1 - at.y0) / h));
                        changed = true;
                    } else if let Some(n) = list.iter().position(|r| inside(&here(r), i.at)) {
                        list.remove(n);
                        changed = true;
                    }
                }
            }
        }
        if !list.is_empty() && self.ui.button("areas none", &Rect::new(b.x0, b.y1 - 36.0, b.x0 + 120.0, b.y1), "Remove all", false) {
            list.clear();
            changed = true;
        }
        if changed {
            self.acts.push(Act::Set("ignore", Some(g), areas_text(&list).into()));
        }
        if self.ui.button("areas done", &Rect::new(b.x1 - 110.0, b.y1 - 36.0, b.x1, b.y1), "Done", true) {
            self.uncover();
        }
    }
}

pub(super) fn settings_out() {
    let Some(root) = WIN.with(|w| w.borrow().as_ref().map(|w| w.view.root.clone())) else { return };
    let Some(to) = ask_file(Some("YumeMiru settings.toml"), w!("Export the settings"), w!("YumeMiru settings"), w!("*.toml")) else {
        return;
    };
    if let Err(e) = std::fs::read(crate::settings::file(&root)).and_then(|b| crate::files::write_out(&to, &b)) {
        say(&format!("The file couldn't be written. {e}"));
    }
}

/// Ask before a file switches on what the window warns about too.
fn sure(risks: &[String]) -> bool {
    let all: String = risks.iter().map(|r| format!("• {r}\n\n")).collect();
    let text = format!("This file changes settings that YumeMiru warns about:\n\n{all}Use the file anyway?");
    let window = WIN.with(|w| w.borrow().as_ref().map(|w| w.window));
    unsafe { MessageBoxW(window, &HSTRING::from(text), w!("YumeMiru"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES }
}

pub(super) fn settings_in() {
    let Some(from) = choose_file(w!("Import settings"), w!("YumeMiru settings"), w!("*.toml")) else { return };
    // One byte more than there may be is enough to see that it's too large.
    let read = |mut b: Vec<u8>| {
        let f = std::fs::File::open(&from)?;
        std::io::Read::read_to_end(&mut std::io::Read::take(f, crate::settings::LARGEST + 1), &mut b).map(|_| b)
    };
    let said = match read(vec![]) {
        Err(e) => Some(format!("The file couldn't be read. {e}")),
        Ok(b) => match crate::files::text(&b) {
            None => Some(
                "YumeMiru can't read the letters in this file. Open it in Notepad, save it with the encoding UTF-8, and try again.".into(),
            ),
            Some(s) => match with_app(|a| a.book.risks(&s)) {
                Some(Err(e)) => Some(e),
                Some(Ok(risks)) if !risks.is_empty() && !sure(&risks) => None,
                _ => with_app(|a| a.take_settings(&s)).and_then(Result::err),
            },
        },
    };
    if let Some(s) = said {
        say(&s);
    }
}
