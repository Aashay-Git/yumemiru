//! Text that isn't level: how far it's tilted, and a straightened copy of that part of the screen.

use crate::picture::{luma, Picture, Rect};

/// A tilted part of the screen, seen as if it were level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Degrees. Above zero the text runs down to the right.
    pub angle: f32,
    /// Where the straightened copy starts, along the text and across it.
    pub x0: f32,
    pub y0: f32,
    pub w: usize,
    pub h: usize,
}

fn level(angle: f32, x: f32, y: f32) -> (f32, f32) {
    let (s, c) = angle.to_radians().sin_cos();
    (x * c + y * s, y * c - x * s)
}

fn around(points: [(f32, f32); 4]) -> Rect {
    points.iter().fold(Rect::new(f32::MAX, f32::MAX, f32::MIN, f32::MIN), |r, p| {
        Rect::new(r.x0.min(p.0), r.y0.min(p.1), r.x1.max(p.0), r.y1.max(p.1))
    })
}

fn corners(r: &Rect) -> [(f32, f32); 4] {
    [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)]
}

impl Turn {
    /// The straightened copy that covers this part of the screen.
    pub fn over(angle: f32, r: &Rect) -> Turn {
        let q = around(corners(r).map(|(x, y)| level(angle, x, y)));
        let (x0, y0) = (q.x0.floor(), q.y0.floor());
        Turn { angle, x0, y0, w: (q.x1 - x0).ceil().max(1.0) as usize, h: (q.y1 - y0).ceil().max(1.0) as usize }
    }

    pub fn to_screen(&self, x: f32, y: f32) -> (f32, f32) {
        let (s, c) = self.angle.to_radians().sin_cos();
        let (u, v) = (x + self.x0, y + self.y0);
        (u * c - v * s, u * s + v * c)
    }

    /// The part of the screen that a piece of the copy covers.
    pub fn on_screen(&self, r: &Rect) -> Rect {
        around(corners(r).map(|(x, y)| self.to_screen(x, y)))
    }

    /// Where a point of the screen is in the copy.
    pub fn from_screen(&self, x: f32, y: f32) -> (f32, f32) {
        let (u, v) = level(self.angle, x, y);
        (u - self.x0, v - self.y0)
    }

    pub fn straighten(&self, p: &Picture) -> Picture {
        let mut out = Picture::new(self.w, self.h);
        if p.w < 2 || p.h < 2 {
            return out;
        }
        let (s, c) = self.angle.to_radians().sin_cos();
        let (mx, my) = ((p.w - 1) as f32 - 0.001, (p.h - 1) as f32 - 0.001);
        for (y, row) in out.px.chunks_exact_mut(self.w * 4).enumerate() {
            // Middle of a pixel to middle of a pixel.
            let (fx, fy) = self.to_screen(0.5, y as f32 + 0.5);
            for (x, d) in row.chunks_exact_mut(4).enumerate() {
                let (sx, sy) = ((fx + x as f32 * c - 0.5).clamp(0.0, mx), (fy + x as f32 * s - 0.5).clamp(0.0, my));
                let (ix, iy) = (sx as usize, sy as usize);
                let (ax, ay) = (((sx - ix as f32) * 256.0) as u32, ((sy - iy as f32) * 256.0) as u32);
                let i = (iy * p.w + ix) * 4;
                let j = i + p.w * 4;
                for k in 0..3 {
                    let t = p.px[i + k] as u32 * (256 - ax) + p.px[i + 4 + k] as u32 * ax;
                    let b = p.px[j + k] as u32 * (256 - ax) + p.px[j + 4 + k] as u32 * ax;
                    d[k] = ((t * (256 - ay) + b * ay + (1 << 15)) >> 16) as u8;
                }
                d[3] = 255;
            }
        }
        out
    }
}

