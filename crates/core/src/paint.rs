//! Removes the Japanese from a small piece of the picture, so English can be drawn where it was.

use crate::picture::{luma, Picture, Rect};
use std::collections::HashMap;

pub struct Patch {
    pub rect: Rect,
    /// BGRA with premultiplied alpha. See-through except where the Japanese was.
    pub pic: Picture,
    /// Colour of the original letters (BGR).
    pub ink: [u8; 3],
    /// Average colour behind them (BGR).
    pub ground: [u8; 3],
    /// A few hundred points on the letters, to tell later whether they're still there.
    pub dots: Vec<Dot>,
    /// Where the Japanese is, a little widened.
    hole: Vec<bool>,
    /// Letters of the line above or below that reach into this picture. They're not background either.
    other: Vec<bool>,
    /// Some points just outside, to notice when the background changes.
    around: Vec<(usize, [u8; 3])>,
}

/// A point inside a letter, its colour, and a point just outside the same letter.
pub struct Dot {
    at: (u32, u32),
    ink: [u8; 3],
    out: (u32, u32),
    /// The colour at `out`.
    ground: [u8; 3],
}

impl Patch {
    /// Has the background around the letters changed enough to see the filling?
    pub fn stale(&self, full: &Picture) -> bool {
        let sum: i32 = self
            .around
            .iter()
            .map(|&(i, c)| {
                let (x, y) = (self.rect.x0 as usize + i % self.pic.w, self.rect.y0 as usize + i / self.pic.w);
                if x < full.w && y < full.h {
                    color_dist(full.at(x, y), c)
                } else {
                    0
                }
            })
            .sum();
        sum > self.around.len() as i32 * 2
    }

    /// Fill in the same letters again on a changed background. Finding them again could go wrong; they haven't moved.
    pub fn refill(&mut self, full: &Picture) {
        let pic = full.crop(&self.rect);
        if (pic.w, pic.h) == (self.pic.w, self.pic.h) {
            (self.pic, _) = cover(&pic, &self.hole, &self.other);
            self.around = around(&pic, &self.hole);
        }
    }

    /// Are the same letters still on screen? The background may move or change; the letters may not.
    pub fn still_there(&self, p: &Picture, lines: &[Rect]) -> bool {
        // Line by line, so that one new line isn't hidden by the old ones around it.
        // Other text in the same place would keep less than half. Some points may turn out to be scenery.
        self.kept(p, lines, 0.62)
    }

    /// The same, but not even one or two letters may have changed.
    pub fn untouched(&self, p: &Picture, lines: &[Rect]) -> bool {
        self.kept(p, lines, 0.92)
    }

    fn kept(&self, p: &Picture, lines: &[Rect], share: f32) -> bool {
        self.dots.len() >= 24 && lines.iter().all(|l| self.held(p, l).is_none_or(|(same, out)| same >= share && out >= 0.6))
    }

    /// Has other text, or nothing, taken the place of these letters?
    pub fn replaced(&self, p: &Picture, lines: &[Rect]) -> bool {
        self.dots.len() >= 24 && !self.fades(p) && lines.iter().filter_map(|l| self.held(p, l)).any(|(same, _)| same < 0.5)
    }

    /// Are these the same letters, only dimmer or brighter? In a fade all of them change alike. Other text in the same
    /// place leaves some points bright and others empty.
    pub fn fades(&self, p: &Picture) -> bool {
        self.strength(p).is_some()
    }

    /// How strong these letters are now, compared with when they were read. None if they aren't the same letters.
    pub fn strength(&self, p: &Picture) -> Option<f32> {
        let mut left: Vec<f32> = self
            .dots
            .iter()
            .filter(|d| inside(p, d.at) && inside(p, d.out))
            .map(|d| {
                let (now, out) = (p.at(d.at.0 as usize, d.at.1 as usize), p.at(d.out.0 as usize, d.out.1 as usize));
                let c = (0..3).max_by_key(|&c| (d.ink[c] as i32 - d.ground[c] as i32).abs()).unwrap();
                (now[c] as f32 - out[c] as f32) / (d.ink[c] as f32 - d.ground[c] as f32 + 0.01)
            })
            .collect();
        if left.len() < 24 {
            return None;
        }
        left.sort_by(f32::total_cmp);
        let mid = left[left.len() / 2];
        (mid > 0.08 && left.iter().filter(|&&k| (k - mid).abs() < 0.3 * mid + 0.04).count() * 100 >= left.len() * 80).then_some(mid)
    }

    /// The shares of points in this line that kept their colour, and that stand out from what's next to them.
    pub fn held(&self, p: &Picture, l: &Rect) -> Option<(f32, f32)> {
        let (mut n, mut same, mut stands_out) = (0, 0, 0);
        for d in self.dots.iter().filter(|d| d.at.1 as f32 >= l.y0 && (d.at.1 as f32) < l.y1) {
            n += 1;
            same += d.kept(p) as usize;
            // Compared with each other, not with the old colour: a wall can happen to be as grey as dim letters were.
            stands_out += (inside(p, d.at)
                && inside(p, d.out)
                && color_dist(p.at(d.out.0 as usize, d.out.1 as usize), p.at(d.at.0 as usize, d.at.1 as usize))
                    > (color_dist(d.ink, d.ground) / 2).clamp(8, 30)) as usize;
        }
        (n >= 12).then(|| (same as f32 / n as f32, stands_out as f32 / n as f32))
    }

    /// Points that changed while the text stayed weren't part of it but of the scenery.
    pub fn drop_scenery(&mut self, p: &Picture) {
        self.dots.retain(|d| d.kept(p));
    }
}

fn inside(p: &Picture, at: (u32, u32)) -> bool {
    (at.0 as usize) < p.w && (at.1 as usize) < p.h
}

impl Dot {
    fn kept(&self, p: &Picture) -> bool {
        inside(p, self.at) && color_dist(p.at(self.at.0 as usize, self.at.1 as usize), self.ink) <= 36
    }
}

/// The colour of a line's letters, and of its background if that's one plain colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub ink: [u8; 3],
    /// The colour on the other side: background or outline. With outlined letters it's easy to mix the two up.
    pub rest: [u8; 3],
    pub ground: Option<[u8; 3]>,
}

impl Tone {
    /// Clearly different letters or a different box: these lines don't belong together.
    pub fn clashes(&self, o: &Tone) -> bool {
        let far = |a, b| color_dist(a, b) > 85;
        (far(self.ink, o.ink) && far(self.ink, o.rest) && far(self.rest, o.ink))
            || matches!((self.ground, o.ground), (Some(a), Some(b)) if color_dist(a, b) > 28)
    }
}

pub fn tone(p: &Picture, r: &Rect) -> Option<Tone> {
    let c = p.crop(r);
    if c.w < 8 || c.h < 8 {
        return None;
    }
    let mut hist = [0u32; 256];
    c.px.chunks_exact(4).for_each(|q| hist[luma([q[0], q[1], q[2]]).clamp(0, 255) as usize] += 1);
    let t = split_point(&hist)?;
    let above = (0..c.w).flat_map(|x| [(x, 0), (x, c.h - 1)]).filter(|&(x, y)| luma(c.at(x, y)) > t).count();
    let bright = hist[(t + 1).clamp(0, 255) as usize..].iter().sum::<u32>() as f32 / (c.w * c.h) as f32;
    let ground = plain_ground(p, r);
    let light_ground = match ground.and_then(|g| on_light_side(&hist, t, luma(g))) {
        Some(light) => light,
        _ if bright > 0.6 => true,
        _ if bright < 0.4 => false,
        _ => above > c.w,
    };
    // The clearest half of each side. Edges are blended.
    let side = |light: bool| -> Option<[u8; 3]> {
        let mut v: Vec<[u8; 3]> = c.px.chunks_exact(4).map(|q| [q[0], q[1], q[2]]).filter(|&q| (luma(q) > t) == light).collect();
        if v.len() < 20 {
            return None;
        }
        v.sort_unstable_by_key(|&q| if light { -luma(q) } else { luma(q) });
        v.truncate(v.len() / 2);
        Some(std::array::from_fn(|i| {
            let mut c: Vec<u8> = v.iter().map(|q| q[i]).collect();
            c.sort_unstable();
            c[c.len() / 2]
        }))
    };
    let (ink, rest) = (side(!light_ground)?, side(light_ground)?);
    Some(Tone { ink, rest, ground })
}

/// Does this brightness belong to the lighter or the darker of the two parts?
fn on_light_side(hist: &[u32; 256], t: i32, l: i32) -> Option<bool> {
    let mean = |r: std::ops::Range<usize>| {
        let (s, n) = r.fold((0u64, 0u64), |a, i| (a.0 + i as u64 * hist[i] as u64, a.1 + hist[i] as u64));
        (n > 0).then(|| (s / n) as i32)
    };
    let cut = (t + 1).clamp(0, 256) as usize;
    let (dark, light) = (mean(0..cut)?, mean(cut..256)?);
    let nearer = (l - dark).abs() - (l - light).abs();
    (nearer.abs() * 3 > light - dark).then_some(nearer > 0)
}

/// The one colour around a line, if there is one.
fn plain_ground(p: &Picture, r: &Rect) -> Option<[u8; 3]> {
    let (x0, x1) = ((r.x0.max(0.0) as usize).min(p.w), (r.x1.ceil() as usize).min(p.w));
    let (y0, y1) = ((r.y0.max(0.0) as usize).saturating_sub(2), (r.y1.ceil() as usize + 1).min(p.h.saturating_sub(1)));
    let (a, b) = (median_row(p, y0, x0, x1), median_row(p, y1, x0, x1));
    (color_dist(a, b) <= 10 && row_uniform(p, y0, x0, x1, a, 12) && row_uniform(p, y1, x0, x1, b, 12)).then_some(a)
}

/// The same where the text runs into the edge of what scrolls it, so there's nothing plain below its last line, or above
/// its first. Then the space at its left and right has to be plain as well.
fn cut_off_ground(p: &Picture, r: &Rect) -> Option<[u8; 3]> {
    let (x0, x1) = ((r.x0.max(0.0) as usize).min(p.w), (r.x1.ceil() as usize).min(p.w));
    let (y0, y1) = ((r.y0.max(0.0) as usize).saturating_sub(2), (r.y1.ceil() as usize + 1).min(p.h.saturating_sub(1)));
    let g = [y0, y1].into_iter().map(|y| (y, median_row(p, y, x0, x1))).find(|&(y, g)| row_uniform(p, y, x0, x1, g, 12))?.1;
    let plain = |x: usize| x < p.w && (y0..=y1).filter(|&y| color_dist(p.at(x, y), g) <= 12).count() * 10 >= (y1 - y0 + 1) * 9;
    (x0 >= 4 && plain(x0 - 4) && plain(x1 + 4)).then_some(g)
}

/// The box of a short text that isn't one flat colour, but has a border on both sides.
pub fn bordered(p: &Picture, r: &Rect) -> Option<Rect> {
    // Nothing of it is in the picture.
    if r.x1 <= 0.0 || r.y1 <= 0.0 || r.x0 >= p.w as f32 || r.y0 >= p.h as f32 {
        return None;
    }
    let (h, edge) = (r.h(), border(p, r));
    let far = (12.0 * h) as usize;
    let (x0, x1) = ((r.x0.max(0.0) as usize).min(p.w - 1), (r.x1.max(0.0) as usize).min(p.w - 1));
    let left = (x0.saturating_sub(far)..=x0).rev().find(|&x| edge(x))?;
    let right = (x1..(x1 + far).min(p.w)).find(|&x| edge(x))?;
    // Right against the letters it's more likely to be shading than a border.
    let clear = |gap: f32| gap > 0.15 * h;
    (clear(r.x0 - left as f32) && clear(right as f32 - r.x1))
        .then(|| Rect::new(left as f32 + 1.0, r.y0 - 0.3 * h, right as f32, r.y1 + 0.3 * h))
}

/// The plain box (button, card, speech box) this text sits in. `None` on anything that isn't one flat colour.
pub fn panel(p: &Picture, r: &Rect) -> Option<Rect> {
    let g = plain_ground(p, r).or_else(|| cut_off_ground(p, r))?;
    let clamp = |v: f32, m: usize| (v.max(0.0) as usize).min(m.saturating_sub(1));
    let (x0, x1, y0, y1) = (clamp(r.x0, p.w), clamp(r.x1, p.w), clamp(r.y0, p.h), clamp(r.y1, p.h));
    let fits = |n: usize, of: usize| n * 10 >= of * 6;
    let col = |x: usize, g: [u8; 3]| fits((y0..=y1).filter(|&y| color_dist(p.at(x, y), g) <= 12).count(), y1 - y0 + 1);
    let row = |y: usize| fits((x0..=x1).filter(|&x| color_dist(p.at(x, y), g) <= 12).count(), x1 - x0 + 1);
    // Three lines of another colour in a row mark the edge.
    let walk = |from: usize, end: usize, ok: &dyn Fn(usize) -> bool| {
        let (mut at, mut last, mut bad) = (from, from, 0);
        while at != end && bad < 3 {
            at = if end > at { at + 1 } else { at - 1 };
            if ok(at) {
                (last, bad) = (at, 0)
            } else {
                bad += 1
            }
        }
        last as f32
    };
    // A shine drawn over a box has a slanted edge and nearly the same colour. The box goes on behind it.
    let side = |from: usize, end: usize| {
        let (mut at, mut g) = (from, g);
        for _ in 0..4 {
            at = walk(at, end, &|x| col(x, g)) as usize;
            let on = |d: usize| if end > at { at + d } else { at.saturating_sub(d) };
            let reach = |y: usize| (1..30).take_while(|&d| on(d) < p.w && color_dist(p.at(on(d), y), g) <= 12).count();
            let next = (4..40)
                .step_by(4)
                .map(on)
                .filter(|&x| x < p.w)
                .map(|x| (x, p.at(x, (y0 + y1) / 2)))
                .find(|&(x, c)| color_dist(c, g) > 12 && col(x, c));
            match next {
                Some((x, c)) if reach(y0).abs_diff(reach(y1)) >= 4 && (luma(c) - luma(g)).abs() < 40 => (at, g) = (x, c),
                _ => break,
            }
        }
        at as f32
    };
    Some(Rect::new(side(x0, 0), walk(y0, 0, &row), side(x1, p.w - 1) + 1.0, walk(y1, p.h - 1, &row) + 1.0))
}

/// How far the space beside a word is empty: up to the first sharp edge at its right, like a number in the next column.
pub fn empty_until(p: &Picture, r: &Rect) -> f32 {
    let (y0, y1) = (((r.y0 + 0.15 * r.h()).max(0.0) as usize).min(p.h), ((r.y1 - 0.15 * r.h()).max(0.0) as usize).min(p.h));
    let from = (r.x1 + 0.2 * r.h()).max(2.0) as usize;
    let edge = |x: &usize| (y0..y1).filter(|&y| (luma(p.at(*x, y)) - luma(p.at(*x - 2, y))).abs() > 40).count() >= 2;
    (from..p.w).find(edge).unwrap_or(p.w) as f32
}

