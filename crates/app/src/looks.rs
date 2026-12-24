//! The look page: the picture at the top that shows what the English will look like, saved looks, and choosing a colour.

use super::*;
use crate::overlay::Painter;
use crate::scene::{Item, Scene};
use crate::settings::{colour, Above, Output, Settings};
use yumemiru_core::layout::{self, Para};
use yumemiru_core::picture::Picture;
use yumemiru_core::romaji::Said;

/// Where the preview stops when the page scrolls.
pub const PIN: f32 = 14.0;

/// The preview, kept until something about it changes.
#[derive(Default)]
pub struct Preview {
    painter: Option<Painter>,
    of: Option<(Settings, u32)>,
}

const SWATCHES: [u32; 32] = [
    0xffffff, 0xf6eedd, 0xd9d9e0, 0xa0a0aa, 0x62626e, 0x3a3a46, 0x10101a, 0x000000, 0xffe14d, 0xffd696, 0xffb35c, 0xff8a5c, 0xff6b6b,
    0xff8fb0, 0xf5a3ff, 0xc9b0ff, 0x9fd0ff, 0x6fb7ff, 0x7be0e0, 0x74dcae, 0xa8e37a, 0xd6f07a, 0xe8d2a6, 0xc8a27a, 0x8a5a10, 0x96300f,
    0x8f1f3f, 0x6a2a8f, 0x2f3f9f, 0x14527f, 0x1a5e46, 0x3a2e26,
];

fn hex(c: u32) -> String {
    format!("#{c:06x}")
}

/// A made-up game: hills in the evening and a text box, with a name and a line in it.
fn page(w: usize, h: usize, k: f32) -> Picture {
    let mut p = Picture::new(w, h);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| (a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) as u8);
    for (i, d) in p.px.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % w) as f32 / k, (i / w) as f32 / k);
        let tall = h as f32 / k;
        let hill = tall * 0.62 + (x * 0.011).sin() * 16.0 + (x * 0.031 + 1.0).sin() * 6.0;
        let sun = ((x - 660.0).powi(2) + (y - 34.0).powi(2)).sqrt();
        let c = if y > hill {
            mix([64.0, 78.0, 52.0], [38.0, 44.0, 30.0], (y - hill) / 60.0)
        } else if sun < 25.0 {
            [190, 226, 250]
        } else {
            mix([150.0, 104.0, 92.0], [142.0, 172.0, 232.0], y / tall / 0.62)
        };
        d[..3].copy_from_slice(&c);
        d[3] = 255;
    }
    p
}

fn example(lines: &[Rect], kind: layout::Kind, jp: &str, romaji: &str, en: &str) -> Item {
    let rect = lines.iter().skip(1).fold(lines[0], |a, b| a.union(b));
    let mut i = Item::new(Para {
        rect,
        lines: lines.to_vec(),
        kind,
        units: vec![jp.into()],
        has_cursor: false,
        tall: false,
        over: vec![],
        rows: vec![],
    });
    i.en = vec![Some(en.into())];
    i.romaji = Some((jp.into(), romaji.into()));
    // The same in phrases: how many letters each has.
    let mut from = 0;
    let said = if kind == layout::Kind::Label {
        vec![(2, romaji)]
    } else {
        vec![(3, "Kyou wa"), (2, "ii"), (5, "tenki da ne."), (3, "Sanpo ni"), (5, "ikanai?")]
    };
    i.said = Some((
        jp.into(),
        vec![],
        said.into_iter()
            .map(|(n, r)| {
                from += n;
                Said { from: from - n, n, romaji: r.into() }
            })
            .collect(),
    ));
    i
}

fn draw(p: &mut Preview, s: &Settings, w: usize, h: usize, k: f32) -> Option<Picture> {
    let mut pic = page(w, h, k);
    // Letters are drawn relative to the height of the Japanese.
    let (x, tall) = (30.0 * k, 27.0 * k);
    let row = |y: f32, wide: f32| Rect::new(x, y * k, x + wide * k, y * k + tall);
    let (jp, romaji) = ("今日はいい天気だね。散歩に行かない？", "Kyou wa ii tenki da ne. Sanpo ni ikanai?");
    let learn = s.output == Output::Learn;
    let lines = if learn { vec![row(104.0, 408.0)] } else { vec![row(56.0, 560.0), row(96.0, 200.0)] };
    let scene = |en: bool| Scene {
        items: vec![
            example(&[row(if learn { 34.0 } else { 14.0 }, 60.0)], layout::Kind::Label, "リナ", "Rina", if en { "Rina" } else { "リナ" }),
            example(
                &lines,
                layout::Kind::Prose,
                jp,
                romaji,
                if !en {
                    jp
                } else if learn {
                    "Nice weather today, isn't it? Want to go for a walk?"
                } else {
                    "\u{201C}Nice weather today, isn't it? Want to go for a walk with me before it gets dark?\u{201D}"
                },
            ),
        ],
        settling: vec![],
        others: vec![],
        swapped: false,
        w,
        h,
        content: Rect::new(0.0, 0.0, w as f32, h as f32),
        ..Default::default()
    };
    if p.painter.is_none() {
        p.painter = Painter::new(s).ok();
    }
    let t = p.painter.as_mut()?;
    if learn || s.look == crate::settings::Look::Box {
        // What shines through the box.
        t.restyle(&Settings { box_opacity: 0, look: crate::settings::Look::Box, font: "Yu Gothic UI".into(), ..Settings::default() });
        t.draw(&scene(false), false, "", None, "", w as i32, h as i32).ok()?;
        t.over(&mut pic);
    }
    t.restyle(s);
    t.draw(&scene(true), false, "", None, "", w as i32, h as i32).ok()?;
    t.over(&mut pic);
    Some(pic)
}

