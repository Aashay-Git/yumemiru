//! Watches the game window, reads new text and keeps the shared scene up to date.

use crate::capture::Capture;
use crate::engine::{Careful, Engine};
use crate::log;
use crate::scene::{Item, Shared};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsIconic;
use yumemiru_core::change::{Grid, Verdict, Watcher};
use yumemiru_core::layout::{columns, could_be_stray, paragraphs, shared_edge, small_over, stray_marks, tall_para, Line, Para};
use yumemiru_core::paint;
use yumemiru_core::picture::{luma, Picture, Rect};
use yumemiru_core::text;
use yumemiru_core::turn::{tilt, Turn};
use yumemiru_reader::{Reader, Reading, StrongReader};

const LOOK_EVERY: u64 = 110;
/// If more than this share of a paragraph's area has changed, its text is gone.
const GONE: f32 = 0.28;
/// Activity score (~6+ changing frames) required before treating a right-end cell as an animated waiting icon.
const ICON_ACTIVITY: u8 = 72;

fn has_line_below(r: &Rect, others: &[Rect]) -> bool {
    let h = r.h();
    others.iter().any(|o| o != r && o.y0 > r.y1 - 0.5 * h && o.y0 < r.y1 + 1.0 * h && o.x0 < r.x1 && r.x0 < o.x1 + 2.0 * h)
}

struct Known {
    rect: Rect,
    /// The whole line as it was found, before an icon at its end was cut off.
    full: Rect,
    small: Vec<u8>,
    reading: Reading,
    waiting: bool,
}

/// A tilted part of the screen, straightened and read.
pub struct Page {
    pub turn: Turn,
    pub pic: Picture,
    pub paras: Vec<Para>,
    /// The part of the screen it was made from, and what that looked like.
    from: Rect,
    small: Vec<u8>,
}

/// Text that's tilted less than this is read and drawn as if it were level.
const LEAN: f32 = 3.0;

/// How many sentences may wait for the careful reader at once.
const MOST_SPLIT: usize = 6;

pub struct Eyes {
    reader: Reader,
    known: Vec<Known>,
    desk: Arc<Desk>,
    /// Lines the strong reader hasn't settled yet.
    pub waiting: Vec<Rect>,
    /// The lines of paragraphs that are held back because one of their lines is still being read.
    pub settling: Vec<Rect>,
    /// What was read but isn't Japanese: MP, a date, a number.
    pub others: Vec<Rect>,
    /// Tilted parts of the screen, each with its own angle.
    pub pages: Vec<Page>,
    /// How far each find is tilted, so it's only worked out once.
    leans: Vec<(Rect, Vec<u8>, Option<f32>)>,
    /// Blocks of text from top to bottom that were read: where, what they looked like, and what was said about them.
    blocks: Vec<(Rect, Vec<u8>, String)>,
    /// Parts of the screen the player doesn't want translated, as shares of its size.
    pub ignore: Vec<Rect>,
    /// Logos and faint text the player asked for with a rescan. Kept while they stay on screen.
    wanted: Vec<Rect>,
}

/// Is this place on the screen one of the lines that were read on a tilted page?
fn on_page(turn: &Turn, paras: &[Para], r: &Rect) -> bool {
    let (x, y) = turn.from_screen((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0);
    paras.iter().flat_map(|p| &p.lines).any(|l| l.x0 <= x && x <= l.x1 && l.y0 <= y && y <= l.y1)
}

/// Which of several tilted pages a point of the screen belongs to: the one with the nearest line.
fn sheet_at(sheets: &[Vec<Rect>], (x, y): (f32, f32)) -> Option<usize> {
    let far = |r: &Rect| (r.x0 - x).max(x - r.x1).max(0.0).hypot((r.y0 - y).max(y - r.y1).max(0.0));
    let near = |v: &[Rect]| v.iter().map(far).fold(f32::MAX, f32::min);
    // Tilted lines have wide boxes that reach into each other: then the one whose middle is nearer.
    let middle = |v: &[Rect]| v.iter().map(|r| ((r.x0 + r.x1) / 2.0 - x).hypot((r.y0 + r.y1) / 2.0 - y)).fold(f32::MAX, f32::min);
    (0..sheets.len()).min_by(|&a, &b| near(&sheets[a]).total_cmp(&near(&sheets[b])).then(middle(&sheets[a]).total_cmp(&middle(&sheets[b]))))
}

fn small(p: &Picture, r: &Rect) -> Vec<u8> {
    let c = p.crop(r);
    let (w, h) = ((c.w / 3).max(1), (c.h / 3).max(1));
    c.resize_bgr(w, h).chunks_exact(3).map(|q| luma([q[0], q[1], q[2]]) as u8).collect()
}

fn alike(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 36).count() * 400 <= a.len()
}

/// A line for the strong reader: where it is and what the quick readers made of it.
struct Job {
    hash: u64,
    rect: Rect,
    quick: String,
    pic: Picture,
}

/// Questions for the strong reader and its answers. It needs up to a second for a line, so it works on its own thread
/// while the rest of the screen carries on.
#[derive(Default)]
pub struct Desk {
    state: Mutex<Papers>,
    asked: Condvar,
    /// An answer has come in since the last look.
    news: AtomicBool,
}

#[derive(Default)]
struct Papers {
    jobs: Vec<Job>,
    /// What was said about a picture, so it never sees the same one twice.
    said: HashMap<u64, Option<String>>,
    /// The same by place and first impression, for a line whose background moves and is a new picture every time.
    placed: Vec<(Rect, String, Option<String>)>,
    /// Goes up when everything is forgotten, so a late answer isn't kept.
    round: u32,
}

impl Desk {
    fn forget(&self) {
        let mut s = self.state.lock().unwrap();
        *s = Papers { round: s.round + 1, ..Papers::default() };
    }