/// How far the text around here is tilted, and how clearly: 1 is as good as any other angle.
/// Looked at along the right angle, lines of text and the gaps between them separate best.
pub fn tilt(p: &Picture, r: &Rect) -> Option<(f32, f32)> {
    let (cx, cy) = ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
    // A disc, so that no angle has an advantage.
    let radius = (r.w() / 2.0 + r.h() * 0.5).max(r.h() * 1.6);
    const N: i32 = 80;
    let k = (radius / N as f32).max(0.75);
    let n = (radius / k) as i32;
    let side = (2 * n + 2) as usize;
    let mut l = vec![0f32; side * side];
    for y in 0..side {
        for x in 0..side {
            let at = |o: f32, v: usize, max: usize| ((o + (v as f32 - n as f32) * k).max(0.0) as usize).min(max - 1);
            // Two points a pixel, or thin strokes would be skipped in large text.
            let (sx, sy, half) = (at(cx, x, p.w), at(cy, y, p.h), (k / 2.0) as usize);
            let (ex, ey) = ((sx + half).min(p.w - 1), (sy + half).min(p.h - 1));
            l[y * side + x] =
                (luma(p.at(sx, sy)) as f32 + luma(p.at(ex, sy)) as f32 + luma(p.at(sx, ey)) as f32 + luma(p.at(ex, ey)) as f32) / 4.0;
        }
    }
    let mut dots: Vec<(f32, f32, f32)> = Vec::new();
    for y in 0..2 * n {
        for x in 0..2 * n {
            let (dx, dy) = (x - n, y - n);
            if dx * dx + dy * dy > n * n {
                continue;
            }
            let i = y as usize * side + x as usize;
            let e = (l[i] - l[i + 1]).abs() + (l[i] - l[i + side]).abs();
            if e > 24.0 {
                dots.push((dx as f32, dy as f32, e.min(200.0)));
            }
        }
    }
    if dots.len() < 60 {
        return None;
    }
    let mut bins = vec![0f32; (2 * n + 4) as usize];
    let mut sharp = |a: f32| {
        bins.fill(0.0);
        let (s, c) = a.to_radians().sin_cos();
        for &(x, y, e) in &dots {
            let v = y * c - x * s + n as f32 + 1.0;
            let i = v as usize;
            let f = v - i as f32;
            bins[i] += e * (1.0 - f);
            bins[i + 1] += e * f;
        }
        bins.windows(2).map(|w| (w[1] - w[0]) * (w[1] - w[0])).sum::<f32>()
    };
    let mut all: Vec<(f32, f32)> = (-45..=45).map(|a| (a as f32, sharp(a as f32))).collect();
    let mut best = all.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
    for d in [-0.75, -0.5, -0.25, 0.25, 0.5, 0.75] {
        let (a, v) = (best.0 + d, sharp(best.0 + d));
        if v > best.1 {
            best = (a, v);
        }
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    Some((best.0, best.1 / all[all.len() / 2].1.max(1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two rows of dark blocks with gaps, like lines of text, on a light page.
    fn page(angle: f32) -> Picture {
        let mut p = Picture::new(400, 300);
        for y in 0..300 {
            for x in 0..400 {
                let (u, v) = level(angle, x as f32 - 200.0, y as f32 - 150.0);
                let row = (-34.0..-10.0).contains(&v) || (10.0..34.0).contains(&v);
                let ink = row && u.abs() < 110.0 && (u + 200.0) % 26.0 < 20.0 && ((u + 200.0) % 26.0 < 5.0 || (v + 50.0) % 11.0 < 5.0);
                p.px[(y * 400 + x) * 4..][..4].copy_from_slice(&if ink { [20, 20, 20, 255] } else { [240, 240, 240, 255] });
            }
        }
        p
    }

    #[test]
    fn the_tilt_of_text_is_found_whichever_way_it_leans() {
        for a in [-38.0, -12.0, -5.0, 0.0, 4.0, 18.0, 30.0] {
            let (found, clear) = tilt(&page(a), &Rect::new(110.0, 110.0, 290.0, 145.0)).unwrap();
            assert!((found - a).abs() <= 1.0 && clear > 3.0, "{a}: {found} x{clear}");
        }
    }

    #[test]
    fn a_plain_area_has_no_tilt() {
        assert_eq!(tilt(&Picture::new(400, 300), &Rect::new(110.0, 110.0, 290.0, 145.0)), None);
    }

    #[test]
    fn straightened_places_lead_back_to_the_screen() {
        let t = Turn::over(20.0, &Rect::new(100.0, 80.0, 300.0, 220.0));
        for (x, y) in [(100.0, 80.0), (300.0, 220.0), (210.0, 90.0)] {
            let (u, v) = t.from_screen(x, y);
            assert!(u >= -0.01 && v >= -0.01 && u <= t.w as f32 + 0.01 && v <= t.h as f32 + 0.01);
            let (a, b) = t.to_screen(u, v);
            assert!((a - x).abs() < 0.01 && (b - y).abs() < 0.01);
        }
    }

    #[test]
    fn a_tilted_line_is_level_in_the_copy() {
        let p = page(15.0);
        let flat = Turn::over(15.0, &Rect::new(60.0, 60.0, 340.0, 240.0)).straighten(&p);
        let (found, _) =
            tilt(&flat, &Rect::new(flat.w as f32 * 0.25, flat.h as f32 * 0.35, flat.w as f32 * 0.75, flat.h as f32 * 0.5)).unwrap();
        assert!(found.abs() <= 1.0, "{found}");
    }
}