impl Win {
    /// The settings with what's under the mouse right now.
    fn tried(&self) -> Settings {
        let mut b = self.view.book.clone();
        match &self.trying {
            Some(("a look", v)) => b.use_look(v.as_str().unwrap_or_default(), self.scope.as_deref()),
            Some((k, v)) => b.set(k, self.scope.as_deref(), v.clone()),
            None => {}
        }
        b.settings(self.scope.as_deref())
    }

    /// Show this in the preview, without keeping it.
    pub(super) fn try_out(&mut self, what: Option<(&'static str, Value)>) {
        if self.trying != what {
            self.trying = what;
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
            }
        }
    }

    /// The preview stays in sight while the page scrolls, unless the window is too low for both.
    pub(super) fn pinned(&self, high: f32) -> bool {
        high > 420.0
    }

    /// Gives where the page goes on, and where the preview itself ends.
    pub(super) fn preview(&mut self, r: &Rect, y: f32) -> (f32, f32) {
        let s = self.tried();
        let k = self.dpi / 96.0;
        let tall = if s.above == Above::Nothing && s.output != Output::Learn { 142.0 } else { 160.0 };
        let top = if self.pinned(r.y1) { y.max(PIN) } else { y };
        let b = Rect::new(r.x0, top, r.x1, top + tall);
        if top > y {
            self.ui.fill(&Rect::new(r.x0 - 4.0, 0.0, r.x1 + 4.0, b.y1 + 6.0), 0.0, self.ui.pal.back, 1.0);
        }
        let (w, h) = ((b.w() * k).round().max(8.0) as usize, (b.h() * k).round() as usize);
        let of = Some((s.clone(), (w * 10000 + h) as u32));
        if self.preview.of != of {
            if let Some(p) = draw(&mut self.preview, &s, w, h, k) {
                self.ui.keep_picture("preview", &p);
            }
            self.preview.of = of;
        }
        self.ui.kept_picture("preview", &b, 10.0);
        (y + tall + 12.0, b.y1 + 6.0)
    }

    pub(super) fn looks(&mut self, r: &Rect, y: f32) -> f32 {
        let now = self.view.book.look_now(self.scope.as_deref());
        let (c, next) = self.card(
            r,
            y,
            "Saved looks",
            "Everything on this page at once. Save the one you made under a name.",
            if r.w() > 640.0 { 326.0 } else { 250.0 },
        );
        let mid = (c.y0 + c.y1) / 2.0;
        let main = Rect::new(c.x0, mid - 17.0, c.x1 - 70.0, mid + 17.0);
        if self.ui.opener("looks", &main, now.as_deref().unwrap_or("Your own, not saved"), UI_FONT) {
            self.cover(Over::Looks(main));
        }
        next
    }

    pub(super) fn looks_list(&mut self, all: &Rect, at: &Rect) {
        let p = self.ui.pal;
        let list = self.view.book.all_looks();
        let now = self.view.book.look_now(self.scope.as_deref());
        let long = list.len() as f32 * 34.0;
        let q = self.list(all, at, at.w(), long.min(306.0) + 12.0 + 46.0);
        if matches!(self.over, Over::None) {
            return;
        }
        let v = Rect::new(q.x0, q.y0, q.x1, q.y1 - 46.0);
        self.ui.push_clip(&v);
        let (mut y, mut under) = (q.y0 - self.list_at, None);
        for (n, own) in list {
            let line = Rect::new(q.x0, y, q.x1, y + 34.0);
            let bin = Rect::new(line.x1 - 68.0, y + 3.0, line.x1 - 14.0, y + 31.0);
            let on_bin = own && self.ui.over(&bin);
            let (over, clicked) = self.row(&format!("look {n}"), &line, &n, UI_FONT, now.as_ref() == Some(&n));
            if over {
                under = Some(("a look", Value::from(n.clone())));
                if own {
                    self.ui.text(&bin, "Delete", ink(12.5, p.accent).bold().centre());
                }
            }
            if clicked && on_bin {
                self.acts.push(Act::DropLook(n));
            } else if clicked {
                self.uncover();
                self.acts.push(Act::UseLook(n, self.scope.clone()));
                break;
            }
            y += 34.0;
        }
        let mut at = self.list_at;
        self.ui.scroll("looks", &v, long, &mut at);
        self.list_at = at;
        self.ui.pop_clip();
        if matches!(self.over, Over::None) {
            return;
        }
        self.try_out(under);
        let save = Rect::new(q.x1 - 74.0, q.y1 - 38.0, q.x1 - 2.0, q.y1 - 4.0);
        let field = Rect::new(q.x0 + 2.0, save.y0, save.x0 - 8.0, save.y1);
        self.ui.fill(&field, 6.0, p.back, 1.0);
        let typing = matches!(self.field, Some((Field::LookName, _)));
        self.ui.frame(&field, 6.0, if typing { p.accent } else { p.line });
        if !typing {
            let (over, clicked) = self.ui.click("look name", &field);
            self.ui.text(&inset(&field, 10.0, 0.0), "Name for this look", ink(13.0, if over { p.text } else { p.dim }));
            if clicked {
                self.type_in(Field::LookName, &inset(&field, 10.0, 8.0), "");
            }
        }
        if self.ui.button("save look", &save, "Save", true) && typing {
            self.finish(true);
        }
    }