    fn work(&self, sh: &Shared, engine: &Careful) {
        while !sh.stopping() {
            let mut s = self.state.lock().unwrap();
            if s.jobs.is_empty() {
                s = self.asked.wait_timeout(s, Duration::from_millis(500)).unwrap().0;
            }
            if s.jobs.is_empty() {
                continue;
            }
            let (job, round) = (s.jobs.remove(0), s.round);
            drop(s);
            let engine = engine.read().unwrap().clone();
            let said = engine.and_then(|e| e.read(&job.pic));
            let mut s = self.state.lock().unwrap();
            if s.round == round {
                s.said.insert(job.hash, said.clone());
                s.placed.retain(|o| o.0.iou(&job.rect) < 0.5);
                s.placed.push((job.rect, job.quick, said));
                self.news.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// How to use the strong reader.
#[derive(Clone, Copy)]
pub enum Strong<'a> {
    No,
    /// Wait for every answer (single pictures).
    Wait(&'a Engine),
    /// Leave the question on the desk and read on (a running game).
    Later,
}

struct Memo<'a> {
    how: Strong<'a>,
    desk: &'a Desk,
    rect: Rect,
    quick: String,
    pending: std::cell::Cell<bool>,
    /// How different the first impression may be from an earlier one of the same place to take over its answer.
    near: f32,
}

impl StrongReader for Memo<'_> {
    fn read(&self, p: &Picture) -> Option<String> {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in p.resize_bgr(48, 16) {
            h = (h ^ (b >> 4) as u64).wrapping_mul(0x100000001b3);
        }
        let mut s = self.desk.state.lock().unwrap();
        if let Some(t) = s.said.get(&h) {
            return t.clone();
        }
        if let Some(o) =
            s.placed.iter().find(|o| (o.1 == self.quick || text::distance(&o.1, &self.quick) < self.near) && o.0.iou(&self.rect) > 0.7)
        {
            return o.2.clone();
        }
        match self.how {
            Strong::No => None,
            Strong::Wait(e) => {
                let t = e.read(p);
                s.said.insert(h, t.clone());
                t
            }
            Strong::Later => {
                // Only the newest picture of each place is worth asking about.
                s.jobs.retain(|j| j.rect.iou(&self.rect) < 0.5);
                s.jobs.push(Job { hash: h, rect: self.rect, quick: self.quick.clone(), pic: p.clone() });
                self.desk.asked.notify_one();
                self.pending.set(true);
                None
            }
        }
    }
}

impl Eyes {
    pub fn open(root: &Path) -> Result<Eyes, yumemiru_reader::Error> {
        Ok(Eyes {
            reader: Reader::open(&root.join("runtime/ocr"), 4)?,
            known: vec![],
            desk: Arc::default(),
            waiting: vec![],
            settling: vec![],
            others: vec![],
            wanted: vec![],
            pages: vec![],
            leans: vec![],
            blocks: vec![],
            ignore: vec![],
        })
    }

    /// Reads tilted text from straightened copies, every page at its own angle. Gives back the finds that are level.
    fn straighten(&mut self, p: &Picture, all: Vec<(Rect, f32)>, deep: bool) -> Result<Vec<(Rect, f32)>, yumemiru_reader::Error> {
        if deep {
            self.pages.clear();
        }
        let old = std::mem::take(&mut self.leans);
        for (r, _) in &all {
            let s = small(p, r);
            let was = old.iter().find(|o| o.0.iou(r) > 0.9 && alike(&o.1, &s)).map(|o| o.2);
            let lean = was.unwrap_or_else(|| tilt(p, r).filter(|t| t.0.abs() >= LEAN && t.1 >= 10.0).map(|t| t.0));
            self.leans.push((*r, s, lean));
        }
        // On a busy background a short word seems to lean with the scenery. By itself that's no proof.
        let alone = |i: usize, v: &[(Rect, Vec<u8>, Option<f32>)]| {
            let r = &v[i].0;
            r.w() < 6.0 * r.h()
                && !v.iter().enumerate().any(|(j, o)| {
                    j != i
                        && o.2.zip(v[i].2).is_some_and(|(a, b)| (a - b).abs() <= 1.5)
                        && o.0.grow(r.h() * 3.0, r.h() * 3.0, p.w, p.h).overlap(r) > 0.0
                })
        };
        let leans: Vec<(Rect, Option<f32>)> = (0..self.leans.len())
            .map(|i| (self.leans[i].0, self.leans[i].2.filter(|a| a.abs() >= 12.0 || !alone(i, &self.leans))))
            .collect();
        // Finds that are close together and lean the same way are one page.
        let mut groups: Vec<(f32, Vec<usize>, Rect)> = Vec::new();
        for (i, (r, lean)) in leans.iter().enumerate() {
            let Some(a) = *lean else { continue };
            let wide = r.grow(r.h() * 2.0 + r.w() * 0.25, r.h() * 2.5 + r.w() * 0.25, p.w, p.h);
            let mut one = (a, vec![i], wide);
            while let Some(k) = groups.iter().position(|g| {
                (g.0 - one.0).abs() <= 1.5
                    && g.2.overlap(&one.2) > 0.0
                    && g.2.x0 < one.2.x1
                    && one.2.x0 < g.2.x1
                    && g.2.y0 < one.2.y1
                    && one.2.y0 < g.2.y1
            }) {
                let g = groups.swap_remove(k);
                one.1.extend(g.1);
                one.2 = one.2.union(&g.2);
                let mut v: Vec<f32> = one.1.iter().filter_map(|&i| leans[i].1).collect();
                v.sort_by(f32::total_cmp);
                one.0 = v[v.len() / 2];
            }
            groups.push(one);
        }
        let sheets: Vec<Vec<Rect>> = groups.iter().map(|g| g.1.iter().map(|&i| leans[i].0).collect()).collect();
        let mut old = std::mem::take(&mut self.pages);
        let mut skip = vec![false; all.len()];
        for (n, (angle, members, from)) in groups.into_iter().enumerate() {
            let s = small(p, &from);
            let page = match old.iter().position(|o| o.from == from && (o.turn.angle - angle).abs() < 0.6 && alike(&o.small, &s)) {
                Some(i) => old.swap_remove(i),
                None => {
                    let turn = Turn::over(angle, &from);
                    let pic = turn.straighten(p);
                    let paras = self.read_page(p, &pic, deep, |r| {
                        sheet_at(&sheets, turn.to_screen((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)) == Some(n)
                    })?;
                    Page { turn, pic, paras, from, small: s }
                }
            };
            for i in members {
                // Strongly tilted text that can't be read even when it's straight is certainly not read well tilted.
                skip[i] = !page.paras.is_empty() || angle.abs() >= 2.0 * LEAN;
            }
            self.pages.push(page);
        }
        // A short line doesn't always show its own angle clearly. When a tilted page has read it, reading it here too would
        // draw it twice.
        for (i, (r, _)) in all.iter().enumerate() {
            skip[i] |= self.pages.iter().any(|g| on_page(&g.turn, &g.paras, r));
        }
        Ok(all.into_iter().zip(skip).filter(|(_, s)| !s).map(|(f, _)| f).collect())
    }

    /// Text from top to bottom. The quick readers can't read that. The careful one learned from comics, and reads a whole
    /// block at once.
    fn read_tall(&mut self, p: &Picture, blocks: Vec<Vec<Rect>>, strong: Strong) -> (Vec<Para>, Vec<Rect>) {
        let (mut paras, mut waiting, mut now) = (Vec::new(), Vec::new(), Vec::new());
        for cols in blocks {
            let w = cols.iter().map(Rect::w).sum::<f32>() / cols.len() as f32;
            let all = cols.iter().skip(1).fold(cols[0], |r, c| r.union(c)).grow(0.2 * w, 0.2 * w, p.w, p.h);
            let old = self.blocks.iter().find(|b| b.0.iou(&all) > 0.9 && alike(&b.1, &small(p, &b.0)));
            let (at, look, said) = match old {
                Some(b) => (b.0, b.1.clone(), Some(b.2.clone())),
                None => {
                    let look = small(p, &all);
                    let mut pic = p.crop(&all);
                    let k = (900_000.0 / (pic.w * pic.h) as f32).sqrt();
                    if k < 1.0 {
                        pic = pic.resized((pic.w as f32 * k) as usize, (pic.h as f32 * k) as usize);
                    }
                    let quick = look.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ (b >> 4) as u64).wrapping_mul(0x100000001b3));
                    let desk = self.desk.clone();
                    let m =
                        Memo { how: strong, desk: &desk, rect: all, quick: format!("{quick:x}"), pending: Default::default(), near: 0.0 };
                    let said = m.read(&pic);
                    if m.pending.get() {
                        waiting.extend(&cols);
                    }
                    (all, look, said)
                }
            };
            let Some(said) = said else { continue };
            paras.extend(tall_para(cols, &said));
            now.push((at, look, said));
        }
        self.blocks = now;
        (paras, waiting)
    }

    /// `mine` tells whether a line of the copy belongs to this page.
    fn read_page(
        &mut self,
        p: &Picture,
        pic: &Picture,
        deep: bool,
        mine: impl Fn(&Rect) -> bool,
    ) -> Result<Vec<Para>, yumemiru_reader::Error> {
        let found: Vec<(Rect, f32)> = self.reader.find(pic, 0.35)?;
        let solid: Vec<Rect> = found.iter().map(|f| f.0).collect();
        let mut lines = Vec::new();
        for (r, found_sure) in found {
            // The copy also shows some of what's around the page: level text, or a page with another angle.
            if !mine(&r) || (r.h() >= 0.13 * p.h as f32 && !deep) || tilt(pic, &r).is_some_and(|t| t.0.abs() > 2.0 && t.1 >= 10.0) {
                continue;
            }
            let full = paint::stretch(pic, &r, &solid);
            let (mut rect, mut reading) = (full, self.reader.read(pic, &full, None)?);
            if full != r && reading.sure < 0.85 {
                let short = self.reader.read(pic, &r, None)?;
                if short.sure > reading.sure {
                    (rect, reading) = (r, short);
                }
            }
            if text::japanese_count(&reading.text) < 2
                || text::garbled(&reading.text)
                || (reading.doubtful && (found_sure < 0.6 || reading.sure < 0.5))
            {
                continue;
            }
            lines.push(Line { rect, text: reading.text, sure: reading.sure, tone: paint::tone(pic, &rect) });
        }
        Ok(paragraphs(lines))
    }

    /// Read every line in the picture. Lines that look the same as last time aren't read again.
    /// `publish` gets a first version before the slow reader is used, if it's needed at all.
    pub fn read(&mut self, p: &Picture, strong: Strong, deep: bool, watch: Option<&Watcher>) -> Result<Vec<Para>, yumemiru_reader::Error> {
        let is_logo = |r: &Rect| r.h() >= 0.1 * p.h as f32;
        let mut all = self.reader.find(p, 0.1)?;
        let (w, h) = (p.w as f32, p.h as f32);
        let off = |r: &Rect| {
            let (x, y) = ((r.x0 + r.x1) / 2.0 / w, (r.y0 + r.y1) / 2.0 / h);
            self.ignore.iter().any(|a| a.x0 <= x && x <= a.x1 && a.y0 <= y && y <= a.y1)
        };
        all.retain(|f| !off(&f.0));
        if deep {
            self.known.clear();
            self.desk.forget();
            self.blocks.clear();
            self.wanted = all.iter().filter(|f| f.1 > 0.2 && (is_logo(&f.0) || f.1 <= 0.35)).map(|f| f.0).collect();
        }
        let blocks = columns(&mut all, p.h as f32);
        let (tall, tall_waiting) = self.read_tall(p, blocks, strong);
        let all = self.straighten(p, all, deep)?;
        let asked = |r: &Rect| self.wanted.iter().any(|w| w.iou(r) > 0.5);
        let (mut found, faint): (Vec<_>, Vec<_>) = all.into_iter().partition(|f| f.1 > 0.35 || (f.1 > 0.15 && asked(&f.0)));
        // A small word on its own, like キー next to a drawn key, hardly looks like text to the finder. If both quick readers
        // are sure of the same word, it's one: they never were for a hundred pieces of scenery.
        for (r, _) in faint.iter().filter(|f| f.1 > 0.2 && f.0.h() >= 12.0 && f.0.h() < 0.05 * h && f.0.w() > 1.6 * f.0.h()) {
            let word = self.reader.read(p, r, None)?;
            if word.sure >= 0.95
                && !word.doubtful
                && text::looks_like_label(&word.text)
                && found.iter().all(|f: &(Rect, f32)| f.0.overlap(r) == 0.0)
            {
                found.push((*r, 0.5));
            }
        }
        let raw_solid: Vec<Rect> = found.iter().map(|f| f.0).collect();
        let mut marks = Vec::new();
        for (r, _) in faint.iter().filter(|f| could_be_stray(&f.0, &raw_solid)) {
            marks.push((*r, self.reader.read(p, r, None)?.text));
        }
        // Very large lettering is a logo. It's art, so it's left alone unless the player asks for a deep scan.
        let found: Vec<_> = found.into_iter().filter(|f| !is_logo(&f.0) || asked(&f.0)).collect();
        let found: Vec<_> = if let Some(w) = watch {
            let rects: Vec<Rect> = found.iter().map(|f| f.0).collect();
            found
                .into_iter()
                .filter(|(r, _)| {
                    let h = r.h();
                    if r.w() > 2.2 * h || w.active_share(r, ICON_ACTIVITY) < 0.25 {
                        return true;
                    }
                    let has_calm_left = rects.iter().any(|o| {
                        if o == r {
                            return false;
                        }
                        let shared_y = o.y1.min(r.y1) - o.y0.max(r.y0);
                        o.x1 <= r.x0 + 0.5 * h && r.x0 - o.x1 < 1.2 * h && shared_y > 0.5 * o.h().min(h) && w.active_share(o, 36) < 0.15
                    });
                    !has_calm_left
                })
                .collect()
        } else {
            found
        };
        let whole: Vec<Rect> = found.iter().map(|f| f.0).collect();
        let found: Vec<(Rect, f32)> =
            found.iter().zip(paint::part_columns(p, &whole)).flat_map(|(f, v)| v.into_iter().map(|r| (r, f.1))).collect();
        let whole: Vec<Rect> = found.iter().map(|f| f.0).collect();
        let found: Vec<_> = found
            .into_iter()
            .flat_map(|(r, s)| match paint::split_columns(p, &r, &whole) {
                Some((a, b)) => vec![(a, s), (b, s)],
                None => vec![(r, s)],
            })
            .collect();
        let mut symbols = Vec::new();
        let mut parted = Vec::with_capacity(found.len());
        for (r, s) in found {
            let (words, v) = paint::ratings(p, &r);
            // うわああああ is a shape again and again too. What reads as letters stays text.
            let mut letters = false;
            for m in &v {
                let q = self.reader.read(p, m, None)?;
                letters |= q.sure >= 0.6 && text::same_letters(&q.text);
            }
            if letters {
                parted.push((r, s));
            } else {
                symbols.extend(v);
                parted.extend(words.into_iter().map(|w| (w, s)));
            }
        }
        let mut found = parted;
        found.retain(|f| symbols.iter().all(|m| m.overlap(&f.0) < 0.6 * f.0.w() * f.0.h()));
        // Symbols are walls for the letters beside them.
        let solid: Vec<Rect> = found.iter().map(|f| f.0).chain(symbols.iter().copied()).collect();
        let marks = stray_marks(&marks, &solid);
        let mut now: Vec<Known> = Vec::with_capacity(found.len());
        let mut unsure = Vec::new();
        let mut plan = Vec::with_capacity(found.len());
        for (short, found_sure) in &found {
            let mut full = paint::stretch(p, short, &solid);
            let mut base = *short;
            if let Some(x) = paint::after_icon(p, &full).or_else(|| paint::after_arrow(p, &full)) {
                (full.x0, base.x0) = (x, base.x0.max(x));
            }
            if !has_line_below(short, &solid) {
                if let Some(cut_x) = watch.and_then(|w| w.active_tail_x(&full, ICON_ACTIVITY)) {
                    full.x1 = full.x1.min(cut_x);
                }
                if let Some(cut_x) = watch.and_then(|w| w.active_tail_x(&base, ICON_ACTIVITY)) {
                    base.x1 = base.x1.min(cut_x);
                }
            }
            // One more letter hardly changes the size of a long line, so look at the ends too.
            let grown = |k: &Known| full.x1 - k.full.x1 > 0.3 * full.h() || k.full.x0 - full.x0 > 0.3 * full.h();
            let old = if deep {
                None
            } else {
                self.known.iter().position(|k| {
                    !k.waiting && !grown(k) && k.rect.iou(&full).max(k.full.iou(&full)) > 0.9 && alike(&k.small, &small(p, &k.rect))
                })
            };
            plan.push((short, found_sure, full, base, old));
        }
        // A menu page has dozens of words. Reading them together is much faster than one after the other.
        let fresh: Vec<Rect> = plan.iter().filter(|x| x.4.is_none()).map(|x| x.2).collect();
        self.reader.prepare(p, &fresh)?;
        for (short, found_sure, full, base, old) in plan {
            match old.map(|i| &self.known[i]) {
                Some(k) => {
                    now.push(Known { rect: k.rect, full: k.full, small: k.small.clone(), reading: k.reading.clone(), waiting: false })
                }
                None => {
                    let mut r = full;
                    let mut reading = self.reader.read(p, &r, None)?;
                    // 多い。0: the 0 was a scribble on the page behind the text.
                    if full != base
                        && reading.text.ends_with(|c: char| c.is_ascii_alphanumeric())
                        && text::ends_sentence(&reading.text[..reading.text.len() - 1])
                    {
                        let short = self.reader.read(p, &base, None)?;
                        if text::ends_sentence(&short.text) {
                            (r, reading) = (base, short);
                        }
                    }
                    if full != base && r != base && reading.sure < 0.85 {
                        let mut adopted_trim = false;
                        let trimmed = paint::trim_trailing_icon(p, &full, false);
                        if trimmed != full && trimmed.x1 > base.x1 + 2.0 {
                            let t_read = self.reader.read(p, &trimmed, None)?;
                            if t_read.sure >= 0.85 || (t_read.sure > reading.sure && !text::garbled(&t_read.text)) {
                                r = trimmed;
                                reading = t_read;
                                adopted_trim = true;
                            }
                        }
                        if !adopted_trim {
                            let alt = self.reader.read(p, &base, None)?;
                            let rescued = text::japanese_count(&alt.text) == 1
                                && text::japanese_count(&reading.text) >= 2
                                && !text::garbled(&reading.text)
                                && reading.sure >= 0.6;
                            if !rescued {
                                r = base;
                                reading = alt;
                            }
                        }
                    }
                    // Barely looks like text, and the readers don't agree on it: a picture on a wall, not words.
                    if *found_sure < 0.45 && reading.doubtful && !asked(short) {
                        reading.text.clear();
                        (reading.doubtful, reading.split) = (false, false);
                    }
                    // A menu word that starts a letter further in than the words above and below may have lost its first one.
                    if let Some(x) = shared_edge(&r, &solid).filter(|_| text::looks_like_label(&reading.text)) {
                        let wide = Rect::new(x, r.y0, r.x1, r.y1);
                        let more = self.reader.read(p, &wide, None)?;
                        let end = |s: &str| text::key(s).chars().last();
                        if more.sure >= 0.8
                            && !more.doubtful
                            && text::japanese_count(&more.text) > text::japanese_count(&reading.text)
                            && end(&more.text) == end(&reading.text)
                        {
                            (r, reading) = (wide, more);
                        }
                    }
                    // The careful reader makes something up for letters this small.
                    if reading.doubtful && solid.iter().any(|q| small_over(short, q)) {
                        if let Some(text) = self.reader.read_furigana(p, short)? {
                            reading = Reading { text, sure: 0.8, doubtful: false, split: false };
                        }
                    }
                    if reading.doubtful
                        && !matches!(strong, Strong::No)
                        && (text::looks_like_label(&reading.text) || text::garbled(&reading.text))
                    {
                        unsure.push(now.len());
                    }
                    now.push(Known { rect: r, full, small: small(p, &r), reading, waiting: false });
                }
            }
        }
        let lines = |k: &[Known], skip: &[usize]| {
            let v =
                k.iter().enumerate().filter(|(i, k)| !skip.contains(i) && !k.reading.text.is_empty() && !text::garbled(&k.reading.text));
            let mut paras = paragraphs(
                v.map(|(_, k)| Line { rect: k.rect, text: k.reading.text.clone(), sure: k.reading.sure, tone: paint::tone(p, &k.rect) })
                    .chain(marks.iter().cloned())
                    .collect(),
            );
            for para in &mut paras {
                if para.kind == yumemiru_core::layout::Kind::Prose {
                    if let Some(last) = para.lines.last_mut() {
                        // The last mark of でち？ is as wide as an arrow and stands as far off, but it was read as a mark.
                        let asks = |u: &String| u.ends_with(['?', '？', '!', '！']);
                        if para.has_cursor || para.units.last().is_some_and(|u| text::ends_sentence(u) && !asks(u)) {
                            *last = paint::trim_trailing_icon(p, last, para.has_cursor);
                        }
                        if let Some(cut_x) = watch.and_then(|w| w.active_tail_x(last, ICON_ACTIVITY)) {
                            last.x1 = last.x1.min(cut_x);
                        }
                    }
                    if let Some(first) = para.lines.first().copied() {
                        para.rect = para.lines.iter().skip(1).fold(first, |r, l| r.union(l));
                    }
                }
            }
            paras
        };
        // Sentences the quick readers see differently, once they stand still. A few at a time: every one takes a moment.
        if !matches!(strong, Strong::No) {
            let still = |r: &Rect| deep || watch.is_none_or(|w| w.steady(r));
            let split: Vec<usize> =
                (0..now.len()).filter(|&i| now[i].reading.split && !unsure.contains(&i) && still(&now[i].rect)).take(MOST_SPLIT).collect();
            unsure.extend(split);
        }
        let mut sentences = Vec::new();
        for i in unsure {
            let desk = self.desk.clone();
            let m = Memo {
                how: strong,
                desk: &desk,
                rect: now[i].rect,
                quick: now[i].reading.text.clone(),
                pending: Default::default(),
                near: if now[i].reading.split { 0.2 } else { 0.0 },
            };
            let reading = self.reader.read(p, &now[i].rect, Some(&m))?;
            now[i].waiting = m.pending.get();
            if now[i].waiting && now[i].reading.split {
                sentences.push(now[i].rect);
            }
            now[i].reading = Reading { doubtful: false, split: false, ..reading };
        }
        let waiting: Vec<usize> = (0..now.len()).filter(|&i| now[i].waiting).collect();
        self.waiting = waiting.iter().map(|&i| now[i].rect).collect();
        self.known = now;
        // Without one of its lines a paragraph makes no sense, so the whole of it waits.
        let skip: Vec<usize> = waiting.into_iter().filter(|&i| !sentences.contains(&self.known[i].rect)).collect();
        let mut paras = lines(&self.known, &skip);
        self.settling.clear();
        paras.retain(|q| {
            let wait = q.lines.iter().any(|l| sentences.iter().any(|s| s.iou(l) > 0.4));
            if wait {
                self.waiting.extend(&q.lines);
                self.settling.push(q.rect);
            }
            !wait
        });
        let japanese =
            |r: &Rect| paras.iter().flat_map(|q| &q.lines).chain(&self.waiting).any(|l| l.iou(r) > 0.1 || r.overlap(l) > 0.3 * r.area());
        self.others = self
            .known
            .iter()
            .filter(|k| !k.reading.text.trim().is_empty() && !text::garbled(&k.reading.text) && !japanese(&k.rect))
            .map(|k| k.rect)
            .chain(symbols)
            .collect();
        paras.extend(tall);
        self.waiting.extend(tall_waiting);
        Ok(paras)
    }
}

impl Eyes {
    /// Look for words in another colour in what has just been read. The coloured part is read once more by itself, and
    /// it has to be a piece of the line.
    pub fn look_for_colours(&mut self, p: &Picture, sh: &Shared) {
        let mut todo = Vec::new();
        for i in sh
            .scene
            .lock()
            .unwrap()
            .items
            .iter_mut()
            .filter(|i| i.marked.is_none() && i.settled && i.gone.is_none() && !i.hidden && i.turn.is_none())
        {
            let found = match &i.patch {
                Some(q) if i.para.kind == yumemiru_core::layout::Kind::Prose && !i.para.tall => paint::highlights(q, &i.para.lines),
                _ => vec![],
            };
            if found.is_empty() {
                i.marked = Some(vec![]);
            } else {
                todo.push((i.id, i.para.text(), found));
            }
        }
        for (id, whole, found) in todo {
            let mut marked = Vec::new();
            for (r, c) in found {
                let h = r.h();
                // The points on the letters don't reach their edges.
                let word = [0.12, 0.3, 0.0].into_iter().find_map(|more| {
                    let wide = Rect::new((r.x0 - more * h).max(0.0), r.y0, (r.x1 + more * h).min(p.w as f32), r.y1);
                    let t = text::mend(self.reader.read(p, &wide, None).ok()?.text.trim());
                    let t = t.trim_matches(|c: char| "「」『』、。…・ー".contains(c)).to_string();
                    (!t.is_empty() && t != whole && whole.contains(&t)).then_some(t)
                });
                marked.extend(word.map(|w| (w, c)));
            }
            if !marked.is_empty() {
                log!("{} words in another colour", marked.len());
            }
            if let Some(i) = sh.scene.lock().unwrap().items.iter_mut().find(|i| i.id == id) {
                i.marked = Some(marked);
            }
            sh.news.notify_all();
        }
    }
}

fn same_units(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| text::key(x) == text::key(y))
}

