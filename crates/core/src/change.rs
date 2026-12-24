//! Decides when the screen is worth reading again, so that a still screen costs almost nothing.
//!
//! The picture is reduced to a grid of brightness cells. Cells that keep changing (a blinking cursor, falling
//! snow) are marked noisy and don't hold up reading, because waiting for them to settle would wait forever.

use crate::picture::{Picture, Rect};
use std::collections::VecDeque;

pub const CELL: usize = 8;
const DIFF: i32 = 7;

#[derive(Clone, Default, PartialEq)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub v: Vec<u8>,
}

impl Grid {
    pub fn of(p: &Picture) -> Grid {
        let (w, h) = (p.w / CELL, p.h / CELL);
        let mut v = Vec::with_capacity(w * h);
        for cy in 0..h {
            for cx in 0..w {
                let mut s = 0u32;
                for y in (0..CELL).step_by(2) {
                    let i = ((cy * CELL + y) * p.w + cx * CELL) * 4;
                    for q in p.px[i..i + CELL * 4].chunks_exact(8) {
                        s += q[0] as u32 * 29 + q[1] as u32 * 150 + q[2] as u32 * 77;
                    }
                }
                v.push((s >> 12) as u8);
            }
        }
        Grid { w, h, v }
    }

    /// Share of the cells under `r` that differ between two grids.
    pub fn changed_share(&self, o: &Grid, r: &Rect) -> f32 {
        if self.w != o.w || self.h != o.h {
            return 1.0;
        }
        let c = CELL as f32;
        let (x0, y0) = ((r.x0 / c) as usize, (r.y0 / c) as usize);
        let (x1, y1) = (((r.x1 / c).ceil() as usize).min(self.w), ((r.y1 / c).ceil() as usize).min(self.h));
        let (mut n, mut d) = (0, 0);
        for y in y0..y1 {
            for x in x0..x1 {
                n += 1;
                d += (differs(self.v[y * self.w + x], o.v[y * self.w + x])) as usize;
            }
        }
        if n == 0 {
            0.0
        } else {
            d as f32 / n as f32
        }
    }

    /// True when text under `r` is simply dimming into its background (a fade-out card), not changing or disappearing yet.
    pub fn fading_out(&self, old: &Grid, r: &Rect) -> bool {
        if self.w != old.w || self.h != old.h {
            return false;
        }
        let c = CELL as f32;
        let (x0, y0) = ((r.x0 / c) as usize, (r.y0 / c) as usize);
        let (x1, y1) = (((r.x1 / c).ceil() as usize).min(self.w), ((r.y1 / c).ceil() as usize).min(self.h));
        let mut pairs = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * self.w + x;
                pairs.push((old.v[i] as i32, self.v[i] as i32));
            }
        }
        if pairs.len() < 4 {
            return false;
        }
        let mut vals: Vec<i32> = pairs.iter().map(|&(a, _)| a).collect();
        vals.sort_unstable();
        let (lo, hi, med) = (vals[0], vals[vals.len() - 1], vals[vals.len() / 2]);
        if hi - lo < 18 {
            return false;
        }
        let mut border = Vec::new();
        for y in [y0.checked_sub(1), (y1 < self.h).then_some(y1)].into_iter().flatten() {
            for x in x0..x1 {
                let i = y * self.w + x;
                border.push((old.v[i] as i32, self.v[i] as i32));
            }
        }
        for x in [x0.checked_sub(1), (x1 < self.w).then_some(x1)].into_iter().flatten() {
            for y in y0..y1 {
                let i = y * self.w + x;
                border.push((old.v[i] as i32, self.v[i] as i32));
            }
        }
        let bg = if !border.is_empty() {
            let mut still: Vec<i32> = border.iter().filter(|&&(oa, nb)| (oa - nb).abs() <= 8).map(|&(oa, _)| oa).collect();
            if still.len() < 2 || still.len() * 4 < border.len() {
                return false;
            }
            still.sort_unstable();
            let b = still[still.len() / 2];
            let (mut bn, mut bok) = (0usize, 0usize);
            for &(oa, nb) in &border {
                if (oa - b).abs() <= 8 {
                    bn += 1;
                    bok += ((nb - b).abs() <= 12) as usize;
                }
            }
            if bn == 0 || bok * 10 < bn * 9 {
                return false;
            }
            b
        } else if hi - med > med - lo {
            lo
        } else {
            hi
        };
        let (mut bg_n, mut bg_ok) = (0usize, 0usize);
        let (mut fg_n, mut fg_ok, mut sum_a, mut sum_b, mut max_b) = (0usize, 0usize, 0i64, 0i64, 0i32);
        for &(a, b) in &pairs {
            let (da, db) = (a - bg, b - bg);
            if da.abs() <= 8 {
                bg_n += 1;
                bg_ok += (db.abs() <= 12) as usize;
            } else if da.abs() >= 15 {
                fg_n += 1;
                if da * db >= 0 && db.abs() <= da.abs() + 4 {
                    fg_ok += 1;
                }
                sum_a += da.abs() as i64;
                sum_b += db.abs() as i64;
                max_b = max_b.max(db.abs());
            }
        }
        if fg_n < 2 || (bg_n > 0 && bg_ok * 10 < bg_n * 9) || fg_ok * 20 < fg_n * 17 {
            return false;
        }
        sum_b < sum_a && sum_b * 5 >= sum_a && max_b >= 12
    }
}