/// The space around a word up to the next straight line at the left, the right and above it: the frame of a window, or a bar.
pub fn frame_around(p: &Picture, r: &Rect) -> Rect {
    let h = r.h();
    let to = |v: f32, most: usize| (v.max(0.0) as usize).min(most);
    let xs = to(r.x0 - 0.3 * h, p.w)..to(r.x1 + 0.3 * h, p.w);
    let line = |n: usize, all: usize| all > 0 && n * 100 >= all * 85;
    let far = |a: [u8; 3], b: [u8; 3]| (luma(a) - luma(b)).abs() > 40;
    let row = |y: usize| line(xs.clone().filter(|&x| far(p.at(x, y), p.at(x, y - 2))).count(), xs.len());
    let top = (to(r.y0 - 4.0 * h, p.h).max(2)..to(r.y0 + 0.15 * h, p.h)).rev().find(|&y| row(y)).map_or(0.0, |y| y as f32);
    let ys = to((r.y0 - 0.8 * h).max(top), p.h)..to(r.y1, p.h);
    let column = |x: usize| line(ys.clone().filter(|&y| far(p.at(x, y), p.at(x - 2, y))).count(), ys.len());
    let left = (2..to(r.x0 - 0.1 * h, p.w)).rev().find(|&x| column(x)).map_or(0.0, |x| x as f32);
    let right = (to(r.x1 + 0.1 * h, p.w).max(2)..p.w).find(|&x| column(x)).map_or(p.w as f32, |x| x as f32 - 2.0);
    Rect::new(left, top, right, p.h as f32)
}

/// `None` when the letters can't be told apart from the background.
pub fn erase(full: &Picture, area: &Rect, lines: &[Rect]) -> Option<Patch> {
    // Looking for an outline can mark too much on a busy background. The plain way may still do.
    erase_with(full, area, lines, true).or_else(|| erase_with(full, area, lines, false))
}

/// The same for text from top to bottom: done on a copy lying on its side, where columns are lines.
pub fn erase_tall(full: &Picture, area: &Rect, columns: &[Rect]) -> Option<Patch> {
    let m = 2.0 * columns.iter().map(Rect::w).sum::<f32>() / columns.len().max(1) as f32;
    let outer = area.grow(m, m, full.w, full.h);
    let (ox, oy) = (outer.x0.floor(), outer.y0.floor());
    let side = full.crop(&outer).on_its_side();
    let lay = |r: &Rect| Rect::new(r.y0 - oy, r.x0 - ox, r.y1 - oy, r.x1 - ox);
    let lines: Vec<Rect> = columns.iter().map(lay).collect();
    let q = erase(&side, &lay(area), &lines)?;
    let (w, h) = (q.pic.w, q.pic.h);
    let turned = |i: usize| (i % w) * h + i / w;
    let mut hole = vec![false; w * h];
    q.hole.iter().enumerate().for_each(|(i, &b)| hole[turned(i)] = b);
    let mut other = vec![false; w * h];
    q.other.iter().enumerate().for_each(|(i, &b)| other[turned(i)] = b);
    let up = |a: (u32, u32)| (a.1 + ox as u32, a.0 + oy as u32);
    Some(Patch {
        rect: Rect::new(q.rect.y0 + ox, q.rect.x0 + oy, q.rect.y1 + ox, q.rect.x1 + oy),
        pic: q.pic.on_its_side(),
        dots: q.dots.into_iter().map(|d| Dot { at: up(d.at), out: up(d.out), ..d }).collect(),
        hole,
        other,
        around: q.around.into_iter().map(|(i, c)| (turned(i), c)).collect(),
        ..q
    })
}

fn erase_with(full: &Picture, area: &Rect, lines: &[Rect], outlines: bool) -> Option<Patch> {
    let h = lines.iter().map(|l| l.h()).sum::<f32>() / lines.len().max(1) as f32;
    let reach = (h * 0.13).max(2.0);
    let m = reach + 3.0 + h * 0.1;
    let outer = area.grow(m, m, full.w, full.h);
    let pic = full.crop(&outer);
    if pic.w < 8 || pic.h < 8 {
        return None;
    }
    let (ox, oy) = (outer.x0.floor(), outer.y0.floor());
    let mut ink_mask = vec![false; pic.w * pic.h];
    let mut n = 0u64;
    let (mut plain, mut fill_ink) = (0.0, None);
    // The letters alone, without outline or shadow, which may be the same colour as scenery that moves.
    let mut letters = vec![false; pic.w * pic.h];
    for l in lines {
        let (x0, y0) = ((l.x0 - ox - 1.0).max(0.0) as usize, (l.y0 - oy - 1.0).max(0.0) as usize);
        let (x1, y1) = (((l.x1 - ox + 1.0) as usize).min(pic.w), ((l.y1 - oy + 1.0) as usize).min(pic.h));
        if x1 <= x0 + 2 || y1 <= y0 + 2 {
            continue;
        }
        let mut hist = [0u32; 256];
        for y in y0..y1 {
            for x in x0..x1 {
                hist[luma(pic.at(x, y)).clamp(0, 255) as usize] += 1;
            }
        }
        let t = split_point(&hist);
        let pad = ((l.h() * 0.12).round() as usize).clamp(2, 4);
        let (yt, yb) = (y0.saturating_sub(pad), (y1 - 1 + pad).min(pic.h - 1));
        let top_bg = median_row(&pic, yt, x0, x1);
        let bot_bg = median_row(&pic, yb, x0, x1);
        let uniform_bg =
            row_uniform(&pic, yt, x0, x1, top_bg, 24) && row_uniform(&pic, yb, x0, x1, bot_bg, 24) && color_dist(top_bg, bot_bg) <= 40;
        if t.is_none() && !uniform_bg {
            return None;
        }
        // The box is often a little tight for an outline or shadow.
        let more = (l.h() * 0.16) as usize;
        let wide = (x0.saturating_sub(more).max(1), y0.saturating_sub(more).max(1), (x1 + more).min(pic.w - 1), (y1 + more).min(pic.h - 1));
        // On plain black, everything around the letters would pass for an outline.
        let extreme = uniform_bg && !(70..=210).contains(&luma(top_bg));
        // Whichever side is common along the edge of the line is the background.
        let light_ground = t.is_some_and(|t| {
            let (mut above, mut edge) = (0, 0);
            for x in x0..x1 {
                for y in [y0, y1 - 1] {
                    above += (luma(pic.at(x, y)) > t) as usize;
                    edge += 1;
                }
            }
            above * 2 > edge
        });
        // Dense lettering touches the edges and turns that around. But letters never cover most of a line, and a plain colour
        // right above and below is the background for certain. On one side it still says more than the edge of the letters.
        let bright: u32 = t.map_or(0, |t| hist[(t + 1).clamp(0, 255) as usize..].iter().sum());
        let share = bright as f32 / ((x1 - x0) * (y1 - y0)) as f32;
        // The thin frame around a neighbour isn't meant by that.
        let mut sides = [(yt, yt + 1, top_bg), (yb, yb - 1, bot_bg)]
            .into_iter()
            .filter(|&(y, z, bg)| row_uniform(&pic, y, x0, x1, bg, 24) && row_uniform(&pic, z, x0, x1, bg, 24))
            .filter_map(|(.., bg)| on_light_side(&hist, t?, luma(bg)));
        let side = sides.next().filter(|&a| (uniform_bg || (0.25..=0.75).contains(&share)) && sides.all(|b| b == a));
        plain += if uniform_bg {
            1.0
        } else if side.is_some() {
            0.5
        } else {
            0.0
        };
        let light_ground = match side {
            Some(light) => light,
            None if share > 0.6 => true,
            None if share < 0.4 => false,
            None => light_ground,
        };
        let (t, light_ground) =
            t.and_then(|t| third_tone(&pic, (x0, y0, x1, y1), &hist, t, light_ground)).map_or((t, light_ground), |(t, g)| (Some(t), g));
        if outlines && !extreme {
            // Next to a black wall everything seems to have an outline, except the letters that stand elsewhere.
            let more = strokes_in(&pic, (x0, y0, x1, y1), &hist, t, light_ground);
            let before = (ink_mask.clone(), letters.clone());
            if let Some(ink) = outlined(&pic, wide, l.h(), &mut ink_mask, &mut letters) {
                let marked = (y0..y1).flat_map(|y| y * pic.w + x0..y * pic.w + x1).filter(|&i| letters[i] && !before.1[i]).count();
                if more <= marked + marked / 3 {
                    fill_ink = Some(ink);
                    continue;
                }
                (ink_mask, letters) = before;
            }
        }
        let is_ink = |x: usize, y: usize| {
            let p = pic.at(x, y);
            t.is_some_and(|t| (luma(p) > t) != light_ground) || uniform_bg && color_dist(p, top_bg).min(color_dist(p, bot_bg)) > 48
        };
        // Strokes can stick out of the box a little. What's left of them would bleed into the filling.
        let mut out = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                if is_ink(x, y) {
                    ink_mask[y * pic.w + x] = true;
                    if x == x0 || x + 1 == x1 || y == y0 || y + 1 == y1 {
                        out.push((x, y));
                    }
                }
            }
        }
        while let Some((x, y)) = out.pop() {
            for (a, b) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if (wide.0..wide.2).contains(&a) && (wide.1..wide.3).contains(&b) && !ink_mask[b * pic.w + a] && is_ink(a, b) {
                    ink_mask[b * pic.w + a] = true;
                    out.push((a, b));
                }
            }
        }
    }
    let mut frame = vec![false; ink_mask.len()];
    lines.iter().for_each(|l| mark_frame(full, l, (ox as usize, oy as usize), pic.w, &mut frame));
    for i in (0..frame.len()).filter(|&i| frame[i]) {
        (ink_mask[i], letters[i]) = (false, false);
    }
    // The middle of each stroke gives the true letter colour. Edges are blended, and an outline is another colour,
    // so take the most common colour rather than the average. What's marked of the scenery by mistake has many colours,
    // letters have one.
    let mut bins: HashMap<[u8; 3], [u64; 4]> = HashMap::new();
    let mut strokes: Vec<[u8; 3]> = Vec::new();
    let marked = ink_mask.iter().filter(|&&b| b).count() as u64;
    for thin in [false, true] {
        for y in 1..pic.h - 1 {
            for x in 1..pic.w - 1 {
                let i = y * pic.w + x;
                let (flat, up) = (ink_mask[i - 1] && ink_mask[i + 1], ink_mask[i - pic.w] && ink_mask[i + pic.w]);
                if ink_mask[i] && if thin { flat != up } else { flat && up } {
                    let p = pic.at(x, y);
                    let b = bins.entry(p.map(|v| v / 16)).or_default();
                    (0..3).for_each(|c| b[c] += p[c] as u64);
                    b[3] += 1;
                    n += 1;
                    if thin {
                        strokes.push(p);
                    }
                }
            }
        }
        // Small letters and pixel fonts have strokes of one or two points, which have no middle.
        if n >= 24 && n * 5 > marked * 2 {
            break;
        }
    }
    let covered = ink_mask.iter().filter(|&&b| b).count() as f32 / lines.iter().map(|l| l.area()).sum::<f32>().max(1.0);
    // On one plain colour the filling is safe however dense the letters are.
    if n < 6 || covered > if fill_ink.is_some() { 0.88 } else { 0.62 + 0.26 * plain / lines.len().max(1) as f32 } {
        return None;
    }
    let mut ink = fill_ink.unwrap_or_else(|| commonest(&bins));
    if fill_ink.is_none() && strokes.len() >= 24 {
        // Many of these strokes are half background, or smeared over two rows. The few that stand out most have the true colour.
        let mut away = [0u64; 4];
        for i in (0..ink_mask.len()).filter(|&i| !ink_mask[i]) {
            (0..3).for_each(|c| away[c] += pic.px[i * 4 + c] as u64);
            away[3] += 1;
        }
        let ground = [0, 1, 2].map(|c| (away[c] / away[3].max(1)) as u8);
        // The first guess may itself be too weak, so stronger ones of the same colour count too.
        strokes.retain(|c| off_line(*c, ground, ink).min(off_line(ink, ground, *c)) < 40.0);
        strokes.sort_by_key(|&c| -color_dist(c, ground));
        strokes.truncate((strokes.len() / 8).max(6));
        if !strokes.is_empty() {
            ink = [0, 1, 2].map(|i| {
                let mut v: Vec<u8> = strokes.iter().map(|c| c[i]).collect();
                v.sort_unstable();
                v[v.len() / 2]
            });
        }
    }
    let dots = dots(&pic, if fill_ink.is_some() { &letters } else { &ink_mask }, (ox as u32, oy as u32));
    let mut hole = spread(&ink_mask, pic.w, pic.h, reach.round() as usize + fill_ink.is_some() as usize);
    hole.iter_mut().zip(&frame).for_each(|(h, f)| *h &= !f);
    let (mut out, mut ground) = cover(&pic, &hole, &vec![false; hole.len()]);
    let (top, bottom) =
        (lines.iter().map(|l| l.y0 - oy).fold(f32::MAX, f32::min) as usize, lines.iter().map(|l| l.y1 - oy).fold(0.0, f32::max) as usize);
    let mut other: Vec<bool> = (0..hole.len())
        .map(|i| {
            let (c, y) = (pic.at(i % pic.w, i / pic.w), i / pic.w);
            !hole[i] && (y < top || y > bottom) && color_dist(c, ink) < color_dist(c, ground)
        })
        .collect();
    if color_dist(ink, ground) <= 90 {
        other.fill(false);
    }
    other.iter_mut().zip(&frame).for_each(|(o, f)| *o |= f);
    if other.contains(&true) {
        other = spread(&other, pic.w, pic.h, 2);
        (out, ground) = cover(&pic, &hole, &other);
    }
    let around = around(&pic, &hole);
    Some(Patch { rect: Rect::new(ox, oy, ox + pic.w as f32, oy + pic.h as f32), pic: out, ink, ground, dots, hole, other, around })
}

/// The colour most of the counted points are close to. A colour can fall between two steps, so the ones beside count too.
fn commonest(bins: &HashMap<[u8; 3], [u64; 4]>) -> [u8; 3] {
    let mut top: Vec<(&[u8; 3], u64)> = bins.iter().map(|(k, b)| (k, b[3])).collect();
    top.sort_unstable_by_key(|&(k, n)| (std::cmp::Reverse(n), *k));
    let around = |k: &[u8; 3]| {
        let mut all = [0u64; 4];
        for n in 0..27u8 {
            let near = [n % 3, n / 3 % 3, n / 9].iter().zip(k).map(|(d, v)| (v + d).checked_sub(1)).collect::<Option<Vec<u8>>>();
            if let Some(b) = near.and_then(|v| bins.get(&[v[0], v[1], v[2]])) {
                (0..4).for_each(|i| all[i] += b[i]);
            }
        }
        all
    };
    let mut best = [0u64; 4];
    for (k, _) in top.into_iter().take(12) {
        let a = around(k);
        if a[3] > best[3] {
            best = a;
        }
    }
    [0, 1, 2].map(|i| (best[i] / best[3].max(1)) as u8)
}