fn same_place(a: &Para, b: &Para) -> bool {
    if a.rect.iou(&b.rect) > 0.7 {
        return true;
    }
    if a.lines.len() != b.lines.len() {
        return false;
    }
    let h = a.line_h().max(b.line_h()).max(1.0);
    a.lines.iter().zip(&b.lines).all(|(x, y)| {
        (x.x0 - y.x0).abs() < 0.5 * h && (x.y0 - y.y0).abs() < 0.5 * h && (x.y1 - y.y1).abs() < 0.5 * h && (x.x1 - y.x1).abs() <= 2.2 * h
    })
}

fn close_rect(a: &Rect, b: &Rect) -> bool {
    (a.x0 - b.x0).abs() <= 2.0 && (a.y0 - b.y0).abs() <= 2.0 && (a.x1 - b.x1).abs() <= 2.0 && (a.y1 - b.y1).abs() <= 2.0
}

fn frame_of(p: &Picture, para: &Para) -> Rect {
    if para.kind == yumemiru_core::layout::Kind::Label && !para.tall {
        paint::frame_around(p, &para.rect)
    } else {
        Rect::new(0.0, 0.0, p.w as f32, p.h as f32)
    }
}

fn wipe(p: &Picture, para: &Para) -> Option<paint::Patch> {
    if para.tall {
        return paint::erase_tall(p, &para.rect, &para.lines);
    }
    let mut lines = para.lines.clone();
    lines.extend(para.over.iter().map(|o| o.rect));
    let area = para.over.iter().fold(para.rect, |a, o| a.union(&o.rect));
    paint::erase(p, &area, &lines).or_else(|| paint::erase(p, &para.rect, &para.lines))
}