fn differs(a: u8, b: u8) -> bool {
    (a as i32 - b as i32).abs() > DIFF
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Verdict {
    /// Nothing new since the last read.
    Same,
    /// Something is changing, so wait for it to settle.
    Settling,
    /// Read the screen now.
    Read,
}

#[derive(Default)]
pub struct Watcher {
    last_read: Option<Grid>,
    /// The last few grids. The first is at least `QUIET_MS` old once there are enough.
    past: VecDeque<(u64, Grid)>,
    activity: Vec<u8>,
    changed_at: Option<u64>,
    read_at: u64,
    /// Grows while only noisy areas change, so an animated background is read less and less often.
    calm_wait: u64,
}

impl Watcher {
    pub const QUIET_MS: u64 = 300;
    pub const MAX_WAIT_MS: u64 = 1200;

    pub fn look(&mut self, g: Grid, now: u64) -> Verdict {
        if self.last_read.as_ref().is_none_or(|r| r.w != g.w || r.h != g.h) {
            self.activity = vec![0; g.v.len()];
            self.past.clear();
            self.past.push_back((now, g));
            return Verdict::Read;
        }
        while self.past.len() > 1 && self.past[1].0 + Self::QUIET_MS <= now {
            self.past.pop_front();
        }
        let read = self.last_read.as_ref().unwrap();
        let prev = self.past.back().map_or(read, |p| &p.1);
        let old = self.past.front().map_or(read, |p| &p.1);
        let (mut moving, mut fresh, mut noisy_fresh) = (0usize, 0usize, 0usize);
        for i in 0..g.v.len() {
            let a = &mut self.activity[i];
            // About 2 seconds of steady change marks a cell as noisy.
            *a = if differs(g.v[i], prev.v[i]) { a.saturating_add(12).min(200) } else { a.saturating_sub(5) };
            let noisy = *a > 100;
            let f = differs(g.v[i], read.v[i]);
            if noisy {
                noisy_fresh += f as usize;
            } else {
                // Compared with a moment ago rather than the last picture, so that slow fades count too.
                moving += differs(g.v[i], old.v[i]) as usize;
                fresh += f as usize;
            }
        }
        self.past.push_back((now, g));
        let quiet = moving <= 1 && self.past[0].0 + Self::QUIET_MS <= now;
        if fresh > 1 {
            let since = *self.changed_at.get_or_insert(now);
            return if quiet || now - since >= Self::MAX_WAIT_MS { Verdict::Read } else { Verdict::Settling };
        }
        self.changed_at = None;
        if noisy_fresh > 1 && now - self.read_at >= self.calm_wait {
            self.calm_wait = (self.calm_wait * 2).min(4000);
            return Verdict::Read;
        }
        Verdict::Same
    }

    /// Has this part of the screen stayed the same for a moment? Text that's still fading in or being typed hasn't.
    pub fn steady(&self, r: &Rect) -> bool {
        let (Some(a), Some(b)) = (self.past.front(), self.past.back()) else { return false };
        a.0 + Self::QUIET_MS <= b.0 && (a.1.changed_share(&b.1, r) < 0.02 || b.1.fading_out(&a.1, r))
    }

    /// Share of cells under `r` whose recent motion score is at least `min_activity`.
    pub fn active_share(&self, r: &Rect, min_activity: u8) -> f32 {
        let Some(g) = self.past.back().map(|p| &p.1).or(self.last_read.as_ref()) else { return 0.0 };
        if self.activity.len() != g.w * g.h {
            return 0.0;
        }
        let c = CELL as f32;
        let (x0, y0) = ((r.x0 / c).max(0.0) as usize, (r.y0 / c).max(0.0) as usize);
        let (x1, y1) = (((r.x1 / c).ceil() as usize).min(g.w), ((r.y1 / c).ceil() as usize).min(g.h));
        let (mut n, mut hot) = (0usize, 0usize);
        for y in y0..y1 {
            for x in x0..x1 {
                n += 1;
                hot += (self.activity[y * g.w + x] >= min_activity) as usize;
            }
        }
        if n == 0 {
            0.0
        } else {
            hot as f32 / n as f32
        }
    }

    /// If a line is calm except for an animated icon at its right end, return the X edge that excludes it.
    pub fn active_tail_x(&self, r: &Rect, min_activity: u8) -> Option<f32> {
        let h = r.h();
        if h < 10.0 || r.w() < 2.2 * h {
            return None;
        }
        let g = self.past.back().map(|p| &p.1).or(self.last_read.as_ref())?;
        if self.activity.len() != g.w * g.h {
            return None;
        }
        let c = CELL as f32;
        let (x0, y0) = ((r.x0 / c).max(0.0) as usize, (r.y0 / c).max(0.0) as usize);
        let (x1, y1) = (((r.x1 / c).ceil() as usize).min(g.w), ((r.y1 / c).ceil() as usize).min(g.h));
        if x1 <= x0 + 2 || y1 <= y0 {
            return None;
        }
        let right_hot = (x1.saturating_sub(2).max(x0)..x1).any(|cx| (y0..y1).any(|cy| self.activity[cy * g.w + cx] >= min_activity));
        if !right_hot {
            return None;
        }
        let min_cut = x1.saturating_sub(((2.2 * h) / c).ceil() as usize + 1).max(x0 + 1);
        let (mut cut, mut calm) = (None, 0usize);
        let mut cx = x1;
        while cx > min_cut {
            cx -= 1;
            let col_hot = (y0..y1).any(|cy| self.activity[cy * g.w + cx] >= 24);
            if col_hot {
                cut = Some(cx);
                calm = 0;
            } else {
                calm += 1;
                if calm >= 2 && cut.is_some() {
                    break;
                }
            }
        }
        let cut = cut?;
        let cut_x = (cut * CELL) as f32;
        if cut <= x0 || cut_x - r.x0 < 1.2 * h || r.x1 - cut_x > 2.2 * h + c {
            return None;
        }
        let (mut body_n, mut body_hot) = (0usize, 0usize);
        for y in y0..y1 {
            for x in x0..cut {
                body_n += 1;
                body_hot += (self.activity[y * g.w + x] >= 24) as usize;
            }
        }
        if body_n == 0 || body_hot * 10 > body_n {
            return None;
        }
        Some(cut_x)
    }

    /// Call after reading, with the grid of the picture that was read. `new_text` is whether anything was different.
    pub fn done(&mut self, g: Grid, now: u64, new_text: bool) {
        self.last_read = Some(g);
        self.changed_at = None;
        self.read_at = now;
        if new_text || self.calm_wait == 0 {
            self.calm_wait = 1000;
        }
    }

    pub fn reset(&mut self) {
        *self = Watcher::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grid(f: impl Fn(usize, usize) -> u8) -> Grid {
        Grid { w: 40, h: 30, v: (0..1200).map(|i| f(i % 40, i / 40)).collect() }
    }

    #[test]
    fn a_slow_fade_is_not_read_halfway() {
        let mut w = Watcher::default();
        let at = |v: u8| grid(move |x, y| if (5..15).contains(&x) && y == 5 { v } else { 0 });
        w.look(at(0), 0);
        w.done(at(0), 0, false);
        let r = Rect::new(40.0, 40.0, 120.0, 48.0);
        // 5 steps of brightness per look is less than counts as a change on its own.
        for i in 1..10u64 {
            assert_ne!(w.look(at(i as u8 * 5), i * 110), Verdict::Read, "look {i}");
            assert!(!w.steady(&r) || i < 2);
        }
        let reads = (10..15u64).filter(|i| w.look(at(50), i * 110) == Verdict::Read).count();
        assert!(reads > 0);
        assert!(w.steady(&r));
    }

    #[test]
    fn still_screen_is_read_once() {
        let mut w = Watcher::default();
        let g = grid(|_, _| 50);
        assert_eq!(w.look(g.clone(), 0), Verdict::Read);
        w.done(g.clone(), 0, true);
        for t in 1..50 {
            assert_eq!(w.look(g.clone(), t * 120), Verdict::Same);
        }
    }

    #[test]
    fn typing_is_read_when_it_stops() {
        let mut w = Watcher::default();
        let g = grid(|_, _| 50);
        w.look(g.clone(), 0);
        w.done(g, 0, true);
        for n in 1..6 {
            assert_eq!(w.look(grid(|x, y| if y < 3 && x < n * 3 { 200 } else { 50 }), n as u64 * 120), Verdict::Settling);
        }
        let end = grid(|x, y| if y < 3 && x < 15 { 200 } else { 50 });
        assert_eq!(w.look(end.clone(), 720), Verdict::Settling);
        assert_eq!(w.look(end.clone(), 1030), Verdict::Read);
    }

    #[test]
    fn a_blinking_cursor_does_not_cause_constant_reading() {
        let mut w = Watcher::default();
        let f = |t: u64| grid(move |x, y| if x < 2 && y < 2 { (t % 2) as u8 * 200 } else { 50 });
        w.look(f(0), 0);
        w.done(f(0), 0, true);
        let mut reads = 0;
        for t in 1..200u64 {
            if w.look(f(t), t * 120) == Verdict::Read {
                reads += 1;
                w.done(f(t), t * 120, false);
            }
        }
        assert!(reads < 14, "read {reads} times in 24 seconds");
    }

    #[test]
    fn a_new_line_is_noticed_despite_a_blinking_cursor() {
        let mut w = Watcher::default();
        let f = |t: u64, line: bool| {
            grid(move |x, y| {
                if x < 2 && y < 2 {
                    (t % 2) as u8 * 200
                } else if line && y == 20 {
                    220
                } else {
                    50
                }
            })
        };
        w.look(f(0, false), 0);
        w.done(f(0, false), 0, true);
        for t in 1..60u64 {
            if w.look(f(t, false), t * 120) == Verdict::Read {
                w.done(f(t, false), t * 120, false);
            }
        }
        let seen = (60..66u64).any(|t| w.look(f(t, true), t * 120) == Verdict::Read);
        assert!(seen);
    }

    #[test]
    fn a_fading_out_card_counts_as_steady_until_gone() {
        let mut w = Watcher::default();
        let at = |v: u8| grid(move |x, y| if (5..15).contains(&x) && y == 5 { v } else { 0 });
        let r = Rect::new(40.0, 40.0, 120.0, 56.0);
        let start = at(200);
        w.look(start.clone(), 0);
        w.done(start.clone(), 0, true);
        let mut t = 110u64;
        for v in [180u8, 160, 140, 120, 100, 80, 60, 50] {
            let g = at(v);
            assert!(g.fading_out(&start, &r), "expected fading_out at v={v}");
            w.look(g, t);
            if t >= 330 {
                assert!(w.steady(&r), "expected steady at v={v}, t={t}");
            }
            t += 110;
        }
        assert!(!at(0).fading_out(&start, &r));
    }

    #[test]
    fn fade_in_typing_and_hover_are_not_fading_out() {
        let r = Rect::new(40.0, 40.0, 120.0, 56.0);
        let card = |v: u8| grid(move |x, y| if (5..15).contains(&x) && y == 5 { v } else { 0 });
        // Fade-in brightens instead of dimming.
        assert!(!card(150).fading_out(&card(50), &r));
        // Typing lights up cells that were background.
        let half = grid(|x, y| if (5..10).contains(&x) && y == 5 { 200 } else { 0 });
        let full = grid(|x, y| if (5..15).contains(&x) && y == 5 { 200 } else { 0 });
        assert!(!full.fading_out(&half, &r));
        // Hover changes the background colour behind the text, in either direction.
        let btn = |bg: u8| grid(move |x, y| if (7..13).contains(&x) && y == 5 { 240 } else { bg });
        assert!(!btn(32).fading_out(&btn(64), &r));
        assert!(!btn(64).fading_out(&btn(32), &r));
    }

    #[test]
    fn a_fading_line_touching_another_fading_line_is_still_fading_out() {
        // Three tightly stacked lines on black where top & bottom border rows also hold fading text.
        let stacked = |v: u8| grid(move |x, y| if (5..13).contains(&x) && (4..=6).contains(&y) { v } else { 0 });
        let r = Rect::new(40.0, 40.0, 120.0, 48.0);
        assert!(stacked(120).fading_out(&stacked(200), &r));
        assert!(!stacked(0).fading_out(&stacked(200), &r));
    }

    #[test]
    fn an_animated_trailing_icon_is_located_as_active_tail() {
        let mut w = Watcher::default();
        let line = |t: u64| {
            grid(move |x, y| {
                if (4..18).contains(&x) && (10..14).contains(&y) {
                    200
                } else if (20..22).contains(&x) && (10..14).contains(&y) {
                    if t % 2 == 0 {
                        220
                    } else {
                        20
                    }
                } else {
                    0
                }
            })
        };
        let g0 = line(0);
        w.look(g0.clone(), 0);
        w.done(g0.clone(), 0, true);
        for t in 1..9u64 {
            w.look(line(t), t * 110);
        }
        let r = Rect::new(32.0, 80.0, 176.0, 112.0);
        let cut_x = w.active_tail_x(&r, 72).expect("expected blinking tail to be detected");
        assert!(cut_x <= 160.0 && cut_x >= 144.0, "unexpected cut_x={cut_x}");
        let trimmed = Rect::new(r.x0, r.y0, cut_x, r.y1);
        assert_eq!(line(1).changed_share(&g0, &trimmed), 0.0);
    }

    #[test]
    fn full_line_motion_and_typing_are_not_active_tails() {
        let mut w = Watcher::default();
        let move_all = |t: u64| {
            grid(move |x, y| {
                if (4..22).contains(&x) && (10..14).contains(&y) {
                    if t % 2 == 0 {
                        200
                    } else {
                        20
                    }
                } else {
                    0
                }
            })
        };
        w.look(move_all(0), 0);
        w.done(move_all(0), 0, true);
        for t in 1..9u64 {
            w.look(move_all(t), t * 110);
        }
        let r = Rect::new(32.0, 80.0, 176.0, 112.0);
        assert_eq!(w.active_tail_x(&r, 72), None);

        // Single-pass typing at the right end only adds +12 activity, below 72.
        let mut wt = Watcher::default();
        let base = grid(|x, y| if (4..18).contains(&x) && (10..14).contains(&y) { 200 } else { 0 });
        let typed = grid(|x, y| if (4..22).contains(&x) && (10..14).contains(&y) { 200 } else { 0 });
        wt.look(base.clone(), 0);
        wt.done(base, 0, true);
        wt.look(typed, 110);
        assert_eq!(wt.active_tail_x(&r, 72), None);

        // A 3-frame trailing letter fade-in reaches activity 36, still well below 72.
        let mut wf = Watcher::default();
        let fade = |v: u8| {
            grid(move |x, y| {
                if (4..18).contains(&x) && (10..14).contains(&y) {
                    200
                } else if (20..22).contains(&x) && (10..14).contains(&y) {
                    v
                } else {
                    0
                }
            })
        };
        wf.look(fade(0), 0);
        wf.done(fade(0), 0, true);
        for (i, v) in [70u8, 140, 200].into_iter().enumerate() {
            wf.look(fade(v), (i as u64 + 1) * 110);
        }
        assert_eq!(wf.active_tail_x(&r, 72), None);
    }
}