/// The filling for the hole, and its average colour.
fn cover(pic: &Picture, hole: &[bool], other: &[bool]) -> (Picture, [u8; 3]) {
    // Only what's right next to the letters counts. The border of a button a little further off would leave a smudge.
    let near = spread(hole, pic.w, pic.h, 3);
    let unknown: Vec<bool> = near.iter().zip(hole).zip(other).map(|((n, h), o)| !n || *h || *o).collect();
    let filled = fill(pic, &unknown);
    let mut out = Picture::new(pic.w, pic.h);
    let soft = soften(hole, pic.w, pic.h);
    let (mut g, mut gn) = ([0u64; 3], 0u64);
    for i in 0..pic.w * pic.h {
        let a = soft[i] as u32;
        if a == 0 || other[i] && !hole[i] {
            continue;
        }
        for c in 0..3 {
            out.px[i * 4 + c] = (filled[i * 3 + c] as u32 * a / 255) as u8;
            g[c] += filled[i * 3 + c] as u64;
        }
        out.px[i * 4 + 3] = a as u8;
        gn += 1;
    }
    (out, g.map(|v| (v / gn.max(1)) as u8))
}

fn around(pic: &Picture, hole: &[bool]) -> Vec<(usize, [u8; 3])> {
    let w = pic.w;
    let edge: Vec<usize> = (w..hole.len().saturating_sub(w))
        .filter(|&i| !hole[i] && i % w > 0 && i % w < w - 1 && (hole[i - 1] || hole[i + 1] || hole[i - w] || hole[i + w]))
        .collect();
    edge.iter().step_by(edge.len().div_ceil(150).max(1)).map(|&i| (i, pic.at(i % w, i / w))).collect()
}

/// White letters with a black outline, or the other way round. Marks both, and gives the colour of the letters.
/// Looking for the pair finds them on any background, even one with the same brightness as part of the letters.
fn outlined(
    p: &Picture,
    (x0, y0, x1, y1): (usize, usize, usize, usize),
    h: f32,
    mask: &mut [bool],
    letters: &mut [bool],
) -> Option<[u8; 3]> {
    // 1 is light, -1 is dark, 0 is anything between.
    let kind = |x: usize, y: usize| {
        let v = luma(p.at(x, y));
        (v > 222) as i8 - (v < 58) as i8
    };
    let far = (h * 0.3) as usize + 1;
    let area = (x1 - x0) * (y1 - y0);
    // First a full outline, then a shadow, which falls on one side: to the right.
    for (fill, shadow) in [(1i8, false), (-1, false), (1, true), (-1, true)] {
        let (mut inside, mut total, mut edge, mut sum, mut lean) = (Vec::new(), 0usize, Vec::new(), [0u64; 3], 0i64);
        // The outline is what's right beside that colour. Dark scenery further off doesn't count.
        let mut beside = 0usize;
        for y in y0..y1 {
            // Distance to the outline colour on the left, then on the right.
            let mut left = vec![usize::MAX; x1 - x0];
            let mut counted = vec![false; x1 - x0];
            let (mut last, mut letter) = (None, None);
            for x in x0..x1 {
                let k = kind(x, y);
                if k == -fill {
                    last = Some(x);
                }
                if k == fill {
                    letter = Some(x);
                }
                if k == -fill && letter.is_some_and(|l| x - l <= far) {
                    counted[x - x0] = true;
                    beside += 1;
                }
                left[x - x0] = last.map_or(usize::MAX, |l| x - l);
            }
            (last, letter) = (None, None);
            for x in (x0..x1).rev() {
                let k = kind(x, y);
                if k == -fill {
                    last = Some(x);
                    edge.push(y * p.w + x);
                    beside += (!counted[x - x0] && letter.is_some_and(|l| l - x <= far)) as usize;
                }
                if k == fill {
                    letter = Some(x);
                    total += 1;
                    let (a, b) = (left[x - x0] <= far, last.is_some_and(|l| l - x <= far));
                    lean += b as i64 - a as i64;
                    if a && b || shadow && (a || b) {
                        inside.push(y * p.w + x);
                    }
                }
            }
        }
        // A thin outline with a soft shadow leans to neither side. Neither do plain dark letters on white, but there the
        // light colour is the ground, so it's all along the rim too.
        let even = || {
            let rim = (x0..x1).flat_map(|x| [(x, y0), (x, y1 - 1)]).filter(|&(x, y)| kind(x, y) == fill).count();
            lean.unsigned_abs() as usize * 20 < inside.len() && rim * 10 < (x1 - x0) * 2
        };
        // Most of that colour is wrapped in the other, and there's enough of both.
        if inside.len() * 25 > area
            && beside * 25 > area
            && inside.len() * 10 > total * 7
            && beside < inside.len() * 4
            && (!shadow || lean > 0 || even())
        {
            inside.iter().for_each(|&i| letters[i] = true);
            // Letters often change colour from top to bottom, so go on from the clearest part, a little at a time, while
            // the outline or shadow is still next to it.
            let is_edge = |i: usize| kind(i % p.w, i / p.w) == -fill;
            let v = |i: usize| luma([p.px[i * 4], p.px[i * 4 + 1], p.px[i * 4 + 2]]);
            let mut todo = inside.clone();
            let mut small_parts = false;
            loop {
                let Some(i) = todo.pop() else {
                    if small_parts {
                        break;
                    }
                    // Small parts low in the line, like 。, never had the clearest colour. They look like the letters beside them.
                    small_parts = true;
                    for y in y0..y1 {
                        let row = y * p.w + x0..y * p.w + x1;
                        let (sum, n) = row.clone().filter(|&i| letters[i]).fold((0, 0), |a, i| (a.0 + v(i), a.1 + 1));
                        if n * 40 < (x1 - x0) as i32 {
                            continue;
                        }
                        for i in row {
                            let close = |step: usize| (1..=far / 2 + 1).any(|d| i + d * step < p.w * p.h && is_edge(i + d * step));
                            // A long dash is so thin that its colour is half shadow.
                            let above = (1..=far / 3 + 1).any(|d| i >= d * p.w && is_edge(i - d * p.w));
                            let thin = above
                                && (1..=far / 3 + 1).any(|d| i + d * p.w < p.w * p.h && is_edge(i + d * p.w))
                                && (v(i) - sum / n).abs() < 90
                                && !is_edge(i);
                            if !letters[i] && (thin || (v(i) - sum / n).abs() < 16 && close(1) && close(p.w)) {
                                letters[i] = true;
                                todo.push(i);
                            }
                        }
                    }
                    continue;
                };
                for j in [i - 1, i + 1, i.wrapping_sub(p.w), i + p.w] {
                    let (x, y) = (j % p.w, j / p.w);
                    if x <= x0 || x + 1 >= x1 || y < y0 || y >= y1 || letters[j] || is_edge(j) || (v(i) - v(j)).abs() > 14 {
                        continue;
                    }
                    let right = (1..=far).any(|d| x + d < p.w && is_edge(j + d));
                    let left = (1..=far).any(|d| x >= d && is_edge(j - d));
                    // Long flat strokes have it above and below instead.
                    let down = (1..=far).any(|d| y + d < p.h && is_edge(j + d * p.w));
                    let up = (1..=far).any(|d| y >= d && is_edge(j - d * p.w));
                    if right && (shadow || left) || down && (shadow || up) {
                        letters[j] = true;
                        todo.push(j);
                    }
                }
            }
            (y0 * p.w..y1 * p.w).for_each(|i| mask[i] |= letters[i]);
            let near = (far / 2).max(3);
            for i in edge {
                // Only right next to a letter. The rest is background that happens to be as dark.
                let (x, y) = (i % p.w, i / p.w);
                mask[i] |= (i - near.min(x)..=i + near.min(p.w - 1 - x)).any(|j| letters[j])
                    || (1..=near.min(y)).any(|d| letters[i - d * p.w])
                    || (1..=near).any(|d| y + d < p.h && letters[i + d * p.w]);
            }
            // The rest of the outline or shadow and its soft edge. A dim background isn't part of it, so compare with that.
            let mut rest: Vec<i32> =
                (y0..y1).flat_map(|y| (x0..x1).step_by(3).map(move |x| y * p.w + x)).filter(|&i| !mask[i]).map(v).collect();
            rest.sort_unstable();
            let ground = rest.get(rest.len() / 2).copied().unwrap_or(128);
            let (dark, light) = (105.min(ground - 14), 175.max(ground + 14));
            for _ in 0..(h * 0.15) as usize + 1 {
                let was: Vec<usize> = (y0 * p.w..y1 * p.w).filter(|&i| mask[i] && !letters[i]).collect();
                for i in was {
                    for j in [i - 1, i + 1, i - p.w, i + p.w] {
                        let (x, y) = (j % p.w, j / p.w);
                        mask[j] |= x >= x0 && x < x1 && y >= y0 && y < y1 && if fill > 0 { v(j) < dark } else { v(j) > light };
                    }
                }
            }
            inside.iter().for_each(|i| (0..3).for_each(|c| sum[c] += p.px[i * 4 + c] as u64));
            return Some(sum.map(|v| (v / inside.len() as u64) as u8));
        }
    }
    None
}

fn dots(pic: &Picture, ink: &[bool], (ox, oy): (u32, u32)) -> Vec<Dot> {
    let (w, h) = (pic.w, pic.h);
    let mut core: Vec<(usize, usize)> = Vec::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if ink[i] && ink[i - 1] && ink[i + 1] && ink[i - w] && ink[i + w] {
                core.push((x, y));
            }
        }
    }
    let near = |x: usize, y: usize| {
        (2..14).find_map(|d| {
            [(x + d, y), (x.wrapping_sub(d), y), (x, y + d), (x, y.wrapping_sub(d))]
                .into_iter()
                .find(|&(a, b)| a < w && b < h && !ink[b * w + a])
        })
    };
    if core.len() < 60 {
        // Small letters have strokes of one or two points, so none of them is inside. Take the middle of the strokes.
        core.clear();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let i = y * w + x;
                let (flat, up) = (ink[i - 1] && ink[i + 1], ink[i - w] && ink[i + w]);
                if !ink[i] || !flat && !up {
                    continue;
                }
                let Some(o) = near(x, y) else { continue };
                let from = |x: usize, y: usize| color_dist(pic.at(x, y), pic.at(o.0, o.1));
                let me = from(x, y);
                if me >= 60 && (flat && me >= from(x, y - 1) && me >= from(x, y + 1) || up && me >= from(x - 1, y) && me >= from(x + 1, y))
                {
                    core.push((x, y));
                }
            }
        }
    }
    let step = core.len().div_ceil(300).max(1);
    core.into_iter()
        .step_by(step)
        .filter_map(|(x, y)| {
            near(x, y).map(|o| Dot {
                at: (x as u32 + ox, y as u32 + oy),
                ink: pic.at(x, y),
                out: (o.0 as u32 + ox, o.1 as u32 + oy),
                ground: pic.at(o.0, o.1),
            })
        })
        .collect()
}