fn box_of(p: &Picture, para: &Para) -> Option<Rect> {
    paint::panel(p, &para.rect)
        .or_else(|| if para.kind == yumemiru_core::layout::Kind::Label { paint::bordered(p, &para.rect) } else { None })
}

/// Put a fresh set of paragraphs on screen, keeping whatever hasn't changed.
/// `fading` says that a line is only dimming. `waiting` are lines still being read. `late` are lines a rescan is still
/// waiting for: they get a new translation too.
pub fn show(
    sh: &Shared,
    p: &Picture,
    paras: Vec<Para>,
    same_ground: impl Fn(&Rect) -> bool,
    fading: impl Fn(&Rect) -> bool,
    waiting: &[Rect],
    steady: impl Fn(&Para) -> bool,
    again: bool,
    late: &[Rect],
) -> bool {
    let grid = Arc::new(Grid::of(p));
    let stamp = || Some((grid.clone(), Instant::now()));
    let mut s = sh.scene.lock().unwrap();
    if s.outdated() {
        return false;
    }
    let (turned, old): (Vec<Item>, Vec<Item>) = std::mem::take(&mut s.items).into_iter().partition(|i| i.turn.is_some());
    let (before, mut kept) = (old.len(), 0);
    // Text that fades out gets misread near the end, and a hard line is still being settled. Both keep their English.
    let mut held = Vec::new();
    let touch = |a: &Para, b: &Para| a.lines.iter().any(|x| b.lines.iter().any(|y| x.iou(y) > 0.3 || x.on(y)));
    let proven =
        |o: &Item| !o.hidden && o.en.iter().all(Option::is_some) && o.patch.as_ref().is_some_and(|q| q.untouched(p, &o.para.lines));
    // On a moving background a reading can go wrong at any time. The letters themselves are better proof.
    let misread = |o: &Item| {
        let new: Vec<&Para> = paras.iter().filter(|q| touch(q, &o.para)).collect();
        // A name and what's said can also be read as one, so compare with everything that was there.
        let was: Vec<&Item> =
            old.iter().filter(|x| x.gone.is_none()).filter(|x| x.id == o.id || new.iter().any(|q| touch(q, &x.para))).collect();
        let (a, b) = (
            was.iter().flat_map(|x| &x.para.units).map(String::as_str).collect::<String>(),
            new.iter().flat_map(|q| &q.units).map(String::as_str).collect::<String>(),
        );
        // Only a word out of the middle of this text was found. The whole text knows better.
        let piece = !new.is_empty()
            && new.iter().all(|q| q.lines.iter().all(|l| o.para.lines.iter().any(|m| l.on(m) && l.area() < 0.7 * m.area())))
            && 2 * b.chars().count() < a.chars().count();
        !new.iter().any(|q| same_units(&q.units, &o.para.units))
            && was.iter().all(|x| proven(x))
            && (new.is_empty() || piece || text::same_but_misread(&a, &b))
    };
    let hold: Vec<bool> = old
        .iter()
        .map(|o| {
            !again
                && (!o.hidden && o.para.lines.iter().all(&fading) && o.patch.as_ref().is_some_and(|q| q.fades(p))
                    || proven(o) && misread(o))
        })
        .collect();
    let mut hold = hold.into_iter();
    let (stay, mut old): (Vec<Item>, Vec<Item>) = old.into_iter().partition(|_| hold.next().unwrap());
    held.extend(stay);
    kept += held.len();
    for para in paras {
        if held.iter().any(|o| touch(&o.para, &para)) {
            continue;
        }
        let i = old.iter().position(|o| same_units(&o.para.units, &para.units) && o.para.kind == para.kind && same_place(&o.para, &para));
        let still = steady(&para);
        match i {
            Some(i) => {
                let mut o = old.swap_remove(i);
                // Read the same twice in a row is as good as standing still.
                o.ready.fill(true);
                // The same letters in the same place: what's there is as good as a new reading, which may be cut short.
                let area = |v: &[Rect]| v.iter().map(Rect::area).sum::<f32>();
                let there =
                    o.patch.as_ref().is_some_and(|q| q.untouched(p, &o.para.lines)) && area(&para.lines) < 1.15 * area(&o.para.lines);
                // Except when only a waiting icon came off the end.
                let icon_off = o.para.lines.len() == para.lines.len()
                    && o.para.lines.iter().zip(&para.lines).all(|(a, b)| {
                        (a.y0 - b.y0).abs() <= 2.0 && (a.y1 - b.y1).abs() <= 2.0 && (a.x0 - b.x0).abs() <= 2.0 && a.x1 - b.x1 < 1.4 * a.h()
                    });
                let there = there && !icon_off;
                // Only for a moment: a background that never stops would leave ghosts if it were erased again and again.
                let raw = !o.settled && o.since.elapsed() < UNSETTLED;
                o.settled |= still;
                let same_lines = !raw && there
                    || !raw
                        && o.para.lines.len() == para.lines.len()
                        && o.para.lines.iter().zip(&para.lines).all(|(a, b)| close_rect(a, b) && same_ground(b));
                if !same_lines || o.hidden || o.para.over.len() != para.over.len() {
                    let moved = !o.para.lines.iter().zip(&para.lines).all(|(a, b)| close_rect(a, b));
                    if let Some(n) = wipe(p, &para).or_else(|| if moved { None } else { o.patch.take() }) {
                        o.patch = Some(n);
                    } else if moved {
                        o.patch = None;
                    }
                    o.patched = stamp();
                    o.panel = box_of(p, &para);
                    o.empty_to = paint::empty_until(p, &para.rect);
                    // A cursor that blinks around the word mustn't push the words about.
                    if moved {
                        o.frame = frame_of(p, &para);
                    }
                    o.para.rect = para.rect;
                    o.para.lines = para.lines;
                    o.para.over = para.over;
                    o.para.has_cursor = para.has_cursor;
                    (o.hidden, o.gone) = (false, None);
                } else {
                    kept += 1;
                }
                s.items.push(o);
            }
            None => {
                // Sentences that were already here keep their English, so a growing paragraph doesn't blink.
                let was = |u: &String| {
                    let k = text::key(u);
                    old.iter().find_map(|o| o.para.units.iter().position(|x| text::key(x) == k).map(|i| o.en[i].clone()))
                };
                let was: Vec<_> = para.units.iter().map(was).collect();
                let ready = was.iter().map(|w| still || w.is_some()).collect();
                let en = was.into_iter().map(Option::flatten).collect();
                let patch = wipe(p, &para);
                let (panel, empty_to) = (box_of(p, &para), paint::empty_until(p, &para.rect));
                let frame = frame_of(p, &para);
                let id = sh.next_id.fetch_add(1, Ordering::Relaxed);
                let again = again || para.lines.iter().any(|l| late.iter().any(|r| r.iou(l) > 0.4));
                s.items.push(Item {
                    id,
                    para,
                    turn: None,
                    patch,
                    en,
                    romaji: None,
                    said: None,
                    marked: None,
                    tints: None,
                    part: None,
                    since: Instant::now(),
                    ready,
                    settled: still,
                    hidden: false,
                    gone: None,
                    panel,
                    empty_to,
                    frame,
                    again,
                    patched: stamp(),
                });
            }
        }
    }
    for mut o in old {
        // Only as long as it's the same text that's being settled, not something new in its place.
        let same = o.para.lines.iter().all(&same_ground) || o.patch.as_ref().is_some_and(|q| q.still_there(p, &o.para.lines));
        if !o.hidden && !again && same && o.para.lines.iter().all(|l| waiting.iter().any(|w| w.iou(l) > 0.4)) {
            held.push(o);
            kept += 1;
        } else if !again
            && o.gone.is_none_or(|t| t.elapsed() < BLINK)
            && o.done()
            && o.patch.is_some()
            && !s.items.iter().chain(&held).any(|n| touch(&n.para, &o.para))
        {
            // Nothing took its place. It may only be blinking.
            kept += o.gone.is_some() as usize;
            (o.hidden, o.gone) = (true, o.gone.or(Some(Instant::now())));
            held.push(o);
        }
    }
    s.items.append(&mut held);
    let changed = kept != before || s.items.len() != before;
    s.items.extend(turned);
    (s.w, s.h) = (p.w, p.h);
    s.content = p.content_bounds();
    drop(s);
    if changed {
        sh.news.notify_all();
        sh.redraw();
    }
    changed
}