    pub(super) fn keep_look(&mut self, name: &str) {
        let n = name.trim();
        // The ones that come with the app keep their names.
        if n.is_empty() || self.view.book.all_looks().iter().any(|l| !l.1 && l.0.eq_ignore_ascii_case(n)) {
            return;
        }
        self.acts.push(Act::SaveLook(n.into(), self.scope.clone()));
    }

    pub(super) fn colour_list(&mut self, all: &Rect, d: &'static Def, at: &Rect) {
        let p = self.ui.pal;
        let now = self.view.book.value(d.key, self.scope.as_deref());
        // A box has no colour in the game.
        let game = d.key != "box_colour";
        let top = if game { 38.0 } else { 0.0 };
        let q = self.list(all, at, at.w(), top + 4.0 * 30.0 + 12.0 + 46.0);
        if matches!(self.over, Over::None) {
            return;
        }
        let mut under = None;
        let mut picked = None;
        if game {
            let (over, clicked) = self.row(
                "as in the game",
                &Rect::new(q.x0, q.y0, q.x1, q.y0 + 34.0),
                "As in the game",
                UI_FONT,
                now.as_str() == Some("game"),
            );
            if over {
                under = Some("game".to_string());
            }
            if clicked {
                picked = Some("game".to_string());
            }
        }
        let step = q.w() / 8.0;
        for (i, c) in SWATCHES.iter().enumerate() {
            let (x, y) = (q.x0 + (i % 8) as f32 * step, q.y0 + top + (i / 8) as f32 * 30.0);
            let b = Rect::new(x + 3.0, y + 3.0, x + step - 3.0, y + 27.0);
            let (over, clicked) = self.ui.click(&hex(*c), &b);
            self.ui.fill(&b, 5.0, *c, 1.0);
            self.ui.frame(&b, 5.0, if over || now.as_str() == Some(&hex(*c)) { p.accent } else { p.line });
            if over {
                under = Some(hex(*c));
            }
            if clicked {
                picked = Some(hex(*c));
            }
        }
        let field = Rect::new(q.x0 + 2.0, q.y1 - 38.0, q.x1 - 2.0, q.y1 - 4.0);
        self.ui.fill(&field, 6.0, p.back, 1.0);
        let typing = matches!(self.field, Some((Field::Colour(_), _)));
        self.ui.frame(&field, 6.0, if typing { p.accent } else { p.line });
        if typing {
            if let Some(c) = read_hex(&self.typed()) {
                under = under.or(Some(hex(c)));
            }
        } else {
            let (over, clicked) = self.ui.click("own colour", &field);
            self.ui.text(&inset(&field, 10.0, 0.0), "Another one, like #ffcc00", ink(13.0, if over { p.text } else { p.dim }));
            if clicked {
                self.type_in(Field::Colour(d.key), &inset(&field, 10.0, 8.0), now.as_str().filter(|s| *s != "game").unwrap_or("#"));
            }
        }
        match picked {
            Some(c) => {
                self.uncover();
                self.change(d, c.into());
            }
            None => self.try_out(under.map(|c| (d.key, c.into()))),
        }
    }

    pub(super) fn typed_colour(&mut self, key: &'static str, text: &str) {
        if let (Some(c), Some(d)) = (read_hex(text), crate::settings::find(key)) {
            self.over = Over::None;
            self.trying = None;
            self.change(d, hex(c).into());
        }
    }
}

/// "ffcc00" and "#fc0" are fine too.
fn read_hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    let long: String = if s.chars().count() == 3 { s.chars().flat_map(|c| [c, c]).collect() } else { s.into() };
    colour(&format!("#{long}"))
}