/// Is this letter colour really another one than `ink`? The edges of thin letters are a mix with the background, which
/// makes them paler, but still the same colour.
/// Pale yellow and pale blue are close to white, but still colours. A shade of `ink` points the same way from the background.
fn other_colour(c: [u8; 3], ink: [u8; 3], ground: [u8; 3]) -> bool {
    if color_dist(c, ink) < 60 {
        return false;
    }
    let v = |a: [u8; 3]| [0, 1, 2].map(|i| a[i] as f32 - ground[i] as f32);
    let (a, b) = (v(c), v(ink));
    let long = |x: [f32; 3]| (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
    let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (long(a) * long(b)).max(1.0);
    long(a) > 60.0 && cos < 0.97
}

/// Words in another colour than the rest of their line: where, and which colour. Only when it's clear.
pub fn highlights(patch: &Patch, lines: &[Rect]) -> Vec<(Rect, [u8; 3])> {
    let mut all = Vec::new();
    for l in lines {
        let h = l.h();
        let mut v: Vec<(f32, bool, [u8; 3])> = patch
            .dots
            .iter()
            .filter(|d| inside_line(d, l))
            .map(|d| (d.at.0 as f32, other_colour(d.ink, patch.ink, d.ground), d.ink))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut runs: Vec<Vec<(f32, bool, [u8; 3])>> = Vec::new();
        let mut before: Option<f32> = None;
        for d in v.iter().filter(|d| d.1) {
            // A letter of the usual colour in between ends it.
            let between = before.map_or(0, |b| v.iter().filter(|o| !o.1 && o.0 > b && o.0 < d.0).count());
            match runs.last_mut() {
                Some(r) if between <= 1 && before.is_some_and(|b| d.0 - b < 1.3 * h) => r.push(*d),
                _ => runs.push(vec![*d]),
            }
            before = Some(d.0);
        }
        let mut good = Vec::new();
        for r in runs {
            let (x0, x1) = (r[0].0, r[r.len() - 1].0);
            let mixed = v.iter().filter(|o| !o.1 && o.0 >= x0 && o.0 <= x1).count();
            let mut c = [0u32; 3];
            r.iter().for_each(|d| (0..3).for_each(|i| c[i] += d.2[i] as u32));
            let c = c.map(|s| (s / r.len() as u32) as u8);
            let alike = r.iter().filter(|d| color_dist(d.2, c) < 70).count();
            if r.len() >= 4 && x1 - x0 > 0.5 * h && mixed * 5 <= r.len() && alike * 4 >= r.len() * 3 {
                good.push((Rect::new((x0 - 0.12 * h).max(l.x0), l.y0, (x1 + 0.12 * h).min(l.x1), l.y1), c));
            }
        }
        // Gradients and shines have other colours all over the line.
        let covered: f32 = good.iter().map(|g| g.0.w()).sum();
        let loose = v.iter().filter(|d| d.1 && !good.iter().any(|g| g.0.x0 <= d.0 && d.0 <= g.0.x1)).count();
        if good.len() <= 3 && covered < 0.75 * l.w() && loose * 8 <= v.len() {
            all.extend(good);
        }
    }
    all
}

fn inside_line(d: &Dot, l: &Rect) -> bool {
    let (x, y) = (d.at.0 as f32, d.at.1 as f32);
    x >= l.x0 && x <= l.x1 && y >= l.y0 && y <= l.y1
}

fn color_dist(a: [u8; 3], b: [u8; 3]) -> i32 {
    (a[0] as i32 - b[0] as i32).abs().max((a[1] as i32 - b[1] as i32).abs()).max((a[2] as i32 - b[2] as i32).abs())
}

fn median_row(p: &Picture, y: usize, x0: usize, x1: usize) -> [u8; 3] {
    let n = x1.saturating_sub(x0);
    if n == 0 || y >= p.h {
        return [0; 3];
    }
    let mut out = [0u8; 3];
    for c in 0..3 {
        let mut v: Vec<u8> = (x0..x1).map(|x| p.at(x, y)[c]).collect();
        v.sort_unstable();
        out[c] = v[v.len() / 2];
    }
    out
}

fn row_uniform(p: &Picture, y: usize, x0: usize, x1: usize, bg: [u8; 3], tol: i32) -> bool {
    let n = x1.saturating_sub(x0);
    if n == 0 || y >= p.h {
        return false;
    }
    let ok = (x0..x1).filter(|&x| color_dist(p.at(x, y), bg) <= tol).count();
    ok * 5 >= n * 4
}

/// On a uniform button background, extend a short box across neighbouring glyphs even if they use a different colour.
fn stretch_on_ground(p: &Picture, r: &Rect, others: &[Rect]) -> Rect {
    let h = r.h();
    if h < 10.0 || r.w() < 6.0 || p.w < 8 || p.h < 8 {
        return *r;
    }
    let pad = ((h * 0.12).round() as usize).clamp(3, 6);
    let y_top = (r.y0.floor().max(0.0) as usize).saturating_sub(pad);
    let y_bot = ((r.y1.ceil() as usize) + pad).min(p.h - 1);
    let x0 = (r.x0.max(0.0) as usize).min(p.w - 1);
    let x1 = (r.x1.ceil() as usize).min(p.w);
    let top_bg = median_row(p, y_top, x0, x1);
    let bot_bg = median_row(p, y_bot, x0, x1);
    if !row_uniform(p, y_top, x0, x1, top_bg, 24) || !row_uniform(p, y_bot, x0, x1, bot_bg, 24) || color_dist(top_bg, bot_bg) > 40 {
        return *r;
    }
    let (y_in0, y_in1) = (r.y0.max(0.0) as usize, (r.y1.ceil() as usize).min(p.h));
    let limit = (3.0 * h) as i32;
    let walk = |from: i32, step: i32| {
        let wall = others.iter().filter(|o| o.y0 < r.y1 - 0.3 * h && o.y1 > r.y0 + 0.3 * h);
        let wall = if step > 0 {
            wall.filter(|o| o.x0 > r.x1 - 2.0).map(|o| o.x0).fold(p.w as f32, f32::min)
        } else {
            wall.filter(|o| o.x1 < r.x0 + 2.0).map(|o| o.x1).fold(0.0, f32::max)
        };
        let (mut x, mut end, mut empty, mut solid, mut steps) = (from, from, 0.0, 0.0, 0);
        while x >= 0 && x < p.w as i32 && steps < limit && (if step > 0 { (x as f32) < wall - 2.0 } else { x as f32 > wall + 2.0 }) {
            let ux = x as usize;
            if color_dist(p.at(ux, y_top), top_bg) > 28 && color_dist(p.at(ux, y_bot), bot_bg) > 28 {
                break;
            }
            let k = (y_in0..y_in1)
                .filter(|&y| {
                    let q = p.at(ux, y);
                    color_dist(q, top_bg).min(color_dist(q, bot_bg)) > 48
                })
                .count();
            let (some, full) = (k >= 2, k as f32 > 0.85 * h);
            if some {
                end = x;
                empty = 0.0
            } else {
                empty += 1.0
            }
            solid = if full { solid + 1.0 } else { 0.0 };
            if empty > 0.55 * h || solid > 0.35 * h {
                break;
            }
            x += step;
            steps += 1;
        }
        if solid > 0.35 * h {
            from
        } else {
            end
        }
    };
    let nx0 = walk(r.x0 as i32 - 1, -1) as f32;
    let nx1 = walk(r.x1.ceil() as i32, 1) as f32;
    Rect::new(
        if nx0 < r.x0 - 1.0 { (nx0 - 1.0).max(0.0) } else { r.x0 },
        r.y0,
        if nx1 > r.x1 + 1.0 { (nx1 + 1.0).min(p.w as f32) } else { r.x1 },
        r.y1,
    )
}

/// How far a colour is from every mix of `a` and `b`. The soft edges of letters are such mixes, a coloured picture isn't.
fn off_line(c: [u8; 3], a: [u8; 3], b: [u8; 3]) -> f32 {
    let v = |x: [u8; 3]| [0, 1, 2].map(|i| x[i] as f32);
    let (c, a, b) = (v(c), v(a), v(b));
    let d = [0, 1, 2].map(|i| b[i] - a[i]);
    let long = d.iter().map(|x| x * x).sum::<f32>().max(1.0);
    let k = ((0..3).map(|i| (c[i] - a[i]) * d[i]).sum::<f32>() / long).clamp(0.0, 1.0);
    (0..3).map(|i| (c[i] - a[i] - k * d[i]).powi(2)).sum::<f32>().sqrt()
}

/// Items and skills in a menu often have a small coloured picture in front, which would be read as a letter. Gives where
/// the text starts after it.
pub fn after_icon(p: &Picture, r: &Rect) -> Option<f32> {
    let h = r.h();
    if h < 10.0 || r.w() < 2.2 * h {
        return None;
    }
    let text = Rect::new(r.x0 + 1.45 * h, r.y0, r.x1, r.y1);
    let t = tone(p, &text)?;
    let (y0, y1) = (r.y0.max(0.0) as usize, (r.y1 as usize).min(p.h));
    let odd = |x: usize| (y0..y1).filter(|&y| off_line(p.at(x, y), t.rest, t.ink) > 45.0).count();
    let share = |a: f32, b: f32| {
        let (a, b) = (a.max(0.0) as usize, (b.max(0.0) as usize).min(p.w));
        (a..b).map(odd).sum::<usize>() as f32 / ((b.saturating_sub(a)) * (y1 - y0)).max(1) as f32
    };
    let first = share(r.x0, r.x0 + 1.1 * h);
    if share(text.x0, text.x1) > 0.06 || first < 0.3 {
        return None;
    }
    // A single letter in another colour has one colour of its own, and leaves most of its square empty.
    let from = r.x0.max(0.0) as usize;
    let to = ((r.x0 + 1.45 * h) as usize).min(p.w);
    let mut own: Vec<[u8; 3]> = (from..to)
        .flat_map(|x| (y0..y1).map(move |y| (x, y)))
        .map(|(x, y)| p.at(x, y))
        .filter(|&c| off_line(c, t.rest, t.ink) > 45.0)
        .collect();
    own.sort_by(|a, b| off_line(*b, t.rest, t.ink).total_cmp(&off_line(*a, t.rest, t.ink)));
    let strong = own[own.len() / 10];
    if first < 0.42 && own.iter().filter(|&&c| off_line(c, t.rest, strong) > 40.0).count() * 4 < own.len() {
        return None;
    }
    let end = (from..to).rev().find(|&x| odd(x) >= 2)?;
    // The text starts with its first letter. What's in between belongs to the picture.
    let letter = |x: usize| {
        (y0..y1)
            .filter(|&y| {
                let c = p.at(x, y);
                color_dist(c, t.ink) < color_dist(c, t.rest)
            })
            .count()
            >= 2
    };
    let start = (end + 2..(end + 2 + h as usize).min(p.w)).find(|&x| letter(x)).unwrap_or(end + 2);
    Some((start as f32 - 1.5).max(end as f32 + 1.0))
}

/// The solid triangle of ◀ Back or ▶ Start isn't a letter. Gives where the text starts after it.
pub fn after_arrow(p: &Picture, r: &Rect) -> Option<f32> {
    let h = r.h();
    if h < 10.0 || r.w() < 1.5 * h {
        return None;
    }
    let t = tone(p, r)?;
    let (mut y0, mut y1) = (r.y0.max(0.0) as usize, (r.y1 as usize).min(p.h));
    let ink = |x: usize, y: usize| {
        let c = p.at(x, y);
        color_dist(c, t.ink) < color_dist(c, t.rest)
    };
    let some = |x: usize| (y0..y1).any(|y| ink(x, y));
    let from = (r.x0.max(0.0) as usize..((r.x0 + 0.5 * h) as usize).min(p.w)).find(|&x| some(x))?;
    let to = (from..((from as f32 + h) as usize).min(p.w)).find(|&x| !some(x))?;
    let start = (to..((to as f32 + 0.8 * h) as usize).min(p.w)).find(|&x| some(x))?;
    let wide = to - from;
    // It's often taller than the letters.
    let most = (0.4 * h) as usize;
    let row = |y: usize| (from..to).any(|x| ink(x, y));
    y0 -= (1..=most.min(y0)).take_while(|d| row(y0 - d)).count();
    y1 += (0..most).take_while(|d| y1 + d < p.h && row(y1 + d)).count();
    // Every row has one stroke, and all of them end (or start) at the same upright edge.
    let mut rows = Vec::new();
    for y in y0..y1 {
        let on: Vec<usize> = (from..to).filter(|&x| ink(x, y)).collect();
        if let (Some(&a), Some(&b)) = (on.first(), on.last()) {
            if b - a + 1 != on.len() {
                return None;
            }
            rows.push((a, b));
        }
    }
    let n = rows.len();
    let flat = rows.iter().filter(|q| q.1 + 2 >= to).count().max(rows.iter().filter(|q| q.0 <= from + 1).count());
    let longest = rows.iter().enumerate().max_by_key(|(i, q)| (q.1 - q.0, usize::MAX - i.abs_diff(n / 2)))?.0;
    let fill = rows.iter().map(|q| q.1 - q.0 + 1).sum::<usize>() as f32 / (n * wide) as f32;
    let arrow = wide as f32 > 0.2 * h
        && n as f32 > 0.4 * h
        && flat * 10 >= n * 9
        && (0.4..0.68).contains(&fill)
        && (n / 4..=n * 3 / 4).contains(&longest);
    arrow.then_some((start as f32 - 1.5).max(to as f32))
}

/// Two columns of a menu can be found as one line: a name, and what the person is. They're two when there's a clear gap,
/// and other text starts right where the second one does.
pub fn split_columns(p: &Picture, r: &Rect, others: &[Rect]) -> Option<(Rect, Rect)> {
    let h = r.h();
    let edges = others
        .iter()
        .filter(|o| {
            *o != r
                && (0.65..1.5).contains(&(o.h() / h))
                && (o.y0 - r.y1).max(r.y0 - o.y1) < 10.0 * h
                && (o.y0 > r.y1 - 0.4 * h || o.y1 < r.y0 + 0.4 * h)
        })
        .map(|o| o.x0);
    let edges: Vec<f32> = edges.filter(|x| *x > r.x0 + 1.5 * h && *x < r.x1 - 0.8 * h).collect();
    if edges.is_empty() {
        return None;
    }
    let t = tone(p, r)?;
    let (y0, y1) = (r.y0.max(0.0) as usize, (r.y1 as usize).min(p.h));
    let empty = |x: usize| {
        (y0..y1).all(|y| {
            let c = p.at(x, y);
            color_dist(c, t.rest) * 2 < color_dist(c, t.ink)
        })
    };
    edges.into_iter().find_map(|e| {
        let from = (e as i32 - (0.35 * h) as i32..=e as i32 + (0.25 * h) as i32)
            .rev()
            .find(|&x| x > 0 && (x as usize) < p.w && empty(x as usize))? as usize;
        let start = (0..=from).rev().take_while(|&x| empty(x)).last()?;
        ((from - start) as f32 >= 0.5 * h && start as f32 > r.x0 + h)
            .then(|| (Rect::new(r.x0, r.y0, start as f32, r.y1), Rect::new(from as f32 - 1.0, r.y0, r.x1, r.y1)))
    })
}

/// A part of the picture that isn't background, seen as a shape: where it is, and what it covers with its holes filled.
struct Shape {
    at: Rect,
    /// 12 by 12 cells, true where it covers more than half.
    cells: [bool; 144],
    /// Only a line around something empty, like ☆.
    hollow: bool,
    /// Filled or a clean outline, and thick like no letter is.
    plain: bool,
    /// The thickest place, as a part of its size.
    thick: f32,
    /// How much of it is drawn, from 0 to 1, and in which colour.
    drawn: f32,
    colour: [u8; 3],
}

/// The shapes in a strip that could be a symbol: one piece, about as wide as high.
fn symbols(p: &Picture, strip: &Rect, h: f32, ground: [u8; 3], ink: [u8; 3]) -> Vec<Shape> {
    let c = p.crop(strip);
    let far = (color_dist(ink, ground) / 3).max(24);
    let full: Vec<bool> = c.px.chunks_exact(4).map(|q| color_dist([q[0], q[1], q[2]], ground) > far).collect();
    let mut seen = vec![false; full.len()];
    let mut out = Vec::new();
    for s in 0..full.len() {
        if !full[s] || seen[s] {
            continue;
        }
        let (mut piece, mut k) = (vec![s], 0);
        seen[s] = true;
        while k < piece.len() {
            let (x, y) = (piece[k] % c.w, piece[k] / c.w);
            k += 1;
            for b in y.saturating_sub(1)..(y + 2).min(c.h) {
                for a in x.saturating_sub(1)..(x + 2).min(c.w) {
                    let i = b * c.w + a;
                    if full[i] && !seen[i] {
                        seen[i] = true;
                        piece.push(i);
                    }
                }
            }
        }
        let (x0, x1) = piece.iter().fold((c.w, 0), |v, i| (v.0.min(i % c.w), v.1.max(i % c.w)));
        let (y0, y1) = (piece[0] / c.w, piece.iter().map(|i| i / c.w).max().unwrap_or(0));
        let (w, high) = (x1 - x0 + 1, y1 - y0 + 1);
        let (fw, fh) = (w as f32, high as f32);
        if fh < 0.35 * h || fh > 1.25 * h || fw < 0.45 * fh || fw > 1.8 * fh || w < 6 || high < 6 {
            continue;
        }
        // The piece with an empty border around it. 0 is empty, 1 its own, 2 outside, 3 and more its holes.
        let (gw, gh) = (w + 2, high + 2);
        let mut g = vec![0u8; gw * gh];
        piece.iter().for_each(|i| g[(i / c.w - y0 + 1) * gw + i % c.w - x0 + 1] = 1);
        fill_space(&mut g, gw, 0, 2);
        let mut holes: Vec<usize> = Vec::new();
        while let Some(i) = g.iter().position(|v| *v == 0) {
            holes.push(fill_space(&mut g, gw, i, 3));
        }
        let covered = g.iter().filter(|v| **v != 2).count();
        // How far each covered place is from the outside, in steps along and across.
        let mut deep: Vec<u16> = g.iter().map(|v| if *v == 2 { 0 } else { u16::MAX / 2 }).collect();
        for i in gw + 1..g.len() - gw - 1 {
            if deep[i] > 0 {
                deep[i] = deep[i].min(deep[i - 1] + 1).min(deep[i - gw] + 1).min(deep[i - gw - 1] + 1).min(deep[i - gw + 1] + 1);
            }
        }
        for i in (gw + 1..g.len() - gw - 1).rev() {
            if deep[i] > 0 {
                deep[i] = deep[i].min(deep[i + 1] + 1).min(deep[i + gw] + 1).min(deep[i + gw + 1] + 1).min(deep[i + gw - 1] + 1);
            }
        }
        let thick = 2.0 * deep.iter().copied().max().unwrap_or(0) as f32;
        let empty: usize = holes.iter().sum();
        let line = (0..g.len()).filter(|&i| g[i] == 1).map(|i| deep[i]).max().unwrap_or(0) as f32;
        let hollow = empty as f32 > 0.25 * covered as f32;
        let one_hole = holes.iter().filter(|n| **n as f32 > 0.03 * covered as f32).count() == 1;
        let mut sum = [0usize; 3];
        piece.iter().for_each(|i| (0..3).for_each(|k| sum[k] += c.px[i * 4 + k] as usize));
        let colour = sum.map(|s| (s / piece.len()) as u8);
        let cells: [bool; 144] = std::array::from_fn(|n| {
            let (a, b) = (1 + (2 * (n % 12) + 1) * w / 24, 1 + (2 * (n / 12) + 1) * high / 24);
            g[b * gw + a] != 2
        });
        // Stars are thinner than hearts or squares, but the same on both sides.
        let odd = (0..144).filter(|&n| cells[n] != cells[n / 12 * 12 + 11 - n % 12]).count();
        let clean = if hollow { one_hole && line <= 0.25 * fh } else { empty as f32 <= 0.08 * covered as f32 };
        let part = thick / fh.min(fw);
        let plain = clean && (part >= 0.5 || (part >= 0.36 && odd <= 10));
        out.push(Shape {
            at: Rect::new(
                strip.x0.floor() + x0 as f32,
                strip.y0.floor() + y0 as f32,
                strip.x0.floor() + x1 as f32 + 1.0,
                strip.y0.floor() + y1 as f32 + 1.0,
            ),
            cells,
            hollow,
            plain,
            thick: part,
            drawn: piece.len() as f32 / covered as f32,
            colour,
        });
    }
    out.sort_by(|a, b| a.at.x0.total_cmp(&b.at.x0));
    out
}

/// Marks everything empty that hangs together with `from`, and counts it.
fn fill_space(g: &mut [u8], w: usize, from: usize, mark: u8) -> usize {
    let (mut todo, mut n) = (vec![from], 0);
    g[from] = mark;
    while let Some(i) = todo.pop() {
        n += 1;
        let x = i % w;
        for j in [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), i.checked_sub(w), Some(i + w)].into_iter().flatten() {
            if g.get(j) == Some(&0) {
                g[j] = mark;
                todo.push(j);
            }
        }
    }
    n
}