/// Put the text of tilted pages on screen, keeping what hasn't changed.
pub fn show_pages(sh: &Shared, p: &Picture, pages: &[Page], steady: impl Fn(&Rect) -> bool, again: bool) -> bool {
    let mut s = sh.scene.lock().unwrap();
    if s.outdated() || pages.is_empty() && s.items.iter().all(|i| i.turn.is_none()) {
        return false;
    }
    let grid = Arc::new(Grid::of(p));
    let (mut old, level): (Vec<Item>, Vec<Item>) = std::mem::take(&mut s.items).into_iter().partition(|i| i.turn.is_some());
    s.items = level;
    let (before, mut kept, mut now) = (old.len(), 0, Vec::new());
    for page in pages {
        for para in &page.paras {
            let place = page.turn.on_screen(&para.rect);
            let same =
                |o: &Item| same_units(&o.para.units, &para.units) && o.turn.is_some_and(|t| t.on_screen(&o.para.rect).iou(&place) > 0.5);
            let ready = steady(&place);
            let mut en = vec![None; para.units.len()];
            if let Some(i) = old.iter().position(same).filter(|_| !again) {
                let mut o = old.swap_remove(i);
                if o.turn == Some(page.turn) && o.para.rect == para.rect && !o.hidden {
                    o.ready.fill(true);
                    kept += 1;
                    now.push(o);
                    continue;
                }
                en = o.en;
            }
            let id = sh.next_id.fetch_add(1, Ordering::Relaxed);
            let patch = wipe(&page.pic, para);
            let (panel, empty_to) = (box_of(&page.pic, para), paint::empty_until(&page.pic, &para.rect));
            let frame = frame_of(&page.pic, para);
            now.push(Item {
                id,
                para: para.clone(),
                turn: Some(page.turn),
                patch,
                ready: vec![ready; en.len()],
                en,
                romaji: None,
                said: None,
                marked: None,
                tints: None,
                part: None,
                since: Instant::now(),
                settled: ready,
                hidden: false,
                gone: None,
                panel,
                empty_to,
                frame,
                again,
                patched: Some((grid.clone(), Instant::now())),
            });
        }
    }
    let changed = kept != before || now.len() != before;
    s.items.extend(now);
    drop(s);
    if changed {
        sh.news.notify_all();
        sh.redraw();
    }
    changed
}

fn clear(sh: &Shared) {
    let mut s = sh.scene.lock().unwrap();
    if !s.items.is_empty() {
        s.items.clear();
        drop(s);
        sh.redraw();
    }
}

/// Where pictures come from: the live game, or a recording.
pub trait Source {
    fn get(&mut self, sh: &Shared) -> Got;
}

pub enum Got {
    /// There's no game to look at right now.
    Away,
    /// Nothing was drawn since last time.
    Nothing,
    Picture(Picture),
    End,
}

#[derive(Default)]
pub struct Live {
    pub cap: Option<(isize, Capture)>,
    pub recorder: Option<crate::rec::Recorder>,
}

impl Source for Live {
    fn get(&mut self, sh: &Shared) -> Got {
        let mut s = sh.scene.lock().unwrap();
        if s.outdated() {
            // What's known so far is about the game before. Starting again gives a new picture, also of a still game.
            s.catch_up();
            self.cap = None;
            return Got::Away;
        }
        drop(s);
        let t = sh.target.load(Ordering::Relaxed);
        if t == 0 || !sh.visible.load(Ordering::Relaxed) || sh.paused.load(Ordering::Relaxed) || unsafe { IsIconic(HWND(t as _)) }.as_bool()
        {
            self.cap = None;
            return Got::Away;
        }
        if self.cap.as_ref().is_some_and(|c| c.1.shifted()) {
            // Starting again always gives a new picture.
            self.cap = None;
            return Got::Away;
        }
        if self.cap.as_ref().is_none_or(|c| c.0 != t) {
            match Capture::start(HWND(t as _), LOOK_EVERY as i64) {
                Ok(c) => {
                    self.cap = Some((t, c));
                }
                Err(e) => {
                    log!("couldn't watch the window: {e}");
                    std::thread::sleep(Duration::from_secs(2));
                    return Got::Away;
                }
            }
        }
        match self.cap.as_mut().unwrap().1.grab() {
            Ok(Some(p)) => {
                if let Some(Err(e)) = self.recorder.as_mut().map(|r| r.add(&p)) {
                    log!("recording stopped: {e}");
                    self.recorder = None;
                }
                Got::Picture(p)
            }
            Ok(None) => Got::Nothing,
            Err(e) => {
                log!("capture stopped: {e}");
                self.cap = None;
                Got::Away
            }
        }
    }
}

/// Text that's back within this time was only blinking.
const BLINK: Duration = Duration::from_secs(4);
/// How long after text appeared it's erased again until it stands still.
const UNSETTLED: Duration = Duration::from_millis(2500);

#[derive(Debug, Default, PartialEq, Eq)]
struct Sync {
    redraw: bool,
    notify: bool,
    need_read: bool,
    /// The background moves, so stillness can't tell whether the text is complete. Reading it twice can.
    confirm: bool,
    /// Something new stands right behind a text.
    tail: bool,
}

/// The same check for tilted text, made on a fresh straightened copy, and only when something moved there.
fn sync_pages(items: &mut [Item], p: &Picture, g: &Arc<Grid>, watch: &Watcher, out: &mut Sync) {
    let mut copy: Option<(Turn, Picture)> = None;
    for i in items.iter_mut() {
        let Some(turn) = i.turn else { continue };
        let place = turn.on_screen(&i.para.rect);
        if !i.hidden && i.ready.contains(&false) && watch.steady(&place) {
            i.ready.fill(true);
            out.notify = true;
        }
        if i.patched.as_ref().is_some_and(|(o, _)| g.changed_share(o, &place) == 0.0) {
            continue;
        }
        if copy.as_ref().is_none_or(|c| c.0 != turn) {
            copy = Some((turn, turn.straighten(p)));
        }
        let flat = &copy.as_ref().unwrap().1;
        let there = i.patch.as_ref().is_some_and(|q| q.still_there(flat, &i.para.lines));
        if there {
            let q = i.patch.as_mut().unwrap();
            if q.stale(flat) {
                q.refill(flat);
                q.drop_scenery(flat);
                out.redraw = true;
            }
        }
        i.patched = Some((g.clone(), Instant::now()));
        out.redraw |= i.hidden == there;
        i.hidden = !there;
        // A page that slides in or away stops somewhere else.
        out.need_read |= !there;
    }
}

