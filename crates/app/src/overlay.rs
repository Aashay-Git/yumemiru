//! Draws the English. The same drawing code is used for the window over the game and for test pictures.

use crate::scene::{Item, Scene};
use crate::settings::{colour, Above, Align, Corners, Look, Output, Settings, Weight};
use windows::core::{w, Result, HSTRING};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
use windows_numerics::{Matrix3x2, Vector2};
use yumemiru_core::layout::Kind;
use yumemiru_core::paint::readable;
use yumemiru_core::picture::{luma, Picture, Rect};
use yumemiru_core::text::ends_sentence;
use yumemiru_core::turn::Turn;

/// Like `clamp`, which panics when the upper end is below the lower one, as in a very narrow area.
fn margin(want: f32, least: f32, most: f32) -> f32 {
    want.clamp(least, most.max(least))
}

/// A see-through picture in memory that Direct2D can draw on and Windows can show.
struct Sheet {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Sheet {
    fn new(w: i32, h: i32) -> Result<Sheet> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).inspect_err(|_| {
                let _ = DeleteDC(dc);
            })?;
            SelectObject(dc, bitmap.into());
            Ok(Sheet { dc, bitmap, bits: bits as _, w, h })
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

pub struct Painter {
    write: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    sheet: Option<Sheet>,
    font: HSTRING,
    set: Settings,
    /// Where story text starts, and the furthest to the right it has gone from there.
    reach: std::cell::RefCell<Vec<Rect>>,
    /// The story text of the last while: which item, where, and how high its lines are.
    seen: std::cell::RefCell<Vec<(u64, Rect, f32)>>,
    scale: f32,
}

#[path = "learn.rs"]
mod learn;

struct Placed {
    layout: IDWriteTextLayout,
    at: Rect,
    size: f32,
    /// The original in small letters, and where it goes.
    above: Option<(IDWriteTextLayout, Rect, f32)>,
    /// For learning: the romaji over each phrase, and the Japanese too where it was moved.
    bits: Vec<(IDWriteTextLayout, Rect, f32)>,
    /// The game's own text stays, so nothing goes over it.
    bare: bool,
    /// Letters in another colour: from, how many, and which.
    tints: Vec<(DWRITE_TEXT_RANGE, [u8; 3])>,
}

/// How large the original is above the English.
const SMALL: f32 = 0.62;

fn rgb(c: [u8; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c[2] as f32 / 255.0, g: c[1] as f32 / 255.0, b: c[0] as f32 / 255.0, a }
}
/// "#rrggbb" to the order pictures use.
fn bgr(c: &str) -> Option<[u8; 3]> {
    colour(c).map(|c| [c as u8, (c >> 8) as u8, (c >> 16) as u8])
}
/// Where the words in another colour stand, counted the way Windows does.
fn tints(t: &str, it: &Item) -> Vec<(DWRITE_TEXT_RANGE, [u8; 3])> {
    let n = |s: &str| s.encode_utf16().count() as u32;
    it.tints
        .iter()
        .flatten()
        .filter_map(|(w, c)| t.find(w.as_str()).map(|i| (DWRITE_TEXT_RANGE { startPosition: n(&t[..i]), length: n(w) }, *c)))
        .collect()
}
/// How far something of the lines differs.
fn apart(lines: &[Rect], f: fn(&Rect) -> f32) -> f32 {
    lines.iter().map(f).fold(f32::MIN, f32::max) - lines.iter().map(f).fold(f32::MAX, f32::min)
}
/// Are these lines centred? Then their middles agree and their left ends don't.
fn centred(lines: &[Rect], h: f32) -> bool {
    lines.len() > 1 && apart(lines, |l| l.x0 + l.x1) < 0.8 * h && apart(lines, |l| l.x0) > 1.2 * h
}
/// What's left of `q` without `k`: the parts above, below, left and right of it.
fn around(q: &Rect, k: &Rect) -> Vec<Rect> {
    let (x0, y0, x1, y1) = (k.x0.round().max(q.x0), k.y0.round().max(q.y0), k.x1.round().min(q.x1), k.y1.round().min(q.y1));
    if x0 >= x1 || y0 >= y1 {
        return vec![*q];
    }
    [Rect::new(q.x0, q.y0, q.x1, y0), Rect::new(q.x0, y1, q.x1, q.y1), Rect::new(q.x0, y0, x0, y1), Rect::new(x1, y0, q.x1, y1)]
        .into_iter()
        .filter(|r| r.w() > 0.0 && r.h() > 0.0)
        .collect()
}
fn frect(r: &Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x0, top: r.y0, right: r.x1, bottom: r.y1 }
}