/// A rating behind a word, like 甘さ★★☆☆☆: one shape again and again at even distances, whatever it is. Readers miscount
/// them, and the game's own picture is right. Gives the words without them, and where the symbols are.
pub fn ratings(p: &Picture, r: &Rect) -> (Vec<Rect>, Vec<Rect>) {
    let (h, whole) = (r.h(), (vec![*r], vec![]));
    if h < 10.0 || r.w() > 40.0 * h {
        return whole;
    }
    let Some(t) = tone(p, r) else { return whole };
    // The finder often stops before the symbols, and following the letters would run into them.
    let strip = Rect::new(r.x0, r.y0 - 0.15 * h, r.x1 + 12.0 * h, r.y1 + 0.15 * h).grow(0.0, 0.0, p.w, p.h);
    let v = symbols(p, &strip, h, t.rest, t.ink);
    let mid = |s: &Shape| ((s.at.x0 + s.at.x1) / 2.0, (s.at.y0 + s.at.y1) / 2.0);
    let same = |a: &Shape, b: &Shape| {
        let size = (a.at.w() - b.at.w()).abs().max((a.at.h() - b.at.h()).abs()) <= (0.14 * a.at.h()).max(2.0);
        let (both, any) = a.cells.iter().zip(&b.cells).fold((0, 0), |n, (x, y)| (n.0 + (*x && *y) as i32, n.1 + (*x || *y) as i32));
        size && (mid(a).1 - mid(b).1).abs() <= (0.08 * h).max(1.5) && both * 5 >= any * 4
    };
    let (mut words, mut marks, mut from, mut i) = (Vec::new(), Vec::new(), r.x0, 0);
    while i + 2 < v.len() {
        let step = mid(&v[i + 1]).0 - mid(&v[i]).0;
        let n = 1
            + (i + 1..v.len())
                .take_while(|&k| same(&v[i], &v[k]) && (mid(&v[k]).0 - mid(&v[k - 1]).0 - step).abs() <= (0.08 * h).max(2.0))
                .count();
        let run = &v[i..i + n];
        // The same outline, but some full and some empty or dim: letters never do that. Without it they must look like no
        // letter, and there must be four if they're only outlines, since 000 and 〇〇〇 are text.
        let mixed = run.iter().any(|s| (s.drawn - run[0].drawn).abs() > 0.25 || color_dist(s.colour, run[0].colour) > 60);
        let outlines = run.iter().all(|s| s.hollow);
        let sure = n >= 3
            && ((mixed && run.iter().all(|s| s.thick >= 0.3))
                || (run.iter().all(|s| s.plain) && (!outlines || (n >= 4 && run[0].at.w() > 0.85 * run[0].at.h()))));
        let (a, b) = (run[0].at.x0, run[n - 1].at.x1);
        // Behind a word, not in a sentence, and not far from it.
        if sure && step < 2.5 * h && a - from > 0.6 * h && a - from < 9.0 * h && a < r.x1 + 1.6 * h {
            let gap = |x: usize| {
                (strip.y0 as usize..(strip.y1 as usize).min(p.h)).all(|y| color_dist(p.at(x, y), t.rest) * 3 <= color_dist(t.ink, t.rest))
            };
            let end = (from as usize..(a as usize).min(p.w)).rev().find(|&x| !gap(x)).map_or(a, |x| x as f32 + 1.0);
            words.push(Rect::new(from, r.y0, (end + 1.0).min((end + a) / 2.0).min(r.x1), r.y1));
            marks.push(Rect::new(a, run[0].at.y0, b, run[0].at.y1));
            // More text behind them starts a new word.
            from = (b as usize..(r.x1.max(b) as usize).min(p.w)).find(|&x| !gap(x)).map_or(r.x1, |x| x as f32 - 1.0).max(b);
        }
        i += n.max(1);
    }
    if marks.is_empty() {
        return whole;
    }
    if r.x1 - from > 0.5 * h {
        words.push(Rect::new(from, r.y0, r.x1, r.y1));
    }
    (words, marks)
}

/// Two texts side by side with little space between them: every row is found as one line. An empty strip at the same place in
/// each of them is the space between two columns. In a single text, spaces and full stops don't stand below each other, and
/// some row would run through. One row alone can't tell, so it stays whole.
pub fn part_columns(p: &Picture, rows: &[Rect]) -> Vec<Vec<Rect>> {
    let like = |a: &Rect, b: &Rect| (0.75..1.33).contains(&(a.h() / b.h())) && a.x0 < b.x1 && b.x0 < a.x1;
    let below = |a: &Rect, b: &Rect| (0.5 * a.h()..2.2 * a.h()).contains(&(b.y0 - a.y0));
    let gaps: Vec<Vec<(f32, f32)>> = rows
        .iter()
        .map(|r| {
            let h = r.h();
            if r.w() < 4.0 * h || !rows.iter().any(|o| like(r, o) && (below(r, o) || below(o, r))) {
                return vec![];
            }
            let Some(t) = tone(p, r) else { return vec![] };
            let (y0, y1) = (r.y0.max(0.0) as usize, (r.y1 as usize).min(p.h));
            let empty = |x: usize| {
                (y0..y1).all(|y| {
                    let c = p.at(x, y);
                    color_dist(c, t.rest) * 2 < color_dist(c, t.ink)
                })
            };
            let (mut v, mut start) = (vec![], None);
            for x in (r.x0 + 1.5 * h) as usize..((r.x1 - 0.8 * h).max(0.0) as usize).min(p.w) {
                match (empty(x), start) {
                    (true, None) => start = Some(x),
                    (false, Some(s)) => {
                        if (x - s) as f32 >= 0.45 * h {
                            v.push((s as f32, x as f32));
                        }
                        start = None;
                    }
                    _ => {}
                }
            }
            v
        })
        .collect();
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            let h = r.h();
            let mut cuts = Vec::new();
            for &(a, b) in &gaps[i] {
                // The rows of the same block, from one to the next.
                let mut block = vec![i];
                let mut k = 0;
                while k < block.len() {
                    let q = &rows[block[k]];
                    let more: Vec<usize> = (0..rows.len())
                        .filter(|j| !block.contains(j) && like(q, &rows[*j]) && (below(q, &rows[*j]) || below(&rows[*j], q)))
                        .collect();
                    block.extend(more);
                    k += 1;
                }
                let across: Vec<usize> = block.into_iter().filter(|&j| rows[j].x0 < a - 0.5 * h && rows[j].x1 > b + 0.5 * h).collect();
                let common = across
                    .iter()
                    .map(|&j| gaps[j].iter().filter(|g| (g.1 - b).abs() < 0.25 * h).map(|g| g.1.min(b) - g.0.max(a)).fold(0.0, f32::max))
                    .fold(b - a, f32::min);
                if across.len() >= 3 && common >= 0.4 * h || across.len() == 2 && common >= 0.95 * h {
                    cuts.push((a, b));
                }
            }
            let (mut out, mut x0) = (Vec::new(), r.x0);
            for (a, b) in cuts {
                out.push(Rect::new(x0, r.y0, a, r.y1));
                x0 = b - 1.0;
            }
            out.push(Rect::new(x0, r.y0, r.x1, r.y1));
            out
        })
        .collect()
}

/// The thin lines of a frame that run close by a line of text, like the one around the chosen word of a menu. They're
/// longer than any stroke, so they aren't part of the letters. Marks them in `out`, a map of the `w` wide part at `ox`, `oy`.
fn mark_frame(p: &Picture, l: &Rect, (ox, oy): (usize, usize), w: usize, out: &mut [bool]) {
    let h = l.h();
    let near = (0.35 * h) as i32 + 1;
    let high = (out.len() / w) as i32;
    // `flat` lines run along the text, the others stand beside it.
    for flat in [true, false] {
        let at = |a: i32, b: i32| {
            let (x, y) = if flat { (a, b) } else { (b, a) };
            (x >= 0 && y >= 0 && (x as usize) < p.w && (y as usize) < p.h).then(|| p.at(x as usize, y as usize))
        };
        let (from, to, first, last) = if flat { (l.x0, l.x1, l.y0, l.y1) } else { (l.y0, l.y1, l.x0, l.x1) };
        let (from, to, first, last) = (from as i32, to as i32, first as i32, last as i32);
        let least = if flat { 2.5 * h } else { 1.25 * h };
        let into = (0.15 * h) as i32;
        for b in (first - near..=first + into).chain(last - into..=last + near) {
            let mut a = from - near;
            while a <= to + near {
                let Some(c) = at(a, b) else {
                    a += 1;
                    continue;
                };
                let same = |x: i32| at(x, b).is_some_and(|q| color_dist(q, c) <= 40);
                let start = (1..(3.0 * h) as i32).take_while(|d| same(a - d)).count() as i32;
                let end = (1..(p.w.max(p.h)) as i32).take_while(|d| same(a + d)).count() as i32;
                let n = start + end + 1;
                let alone = |side: i32| {
                    (a - start..=a + end).step_by(2).filter(|&x| at(x, b + side).is_none_or(|q| color_dist(q, c) > 60)).count() as f32
                        > 0.35 * n as f32
                };
                if n as f32 >= least && alone(-3) && alone(3) {
                    for x in a - start..=a + end {
                        let (x, y) = if flat { (x, b) } else { (b, x) };
                        let (x, y) = (x - ox as i32, y - oy as i32);
                        if x >= 0 && y >= 0 && x < w as i32 && y < high {
                            out[y as usize * w + x as usize] = true;
                        }
                    }
                }
                a += end + 1;
            }
        }
    }
}

/// Trim a trailing waiting-for-click arrow/page icon from the end of a line box so the erase patch keeps it visible.
pub fn trim_trailing_icon(p: &Picture, r: &Rect, forced: bool) -> Rect {
    let h = r.h();
    if r.w() <= 2.2 * h || h < 10.0 {
        return *r;
    }
    let c = p.crop(r);
    if c.w < 12 || c.h < 10 {
        return *r;
    }
    let mut hist = [0u32; 256];
    c.px.chunks_exact(4).for_each(|q| hist[luma([q[0], q[1], q[2]]).clamp(0, 255) as usize] += 1);
    let Some(t) = split_point(&hist) else { return *r };
    let light_ground = {
        let (mut above, mut edge) = (0usize, 0usize);
        for x in 0..c.w {
            for y in [0, c.h - 1] {
                above += (luma(c.at(x, y)) > t) as usize;
                edge += 1;
            }
        }
        above * 2 > edge
    };
    let mut cols = Vec::with_capacity(c.w);
    for x in 0..c.w {
        let (mut cnt, mut min_y, mut max_y) = (0usize, c.h, 0usize);
        for y in 0..c.h {
            if (luma(c.at(x, y)) > t) != light_ground {
                cnt += 1;
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
        cols.push((cnt, min_y, max_y));
    }
    let mut x = c.w;
    while x > 0 && cols[x - 1].0 < 2 {
        x -= 1;
    }
    if x == 0 {
        return *r;
    }
    let g1 = x - 1;
    let (mut g0, mut min_y, mut max_y, mut blank) = (g1, c.h, 0usize, 0usize);
    while x > 0 {
        x -= 1;
        let (cnt, my0, my1) = cols[x];
        if cnt > 0 {
            g0 = x;
            min_y = min_y.min(my0);
            max_y = max_y.max(my1);
            blank = 0;
        } else {
            blank += 1;
            if blank >= 2 {
                break;
            }
        }
    }
    let mut prev_x = None;
    for px in (0..g0).rev() {
        if cols[px].0 >= 2 {
            prev_x = Some(px);
            break;
        }
    }
    let Some(prev_x) = prev_x else { return *r };
    let gw = (g1 - g0 + 1) as f32;
    let gh = (max_y.saturating_sub(min_y) + 1) as f32;
    let gap = (g0 as i32 - prev_x as i32 - 1).max(0) as f32;
    let mid_x = g0 + (g1 - g0).div_ceil(2).max(1);
    let mid_y = min_y + (max_y - min_y).div_ceil(2).max(1);
    let (mut ul_ink, mut ul_total) = (0usize, 0usize);
    for y in min_y..mid_y {
        for x in g0..mid_x {
            ul_total += 1;
            if (luma(c.at(x, y)) > t) != light_ground {
                ul_ink += 1;
            }
        }
    }
    let ul_fill = if ul_total == 0 { 0.0 } else { ul_ink as f32 / ul_total as f32 };
    let is_icon = if forced {
        gw >= 0.35 * h && gw <= 1.15 * h && gh >= 0.38 * h && gap >= 0.22 * h
    } else {
        gw >= 0.55 * h && gw <= 1.15 * h && gh >= 0.45 * h && gw >= 0.72 * gh && ul_fill >= 0.16 && gap >= 0.25 * h
    };
    if is_icon {
        Rect::new(r.x0, r.y0, (r.x0 + prev_x as f32 + 2.0).min(r.x1), r.y1)
    } else {
        *r
    }
}

/// Tells whether column `x` is the border of the button that `r` sits in: one straight line of another colour that runs on
/// above and below the text.
fn border<'a>(p: &'a Picture, r: &Rect) -> impl Fn(usize) -> bool + 'a {
    let more = (0.1 * r.h()).max(2.0);
    let (ya, yb) = ((r.y0 - more).max(0.0) as usize, ((r.y1 + more) as usize).min(p.h));
    let ground = median_row(p, ya, (r.x0.max(0.0) as usize).min(p.w - 1), (r.x1 as usize).min(p.w));
    move |x| {
        let c = p.at(x, (ya + yb) / 2);
        color_dist(c, ground) > 48 && (ya..yb).all(|y| color_dist(p.at(x, y), c) <= 16)
    }
}