fn sync_scene(items: &mut [Item], p: &Picture, g: &Arc<Grid>, rg: &Grid, watch: &Watcher) -> Sync {
    let mut out = Sync::default();
    sync_pages(items, p, g, watch, &mut out);
    for i in items.iter_mut().filter(|i| i.turn.is_none()) {
        if let Some(t) = i.gone {
            if t.elapsed() < BLINK && i.patch.as_ref().is_some_and(|q| q.untouched(p, &i.para.lines)) {
                (i.hidden, i.gone, i.patched) = (false, None, Some((g.clone(), Instant::now())));
                out.redraw = true;
            }
            continue;
        }
        if !i.hidden
            && i.patched.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_millis(200))
            && i.patch.as_ref().is_some_and(|q| q.stale(p) && q.still_there(p, &i.para.lines))
        {
            let q = i.patch.as_mut().unwrap();
            q.refill(p);
            q.drop_scenery(p);
            i.patched = Some((g.clone(), Instant::now()));
            out.redraw = true;
        }
        // Read while the menu was still fading in: the letters are the same ones, only brighter now. Take their real colour.
        // The chosen word of a menu often has a pulsing box, so it never stands quite still.
        let since = i.patched.as_ref().map_or(0, |(_, t)| t.elapsed().as_millis());
        if !i.hidden
            && (since > 600 || since > 200 && steady(watch, &i.para))
            && i.patch.as_ref().and_then(|q| q.strength(p)).is_some_and(|k| k > 1.12)
        {
            if let Some(q) = wipe(p, &i.para) {
                (i.patch, i.patched) = (Some(q), Some((g.clone(), Instant::now())));
                out.redraw = true;
            }
        }
        // One more mark at the end can be too small for the watcher to notice.
        out.tail |= !i.hidden
            && i.since.elapsed() < Duration::from_secs(6)
            && behind(&i.para).is_some_and(|r| watch.steady(&r) && g.changed_share(rg, &r) > 0.0);
        // Backgrounds scroll and shines sweep over buttons. As long as the letters are still there, so is the English.
        let since_patch = i.patched.as_ref().map_or(0.0, |(o, _)| i.para.lines.iter().map(|l| g.changed_share(o, l)).fold(0.0, f32::max));
        // The patch can be newer than the reading (a button lit up in between), so look at both.
        let since_read = i.para.lines.iter().map(|l| g.changed_share(rg, l)).fold(0.0, f32::max);
        if (since_patch > 0.02 || i.patched.is_some() && since_read > 0.02)
            && i.patch.as_ref().is_some_and(|q| q.still_there(p, &i.para.lines))
        {
            out.redraw |= i.hidden;
            i.hidden = false;
            if i.ready.contains(&false) && since_read > 0.3 && i.since.elapsed() > Duration::from_millis(350) {
                out.confirm = true;
            }
            continue;
        }
        let diff = i.para.lines.iter().map(|l| g.changed_share(rg, l)).sum::<f32>();
        let lines = i.para.lines.len().max(1) as f32;
        // Thin letters change so little of the picture that only the letters themselves can tell.
        let replaced = (since_read > 0.02 || since_patch > 0.02) && i.patch.as_ref().is_some_and(|q| q.replaced(p, &i.para.lines));
        if i.hidden {
            // The picture under this item went back to what we read (e.g. cursor left a hovered button).
            if i.para.lines.iter().all(|l| g.changed_share(rg, l) < 0.02) {
                i.hidden = false;
                out.redraw = true;
            } else if steady(watch, &i.para) {
                // Still changed, and stopped moving (e.g. hovered button marked noisy by Watcher): read it now.
                out.need_read = true;
            }
        } else if replaced || diff > GONE * lines && !i.para.lines.iter().all(|l| g.fading_out(rg, l)) {
            i.hidden = true;
            out.redraw = true;
        } else if i.ready.contains(&false)
            && steady(watch, &i.para)
            && (!growing(watch, &i.para) && !longer(g, rg, &i.para) || i.since.elapsed() > Duration::from_millis(1500))
            && i.para.lines.iter().all(|l| g.changed_share(rg, l) < 0.02 || g.fading_out(rg, l))
        {
            i.ready.fill(true);
            out.notify = true;
        }
    }
    out
}

pub fn run(sh: Arc<Shared>, mut eyes: Eyes, strong: Careful, mut source: impl Source) {
    let desk = eyes.desk.clone();
    {
        let (desk, sh, strong) = (desk.clone(), sh.clone(), strong.clone());
        std::thread::spawn(move || desk.work(&sh, &strong));
    }
    let start = Instant::now();
    let mut answers_at = 0u64;
    let mut watch = Watcher::default();
    let mut last: Option<Picture> = None;
    let mut read_grid: Option<Arc<Grid>> = None;
    let mut retry_after = 0u64;
    // How often reading has failed in a row.
    let mut fails = 0;
    // Hard lines that a rescan is still waiting for.
    let mut late: Vec<Rect> = Vec::new();
    // Moving pictures would keep the graphics card awake for nothing, so there's a limit until there's a new line.
    let (mut last_wake, mut wakes, mut worked) = (0u64, 0, 0);
    let mut had_strong = strong.read().unwrap().is_some();
    let mut ignoring = String::new();
    while !sh.stopping() {
        std::thread::sleep(Duration::from_millis(LOOK_EVERY));
        match source.get(&sh) {
            Got::Picture(p) => last = Some(p),
            Got::Nothing => {}
            Got::End => return,
            Got::Away => {
                if last.take().is_some() {
                    clear(&sh);
                    watch.reset();
                    eyes.known.clear();
                    eyes.wanted.clear();
                    eyes.pages.clear();
                    eyes.blocks.clear();
                    desk.forget();
                    late.clear();
                    read_grid = None;
                    (retry_after, fails) = (0, 0);
                }
                std::thread::sleep(Duration::from_millis(150));
                continue;
            }
        }
        let Some(p) = last.as_ref() else { continue };
        if sh.want_picture.swap(false, Ordering::Relaxed) {
            *sh.picture.lock().unwrap() = Some(p.clone());
        }
        let set = sh.set();
        if set.ignore != ignoring {
            ignoring.clone_from(&set.ignore);
            eyes.ignore = crate::settings::areas(&ignoring);
            clear(&sh);
            watch.reset();
            read_grid = None;
            sh.redraw();
        }
        let deep = sh.deep_scan.swap(false, Ordering::Relaxed);
        // The careful reader has just arrived: let it go over what the quick readers made of this screen.
        let has_strong = strong.read().unwrap().is_some();
        let second_look = has_strong && !had_strong && read_grid.is_some();
        had_strong = has_strong;
        if second_look {
            eyes.known.clear();
        }
        let now = start.elapsed().as_millis() as u64;
        let g = Arc::new(Grid::of(p));
        let v = watch.look((*g).clone(), now);
        let (mut need_read, mut confirm) = (false, false);
        if deep {
            // Start over: read everything again and ask for new translations.
            clear(&sh);
        }
        if let Some(rg) = &read_grid {
            let mut s = sh.scene.lock().unwrap();
            let sync = sync_scene(&mut s.items, p, &g, rg, &watch);
            (need_read, confirm) = (sync.need_read, (sync.confirm || sync.tail) && now >= retry_after);
            drop(s);
            if sync.redraw {
                sh.redraw();
            }
            if sync.notify {
                sh.news.notify_all();
            }
        }
        let w = sh.worked.load(Ordering::Relaxed);
        if w != worked {
            (worked, wakes) = (w, 0);
        }
        if v == Verdict::Settling && wakes < 6 && now > last_wake + 1500 {
            (last_wake, wakes) = (now, wakes + 1);
            sh.wake.store(true, Ordering::Relaxed);
            sh.news.notify_all();
        }
        // The strong reader's answers are taken a few at a time.
        let answers = desk.news.load(Ordering::Relaxed) && now >= answers_at + 400;
        // After a failure the text is still unread, also when nothing moves any more.
        need_read |= fails > 0;
        if v != Verdict::Read && !deep && !(v == Verdict::Same && need_read && now >= retry_after) && !confirm && !answers && !second_look {
            continue;
        }
        if answers {
            desk.news.store(false, Ordering::Relaxed);
            answers_at = now;
        }
        if confirm {
            retry_after = now + 500;
        }
        let t0 = Instant::now();
        let same = |r: &Rect| read_grid.as_ref().is_some_and(|o| g.changed_share(o, r) < 0.02 || g.fading_out(o, r));
        let still = |x: &Para| deep || steady(&watch, x) && !growing(&watch, x);
        let fading = |r: &Rect| read_grid.as_ref().is_some_and(|o| g.changed_share(o, r) >= 0.02 && g.fading_out(o, r));
        let how = if has_strong { Strong::Later } else { Strong::No };
        let res = eyes.read(p, how, deep, Some(&watch));
        match res {
            Ok(v) => {
                let n = v.len();
                {
                    let mut s = sh.scene.lock().unwrap();
                    if s.outdated() {
                        // Another game was opened while this was read.
                        continue;
                    }
                    s.settling.clone_from(&eyes.settling);
                    s.others.clone_from(&eyes.others);
                }
                let tilted = show_pages(&sh, p, &eyes.pages, |r| deep || watch.steady(r), deep);
                let new = show(&sh, p, v, same, fading, &eyes.waiting, still, deep, &late) || tilted;
                if deep {
                    late.clone_from(&eyes.waiting);
                } else {
                    late.retain(|r| eyes.waiting.iter().any(|w| w.iou(r) > 0.4));
                }
                eyes.look_for_colours(p, &sh);
                if new || deep {
                    log!("read {n} pieces in {} ms{}", t0.elapsed().as_millis(), if deep { " (deep scan)" } else { "" });
                }
                watch.done((*g).clone(), now, new);
                read_grid = Some(g);
                if fails > 0 {
                    (retry_after, fails) = (0, 0);
                }
            }
            Err(e) => {
                log!("reading failed: {e}");
                watch.done((*g).clone(), now, false);
                fails += 1;
                retry_after = now + rest(fails);
            }
        }
    }
}

/// How long to wait after this many failed readings in a row, in milliseconds.
fn rest(fails: u32) -> u64 {
    match fails {
        0 | 1 => 1000,
        2 => 2000,
        3 => 5000,
        _ => 10_000,
    }
}

fn steady(w: &Watcher, p: &Para) -> bool {
    p.lines.iter().all(|l| w.steady(l))
}

/// The place right behind a text that isn't a finished sentence, where more letters may appear.
/// Behind a finished one there's only a blinking cursor.
fn behind(p: &Para) -> Option<Rect> {
    let (l, u) = (p.lines.last()?, p.units.last()?);
    let next = if p.tall { Rect::new(l.x0, l.y1, l.x1, l.y1 + 2.0 * l.w()) } else { Rect::new(l.x1, l.y0, l.x1 + 2.0 * l.h(), l.y1) };
    (!text::ends_sentence(u)).then_some(next)
}

fn growing(w: &Watcher, p: &Para) -> bool {
    behind(p).is_some_and(|r| !w.steady(&r))
}