impl Painter {
    pub fn new(s: &Settings) -> Result<Painter> {
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let f: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            // Drawn by the processor: it only happens when the text changes, and it leaves the graphics card alone.
            let p = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let target = f.CreateDCRenderTarget(&p)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Painter {
                write,
                target,
                sheet: None,
                font: HSTRING::from(s.font.as_str()),
                set: s.clone(),
                reach: Default::default(),
                seen: Default::default(),
                scale: s.text_size.clamp(40, 250) as f32 / 100.0,
            })
        }
    }

    pub fn restyle(&mut self, s: &Settings) {
        self.font = HSTRING::from(s.font.as_str());
        self.set = s.clone();
        self.scale = s.text_size.clamp(40, 250) as f32 / 100.0;
    }

    fn layout(&self, text: &str, size: f32, width: f32) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        unsafe {
            let weight = match self.set.weight {
                Weight::Normal => DWRITE_FONT_WEIGHT_NORMAL,
                Weight::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
            };
            let slant = if self.set.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
            let f = self.write.CreateTextFormat(&self.font, None, weight, slant, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
            let high = 1.2 * self.set.line_spacing.clamp(80, 180) as f32 / 100.0;
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * high, size * (0.94 + (high - 1.2) / 2.0))?;
            let t: Vec<u16> = text.encode_utf16().collect();
            let l = self.write.CreateTextLayout(&t, &f, width.max(8.0), 8192.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            if m.lineCount > 1 {
                // Better a word that sticks out a little than one in two pieces.
                let word = l.DetermineMinWidth()? + 1.0;
                if word > width && word < (width * 1.35).max(6.0 * size) {
                    l.SetMaxWidth(word)?;
                    l.GetMetrics(&mut m)?;
                }
            }
            Ok((l, m))
        }
    }

    fn bounds_for(&self, s: &Scene, turn: Option<Turn>, r: &Rect) -> Rect {
        if let Some(t) = turn {
            Rect::new(0.0, 0.0, t.w as f32, t.h as f32)
        } else if s.content.w() > 0.0 && r.x0 >= s.content.x0 - 4.0 && r.x1 <= s.content.x1 + 4.0 {
            s.content
        } else {
            Rect::new(0.0, 0.0, s.w as f32, s.h as f32)
        }
    }

    /// The space an item's English may use without running into its neighbours or off the game area.
    fn room(&self, s: &Scene, i: usize) -> Rect {
        let it = &s.items[i];
        let r = it.para.rect;
        let h = it.para.line_h();
        let mut bounds = self.bounds_for(s, it.turn, &r);
        // Text in a plain box stays in it.
        if let Some(q) = &it.panel {
            let inner = Rect::new(q.x0 - 2.0, q.y0, q.x1 + 2.0, q.y1);
            bounds = Rect::new(bounds.x0.max(inner.x0).min(r.x0 - 4.0), bounds.y0, bounds.x1.min(inner.x1).max(r.x1 + 4.0), bounds.y1);
        }
        let gap = h * 0.3;
        let others =
            || s.items.iter().enumerate().filter(move |(j, o)| *j != i && o.gone.is_none() && o.turn == it.turn).map(|(_, o)| &o.para.rect);
        let beside = |o: &&Rect| o.y0 < r.y1 && o.y1 > r.y0;
        let right = others().filter(beside).filter(|o| o.x0 >= r.x1 - 2.0).map(|o| o.x0).fold(bounds.x1, f32::min);
        if it.para.kind == Kind::Label {
            // Share the gap with the neighbours, keeping text inside the visible game area.
            let left = others().filter(beside).filter(|o| o.x1 <= r.x0 + 2.0).map(|o| o.x1).fold(bounds.x0, f32::max);
            let (l, rt) = ((r.x0 - left).max(0.0), (right - r.x1).max(0.0));
            let most = r.w() * 1.2 + h * 2.0;
            // Text at the left of its box may use the rest of the box. It's still centred if it's short enough.
            if it.panel.is_some() && l < 1.8 * h && rt > (3.0 * l).max(h) {
                return Rect::new(r.x0 - 1.0, r.y0, (right - l.min(h * 0.5)).max(r.x1), r.y1);
            }
            // Text anchored at the left edge with space after it grows right.
            if l < 1.8 * h && rt > r.w().max(3.0 * h) {
                return Rect::new(r.x0.max(bounds.x0 + 4.0), r.y0, (r.x1 + (rt * 0.7).min(most * 1.5)).min(bounds.x1 - 4.0), r.y1);
            }
            // The next column starts right behind it, so it's in a column of its own and keeps its start.
            if rt < 1.8 * h && l > r.w().max(3.0 * h) && right < bounds.x1 - h {
                return Rect::new(r.x0, r.y0, (right - gap).max(r.x1), r.y1);
            }
            // Text anchored at the right edge with space before it grows left.
            if rt < 1.8 * h && l > r.w().max(3.0 * h) {
                return Rect::new((r.x0 - (l * 0.7).min(most * 1.5)).max(bounds.x0 + 4.0), r.y0, r.x1.min(bounds.x1 - 4.0), r.y1);
            }
            let grow = (rt.min(l) * 0.42).clamp(0.0, most);
            return Rect::new((r.x0 - grow).max(bounds.x0 + 4.0), r.y0, (r.x1 + grow).min(bounds.x1 - 4.0), r.y1);
        }
        if it.para.tall {
            // Columns are narrow and high. English needs some width, to both sides, and then less height.
            let left = others().filter(beside).filter(|o| o.x1 <= r.x0 + 2.0).map(|o| o.x1 + gap).fold(bounds.x0 + 4.0, f32::max);
            let more = ((r.h() * 0.9).min(bounds.w() * 0.45) - r.w()).max(0.0);
            let (l, t) = ((r.x0 - left).max(0.0), (right - gap - r.x1).min(bounds.x1 - 4.0 - r.x1).max(0.0));
            let a = (more / 2.0).max(more - t).min(l);
            return Rect::new(r.x0 - a, r.y0, r.x1 + (more - a).clamp(0.0, t), r.y1);
        }
        let widest = s
            .items
            .iter()
            .filter(|o| o.gone.is_none() && o.turn == it.turn && o.para.kind == Kind::Prose && (o.para.rect.x0 - r.x0).abs() < h * 3.0)
            .map(|o| o.para.rect.x1)
            .fold(r.x1, f32::max);
        let widest = widest.max(self.usual_end(it));
        let x1 = widest
            .max((r.x0 + bounds.w() * 0.5).min(bounds.x1 - (r.x0 - bounds.x0).min(bounds.w() * 0.1)))
            .min(right - gap)
            .max(r.x1)
            .min(bounds.x1 - 4.0);
        let below =
            others().filter(|o| o.y0 > r.y1 - h * 0.4 && o.x0 < x1 && o.x1 > r.x0).map(|o| o.y0 - h * 0.12).fold(f32::MAX, f32::min);
        let y1 = below
            .min(it.panel.as_ref().map_or(r.y1 + h * 1.3, |q| (q.y1 - h * 0.15).clamp(r.y1, r.y1 + h * 4.0)))
            .min(bounds.y1 - 4.0)
            .max(r.y1);
        // Japanese indents and small detection differences would leave a ragged edge. Share the leftmost one nearby.
        let left = s
            .items
            .iter()
            .filter(|o| {
                o.gone.is_none()
                    && o.turn == it.turn
                    && o.para.kind == Kind::Prose
                    && o.para.rect.x0 < r.x0
                    && r.x0 - o.para.rect.x0 < h * 1.5
            })
            .map(|o| o.para.rect.x0)
            .fold(r.x0, f32::min)
            .max(bounds.x0 + 4.0);
        Rect::new(left, r.y0, x1.max(left + 8.0), y1)
    }

    /// How high the letters of an item are. A flat word like ベース has a lower box than its neighbours in a menu, though its
    /// letters are the same size. So labels in one row or column, of the same colour and nearly the same height, share it.
    fn letters_h(&self, s: &Scene, i: usize) -> f32 {
        let it = &s.items[i];
        let (r, h) = (it.para.rect, it.para.line_h());
        if it.para.kind != Kind::Label || it.para.tall {
            return h;
        }
        let ink = |i: &Item| i.patch.as_ref().map(|p| p.ink);
        let same = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 48);
        let mut all: Vec<f32> = s
            .items
            .iter()
            .filter(|o| {
                let (q, oh) = (&o.para.rect, o.para.line_h());
                let row = ((q.y0 + q.y1) - (r.y0 + r.y1)).abs() < h && (q.x0 - r.x1).max(r.x0 - q.x1) < 6.0 * h;
                let column = ((q.x0 - r.x0).abs() < 0.5 * h || ((q.x0 + q.x1) - (r.x0 + r.x1)).abs() < h)
                    && (q.y0 - r.y1).max(r.y0 - q.y1) < 16.0 * h;
                o.gone.is_none()
                    && !o.para.tall
                    && o.para.kind == Kind::Label
                    && o.turn == it.turn
                    && (0.74..1.35).contains(&(oh / h))
                    && (row || column)
                    && ink(o).zip(ink(it)).is_some_and(|(a, b)| same(a, b))
            })
            .map(|o| o.para.line_h())
            .collect();
        all.sort_by(f32::total_cmp);
        all.get(all.len() / 2).map_or(h, |m| m.max(h))
    }

    /// The same room, but as wide as the space beside it allows, up to a third more.
    fn roomier(&self, s: &Scene, i: usize, room: &Rect) -> Rect {
        let it = &s.items[i];
        let (r, h) = (it.para.rect, it.para.line_h());
        let bounds = self.bounds_for(s, it.turn, &r);
        // As far from the right edge as the text starts from the left one.
        let edge =
            it.panel.as_ref().map_or(bounds.x1 - margin(r.x0 - bounds.x0, 4.0, bounds.w() * 0.1), |q| q.x1 - margin(r.x0 - q.x0, 2.0, h));
        let beside =
            s.items.iter().enumerate().filter(|(j, o)| *j != i && o.gone.is_none() && o.turn == it.turn).map(|(_, o)| &o.para.rect);
        let right = beside.filter(|o| o.y0 < room.y1 && o.y1 > room.y0 && o.x0 >= r.x1 - 2.0).map(|o| o.x0 - h * 0.3).fold(edge, f32::min);
        Rect::new(room.x0, room.y0, right.min(room.x0 + room.w() * 1.33).max(room.x1), room.y1)
    }

    /// How far to the right the game's own lines go that start at this edge. English gets that much from the start, so it
    /// needs a second line less often, and that one would lie over the next line of the game. Two of them have to agree,
    /// because a line may have been read together with something beside it.
    fn usual_end(&self, it: &Item) -> f32 {
        let (r, h) = (it.para.rect, it.para.line_h());
        let mut all = self.seen.borrow_mut();
        match all.iter_mut().find(|q| q.0 == it.id) {
            Some(q) => (q.1, q.2) = (r, h),
            None => all.push((it.id, r, h)),
        }
        if all.len() > 60 {
            all.remove(0);
        }
        let mut ends: Vec<f32> =
            all.iter().filter(|q| (q.1.x0 - r.x0).abs() < 1.5 * h && (0.8..1.25).contains(&(q.2 / h))).map(|q| q.1.x1).collect();
        ends.sort_by(|a, b| b.total_cmp(a));
        ends.windows(2).find(|w| w[0] - w[1] < 1.5 * h).map_or(r.x1, |w| w[1].max(r.x1))
    }

    /// How far to the right story text that starts here has ever gone.
    fn reach(&self, r: &Rect, h: f32) -> f32 {
        let mut all = self.reach.borrow_mut();
        let near = |q: &Rect| (q.x0 - r.x0).abs() < 1.5 * h && (q.y0 - r.y0).abs() < 6.0 * h && (0.7..1.4).contains(&(q.h() / h));
        if let Some(q) = all.iter_mut().find(|q| near(q)) {
            q.x1 = q.x1.max(r.x1);
            return q.x1;
        }
        if all.len() > 40 {
            all.remove(0);
        }
        all.push(Rect::new(r.x0, r.y0, r.x1, r.y0 + h));
        r.x1
    }

    /// The biggest size that fits, between a comfortable one and the smallest that's still readable.
    fn fit(&self, text: &str, above: Option<&str>, room: &Rect, start: f32, least: f32, wrap: bool) -> Result<f32> {
        let mut size = start;
        while size > least {
            let (_, m) = self.layout(text, size, if wrap { room.w() } else { 1e5 })?;
            let more = above.map_or(Ok(0.0), |a| self.layout(a, size * SMALL, room.w()).map(|l| l.1.height))?;
            let ok = if wrap { m.height + more <= room.h() + size * 0.3 } else { m.width <= room.w() };
            if ok {
                return Ok(size);
            }
            size *= 0.95;
        }
        Ok(least)
    }

    fn place(&self, s: &Scene) -> Result<Vec<(usize, Placed)>> {
        // Where it goes depends on how long the English is, so the Japanese stays alone until all of it is there.
        let learn = self.set.output == Output::Learn;
        let mut out = if learn { self.learn(s)? } else { vec![] };
        let done: Vec<usize> = out.iter().map(|p| p.0).collect();
        let mut plan = Vec::new();
        for (i, it) in s.items.iter().enumerate().filter(|(i, o)| !o.hidden && !done.contains(i) && (!learn || o.done())) {
            let Some(mut t) = it.english() else { continue };
            if learn && !s.swapped {
                t = Self::spoken(it, &t).unwrap_or(t);
            }
            let h = self.letters_h(s, i);
            let base = (h * 0.84 * self.scale).max(13.0);
            let room = self.room(s, i);
            let prose = it.para.kind == Kind::Prose;
            let above = match self.set.above_now(s.swapped) {
                _ if !prose => None,
                Above::Nothing => None,
                Above::Japanese => Some(it.para.text()),
                Above::Romaji => it.romaji.as_ref().map(|r| r.1.clone()),
            };
            let mut room = room;
            if prose {
                // A word or two more on the line is better than leaving them alone on a line of their own.
                let wide = self.roomier(s, i, &room);
                let rows = |w: f32| self.layout(&t, base, w).map(|l| l.1.lineCount);
                if wide.w() > room.w() && rows(wide.w())? < rows(room.w())? {
                    room = wide;
                }
            }
            let size = self.fit(
                &t,
                above.as_deref(),
                &room,
                base,
                (base * if prose { 0.52 } else { 0.6 }).max(11.0),
                prose || it.para.lines.len() > 1,
            )?;
            plan.push((i, t, above, room, size, base));
        }
        // Paragraphs of the same text should share one size, so the page looks even.
        let evens: Vec<f32> = plan
            .iter()
            .map(|q| {
                plan.iter()
                    .filter(|p| s.items[p.0].para.kind == Kind::Prose && s.items[p.0].turn == s.items[q.0].turn)
                    .map(|p| p.4 / p.5)
                    .fold(1.0, f32::min)
                    .max(0.64)
            })
            .collect();
        for ((i, t, above, room, size, base), even) in plan.into_iter().zip(evens) {
            let it = &s.items[i];
            let r = it.para.rect;
            if it.para.kind == Kind::Prose {
                let size = size.min(base * even);
                let h = it.para.line_h();
                let (k, how) = match self.set.align {
                    Align::Game if centred(&it.para.lines, h) => (0.5, DWRITE_TEXT_ALIGNMENT_CENTER),
                    Align::Game | Align::Left => (0.0, DWRITE_TEXT_ALIGNMENT_LEADING),
                    Align::Centre => (0.5, DWRITE_TEXT_ALIGNMENT_CENTER),
                    Align::Right => (1.0, DWRITE_TEXT_ALIGNMENT_TRAILING),
                };
                // Centred lines in the game have their middle where the Japanese had it.
                // The box of the game isn't always known, but the text has never gone further than its longest line.
                let end = if matches!(self.set.align, Align::Centre | Align::Right) && it.panel.is_none() {
                    self.reach(&r, h).min(room.x1)
                } else {
                    room.x1
                };
                let mid = if self.set.align == Align::Game { (r.x0 + r.x1) / 2.0 } else { (room.x0 + end) / 2.0 };
                let put = |text: &str, size: f32, y: f32| -> Result<(IDWriteTextLayout, Rect)> {
                    let (l, m) = self.layout(text, size, room.w())?;
                    unsafe {
                        l.SetTextAlignment(how)?;
                        l.SetMaxWidth(m.width + 1.0)?;
                    }
                    let x = if k == 0.5 { (mid - m.width / 2.0).max(room.x0) } else { room.x0 + (end - room.x0 - m.width).max(0.0) * k };
                    Ok((l, Rect::new(x, y, x + m.width, y + m.height)))
                };
                let small = above.map(|a| put(&a, size * SMALL, 0.0)).transpose()?;
                let more = small.as_ref().map_or(0.0, |s| s.1.h());
                let (layout, q) = put(&t, size, 0.0)?;
                // Centre inside the Japanese block when shorter, so it doesn't hang at the top.
                let y = r.y0 + ((r.h() - q.h() - more) / 2.0).clamp(0.0, size * 0.25);
                let down = |q: Rect, y: f32| Rect::new(q.x0, y, q.x1, y + q.h());
                out.push((
                    i,
                    Placed {
                        layout,
                        at: down(q, y + more),
                        size,
                        above: small.map(|(l, q)| (l, down(q, y), size * SMALL)),
                        bits: vec![],
                        bare: false,
                        tints: tints(&t, it),
                    },
                ));
            } else {
                let bounds = self.bounds_for(s, it.turn, &r);
                let wide = self.layout(&t, size, 1e5)?.1.width;
                let (layout, m) = self.layout(&t, size, if wide > room.w() * 1.02 { room.w() } else { wide + 2.0 })?;
                // Keep left/right-edge labels anchored to their edge; others centre on the original.
                let h = it.para.line_h();
                // Words on a button, in two rows with one middle.
                if m.lineCount > 1 && apart(&it.para.lines, |l| l.x0 + l.x1) < 0.7 * h && apart(&it.para.lines, |l| l.x0) > 0.25 * h {
                    unsafe {
                        layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                        layout.SetMaxWidth(m.width + 1.0)?;
                    }
                }
                // Two short lines right below each other: a name, and "What?".
                let says = |name: &Item, line: &Item| {
                    let ends = |i: &Item| i.para.units.last().is_some_and(|u| ends_sentence(u));
                    let gap = line.para.rect.y0 - name.para.rect.y1;
                    !ends(name) && ends(line) && (-0.5 * h..1.5 * h).contains(&gap)
                };
                let column = s.items.iter().any(|o| {
                    let q = &o.para.rect;
                    // Letters start a few pixels in or out. Centred texts differ as much at the right as at the left.
                    let (dl, dr) = ((q.x0 - r.x0).abs(), (q.x1 - r.x1).abs());
                    let label = o.para.kind == Kind::Label
                        && (dr > 12.0 && (dl < 5.0 || dl < 0.35 * h && dr > 3.0 * dl) || dl < 0.5 * h && (says(it, o) || says(o, it)));
                    // A speaker's name lines up with what they say.
                    let speech = o.para.kind == Kind::Prose && dl < 0.5 * h && q.y0 > r.y0 && q.y0 - r.y1 < 2.5 * h;
                    o.id != it.id && o.gone.is_none() && o.turn == it.turn && (label || speech)
                });
                // A list keeps its left edge even where something stands close on the right.
                let x = if room.x1 == r.x1 && room.x0 < r.x0 && !(column && m.width <= r.w()) {
                    r.x1 - m.width
                } else if column || (room.x0 == r.x0 && room.x1 > r.x1) {
                    // Every letter leaves a little space before it, each its own. The words of a menu start at one line.
                    let mut starts: Vec<f32> = s
                        .items
                        .iter()
                        .filter(|o| {
                            o.gone.is_none()
                                && o.turn == it.turn
                                && o.para.kind == Kind::Label
                                && (0.74..1.35).contains(&(o.para.line_h() / h))
                                && (o.para.rect.x0 - r.x0).abs() < 0.35 * h
                        })
                        .map(|o| o.para.rect.x0)
                        .collect();
                    starts.sort_by(f32::total_cmp);
                    starts.get(starts.len() / 2).copied().unwrap_or(r.x0)
                } else {
                    ((r.x0 + r.x1 - m.width) / 2.0).min(room.x1 - m.width).max(room.x0)
                }
                .clamp(bounds.x0 + 4.0, (bounds.x1 - m.width - 4.0).max(bounds.x0 + 4.0));
                let y = (r.y0 + r.y1 - m.height) / 2.0;
                out.push((
                    i,
                    Placed {
                        layout,
                        at: Rect::new(x, y, x + m.width, y + m.height),
                        size,
                        above: None,
                        bits: vec![],
                        bare: false,
                        tints: vec![],
                    },
                ));
            }
        }
        Ok(out)
    }

    /// The colours and the outline the player chose, or the ones that are given.
    fn text(&self, p: &Placed, ink: [u8; 3], edge: [u8; 3], strong_edge: bool) -> Result<()> {
        let own = bgr(&self.set.text_colour);
        let ink = own.unwrap_or(ink);
        let edge = match (bgr(&self.set.outline_colour), own) {
            (Some(e), _) => e,
            (None, Some(_)) if luma(ink) > 125 => [12, 10, 10],
            (None, Some(_)) => [250, 250, 250],
            _ => edge,
        };
        if let Some((l, r, size)) = &p.above {
            self.stroke(l, r, *size, ink, edge, strong_edge, 0.8, &[])?;
        }
        for (l, r, size) in &p.bits {
            self.stroke(l, r, *size, ink, edge, strong_edge, 1.0, &[])?;
        }
        // A colour the player chose is for everything.
        let tints: Vec<_> = if own.is_some() {
            vec![]
        } else {
            p.tints.iter().map(|(r, c)| (*r, if (luma(*c) - luma(edge)).abs() >= 50 { *c } else { ink })).collect()
        };
        self.stroke(&p.layout, &p.at, p.size, ink, edge, strong_edge, 1.0, &tints)
    }

    #[allow(clippy::too_many_arguments)]
    fn stroke(
        &self,
        layout: &IDWriteTextLayout,
        r: &Rect,
        size: f32,
        ink: [u8; 3],
        edge: [u8; 3],
        strong_edge: bool,
        alpha: f32,
        tints: &[(DWRITE_TEXT_RANGE, [u8; 3])],
    ) -> Result<()> {
        unsafe {
            let t = &self.target;
            let at = |dx: f32, dy: f32| Vector2 { x: r.x0 + dx, y: r.y0 + dy };
            let thick = self.set.outline.min(300) as f32 / 100.0;
            let d = (size * 0.055).clamp(1.0, 3.0) * thick;
            if self.set.shadow > 0 {
                // Many faint copies next to each other look soft.
                let b = t.CreateSolidColorBrush(&rgb([0, 0, 0], self.set.shadow.min(100) as f32 / 100.0 * 0.13), None)?;
                let (away, soft) = ((size * 0.09).max(1.5) + d * 0.5, (size * 0.05).max(1.0));
                for (x, y) in (-2..=2).flat_map(|x| (-2..=2).map(move |y| (x as f32, y as f32))).filter(|(x, y)| x.abs() + y.abs() < 4.0) {
                    t.DrawTextLayout(at(away + x * soft, away + y * soft), layout, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
            }
            let b = t.CreateSolidColorBrush(&rgb(edge, if strong_edge { 0.85 } else { 0.5 }), None)?;
            let around = [
                (-d, 0.0),
                (d, 0.0),
                (0.0, -d),
                (0.0, d),
                (d * 0.7, d * 0.7),
                (-d * 0.7, d * 0.7),
                (d * 0.7, -d * 0.7),
                (-d * 0.7, -d * 0.7),
                (d * 1.3, d * 1.3),
            ];
            // A thick line needs a second ring inside, or gaps show between the letters and the line.
            let rings: &[f32] = if thick > 1.6 {
                &[1.0, 0.5]
            } else if thick > 0.0 {
                &[1.0]
            } else {
                &[]
            };
            for (x, y) in rings.iter().flat_map(|k| around.map(|(x, y)| (x * k, y * k))) {
                t.DrawTextLayout(at(x, y), layout, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            for (r, c) in tints {
                layout.SetDrawingEffect(&t.CreateSolidColorBrush(&rgb(*c, 1.0), None)?, *r)?;
            }
            let b = t.CreateSolidColorBrush(&rgb(ink, alpha), None)?;
            t.DrawTextLayout(at(0.0, 0.0), layout, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
            Ok(())
        }
    }

    /// Draw everything that follows at this tilt.
    fn lean(&self, turn: Option<Turn>) {
        let m = turn.map_or(Matrix3x2::identity(), |t| {
            let (s, c) = t.angle.to_radians().sin_cos();
            Matrix3x2 { m11: c, m12: s, m21: -s, m22: c, m31: t.x0 * c - t.y0 * s, m32: t.x0 * s + t.y0 * c }
        });
        unsafe { self.target.SetTransform(&m) };
    }

    /// What goes under the English. All of these are drawn before any text, so none can cover a neighbour's words.
    fn under(&self, it: &Item, p: &Placed, stay: &[Rect]) -> Result<()> {
        unsafe {
            let t = &self.target;
            if p.bare && self.set.look == Look::Natural {
                return Ok(());
            }
            if let (Look::Natural, Some(c)) = (self.set.look, &it.patch) {
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                let b = t.CreateBitmap(
                    D2D_SIZE_U { width: c.pic.w as u32, height: c.pic.h as u32 },
                    Some(c.pic.px.as_ptr() as _),
                    c.pic.w as u32 * 4,
                    &props,
                )?;
                let smooth =
                    if it.turn.is_some() { D2D1_BITMAP_INTERPOLATION_MODE_LINEAR } else { D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR };
                // Text of the game that stays isn't covered by what's next to it.
                let mut parts = vec![c.rect];
                for k in stay {
                    parts = parts.iter().flat_map(|q| around(q, k)).collect();
                }
                for q in &parts {
                    let from = Rect::new(q.x0 - c.rect.x0, q.y0 - c.rect.y0, q.x1 - c.rect.x0, q.y1 - c.rect.y0);
                    t.DrawBitmap(&b, Some(&frect(q)), 1.0, smooth, Some(&frect(&from)));
                }
                return Ok(());
            }
            let m = it.para.line_h() * 0.22;
            let b = t.CreateSolidColorBrush(
                &rgb(bgr(&self.set.box_colour).unwrap_or([26, 16, 16]), self.set.box_opacity.min(100) as f32 / 100.0),
                None,
            )?;
            let round = if self.set.box_corners == Corners::Round { m } else { 0.0 };
            let fill = |r: Rect, m: f32| {
                t.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: frect(&Rect::new(r.x0 - m * 1.6, r.y0 - m, r.x1 + m * 1.6, r.y1 + m)),
                        radiusX: round,
                        radiusY: round,
                    },
                    &b,
                )
            };
            if p.bare {
                fill(p.at, 1.0);
                p.bits.iter().for_each(|b| fill(b.1, 0.0));
            } else {
                fill(
                    p.above
                        .iter()
                        .chain(&p.bits.iter().map(|b| (b.0.clone(), b.1, b.2)).collect::<Vec<_>>())
                        .fold(it.para.rect.union(&p.at), |r, a| r.union(&a.1)),
                    m,
                );
            }
            Ok(())
        }
    }

    fn words(&self, it: &Item, p: &Placed) -> Result<()> {
        let (Look::Natural, Some(c)) = (self.set.look, &it.patch) else {
            return self.text(p, [250, 250, 250], [0, 0, 0], false);
        };
        let ink = readable(c.ink, c.ground);
        let edge = match (luma(ink) > 125, it.panel.is_some()) {
            // Grey letters on white have no dark line around them either.
            (true, true) if luma(c.ground) > luma(ink) + 40 => c.ground,
            (true, _) => [12, 10, 10],
            // Dark letters on a plain button need no white line around them.
            (false, true) => c.ground,
            (false, false) => [250, 250, 250],
        };
        self.text(p, ink, edge, true)
    }

    /// Earlier lines, newest at the bottom, skipping the newest `at`.
    fn history(&self, v: &[(String, String)], at: usize, hint: &str, w: f32, h: f32) -> Result<()> {
        unsafe {
            let r = Rect::new(w * 0.08, h * 0.06, w * 0.92, h * 0.94);
            let b = self.target.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.085, a: 0.94 }, None)?;
            self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: frect(&r), radiusX: 12.0, radiusY: 12.0 }, &b);
            let (size, pad) = ((h / 40.0).clamp(14.0, 34.0) * self.scale, h * 0.03);
            let wide = r.w() - pad * 2.0;
            let put = |t: &str, size: f32, bottom: f32, c: [u8; 3]| -> Result<f32> {
                let (layout, m) = self.layout(t, size, wide)?;
                let y = bottom - m.height;
                if y > r.y0 + pad * 0.5 {
                    let b = self.target.CreateSolidColorBrush(&rgb(c, 1.0), None)?;
                    self.target.DrawTextLayout(Vector2 { x: r.x0 + pad, y }, &layout, &b, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
                Ok(y)
            };
            if v.len() > 1 {
                // Shows how far back this is: at the bottom is now, at the top is the first line.
                let track = Rect::new(r.x1 - pad * 0.55, r.y0 + pad, r.x1 - pad * 0.55 + (h * 0.006).max(5.0), r.y1 - pad);
                let bar = (track.h() * 6.0 / v.len() as f32).clamp(track.h() * 0.06, track.h() * 0.9);
                let y = track.y1 - bar - (track.h() - bar) * at as f32 / (v.len() - 1) as f32;
                for (q, a) in [(track, 0.14), (Rect::new(track.x0, y, track.x1, y + bar), 0.7)] {
                    let b = self.target.CreateSolidColorBrush(&rgb([245, 245, 245], a), None)?;
                    self.target
                        .FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: frect(&q), radiusX: q.w() / 2.0, radiusY: q.w() / 2.0 }, &b);
                }
            }
            let mut y = put(hint, size * 0.7, r.y1 - pad * 0.5, [150, 135, 130])? - size * 0.6;
            if v.is_empty() {
                put("Nothing translated yet.", size, y, [245, 245, 245])?;
            }
            for (jp, en) in v.iter().rev().skip(at) {
                y = put(jp, size * 0.72, y, [170, 150, 140])?;
                y = put(en, size, y, [248, 248, 248])? - size * 0.65;
                if y < r.y0 + pad {
                    break;
                }
            }
            Ok(())
        }
    }

    fn note(&self, s: &str) -> Result<()> {
        unsafe {
            let (layout, m) = self.layout(s, 18.0, 900.0)?;
            let r = Rect::new(14.0, 14.0, 14.0 + m.width + 28.0, 14.0 + m.height + 14.0);
            let b = self.target.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.063, g: 0.063, b: 0.1, a: 0.82 }, None)?;
            self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: frect(&r), radiusX: 9.0, radiusY: 9.0 }, &b);
            let at = Rect::new(28.0, 21.0, 28.0 + m.width, 21.0 + m.height);
            self.text(
                &Placed { layout, at, size: 18.0, above: None, bits: vec![], bare: false, tints: vec![] },
                [245, 245, 245],
                [0, 0, 0],
                false,
            )
        }
    }

    pub fn draw(
        &mut self,
        s: &Scene,
        hide: bool,
        note: &str,
        past: Option<(&[(String, String)], usize)>,
        hint: &str,
        w: i32,
        h: i32,
    ) -> Result<()> {
        unsafe {
            if self.sheet.as_ref().is_none_or(|x| (x.w, x.h) != (w, h)) {
                self.sheet = None;
                self.sheet = Some(Sheet::new(w, h)?);
            }
            let sheet = self.sheet.as_ref().unwrap();
            self.target.BindDC(sheet.dc, &windows::Win32::Foundation::RECT { left: 0, top: 0, right: w, bottom: h })?;
            // The history covers most of the picture, and English shining through it would be hard to read.
            let placed = if hide || past.is_some() { vec![] } else { self.place(s)? };
            self.target.BeginDraw();
            self.target.Clear(Some(&D2D1_COLOR_F::default()));
            let mut result = Ok(());
            for (i, p) in &placed {
                self.lean(s.items[*i].turn);
                result = result.and_then(|_| {
                    self.under(
                        &s.items[*i],
                        p,
                        &placed
                            .iter()
                            .filter(|(j, q)| q.bare && s.items[*j].turn == s.items[*i].turn)
                            .map(|(j, _)| s.items[*j].para.rect)
                            .collect::<Vec<_>>(),
                    )
                });
            }
            for (i, p) in &placed {
                self.lean(s.items[*i].turn);
                result = result.and_then(|_| self.words(&s.items[*i], p));
            }
            self.lean(None);
            if let Some((v, at)) = past {
                result = result.and_then(|_| self.history(v, at, hint, w as f32, h as f32));
            }
            if !note.is_empty() {
                result = result.and_then(|_| self.note(note));
            }
            self.target.EndDraw(None, None)?;
            let _ = GdiFlush();
            result
        }
    }

    pub fn present(&self, window: HWND, x: i32, y: i32) -> Result<()> {
        let Some(s) = &self.sheet else { return Ok(()) };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe {
            UpdateLayeredWindow(
                window,
                None,
                Some(&POINT { x, y }),
                Some(&SIZE { cx: s.w, cy: s.h }),
                Some(s.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    /// Lay the drawing over a picture, for tests.
    pub fn over(&self, p: &mut Picture) {
        let Some(s) = &self.sheet else { return };
        let d = unsafe { std::slice::from_raw_parts(s.bits, (s.w * s.h * 4) as usize) };
        for (o, n) in p.px.chunks_exact_mut(4).zip(d.chunks_exact(4)) {
            for c in 0..3 {
                o[c] = (n[c] as u32 + o[c] as u32 * (255 - n[3] as u32) / 255).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_very_narrow_area_has_a_margin_too() {
        // The upper end is a tenth of the width: below 40 it's less than the 4 that are always kept.
        assert_eq!(margin(9.0, 4.0, 30.0 * 0.1), 4.0);
        assert_eq!(margin(9.0, 4.0, 800.0 * 0.1), 9.0);
        assert_eq!(margin(200.0, 4.0, 800.0 * 0.1), 80.0);
        assert_eq!(margin(-5.0, 2.0, 0.0), 2.0);
    }
}