/// The detector sometimes stops a little before the end of a line. Follow letters of the same colour past both ends.
pub fn stretch(p: &Picture, r: &Rect, others: &[Rect]) -> Rect {
    let h = r.h();
    if r.w() < 4.0 * h {
        return stretch_on_ground(p, r, others);
    }
    let c = p.crop(r);
    if c.h < 8 {
        return *r;
    }
    let mut hist = [0u32; 256];
    c.px.chunks_exact(4).for_each(|q| hist[luma([q[0], q[1], q[2]]).clamp(0, 255) as usize] += 1);
    let Some(t) = split_point(&hist) else { return *r };
    let light = c.px.chunks_exact(4).filter(|q| luma([q[0], q[1], q[2]]) > t).count() * 2 > c.w * c.h;
    // Letters fill less of the line than the background does.
    let ink_px = |q: [u8; 3]| (luma(q) > t) != light;
    let (mut sum, mut n) = ([0i64; 3], 0i64);
    for y in 1..c.h - 1 {
        for x in 1..c.w - 1 {
            if [(x, y), (x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].iter().all(|&(a, b)| ink_px(c.at(a, b))) {
                let q = c.at(x, y);
                (0..3).for_each(|i| sum[i] += q[i] as i64);
                n += 1;
            }
        }
    }
    if n < 20 {
        return *r;
    }
    let ink = sum.map(|s| (s / n) as i32);
    let (y0, y1) = (r.y0.max(0.0) as usize, (r.y1 as usize).min(p.h));
    // Outlined letters stay outlined past the ends. Clouds or rocks of the same colour aren't.
    let mut scratch = (vec![false; c.w * c.h], vec![false; c.w * c.h]);
    let lined = outlined(&c, (1, 1, c.w - 1, c.h - 1), h, &mut scratch.0, &mut scratch.1).map(|i| luma(i) > 128);
    let has_line = |x: usize| {
        let Some(light) = lined else { return true };
        let near = (x.saturating_sub(3)..(x + 4).min(p.w)).flat_map(|a| (y0..y1).map(move |y| (a, y)));
        near.filter(|&(a, y)| {
            let v = luma(p.at(a, y));
            if light {
                v < 58
            } else {
                v > 222
            }
        })
        .count() as f32
            > 0.12 * h
    };
    let has_ink = |x: usize| {
        let k = (y0..y1)
            .filter(|&y| {
                let q = p.at(x, y);
                (0..3).all(|i| (q[i] as i32 - ink[i]).abs() < 32)
            })
            .count();
        (k > 0 && has_line(x), k as f32 > 0.8 * h)
    };
    let border = border(p, r);
    let walk = |from: i32, step: i32| {
        let wall = others.iter().filter(|o| o.y0 < r.y1 - 0.3 * h && o.y1 > r.y0 + 0.3 * h);
        let wall = if step > 0 {
            wall.filter(|o| o.x0 > r.x1 - 2.0).map(|o| o.x0).fold(p.w as f32, f32::min)
        } else {
            wall.filter(|o| o.x1 < r.x0 + 2.0).map(|o| o.x1).fold(0.0, f32::max)
        };
        let (mut x, mut end, mut empty, mut solid) = (from, from, 0.0, 0.0);
        while x >= 0 && x < p.w as i32 && (if step > 0 { (x as f32) < wall - 2.0 } else { x as f32 > wall + 2.0 }) {
            if border(x as usize) {
                // Letters don't touch the border. Something that does is its shading.
                return if (x - end).abs() as f32 > 0.15 * h { end } else { from };
            }
            let (some, full) = has_ink(x as usize);
            if some {
                end = x;
                empty = 0.0
            } else {
                empty += 1.0
            }
            solid = if full { solid + 1.0 } else { 0.0 };
            // A gap wider than a letter means the line is over. A solid area isn't text.
            if empty > 0.9 * h || solid > 0.5 * h {
                break;
            }
            x += step;
        }
        if solid > 0.5 * h {
            from
        } else {
            end
        }
    };
    let x1 = walk(r.x1 as i32, 1) as f32;
    let x0 = walk(r.x0 as i32, -1) as f32;
    Rect::new(if x0 < r.x0 - 1.0 { x0 - 1.0 } else { r.x0 }, r.y0, if x1 > r.x1 { x1 + 2.0 } else { r.x1 }, r.y1)
}

/// Otsu's method: the brightness that best separates letters from background. `None` if there's only one brightness.
fn split_point(h: &[u32; 256]) -> Option<i32> {
    let total: u32 = h.iter().sum();
    let all: f64 = h.iter().enumerate().map(|(i, &n)| i as f64 * n as f64).sum();
    let (mut w, mut s, mut best, mut at) = (0f64, 0f64, 0f64, 0);
    for (i, &n) in h.iter().enumerate() {
        w += n as f64;
        s += i as f64 * n as f64;
        let r = total as f64 - w;
        if w == 0.0 || r <= 0.0 {
            continue;
        }
        let d = s / w - (all - s) / r;
        let v = w * r * d * d;
        if v > best {
            (best, at) = (v, i as i32);
        }
    }
    (best > total as f64 * total as f64 * 25.0).then_some(at)
}

/// How much of a line is on one side of `t`, and how much of that lies deep inside of something solid.
fn solid(p: &Picture, (x0, y0, x1, y1): (usize, usize, usize, usize), t: i32, light_ground: bool) -> (f32, f32) {
    let (w, h) = (x1 - x0, y1 - y0);
    let rest: Vec<bool> = (0..w * h).map(|i| (luma(p.at(x0 + i % w, y0 + i / w)) > t) == light_ground).collect();
    let n = rest.iter().filter(|r| !**r).count().max(1);
    let deep = spread(&rest, w, h, (h as f32 * 0.16).round().max(2.0) as usize).iter().filter(|r| !**r).count();
    (n as f32 / (w * h) as f32, deep as f32 / n as f32)
}

/// The points of the letters in a line that has much black or white in it, if they're all strokes. Otherwise 0.
fn strokes_in(p: &Picture, at: (usize, usize, usize, usize), hist: &[u32; 256], t: Option<i32>, light_ground: bool) -> usize {
    let area = ((at.2 - at.0) * (at.3 - at.1)) as u32;
    let Some(t) = t.filter(|_| (hist[..58].iter().sum::<u32>().max(hist[223..].iter().sum())) * 3 > area) else { return 0 };
    let (share, deep) = solid(p, at, t, light_ground);
    if (0.03..0.4).contains(&share) && deep < 0.02 {
        (share * area as f32) as usize
    } else {
        0
    }
}

/// White letters that reach from a black wall over a grey page: split in two, the page would count as letters. Strokes
/// are never as thick as a third of the line, so if that's what was found, one end of the brightness is split off again.
fn third_tone(p: &Picture, at: (usize, usize, usize, usize), hist: &[u32; 256], t: i32, light_ground: bool) -> Option<(i32, bool)> {
    let solid = |t: i32, light_ground: bool| solid(p, at, t, light_ground);
    if solid(t, light_ground).1 < 0.12 {
        return None;
    }
    let part = |keep: &dyn Fn(i32) -> bool| {
        let mut h = *hist;
        (0..256).filter(|&i| !keep(i as i32)).for_each(|i| h[i] = 0);
        split_point(&h)
    };
    let ends = [(part(&|v| v > t), false), (part(&|v| v <= t), true)];
    // Of what's left, what stands out more.
    let mean = |keep: &dyn Fn(i32) -> bool| {
        let (s, n) = (0..256)
            .filter(|&i| keep(i))
            .fold((0u64, 0u64), |a, i| (a.0 + i as u64 * hist[i as usize] as u64, a.1 + hist[i as usize] as u64));
        s as f32 / n.max(1) as f32
    };
    ends.into_iter()
        .filter_map(|(q, light)| Some((q?, light)))
        .filter(|&(q, light)| {
            let (share, deep) = solid(q, light);
            (0.03..0.4).contains(&share) && deep < 0.02
        })
        .map(|(q, light)| {
            (if light { mean(&|v| v > q && v <= t) - mean(&|v| v <= q) } else { mean(&|v| v > q) - mean(&|v| v <= q && v > t) }, q, light)
        })
        .filter(|e| e.0 > 50.0)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, q, light)| (q, light))
}

fn spread(m: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let mut a = vec![false; w * h];
    for y in 0..h {
        // Widen sideways: mark everything within r of a set pixel.
        let mut last: Option<usize> = None;
        for x in 0..w {
            if m[y * w + x] {
                last = Some(x);
            }
            if last.is_some_and(|l| x - l <= r) {
                a[y * w + x] = true;
            }
        }
        last = None;
        for x in (0..w).rev() {
            if m[y * w + x] {
                last = Some(x);
            }
            if last.is_some_and(|l| l - x <= r) {
                a[y * w + x] = true;
            }
        }
    }
    let mut b = vec![false; w * h];
    for x in 0..w {
        let mut last: Option<usize> = None;
        for y in 0..h {
            if a[y * w + x] {
                last = Some(y);
            }
            if last.is_some_and(|l| y - l <= r) {
                b[y * w + x] = true;
            }
        }
        last = None;
        for y in (0..h).rev() {
            if a[y * w + x] {
                last = Some(y);
            }
            if last.is_some_and(|l| l - y <= r) {
                b[y * w + x] = true;
            }
        }
    }
    b
}

fn soften(m: &[bool], w: usize, h: usize) -> Vec<u8> {
    let mut o = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            if m[y * w + x] {
                o[y * w + x] = 255;
                continue;
            }
            let near = (y.saturating_sub(1)..(y + 2).min(h)).any(|b| (x.saturating_sub(1)..(x + 2).min(w)).any(|a| m[b * w + a]));
            if near {
                o[y * w + x] = 128;
            }
        }
    }
    o
}

/// Fill the hole from its surroundings: shrink the known pixels step by step, then grow them back over the gaps.
fn fill(p: &Picture, hole: &[bool]) -> Vec<u8> {
    struct Level {
        w: usize,
        h: usize,
        v: Vec<[f32; 4]>,
    }
    let first = Level {
        w: p.w,
        h: p.h,
        v: (0..p.w * p.h)
            .map(|i| if hole[i] { [0.0; 4] } else { [p.px[i * 4] as f32, p.px[i * 4 + 1] as f32, p.px[i * 4 + 2] as f32, 1.0] })
            .collect(),
    };
    let mut ls = vec![first];
    while let Some(l) = ls.last().filter(|l| l.w > 1 || l.h > 1) {
        let (w, h) = (l.w.div_ceil(2), l.h.div_ceil(2));
        let mut v = vec![[0f32; 4]; w * h];
        for y in 0..l.h {
            for x in 0..l.w {
                let s = l.v[y * l.w + x];
                let d = &mut v[(y / 2) * w + x / 2];
                (0..3).for_each(|c| d[c] += s[c] * s[3]);
                d[3] += s[3];
            }
        }
        for d in &mut v {
            if d[3] > 0.0 {
                let k = d[3];
                (0..3).for_each(|c| d[c] /= k);
                d[3] = 1.0;
            }
        }
        ls.push(Level { w, h, v });
    }
    for i in (0..ls.len() - 1).rev() {
        let (a, b) = ls.split_at_mut(i + 1);
        let (f, c) = (&mut a[i], &b[0]);
        for y in 0..f.h {
            for x in 0..f.w {
                if f.v[y * f.w + x][3] > 0.0 {
                    continue;
                }
                let (u, v) = ((x as f32 + 0.5) / 2.0 - 0.5, (y as f32 + 0.5) / 2.0 - 0.5);
                let (x0, y0) = (u.floor().max(0.0) as usize, v.floor().max(0.0) as usize);
                let (x1, y1) = ((x0 + 1).min(c.w - 1), (y0 + 1).min(c.h - 1));
                let (fx, fy) = ((u - x0 as f32).clamp(0.0, 1.0), (v - y0 as f32).clamp(0.0, 1.0));
                let mut o = [0f32; 4];
                for k in 0..3 {
                    let t = c.v[y0 * c.w + x0][k] * (1.0 - fx) + c.v[y0 * c.w + x1][k] * fx;
                    let s = c.v[y1 * c.w + x0][k] * (1.0 - fx) + c.v[y1 * c.w + x1][k] * fx;
                    o[k] = t * (1.0 - fy) + s * fy;
                }
                o[3] = 1.0;
                f.v[y * f.w + x] = o;
            }
        }
    }
    ls[0].v.iter().flat_map(|v| [v[0] as u8, v[1] as u8, v[2] as u8]).collect()
}