/// Has more been typed since it was read? The letters right behind it, or at the start of the next line, can stand still
/// already while the rest is still coming.
fn longer(now: &Grid, read: &Grid, p: &Para) -> bool {
    let (Some(r), Some(l), Some(f)) = (behind(p), p.lines.last(), p.lines.first()) else { return false };
    // The start of the next line, or of the next column.
    let below = if p.tall {
        Rect::new(l.x0 - 1.7 * l.w(), f.y0, l.x0 - 0.3 * l.w(), f.y0 + 2.0 * l.w())
    } else {
        Rect::new(f.x0, l.y1 + 0.1 * l.h(), f.x0 + 2.0 * l.h(), l.y1 + 1.2 * l.h())
    };
    [r, below].iter().any(|r| now.changed_share(read, r) > 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use yumemiru_core::layout::Kind;

    #[test]
    fn what_was_read_in_one_game_stays_out_of_the_next() {
        let (sh, p) = (Shared::default(), Picture::new(320, 160));
        let read = |sh: &Shared| {
            let para = button_item(Rect::new(32.0, 32.0, 160.0, 64.0)).para;
            show(sh, &p, vec![para], |_| false, |_| false, &[], |_| true, false, &[]);
            sh.scene.lock().unwrap().items.len()
        };
        sh.new_game("a");
        sh.scene.lock().unwrap().catch_up();
        assert_eq!(read(&sh), 1);
        // Another one is opened while the picture of the first is still being read.
        sh.new_game("b");
        assert_eq!(sh.scene.lock().unwrap().items.len(), 0);
        assert_eq!(read(&sh), 0);
        // The watching thread notices, and starts over with a picture of the new one.
        assert!(matches!(Live::default().get(&sh), Got::Away));
        assert_eq!(read(&sh), 1);
    }

    #[test]
    fn a_failed_reading_is_tried_again_less_and_less_often() {
        assert_eq!([1, 2, 3, 4, 50].map(rest), [1000, 2000, 5000, 10_000, 10_000]);
    }

    fn solid_bar(w: usize, h: usize, r: Rect, bgr: [u8; 3]) -> Picture {
        let mut p = Picture::new(w, h);
        for y in r.y0 as usize..(r.y1 as usize).min(h) {
            for x in r.x0 as usize..(r.x1 as usize).min(w) {
                let i = (y * w + x) * 4;
                p.px[i..i + 4].copy_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
            }
        }
        p
    }

    #[test]
    fn a_line_belongs_to_the_nearest_of_several_tilted_pages() {
        let poster = vec![Rect::new(200.0, 280.0, 590.0, 320.0), Rect::new(220.0, 460.0, 650.0, 560.0)];
        let note = vec![Rect::new(815.0, 270.0, 1025.0, 300.0)];
        let sheets = [poster, note];
        assert_eq!(sheet_at(&sheets, (895.0, 190.0)), Some(1));
        assert_eq!(sheet_at(&sheets, (400.0, 300.0)), Some(0));
        assert_eq!(sheet_at(&sheets, (700.0, 500.0)), Some(0));
        assert_eq!(sheet_at(&[], (1.0, 1.0)), None);
    }

    #[test]
    fn what_a_tilted_page_has_read_is_not_read_again_as_level_text() {
        let turn = Turn::over(-7.0, &Rect::new(100.0, 400.0, 900.0, 700.0));
        let line = Rect::new(150.0, 160.0, 450.0, 195.0);
        let page = [Para {
            rect: line,
            lines: vec![line],
            kind: Kind::Prose,
            units: vec!["理由は聞かないでくれ。".into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        }];
        let r = turn.on_screen(&line);
        assert!(on_page(&turn, &page, &r));
        // The line under it, which the page didn't read.
        assert!(!on_page(&turn, &page, &Rect::new(r.x0, r.y1, r.x1, r.y1 + 35.0)));
    }

    fn button_item(rect: Rect) -> Item {
        let para = Para {
            rect,
            lines: vec![rect],
            kind: Kind::Label,
            units: vec!["スタート".into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        Item { id: 1, en: vec![Some("Start".into())], ..Item::new(para) }
    }

    #[test]
    fn a_hidden_item_reappears_when_its_area_returns() {
        let rect = Rect::new(32.0, 32.0, 160.0, 64.0);
        let rg = Arc::new(Grid::of(&solid_bar(240, 120, rect, [2, 2, 214])));
        let g_hover = Arc::new(Grid::of(&solid_bar(240, 120, rect, [222, 1, 22])));
        let mut watch = Watcher::default();
        watch.look((*rg).clone(), 0);
        watch.done((*rg).clone(), 0, true);

        let mut items = vec![button_item(rect)];
        let s1 = sync_scene(&mut items, &Picture::new(240, 120), &g_hover, &rg, &watch);
        assert_eq!(s1, Sync { redraw: true, notify: false, need_read: false, ..Sync::default() });
        assert!(items[0].hidden);

        let s2 = sync_scene(&mut items, &Picture::new(240, 120), &rg, &rg, &watch);
        assert_eq!(s2, Sync { redraw: true, notify: false, need_read: false, ..Sync::default() });
        assert!(!items[0].hidden);
    }

    #[test]
    fn half_a_sentence_waits_while_more_is_typed() {
        let bar = |x1: f32| Arc::new(Grid::of(&solid_bar(600, 120, Rect::new(32.0, 32.0, x1, 64.0), [222, 222, 222])));
        let (rg, g) = (bar(160.0), bar(480.0));
        let mut half = button_item(Rect::new(32.0, 32.0, 160.0, 64.0));
        half.para.units = vec!["朝早くに起き、昼過ぎに出かけ、夕方まで".into()];
        (half.en, half.ready) = (vec![None], vec![false]);
        let ready = |now: &Arc<Grid>, items: &mut [Item]| {
            let mut watch = Watcher::default();
            for t in [0, 110, 220, 330, 440, 550] {
                watch.look((**now).clone(), t);
                watch.done((*rg).clone(), t, false);
            }
            sync_scene(items, &Picture::new(600, 120), now, &rg, &watch);
            items[0].ready[0]
        };
        let mut items = vec![half];
        assert!(!ready(&g, &mut items), "the letters behind it are new");
        assert!(ready(&rg, &mut items), "nothing more came");
    }

    #[test]
    fn a_steady_hidden_item_triggers_a_read() {
        let rect = Rect::new(32.0, 32.0, 160.0, 64.0);
        let rg = Arc::new(Grid::of(&solid_bar(240, 120, rect, [2, 2, 214])));
        let g_hover = Arc::new(Grid::of(&solid_bar(240, 120, rect, [222, 1, 22])));
        let mut watch = Watcher::default();
        watch.look((*rg).clone(), 0);
        watch.done((*rg).clone(), 0, true);

        let mut items = vec![button_item(rect)];
        assert!(sync_scene(&mut items, &Picture::new(240, 120), &g_hover, &rg, &watch).redraw);
        assert!(items[0].hidden);

        for t in [110, 220, 330, 440, 550] {
            watch.look((*g_hover).clone(), t);
        }
        let s = sync_scene(&mut items, &Picture::new(240, 120), &g_hover, &rg, &watch);
        assert_eq!(s, Sync { redraw: false, notify: false, need_read: true, ..Sync::default() });
        assert!(items[0].hidden);
    }

    #[test]
    fn a_still_changing_hidden_item_does_not_trigger_a_read() {
        let rect = Rect::new(32.0, 32.0, 160.0, 64.0);
        let rg = Arc::new(Grid::of(&solid_bar(240, 120, rect, [2, 2, 214])));
        let g_hover = Arc::new(Grid::of(&solid_bar(240, 120, rect, [222, 1, 22])));
        let mut watch = Watcher::default();
        watch.look((*rg).clone(), 0);
        watch.done((*rg).clone(), 0, true);

        let mut items = vec![button_item(rect)];
        assert!(sync_scene(&mut items, &Picture::new(240, 120), &g_hover, &rg, &watch).redraw);

        for (k, t) in [110u64, 220, 330, 440, 550].into_iter().enumerate() {
            watch.look(if k % 2 == 0 { (*g_hover).clone() } else { (*rg).clone() }, t);
        }
        let s = sync_scene(&mut items, &Picture::new(240, 120), &g_hover, &rg, &watch);
        assert_eq!(s, Sync { redraw: false, notify: false, need_read: false, ..Sync::default() });
        assert!(items[0].hidden);
    }

    #[test]
    fn a_fading_out_item_is_not_hidden_until_gone() {
        let rect = Rect::new(32.0, 32.0, 160.0, 64.0);
        let text_pic = |v: u8| {
            let mut p = Picture::new(240, 120);
            for y in 40..56 {
                for x in 48..144 {
                    let i = (y * 240 + x) * 4;
                    p.px[i..i + 4].copy_from_slice(&[v, v, v, 255]);
                }
            }
            p
        };
        let rg = Arc::new(Grid::of(&text_pic(200)));
        let g_dim = Arc::new(Grid::of(&text_pic(120)));
        let g_gone = Arc::new(Grid::of(&text_pic(0)));
        let mut watch = Watcher::default();
        watch.look((*rg).clone(), 0);
        watch.done((*rg).clone(), 0, true);

        let mut items = vec![button_item(rect)];
        let s1 = sync_scene(&mut items, &Picture::new(240, 120), &g_dim, &rg, &watch);
        assert_eq!(s1, Sync { redraw: false, notify: false, need_read: false, ..Sync::default() });
        assert!(!items[0].hidden);

        let s2 = sync_scene(&mut items, &Picture::new(240, 120), &g_gone, &rg, &watch);
        assert_eq!(s2, Sync { redraw: true, notify: false, need_read: false, ..Sync::default() });
        assert!(items[0].hidden);
    }

    #[test]
    fn show_keeps_streaming_item_across_key_jitter_and_icon_trim() {
        let p = solid_bar(640, 240, Rect::new(40.0, 40.0, 400.0, 72.0), [240, 240, 240]);
        let sh = Shared::default();
        let l1 = Rect::new(40.0, 40.0, 560.0, 72.0);
        let l2_a = Rect::new(40.0, 80.0, 240.0, 112.0);
        let l2_b = Rect::new(40.0, 80.0, 200.0, 112.0);
        let para_a = Para {
            rect: l1.union(&l2_a),
            lines: vec![l1, l2_a],
            kind: Kind::Prose,
            units: vec!["……ええ……」。".into()],
            has_cursor: true,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        show(&sh, &p, vec![para_a], |_| true, |_| false, &[], |_| true, false, &[]);
        {
            let mut s = sh.scene.lock().unwrap();
            s.items[0].part = Some((0, "Wait, um...".into()));
        }
        // Ellipsis count jitters and trailing icon gets trimmed on the next read.
        let para_b = Para {
            rect: l1.union(&l2_b),
            lines: vec![l1, l2_b],
            kind: Kind::Prose,
            units: vec!["………ええ………」。".into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        show(&sh, &p, vec![para_b], |_| true, |_| false, &[], |_| true, false, &[]);
        {
            let s = sh.scene.lock().unwrap();
            assert_eq!(s.items.len(), 1);
            assert_eq!(s.items[0].part.as_ref().map(|p| p.1.as_str()), Some("Wait, um..."));
            assert_eq!(s.items[0].para.lines[1], l2_b);
        }
        // Same lines unchanged while a pixel in the blank lower-right corner of para.rect changes.
        let rg = Grid::of(&p);
        let mut moved = p.clone();
        for y in 88..108 {
            for x in 500..524 {
                let i = (y * 640 + x) * 4;
                moved.px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let g_moved = Arc::new(Grid::of(&moved));
        let mut s = sh.scene.lock().unwrap();
        s.items[0].hidden = true;
        let sync = sync_scene(&mut s.items, &moved, &g_moved, &rg, &Watcher::default());
        assert!(sync.redraw);
        assert!(!s.items[0].hidden);
    }

    /// White letters with a dark outline, on stripes that can be moved sideways.
    fn on_stripes(shift: usize, letters: bool) -> Picture {
        let mut p = Picture::new(480, 160);
        for y in 0..160usize {
            for x in 0..480usize {
                let v = if (x + shift) / 24 % 2 == 0 { [150, 110, 60] } else { [60, 40, 20] };
                let (gx, gy) = (x.wrapping_sub(60) % 30, y.wrapping_sub(60));
                let inside = letters && (60..420).contains(&x) && (58..92).contains(&y);
                let (stroke, edge) = ((6..13).contains(&gx) && (4..28).contains(&gy), (3..16).contains(&gx));
                let c = if inside && stroke {
                    [250, 250, 250]
                } else if inside && edge {
                    [10, 10, 10]
                } else {
                    v
                };
                p.px[(y * 480 + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        p
    }

    #[test]
    fn english_stays_while_the_background_scrolls() {
        let line = Rect::new(58.0, 60.0, 420.0, 90.0);
        let para = || Para {
            rect: line,
            lines: vec![line],
            kind: Kind::Prose,
            units: vec!["道はだんだん細くなり。".into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        let sh = Shared::default();
        let first = on_stripes(0, true);
        show(&sh, &first, vec![para()], |_| false, |_| false, &[], |_| true, false, &[]);
        let rg = Grid::of(&first);
        let mut s = sh.scene.lock().unwrap();
        for shift in [5, 11, 24, 30] {
            let p = on_stripes(shift, true);
            sync_scene(&mut s.items, &p, &Arc::new(Grid::of(&p)), &rg, &Watcher::default());
            assert!(!s.items[0].hidden, "hidden at shift {shift}");
        }
        let gone = on_stripes(24, false);
        sync_scene(&mut s.items, &gone, &Arc::new(Grid::of(&gone)), &rg, &Watcher::default());
        assert!(s.items[0].hidden);
    }

    #[test]
    fn letters_read_while_fading_in_get_their_real_colour() {
        let draw = |v: u8| {
            let mut p = solid_bar(480, 160, Rect::new(0.0, 0.0, 480.0, 160.0), [30, 20, 20]);
            for k in 0..12 {
                let bar = Rect::new(66.0 + 30.0 * k as f32, 62.0, 72.0 + 30.0 * k as f32, 86.0);
                (bar.y0 as usize..bar.y1 as usize)
                    .for_each(|y| (bar.x0 as usize..bar.x1 as usize).for_each(|x| p.px[(y * 480 + x) * 4..][..3].copy_from_slice(&[v; 3])));
            }
            p
        };
        let (dim, full) = (draw(120), draw(250));
        let rect = Rect::new(58.0, 56.0, 422.0, 94.0);
        let sh = Shared::default();
        let para = Para {
            rect,
            lines: vec![rect],
            kind: Kind::Label,
            units: vec!["日本語".into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        show(&sh, &dim, vec![para], |_| false, |_| false, &[], |_| true, false, &[]);
        let (rg, g) = (Grid::of(&dim), Arc::new(Grid::of(&full)));
        let mut watch = Watcher::default();
        watch.look(rg.clone(), 0);
        watch.done(rg.clone(), 0, true);
        for n in 1..12 {
            watch.look((*g).clone(), n * 110);
        }
        let mut s = sh.scene.lock().unwrap();
        s.items[0].en = vec![Some("Japanese".into())];
        s.items[0].patched = Some((Arc::new(rg.clone()), Instant::now() - Duration::from_secs(1)));
        assert!(s.items[0].patch.as_ref().unwrap().ink[0] < 140);
        sync_scene(&mut s.items, &full, &g, &rg, &watch);
        assert!(!s.items[0].hidden && s.items[0].patch.as_ref().unwrap().ink[0] > 240);
    }

    #[test]
    fn a_hard_line_keeps_its_english_only_while_it_is_the_same_text() {
        let first = on_stripes(0, true);
        let rect = Rect::new(58.0, 56.0, 422.0, 94.0);
        let settle = |second: &Picture| {
            let sh = Shared::default();
            let para = || Para {
                rect,
                lines: vec![rect],
                kind: Kind::Label,
                units: vec!["日本語".into()],
                has_cursor: false,
                tall: false,
                over: vec![],
                rows: vec![],
            };
            show(&sh, &first, vec![para()], |_| false, |_| false, &[], |_| true, false, &[]);
            sh.scene.lock().unwrap().items[0].en = vec![Some("Japanese".into())];
            show(&sh, second, vec![], |_| false, |_| false, &[rect], |_| true, false, &[]);
            let n = sh.scene.lock().unwrap().items.iter().filter(|i| !i.hidden).count();
            n
        };
        assert_eq!(settle(&on_stripes(3, true)), 1);
        assert_eq!(settle(&on_stripes(3, false)), 0);
    }

    #[test]
    fn a_line_settled_after_a_rescan_is_translated_anew() {
        let first = on_stripes(0, true);
        let rect = Rect::new(58.0, 56.0, 422.0, 94.0);
        let marked = |late: &[Rect]| {
            let sh = Shared::default();
            let name = Para {
                rect,
                lines: vec![rect],
                kind: Kind::Label,
                units: vec!["店員".into()],
                has_cursor: false,
                tall: false,
                over: vec![],
                rows: vec![],
            };
            show(&sh, &first, vec![name], |_| false, |_| false, &[], |_| true, false, late);
            let again = sh.scene.lock().unwrap().items[0].again;
            again
        };
        assert!(marked(&[rect]));
        assert!(!marked(&[]) && !marked(&[Rect::new(58.0, 5.0, 422.0, 40.0)]));
    }

    /// What's in the scene after `first` was read and translated, and then `second`, with the letters standing still.
    fn after(first: (Rect, &str), second: (Rect, &str)) -> Vec<String> {
        let p = on_stripes(0, true);
        let sh = Shared::default();
        let para = |(rect, jp): (Rect, &str)| Para {
            rect,
            lines: vec![rect],
            kind: Kind::Prose,
            units: vec![jp.into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        show(&sh, &p, vec![para(first)], |_| false, |_| false, &[], |_| true, false, &[]);
        sh.scene.lock().unwrap().items[0].en = vec![Some("English".into())];
        show(&sh, &p, vec![para(second)], |_| false, |_| false, &[], |_| true, false, &[]);
        let mut s = sh.scene.lock().unwrap();
        sync_scene(&mut s.items, &p, &Arc::new(Grid::of(&p)), &Grid::of(&p), &Watcher::default());
        s.items.iter().map(|i| i.para.text()).collect()
    }

    #[test]
    fn a_piece_of_a_line_and_the_whole_line_never_stand_together() {
        let (piece, whole) = (Rect::new(58.0, 56.0, 152.0, 94.0), Rect::new(58.0, 56.0, 422.0, 94.0));
        let (short, long) = ("リナ、リナ～！", "リナ、リナ～！妹ちゃんがまた泣いてるのー！");
        // The first word was read before the rest was typed.
        assert_eq!(after((piece, short), (whole, long)), [long]);
        // A word is read out of the middle of a line that hasn't changed.
        let word = Rect::new(200.0, 56.0, 270.0, 94.0);
        assert_eq!(after((whole, "星のふる丘の物語の世界へようこそ。"), (word, "世界")), ["星のふる丘の物語の世界へようこそ。"]);
    }

    #[test]
    fn blinking_text_gets_its_english_back_at_once() {
        let (on, off) = (on_stripes(0, true), on_stripes(0, false));
        let rect = Rect::new(58.0, 56.0, 422.0, 94.0);
        let sh = Shared::default();
        let label = Para {
            rect,
            lines: vec![rect],
            kind: Kind::Label,
            units: vec!["材料".into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        show(&sh, &on, vec![label], |_| false, |_| false, &[], |_| true, false, &[]);
        sh.scene.lock().unwrap().items[0].en = vec![Some("Ingredient".into())];
        let sync = |p: &Picture, read: &Picture| {
            sync_scene(&mut sh.scene.lock().unwrap().items, p, &Arc::new(Grid::of(p)), &Grid::of(read), &Watcher::default());
            sh.scene.lock().unwrap().items[0].hidden
        };
        assert!(sync(&off, &on));
        show(&sh, &off, vec![], |_| false, |_| false, &[], |_| true, false, &[]);
        assert!(sync(&off, &off));
        assert!(!sync(&on, &off));
        // Other text in its place ends it.
        let other = Para {
            rect,
            lines: vec![rect],
            kind: Kind::Label,
            units: vec!["設定".into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![],
        };
        assert!(sync(&off, &off));
        show(&sh, &on, vec![other], |_| false, |_| false, &[], |_| true, false, &[]);
        assert_eq!(sh.scene.lock().unwrap().items.len(), 1);
    }
}