/// A letter colour that can be read on `ground`: the game's own colour if it stands out enough.
pub fn readable(ink: [u8; 3], ground: [u8; 3]) -> [u8; 3] {
    if (luma(ink) - luma(ground)).abs() >= 70 {
        ink
    } else if luma(ground) > 120 {
        [20, 16, 16]
    } else {
        [248, 248, 248]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A menu like those of old RPGs: white letters of one-point strokes, a thin frame close around them, a small picture.
    fn menu() -> Picture {
        let mut p = Picture::new(240, 80);
        let mut set = |x: usize, y: usize, c: [u8; 3]| p.px[(y * 240 + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        (0..80).for_each(|y| (0..240).for_each(|x| set(x, y, [70, 45, 25])));
        // The frame.
        for x in 40..200 {
            set(x, 20, [250; 3]);
            set(x, 46, [250; 3]);
        }
        for y in 20..47 {
            set(40, y, [250; 3]);
            set(199, y, [250; 3]);
        }
        // The picture: red, green and yellow.
        for y in 24..42 {
            for x in 46..62 {
                set(x, y, [[20, 20, 220], [30, 200, 30], [40, 220, 250]][(x / 3 + y / 4) % 3]);
            }
        }
        // Letters like ロ.
        for k in 0..5 {
            for i in 0..14 {
                let x = 68 + k * 20;
                for (a, b) in [(x + i, 26), (x + i, 39), (x, 26 + i), (x + 13, 26 + i)] {
                    set(a, b, [250; 3]);
                    set(a, b + 1, [250; 3]);
                }
            }
        }
        p
    }

    /// Rows of square letters, 20 high and 22 apart. A space in the text leaves its place empty.
    fn rows_of(text: &[&str]) -> (Picture, Vec<Rect>) {
        let (w, h) = (900, 60 + 34 * text.len());
        let mut p = Picture::new(w, h);
        p.px.chunks_exact_mut(4).for_each(|q| q.copy_from_slice(&[30, 30, 30, 255]));
        let mut rows = Vec::new();
        for (n, t) in text.iter().enumerate() {
            let y = 20 + 34 * n;
            for (k, _) in t.chars().enumerate().filter(|c| c.1 != ' ') {
                for i in 0..18 {
                    for (a, b) in [(i, 0), (i, 1), (i, 9), (i, 17), (i, 18), (0, i), (1, i), (9, i), (17, i), (16, i)] {
                        p.px[((y + 1 + b) * w + 40 + 11 * k + a) * 4..][..3].copy_from_slice(&[240; 3]);
                    }
                }
            }
            rows.push(Rect::new(38.0, y as f32 - 2.0, 40.0 + 11.0 * t.chars().count() as f32 + 12.0, y as f32 + 22.0));
        }
        (p, rows)
    }

    /// A word of thin strokes, then diamonds, `full` of them filled. 24 high.
    fn rated(full: usize, all: usize) -> Picture {
        let mut p = Picture::new(420, 60);
        p.px.chunks_exact_mut(4).for_each(|q| q.copy_from_slice(&[40, 40, 50, 255]));
        let mut dot = |x: usize, y: usize| p.px[(y * 420 + x) * 4..][..3].copy_from_slice(&[240; 3]);
        for k in 0..3 {
            for i in 0..22 {
                [(i, 0), (i, 1), (i, 10), (i, 21), (0, i), (1, i), (12, i)].iter().for_each(|(a, b)| dot(20 + 26 * k + a, 18 + b));
            }
        }
        for k in 0..all {
            for (y, x) in (0..23usize).flat_map(|y| (0..23usize).map(move |x| (y, x))) {
                let d = x.abs_diff(11) + y.abs_diff(11);
                if d <= 11 && (k < full || d >= 10) {
                    dot(110 + 30 * k + x, 18 + y);
                }
            }
        }
        p
    }

    #[test]
    fn a_rating_behind_a_word_is_left_out() {
        for (full, end) in [(2, 98.0), (5, 98.0), (0, 98.0), (2, 260.0)] {
            let (words, marks) = ratings(&rated(full, 5), &Rect::new(18.0, 16.0, end, 42.0));
            assert_eq!((words.len(), marks.len()), (1, 1), "{full} {end}");
            assert!((93.0..100.0).contains(&words[0].x1) && marks[0].x0 == 110.0 && marks[0].x1 == 253.0, "{words:?} {marks:?}");
        }
    }

    #[test]
    fn letters_and_two_symbols_are_no_rating() {
        let r = Rect::new(18.0, 16.0, 260.0, 42.0);
        assert_eq!(ratings(&rated(2, 2), &r), (vec![r], vec![]));
        let (p, rows) = rows_of(&["o o o o o o o"]);
        assert_eq!(ratings(&p, &rows[0]), (vec![rows[0]], vec![]));
    }

    #[test]
    fn rows_with_the_same_gap_are_two_columns() {
        let r = "o o o o o o o  o o o o o o o";
        let (p, rows) = rows_of(&[r, r, r]);
        let cut = part_columns(&p, &rows);
        assert!(cut.iter().all(|c| c.len() == 2 && c[0].x1 < c[1].x0 && (c[1].x0 - 204.0).abs() < 4.0), "{cut:?}");
        // One row alone could as well be a sentence with a space in it, and so could two with a narrow one.
        assert_eq!(part_columns(&p, &rows[..1])[0].len(), 1);
        assert!(part_columns(&p, &rows[..2]).iter().all(|c| c.len() == 1));
    }

    #[test]
    fn a_row_that_runs_through_makes_it_one_text() {
        let r = "o o o o o o o   o o o o o o o";
        let (p, rows) = rows_of(&[r, r, r, "o o o o o o o o o o o o o o o"]);
        assert!(part_columns(&p, &rows).iter().all(|c| c.len() == 1));
    }

    #[test]
    fn the_frame_around_a_word_is_found_but_its_letters_are_not_a_frame() {
        let q = frame_around(&menu(), &Rect::new(66.0, 25.0, 164.0, 42.0));
        assert!((39.0..64.0).contains(&q.x0) && (196.0..200.0).contains(&q.x1) && (19.0..24.0).contains(&q.y0), "{q:?}");
        assert_eq!(frame_around(&Picture::new(200, 100), &Rect::new(50.0, 40.0, 90.0, 60.0)), Rect::new(0.0, 0.0, 200.0, 100.0));
    }

    #[test]
    fn a_small_picture_before_a_word_is_no_letter() {
        let p = menu();
        let x = after_icon(&p, &Rect::new(46.0, 24.0, 164.0, 43.0)).unwrap();
        assert!((61.0..67.0).contains(&x), "{x}");
        // The word alone, and a word in colour.
        assert_eq!(after_icon(&p, &Rect::new(66.0, 24.0, 164.0, 43.0)), None);
        let mut red = menu();
        (46..62).for_each(|x| {
            (24..42).for_each(|y| {
                red.px[(y * 240 + x) * 4..][..3].copy_from_slice(&if x == 50 || y == 30 { [40, 40, 230] } else { [70, 45, 25] })
            })
        });
        assert_eq!(after_icon(&red, &Rect::new(46.0, 24.0, 164.0, 43.0)), None);
    }

    #[test]
    fn a_box_that_is_cut_off_is_still_a_box() {
        // A white card on a grey page. The page ends in the middle of a line of text.
        let mut p = Picture::new(300, 100);
        for y in 0..100 {
            for x in 0..300 {
                let c = if y >= 70 {
                    [0, 0, 0]
                } else if (20..240).contains(&x) && y >= 10 {
                    [255, 255, 255]
                } else {
                    [239, 239, 239]
                };
                p.px[(y * 300 + x) * 4..][..3].copy_from_slice(&c);
            }
        }
        for (top, end) in [(20, 40), (52, 70)] {
            (0..8).for_each(|k| {
                (top..end).for_each(|y| (0..9).for_each(|x| p.px[(y * 300 + 40 + k * 18 + x) * 4..][..3].copy_from_slice(&[20, 20, 20])))
            });
        }
        let q = panel(&p, &Rect::new(38.0, 18.0, 178.0, 69.0)).unwrap();
        assert!((q.x0 - 20.0).abs() < 2.0 && (q.x1 - 240.0).abs() < 2.0, "{q:?}");
        // With something else right beside the text, nobody knows.
        (0..70).for_each(|y| (180..190).for_each(|x| p.px[(y * 300 + x) * 4..][..3].copy_from_slice(&[90, 40, 40])));
        assert!(panel(&p, &Rect::new(38.0, 18.0, 178.0, 69.0)).is_none());
    }

    #[test]
    fn a_shine_over_a_box_is_no_border() {
        let mut p = Picture::new(300, 80);
        for y in 0..80 {
            for x in 0..300 {
                let inside = (10..280).contains(&x) && (8..70).contains(&y);
                let c = if !inside {
                    [60, 40, 60]
                } else if (110..200).contains(&(x + y / 2)) {
                    [237, 251, 230]
                } else {
                    [180, 240, 204]
                };
                p.px[(y * 300 + x) * 4..][..3].copy_from_slice(&c);
            }
        }
        (0..3).for_each(|k| {
            (24..46).for_each(|y| (0..3).for_each(|x| p.px[(y * 300 + 24 + k * 16 + x) * 4..][..3].copy_from_slice(&[70, 70, 90])))
        });
        let q = panel(&p, &Rect::new(22.0, 22.0, 62.0, 48.0)).unwrap();
        assert!(q.x1 > 270.0 && q.x1 < 285.0 && q.x0 > 6.0 && q.x0 < 14.0, "{q:?}");
    }

    #[test]
    fn an_arrow_before_a_word_is_no_letter() {
        let draw = |left: bool| {
            let mut p = menu();
            (40..62).for_each(|x| (20..46).for_each(|y| p.px[(y * 240 + x) * 4..][..3].copy_from_slice(&[70, 45, 25])));
            for y in 24..43usize {
                let long = 10 - (33i32 - y as i32).unsigned_abs() as usize;
                (0..long).for_each(|k| p.px[(y * 240 + if left { 60 - k } else { 50 + k }) * 4..][..3].copy_from_slice(&[255; 3]));
            }
            p
        };
        for left in [true, false] {
            let x = after_arrow(&draw(left), &Rect::new(48.0, 24.0, 164.0, 43.0)).unwrap();
            assert!((61.0..69.0).contains(&x), "{x}");
        }
        assert_eq!(after_arrow(&menu(), &Rect::new(66.0, 24.0, 164.0, 43.0)), None);
    }

    #[test]
    fn dense_letters_on_a_button_are_not_its_background() {
        // 55 % of the tight box is letter, and the next row of text begins right below.
        let mut p = Picture::new(100, 60);
        for y in 0..60 {
            for x in 0..100 {
                let letter =
                    (20..80).contains(&x) && ((16..30).contains(&y) && (x % 9 < 5 || y % 7 == 0) || (32..44).contains(&y) && x % 5 < 3);
                p.px[(y * 100 + x) * 4..][..3].copy_from_slice(&if letter { [254, 246, 232] } else { [250, 180, 63] });
            }
        }
        let r = Rect::new(20.0, 16.0, 80.0, 30.0);
        assert!(tone(&p, &r).unwrap().ink[2] > 200);
        assert!(erase(&p, &r, &[r]).unwrap().ink[2] > 200);
    }

    #[test]
    fn white_letters_over_a_page_and_a_black_wall_are_told_from_the_page() {
        let mut p = Picture::new(600, 90);
        for y in 0..90 {
            for x in 0..600 {
                // A page with a slanted edge, and letters of 3 points wide strokes over both.
                let page = x > 180 + y && x < 400 + y;
                let letter = (30..60).contains(&y) && (20..580).contains(&x) && (x % 14 < 3 || x % 28 > 3 && (44..47).contains(&y));
                p.px[(y * 600 + x) * 4..][..3].copy_from_slice(&if letter {
                    [240; 3]
                } else if page {
                    [98, 102, 100]
                } else {
                    [2, 3, 2]
                });
            }
        }
        let r = Rect::new(18.0, 28.0, 582.0, 62.0);
        let q = erase(&p, &r, &[r]).unwrap();
        assert!(q.ink.iter().all(|&c| c > 225), "{:?}", q.ink);
        // Outside of the line nothing of the page or the wall is painted over.
        let shown = |x: usize, y: usize| q.pic.px[((y - q.rect.y0 as usize) * q.pic.w + x - q.rect.x0 as usize) * 4 + 3];
        assert!((40..560).all(|x| shown(x, 22) == 0));
    }

    #[test]
    fn the_frame_around_a_word_stays() {
        let p = menu();
        let r = Rect::new(66.0, 24.0, 164.0, 43.0);
        let q = erase(&p, &r, &[r]).unwrap();
        let shown = |x: usize, y: usize| q.pic.px[((y - q.rect.y0 as usize) * q.pic.w + x - q.rect.x0 as usize) * 4 + 3];
        assert!((70..160).all(|x| shown(x, 20) == 0 && shown(x, 46) == 0));
        assert!(shown(75, 26) == 255 && shown(68, 32) == 255);
    }

    #[test]
    fn two_columns_are_two_texts() {
        let mut p = menu();
        // A gap where the third letter was.
        (106..126).for_each(|x| (24..43).for_each(|y| p.px[(y * 240 + x) * 4..][..3].copy_from_slice(&[70, 45, 25])));
        let r = Rect::new(66.0, 24.0, 164.0, 43.0);
        let (a, b) = split_columns(&p, &r, &[r, Rect::new(127.0, 55.0, 200.0, 74.0)]).unwrap();
        assert!(a.x1 < 110.0 && (124.0..129.0).contains(&b.x0));
        // Nothing else starts there.
        assert_eq!(split_columns(&p, &r, &[r, Rect::new(66.0, 55.0, 200.0, 74.0)]), None);
    }

    #[test]
    fn a_broken_outline_that_leans_to_no_side_is_still_an_outline() {
        // Every other stroke has its dark side at the left, the others at the right.
        let mut p = Picture::new(400, 80);
        let mut set = |x: usize, y: usize, v: u8| p.px[(y * 400 + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
        (0..80).for_each(|y| (0..400).for_each(|x| set(x, y, 155)));
        for n in 0..12 {
            let x0 = 30 + n * 29;
            for y in 27..53 {
                (x0..x0 + 4).for_each(|x| set(x, y, 255));
                (0..4).for_each(|d| set(if n % 2 == 0 { x0 - 1 - d } else { x0 + 4 + d }, y, 8));
            }
        }
        let line = Rect::new(24.0, 25.0, 380.0, 55.0);
        assert!(luma(erase(&p, &line, &[line]).unwrap().ink) > 235);
        // Plain dark letters on white stay dark.
        let mut p = Picture::new(400, 80);
        let mut set = |x: usize, y: usize, v: u8| p.px[(y * 400 + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
        (0..80).for_each(|y| (0..400).for_each(|x| set(x, y, 250)));
        (0..30).for_each(|n| (27..53).for_each(|y| (0..4).for_each(|d| set(30 + n * 11 + d, y, 20))));
        assert!(luma(erase(&p, &line, &[line]).unwrap().ink) < 60);
    }

    #[test]
    fn pale_yellow_and_pale_blue_are_not_shades_of_white() {
        let (white, ground) = ([251, 247, 249], [30, 14, 16]);
        assert!(other_colour([128, 244, 255], white, ground) && other_colour([255, 233, 94], white, ground));
        assert!(!other_colour([178, 170, 172], white, ground) && !other_colour([255, 255, 255], white, ground));
    }

    #[test]
    fn letters_over_a_pale_wall_and_dark_scenery_keep_their_colour() {
        // White letters with a thin outline. The game dimmed a white wall to the grey 155, and the rest of the
        // line lies over dark scenery.
        let mut p = Picture::new(400, 80);
        let mut set = |x: usize, y: usize, v: u8| p.px[(y * 400 + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
        for y in 0..80 {
            for x in 0..400 {
                set(x, y, if x < 150 { 155 } else { 18 });
            }
        }
        let line = Rect::new(20.0, 25.0, 380.0, 55.0);
        // Strokes of 4 pixels with an outline of 2.
        for n in 0..17 {
            let x0 = 26 + n * 21;
            for y in 25..55 {
                for x in x0 - 2..x0 + 6 {
                    set(x, y, if (x0..x0 + 4).contains(&x) && (27..53).contains(&y) { 255 } else { 8 });
                }
            }
        }
        let q = erase(&p, &line, &[line]).unwrap();
        assert!(luma(q.ink) > 235, "{:?}", q.ink);
    }

    #[test]
    fn erases_strokes_and_keeps_the_colour() {
        let mut p = Picture::new(120, 50);
        for i in 0..120 * 50 {
            p.px[i * 4..i * 4 + 4].copy_from_slice(&[60, 40, 30, 255]);
        }
        for y in 15..35 {
            for x in (25..95).filter(|x| x % 14 < 5) {
                p.px[(y * 120 + x) * 4..][..3].copy_from_slice(&[240, 250, 255]);
            }
        }
        let r = Rect::new(20.0, 10.0, 100.0, 40.0);
        let e = erase(&p, &r, &[r]).unwrap();
        assert!(e.ink[2] > 245);
        assert!(luma(e.ground) < 70, "{:?}", e.ground);
        for (i, px) in e.pic.px.chunks_exact(4).enumerate() {
            assert!(px[0] < 80, "pixel {i} still bright: {px:?}");
        }
    }

    #[test]
    fn follows_a_line_that_was_cut_short() {
        let mut p = Picture::new(500, 60);
        for y in 15..40 {
            for x in (30..330).filter(|x| x % 20 < 6) {
                p.px[(y * 500 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let r = stretch(&p, &Rect::new(28.0, 12.0, 250.0, 43.0), &[]);
        assert!((320.0..335.0).contains(&r.x1), "{r:?}");
        assert!(r.x0 > 25.0);
        let w = Rect::new(290.0, 12.0, 330.0, 43.0);
        assert!(stretch(&p, &Rect::new(28.0, 12.0, 250.0, 43.0), &[w]).x1 < 290.0);
    }

    #[test]
    fn plain_areas_are_left_alone() {
        let p = Picture::new(60, 40);
        let r = Rect::new(10.0, 10.0, 50.0, 30.0);
        assert!(erase(&p, &r, &[r]).is_none());
    }

    #[test]
    fn stretches_onto_a_differently_coloured_first_letter() {
        let mut p = Picture::new(200, 80);
        // Dark-teal button inside a black frame.
        for y in 12..68 {
            for x in 20..180 {
                p.px[(y * 200 + x) * 4..][..4].copy_from_slice(&[97, 66, 9, 255]);
            }
        }
        // Red strokes on the left (low luma like 削).
        for y in 22..58 {
            for x in (48..76).filter(|x| x % 10 < 4) {
                p.px[(y * 200 + x) * 4..][..3].copy_from_slice(&[41, 28, 178]);
            }
        }
        // White strokes on the right (like 除).
        for y in 22..58 {
            for x in (86..120).filter(|x| x % 10 < 4) {
                p.px[(y * 200 + x) * 4..][..3].copy_from_slice(&[235, 232, 228]);
            }
        }
        let r = stretch(&p, &Rect::new(84.0, 22.0, 122.0, 58.0), &[]);
        assert!(r.x0 <= 50.0 && r.x0 >= 20.0, "expected x0 to cover red strokes inside button: {r:?}");
        assert!(r.x1 <= 125.0, "expected x1 to stay tight on white strokes: {r:?}");
    }

    #[test]
    fn erases_two_colour_text_on_a_uniform_button() {
        let mut p = Picture::new(200, 80);
        for i in 0..200 * 80 {
            p.px[i * 4..i * 4 + 4].copy_from_slice(&[97, 66, 9, 255]);
        }
        for y in 22..58 {
            for x in (48..76).filter(|x| x % 10 < 4) {
                p.px[(y * 200 + x) * 4..][..3].copy_from_slice(&[41, 28, 178]);
            }
            for x in (86..120).filter(|x| x % 10 < 4) {
                p.px[(y * 200 + x) * 4..][..3].copy_from_slice(&[235, 232, 228]);
            }
        }
        let r = Rect::new(45.0, 20.0, 124.0, 60.0);
        let e = erase(&p, &r, &[r]).expect("should erase two-colour text");
        for (i, px) in e.pic.px.chunks_exact(4).enumerate() {
            if px[3] == 255 {
                // Recover un-premultiplied BGR; neither red nor white strokes should remain.
                assert!(px[2] < 60 && px[1] < 110, "pixel {i} kept stroke colour: {px:?}");
            }
        }
    }

    #[test]
    fn erases_low_luma_coloured_text_on_a_uniform_button() {
        let mut p = Picture::new(140, 80);
        // Background luma ~52, red text with similar luma ~52 so Otsu luma alone cannot split it.
        for i in 0..140 * 80 {
            p.px[i * 4..i * 4 + 4].copy_from_slice(&[97, 66, 9, 255]);
        }
        for y in 22..58 {
            for x in (40..100).filter(|x| x % 12 < 4) {
                p.px[(y * 140 + x) * 4..][..3].copy_from_slice(&[20, 4, 165]);
            }
        }
        let r = Rect::new(36.0, 20.0, 104.0, 60.0);
        let e = erase(&p, &r, &[r]).expect("should erase equal-luma coloured text");
        for (i, px) in e.pic.px.chunks_exact(4).enumerate() {
            if px[3] == 255 {
                assert!(px[2] < 60, "pixel {i} kept red stroke: {px:?}");
            }
        }
    }

    #[test]
    fn trims_trailing_waiting_arrow_but_keeps_full_stop() {
        let mut p = Picture::new(360, 60);
        // Dark background with white text, small full stop, wide gap, and tall arrow icon.
        for px in p.px.chunks_exact_mut(4) {
            px.copy_from_slice(&[0, 0, 0, 255]);
        }
        // Main text strokes (x=20..190, y=14..46)
        for y in 14..46 {
            for x in (20..190).filter(|x| x % 14 < 6) {
                p.px[(y * 360 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        // Small full stop 。 (x=200..210, y=36..46)
        for y in 36..46 {
            for x in 200..210 {
                p.px[(y * 360 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        // With icon after gap (x=232..256, y=16..44)
        let mut with_icon = p.clone();
        for y in 16..44 {
            for x in 232..256 {
                with_icon.px[(y * 360 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let r_icon = Rect::new(15.0, 10.0, 260.0, 50.0);
        let trimmed = trim_trailing_icon(&with_icon, &r_icon, true);
        assert!(trimmed.x1 < 230.0 && trimmed.x1 > 208.0, "expected trim right after full stop: {trimmed:?}");

        // Without icon: stays untouched.
        let r_plain = Rect::new(15.0, 10.0, 214.0, 50.0);
        assert_eq!(trim_trailing_icon(&p, &r_plain, false), r_plain);
    }

    #[test]
    fn does_not_trim_closing_quote_bracket() {
        let mut p = Picture::new(320, 60);
        for px in p.px.chunks_exact_mut(4) {
            px.copy_from_slice(&[0, 0, 0, 255]);
        }
        // Main text ending in narrow ! at x=190..195
        for y in 14..46 {
            for x in (20..180).filter(|x| x % 14 < 6) {
                p.px[(y * 320 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        for y in 14..38 {
            for x in 190..195 {
                p.px[(y * 320 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        // L-shaped closing bracket 」 (x=212..231, y=14..45) — empty upper-left quadrant!
        for y in 14..45 {
            for x in 226..232 {
                p.px[(y * 320 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        for y in 40..45 {
            for x in 212..232 {
                p.px[(y * 320 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let r_quote = Rect::new(15.0, 10.0, 236.0, 50.0);
        assert_eq!(trim_trailing_icon(&p, &r_quote, false), r_quote);

        // Square page icon after 」 (gap 12px = 0.30*h) IS trimmed cleanly right after 」.
        let mut with_page = p.clone();
        for y in 14..46 {
            for x in 244..276 {
                if y < 18 || y >= 42 || x < 248 || x >= 272 || (y % 6 < 2 && x >= 251 && x < 269) {
                    with_page.px[(y * 320 + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
                }
            }
        }
        let r_page = Rect::new(15.0, 10.0, 280.0, 50.0);
        let trimmed = trim_trailing_icon(&with_page, &r_page, false);
        assert!(trimmed.x1 < 244.0 && trimmed.x1 > 230.0, "expected trim right after 」: {trimmed:?}");
    }

    #[test]
    fn white_letters_with_a_shadow_are_white() {
        // A mid-grey background that's neither darker nor lighter than everything else.
        let mut p = Picture::new(260, 60);
        p.px.chunks_exact_mut(4).enumerate().for_each(|(i, q)| q.copy_from_slice(&[110 + (i % 40) as u8, 140, 150, 255]));
        for k in 0..8 {
            for y in 18..42 {
                for x in 0..9 {
                    let v = if x < 5 && y < 40 {
                        250
                    } else if x > 1 && y > 19 {
                        8
                    } else {
                        continue;
                    };
                    p.px[(y * 260 + 24 + k * 26 + x) * 4..][..3].copy_from_slice(&[v, v, v]);
                }
            }
        }
        let r = Rect::new(20.0, 16.0, 220.0, 44.0);
        assert!(erase(&p, &r, &[r]).unwrap().ink[0] > 230);
    }

    #[test]
    fn a_changed_background_is_filled_in_again() {
        let draw = |g: u8| {
            let mut p = Picture::new(200, 60);
            p.px.chunks_exact_mut(4).for_each(|q| q.copy_from_slice(&[g, g, g, 255]));
            for k in 0..8 {
                (18..42).for_each(|y| (0..5).for_each(|x| p.px[(y * 200 + 24 + k * 18 + x) * 4..][..3].fill(250)));
            }
            p
        };
        let r = Rect::new(20.0, 16.0, 170.0, 44.0);
        let mut q = erase(&draw(40), &r, &[r]).unwrap();
        assert!(!q.stale(&draw(40)) && q.stale(&draw(60)));
        q.refill(&draw(60));
        let mid = ((30.0 - q.rect.y0) as usize * q.pic.w + (26.0 - q.rect.x0) as usize) * 4;
        assert!(!q.stale(&draw(60)) && q.pic.px[mid].abs_diff(60) < 4 && q.pic.px[mid + 3] > 250);
    }

    #[test]
    fn letters_that_change_colour_downwards_are_erased_whole() {
        // White at the top, light blue at the bottom, with a shadow and a long flat stroke, on a middling background.
        let mut p = Picture::new(260, 70);
        p.px.chunks_exact_mut(4).for_each(|q| q.copy_from_slice(&[190, 150, 110, 255]));
        let mut letter = |x0: usize, y0: usize, w: usize, h: usize| {
            for (off, shadow) in [(2, true), (0, false)] {
                for y in y0..y0 + h {
                    for x in x0..x0 + w {
                        let k = ((y - 20) * 2) as u8;
                        let c = if shadow { [5, 5, 5] } else { [252, 250 - k, 250 - 2 * k] };
                        p.px[((y + off) * 260 + x + off) * 4..][..3].copy_from_slice(&c);
                    }
                }
            }
        };
        for k in 0..7 {
            letter(24 + k * 30, 20, 5, 28);
            letter(24 + k * 30, 44, 24, 4);
        }
        let r = Rect::new(20.0, 18.0, 232.0, 50.0);
        let q = erase(&p, &r, &[r]).unwrap();
        let left = |x: usize, y: usize| q.pic.px[((y - q.rect.y0 as usize) * q.pic.w + x - q.rect.x0 as usize) * 4 + 3] < 200;
        assert!((0..7).all(|k| !left(26 + k * 30, 22) && !left(26 + k * 30, 40) && !left(38 + k * 30, 45) && !left(40 + k * 30, 49)));
    }

    #[test]
    fn a_fade_is_told_from_other_text() {
        let draw = |level: u8, shift: usize| {
            let mut p = Picture::new(240, 60);
            p.px.chunks_exact_mut(4).for_each(|q| q.copy_from_slice(&[20, 20, 20, 255]));
            for k in 0..9 {
                (18..42).for_each(|y| (0..6).for_each(|x| p.px[(y * 240 + 24 + shift + k * 20 + x) * 4..][..3].fill(level)));
            }
            p
        };
        let r = Rect::new(20.0, 16.0, 200.0, 44.0);
        let q = erase(&draw(250, 0), &r, &[r]).unwrap();
        assert!(q.fades(&draw(140, 0)) && q.fades(&draw(60, 0)));
        assert!(!q.fades(&draw(140, 4)) && !q.fades(&draw(250, 9)) && !q.fades(&draw(20, 0)));
    }

    #[test]
    fn a_shadow_on_a_dim_sky_doesnt_take_the_sky_with_it() {
        // White strokes with a shadow to the lower right, on a grainy purple that's darker than most backgrounds.
        let mut p = Picture::new(400, 70);
        for y in 0..70 {
            for x in 0..400 {
                let g = ((x * 7 + y * 13) % 11) as u8 * 2;
                let c = |x: usize, y: usize| {
                    (30..370).contains(&x) && (18..52).contains(&y) && ((x - 30) % 26 < 6 || (x - 30) % 26 < 20 && (32..37).contains(&y))
                };
                let px = if c(x, y) {
                    [253, 253, 253]
                } else if x > 2 && y > 2 && c(x - 3, y - 3) {
                    [20, 10, 14]
                } else {
                    [96 + g, 60 + g, 88 + g]
                };
                p.px[(y * 400 + x) * 4..][..4].copy_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        let r = Rect::new(26.0, 14.0, 374.0, 58.0);
        let q = erase(&p, &r, &[r]).expect("erased");
        assert!(q.ink[1] > 245 && q.ground[1] < 100, "{:?} {:?}", q.ink, q.ground);
    }

    #[test]
    fn a_line_isnt_stretched_past_the_border_of_its_button() {
        let mut p = Picture::new(400, 90);
        for y in 0..90 {
            for x in 0..400 {
                let border = (40..43).contains(&x) && (15..75).contains(&y);
                // Scenery of the letters' colour outside, one more letter inside.
                let letter = (28..60).contains(&y) && (80..320).contains(&x) && x % 20 < 5;
                let c = if border || letter || x < 30 { [70, 40, 60] } else { [180, 240, 200] };
                p.px[(y * 400 + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let q = stretch(&p, &Rect::new(98.0, 26.0, 300.0, 62.0), &[]);
        assert!(q.x0 > 70.0 && q.x0 <= 80.0 && q.x1 >= 305.0, "{q:?}");
    }

    #[test]
    fn strokes_that_stick_out_of_the_box_leave_no_smudge() {
        let ground = [180, 240, 200];
        let mut p = Picture::new(200, 80);
        for y in 0..80 {
            for x in 0..200 {
                let c = if (22..56).contains(&y) && (40..160).contains(&x) && x % 20 < 5 { [80, 60, 70] } else { ground };
                p.px[(y * 200 + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let r = Rect::new(36.0, 26.0, 164.0, 52.0);
        let q = erase(&p, &r, &[r]).unwrap();
        for i in (0..q.pic.w * q.pic.h).filter(|i| q.pic.px[i * 4 + 3] == 255) {
            assert!(color_dist(q.pic.at(i % q.pic.w, i / q.pic.w), ground) < 8, "{:?}", q.pic.at(i % q.pic.w, i / q.pic.w));
        }
    }

    #[test]
    fn a_box_outside_the_picture_has_no_border() {
        for r in [Rect::new(300.0, 10.0, 340.0, 30.0), Rect::new(-40.0, 10.0, -5.0, 30.0), Rect::new(10.0, 90.0, 60.0, 120.0)] {
            assert!(bordered(&menu(), &r).is_none());
        }
        assert!(bordered(&Picture::new(0, 0), &Rect::new(0.0, 0.0, 10.0, 10.0)).is_none());
    }

    #[test]
    fn a_border_around_a_two_colour_button_is_its_box() {
        let mut p = Picture::new(400, 90);
        for y in 0..90 {
            for x in 0..400 {
                let c = if [40, 41, 350, 351].contains(&x) && (10..80).contains(&y) {
                    [60, 40, 66]
                } else if (x + y) % 200 < 100 {
                    [180, 240, 200]
                } else {
                    [225, 250, 235]
                };
                p.px[(y * 400 + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let q = bordered(&p, &Rect::new(60.0, 26.0, 200.0, 62.0)).unwrap();
        assert_eq!((q.x0, q.x1), (42.0, 350.0));
    }

    #[test]
    fn dim_letters_arent_mistaken_for_a_wall_of_their_colour() {
        let draw = |ground: [u8; 3], letters: bool| {
            let mut p = Picture::new(240, 60);
            for y in 0..60 {
                for x in 0..240 {
                    let c = if letters && (18..42).contains(&y) && x > 24 && x % 20 < 6 { [100, 100, 106] } else { ground };
                    p.px[(y * 240 + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
            p
        };
        let r = Rect::new(20.0, 16.0, 230.0, 44.0);
        let q = erase(&draw([20, 20, 24], true), &r, &[r]).unwrap();
        assert!(q.still_there(&draw([20, 20, 24], true), &[r]) && q.still_there(&draw([40, 46, 30], true), &[r]));
        assert!(!q.still_there(&draw([102, 96, 74], false), &[r]));
    }

    #[test]
    fn a_number_in_the_next_column_ends_the_empty_space() {
        let mut p = Picture::new(200, 40);
        for (i, d) in p.px.chunks_exact_mut(4).enumerate() {
            // A soft slope isn't an edge.
            d.fill((i % 200 / 4) as u8);
            if (120..124).contains(&(i % 200)) && (12..28).contains(&(i / 200)) {
                d.fill(240);
            }
        }
        let word = Rect::new(10.0, 8.0, 60.0, 32.0);
        assert!((118.0..124.0).contains(&empty_until(&p, &word)));
        assert_eq!(empty_until(&p, &Rect::new(10.0, 30.0, 60.0, 39.0)), 200.0);
    }
}
