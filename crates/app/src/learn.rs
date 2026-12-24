//! Learning mode: the Japanese stays, with how it sounds above each line and the English above the paragraph.

use super::*;
use yumemiru_core::romaji::Said;

type Bit = (IDWriteTextLayout, Rect, f32);

/// Smaller letters than this can't be read.
const LEAST: f32 = 11.0;

/// How much of a line a letter takes.
fn wide(c: char) -> f32 {
    if c.is_ascii() || ('｡'..='ﾟ').contains(&c) {
        0.5
    } else {
        1.0
    }
}
fn crosses(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && a.x1 > b.x0 && a.y0 < b.y1 && a.y1 > b.y0
}

impl Painter {
    /// How a menu word sounds, unless that's the same as its English.
    pub(super) fn spoken(it: &Item, t: &str) -> Option<String> {
        let said =
            it.said.as_ref().filter(|_| it.para.kind == Kind::Label)?.2.iter().map(|q| q.romaji.as_str()).collect::<Vec<_>>().join(" ");
        let plain = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        (!said.is_empty() && plain(&said) != plain(t)).then_some(said)
    }

    /// What can be shown this way. The rest is translated as usual.
    pub(super) fn learn(&self, s: &Scene) -> Result<Vec<(usize, Placed)>> {
        let mut order: Vec<usize> = (0..s.items.len()).filter(|i| !s.items[*i].hidden && s.items[*i].gone.is_none()).collect();
        order.sort_by(|a, b| s.items[*a].para.rect.y0.total_cmp(&s.items[*b].para.rect.y0));
        let mut out: Vec<(usize, Placed)> = Vec::new();
        for &i in &order {
            let it = &s.items[i];
            let Some(t) = it.english().filter(|_| it.done()) else { continue };
            // Where other text is, and what was already put above it.
            let mut taken: Vec<Rect> =
                order.iter().filter(|j| **j != i && s.items[**j].turn == it.turn).map(|j| s.items[*j].para.rect).collect();
            taken.extend(
                out.iter().filter(|(j, _)| s.items[*j].turn == it.turn).flat_map(|(_, p)| p.bits.iter().map(|b| b.1).chain([p.at])),
            );
            if it.turn.is_none() {
                taken.extend(&s.others);
            }
            let said = it.said.as_ref().map_or(&[][..], |q| &q.2);
            let p = if it.para.tall {
                self.moved(s, i, &t, said, &taken)?
            } else if it.para.kind == Kind::Label {
                self.over_label(s, i, &t, &taken)?
            } else {
                match self.over_lines(s, i, &t, said, &taken)? {
                    Some(p) => Some(p),
                    None => self.moved(s, i, &t, said, &taken)?,
                }
            };
            out.extend(p.map(|p| (i, p)));
        }
        Ok(out)
    }

    fn bit(&self, t: &str, size: f32, x: f32, y: f32) -> Result<Bit> {
        let (l, m) = self.layout(t, size, 1e5)?;
        unsafe { l.SetMaxWidth(m.width + 1.0)? };
        Ok((l, Rect::new(x, y, x + m.width, y + m.height), size))
    }

    /// Romaji between the lines, and the English above them where there's space.
    fn over_lines(&self, s: &Scene, i: usize, t: &str, said: &[Said], taken: &[Rect]) -> Result<Option<Placed>> {
        let it = &s.items[i];
        let (r, h) = (it.para.rect, it.para.line_h());
        let base = (h * 0.84 * self.scale).max(13.0);
        let bounds = self.bounds_for(s, it.turn, &r);
        let room = self.room(s, i);
        // The rows of the detector are a little higher than the letters.
        let ceiling = taken.iter().filter(|q| q.x0 < r.x1 && q.x1 > r.x0 && q.y1 < r.y0 + 0.5 * h).map(|q| q.y1).fold(bounds.y0, f32::max);
        let gap = it
            .para
            .lines
            .iter()
            .enumerate()
            .map(|(n, l)| l.y0 - if n == 0 { ceiling } else { it.para.lines[n - 1].y1 })
            .fold(f32::MAX, f32::min);
        let high = 1.2 * self.set.line_spacing.clamp(80, 180) as f32 / 100.0;
        let mut bits = Vec::new();
        if !said.is_empty() {
            let size = (gap + 0.2 * h).min(0.55 * base);
            if size < LEAST {
                return Ok(None);
            }
            let letters: Vec<char> = it.para.text().chars().collect();
            let starts = it.para.starts();
            for (n, l) in it.para.lines.iter().enumerate() {
                let (a, b) = (starts[n].min(letters.len()), starts.get(n + 1).copied().unwrap_or(letters.len()).min(letters.len()));
                let long = |a: usize, b: usize| letters[a.min(b)..b].iter().map(|c| wide(*c)).sum::<f32>();
                let all = long(a, b).max(1.0);
                let here: Vec<&Said> = said.iter().filter(|q| (a..b).contains(&(q.from + q.n / 2))).collect();
                let mut k = size;
                let mut row: Vec<Bit>;
                loop {
                    let y = l.y0 + 0.1 * h - k * (high + 1.0) / 2.0;
                    row = Vec::new();
                    for q in &here {
                        let x = l.x0 + l.w() * long(a, q.from.clamp(a, b)) / all;
                        row.push(self.bit(&q.romaji, k, x.max(row.last().map_or(0.0, |p| p.1.x1 + k * 0.45)), y)?);
                    }
                    // Too far to the right: everything moves back a little.
                    let mut end = room.x1.max(l.x1);
                    for p in row.iter_mut().rev() {
                        let w = p.1.w();
                        p.1.x0 = p.1.x0.min(end - w);
                        p.1.x1 = p.1.x0 + w;
                        end = p.1.x0 - k * 0.45;
                    }
                    if row.first().is_none_or(|p| p.1.x0 > l.x0 - h) {
                        break;
                    }
                    k *= 0.93;
                    if k < LEAST {
                        return Ok(None);
                    }
                }
                bits.extend(row);
            }
        }
        // Above the lines, beside a name that's there, above that name, or below.
        let top = bits.iter().map(|b| b.1.y0 + (b.1.h() - b.2) / 2.0).fold(r.y0, f32::min);
        let mut taken = taken.to_vec();
        taken.extend(s.settling.iter().copied());
        let names: Vec<Rect> = s
            .items
            .iter()
            .enumerate()
            .filter(|(j, o)| {
                *j != i
                    && o.gone.is_none()
                    && o.turn == it.turn
                    && o.para.kind == Kind::Label
                    && o.para.rect.y1 > top - 2.5 * h
                    && o.para.rect.y1 < r.y0 + 0.5 * h
                    && o.para.rect.x0 < room.x1
                    && o.para.rect.x1 > r.x0
            })
            .map(|(_, o)| o.para.rect)
            .collect();
        let beside = names.iter().map(|q| q.x1 + h).fold(r.x0, f32::max);
        let over = taken
            .iter()
            .filter(|q| names.iter().any(|n| q.x0 < n.x1 + h && q.x1 > n.x0 - h && q.y1 > n.y0 - 1.5 * h) && q.y1 < r.y0 + 0.5 * h)
            .map(|q| q.y0)
            .fold(top, f32::min);
        for k in [0.78, 0.7, 0.62, 0.55] {
            let size = (base * k).max(LEAST + 1.0);
            for (x, y, down) in [(r.x0, top, false), (beside, top, false), (r.x0, over, false), (r.x0, r.y1 + 0.1 * h, true)] {
                if room.x1 - x < (r.w() * 0.5).max(6.0 * h).min(bounds.w() * 0.4) {
                    continue;
                }
                let (layout, m) = self.layout(t, size, room.x1 - x)?;
                let y = if down { y } else { y - m.height };
                let at = Rect::new(x, y, x + m.width, y + m.height);
                if at.y0 > bounds.y0 && at.y1 < bounds.y1 && !taken.iter().any(|q| crosses(q, &at)) {
                    return Ok(Some(Placed { layout, at, size, above: None, bits, bare: true, tints: tints(t, it) }));
                }
            }
        }
        Ok(None)
    }

    /// A word in a menu: two small rows above it, or both in one row, or only one of them. A key changes which one.
    fn over_label(&self, s: &Scene, i: usize, t: &str, taken: &[Rect]) -> Result<Option<Placed>> {
        let it = &s.items[i];
        let (r, h) = (it.para.rect, self.letters_h(s, i));
        let bounds = self.bounds_for(s, it.turn, &r);
        let spoken = Self::spoken(it, t);
        let same = spoken.is_none();
        let spoken = spoken.unwrap_or_default();
        let both = format!("{spoken} · {t}");
        let one = if same || s.swapped { t } else { spoken.as_str() };
        let whole = Rect::new(bounds.x0 + 4.0, bounds.y0, bounds.x1 - 4.0, bounds.y1);
        // Some games draw the frame very close above. Then a word may stand on it, but not run out at the side.
        let inner = Rect::new(whole.x0.max(it.frame.x0 + 2.0), whole.y0.max(it.frame.y0 - 2.0), whole.x1.min(it.frame.x1 - 2.0), whole.y1);
        let on = Rect { y0: whole.y0, ..inner };
        let above = |rows: &[&str], within: &Rect| -> Result<Option<Placed>> {
            for size in [0.55, 0.48, 0.42].map(|k| (h * 0.84 * self.scale * k).max(LEAST)) {
                let mut y = r.y0 + 0.1 * h;
                let mut bits = Vec::new();
                for q in rows {
                    let b = self.bit(q, size, r.x0, 0.0)?;
                    let x = (if b.1.w() > r.w() { (r.x0 + r.x1 - b.1.w()) / 2.0 } else { r.x0 }).min(within.x1 - b.1.w()).max(within.x0);
                    y -= size * if bits.is_empty() { 1.0 } else { 1.12 };
                    bits.push((b.0, Rect::new(x, y - (b.1.h() - size) / 2.0, x + b.1.w(), y - (b.1.h() - size) / 2.0 + b.1.h()), size));
                }
                let tight = |q: &Rect| Rect::new(q.x0, q.y0 + size * 0.15, q.x1, q.y1 - size * 0.15);
                if bits
                    .iter()
                    .all(|b| tight(&b.1).y0 > within.y0 && b.1.x1 < within.x1 + 1.0 && !taken.iter().any(|q| crosses(q, &tight(&b.1))))
                {
                    let (layout, at, size) = bits.pop().unwrap();
                    return Ok(Some(Placed { layout, at, size, above: None, bits, bare: true, tints: vec![] }));
                }
            }
            Ok(None)
        };
        // Lists are often too tight for that, but have space at the right.
        let empty = it.empty_to.min(it.panel.as_ref().map_or(bounds.x1, |q| q.x1));
        let beside = |text: &str, k: f32| -> Result<Option<Placed>> {
            let size = (h * 0.84 * self.scale * k).max(LEAST);
            let (layout, at, size) = self.bit(text, size, r.x1 + size * 0.5, 0.0)?;
            let y = (r.y0 + r.y1 - at.h()) / 2.0;
            let at = Rect::new(at.x0, y, at.x1, y + at.h());
            let free = at.x1 < empty - size * 0.4 && !taken.iter().any(|q| crosses(q, &at));
            Ok(free.then(|| Placed { layout, at, size, above: None, bits: vec![], bare: true, tints: vec![] }))
        };
        // Both where they cover nothing, then both on the frame above, then one of them. Small letters are better than losing the Japanese.
        let two = [spoken.as_str(), t];
        let (stack, line) = if same { (&two[1..], t) } else { (&two[..], both.as_str()) };
        for within in [&inner, &on] {
            if let Some(p) = above(stack, within)? {
                return Ok(Some(p));
            }
            if let Some(p) = above(&[line], within)? {
                return Ok(Some(p));
            }
            if let Some(p) = beside(line, 0.6)? {
                return Ok(Some(p));
            }
        }
        for p in [beside(one, 0.6)?, above(&[one], &on)?, beside(one, 0.5)?, above(stack, &whole)?, above(&[one], &whole)?] {
            if p.is_some() {
                return Ok(p);
            }
        }
        Ok(None)
    }

    /// No space around the game's text: everything is written anew in its place, a little smaller.
    fn moved(&self, s: &Scene, i: usize, t: &str, said: &[Said], taken: &[Rect]) -> Result<Option<Placed>> {
        let it = &s.items[i];
        let h = it.para.line_h();
        if it.patch.is_none() || said.is_empty() {
            return Ok(None);
        }
        let room = self.room(s, i);
        // It may start higher when nothing is there.
        let free = taken
            .iter()
            .filter(|q| q.x0 < room.x1 && q.x1 > room.x0 && q.y1 < room.y0 + 0.5 * h)
            .map(|q| q.y1 + 0.1 * h)
            .fold(self.bounds_for(s, it.turn, &it.para.rect).y0, f32::max);
        let free = free.clamp(room.y0 - 3.5 * h, room.y0);
        let letters: Vec<char> = it.para.text().chars().collect();
        let base = (h * 0.84 * self.scale).max(13.0);
        let mut size = base * 0.9;
        while size > (base * 0.5).max(LEAST + 1.0) {
            let (en, small) = ((size * 0.86).max(LEAST), (size * 0.62).max(LEAST - 1.0));
            let (layout, m) = self.layout(t, en, room.w())?;
            let (mut x, mut y) = (room.x0, room.y0 + m.height);
            let mut bits = Vec::new();
            for (n, q) in said.iter().enumerate() {
                // The text may have been read anew since, and be shorter now.
                let end = said.get(n + 1).map_or(letters.len(), |q| q.from.min(letters.len()));
                // What isn't spoken belongs to the phrase before it, and at the start to the first one.
                let jp: String = letters[if n == 0 { 0 } else { q.from.min(end) }..end].iter().collect();
                let mut over = self.bit(&q.romaji, small, x, y)?;
                let mut under = self.bit(&jp, size, x, y + small)?;
                let w = under.1.w().max(over.1.w() + small * 0.45);
                if x > room.x0 && x + w > room.x1 {
                    let (dx, dy) = (room.x0 - x, small + size * 1.15);
                    for b in [&mut over, &mut under] {
                        b.1 = Rect::new(b.1.x0 + dx, b.1.y0 + dy, b.1.x1 + dx, b.1.y1 + dy);
                    }
                    (x, y) = (room.x0, y + dy);
                }
                x += w;
                bits.extend([over, under]);
            }
            let up = (y + small + size * 1.1 - room.y1).max(0.0);
            if room.y0 - up >= free {
                bits.iter_mut().for_each(|b| (b.1.y0, b.1.y1) = (b.1.y0 - up, b.1.y1 - up));
                return Ok(Some(Placed {
                    layout,
                    at: Rect::new(room.x0, room.y0 - up, room.x0 + m.width, room.y0 - up + m.height),
                    size: en,
                    above: None,
                    bits,
                    bare: false,
                    tints: tints(t, it),
                }));
            }
            size *= 0.95;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yumemiru_core::layout::Para;
    use yumemiru_core::romaji::phrases;

    const H: f32 = 28.0;

    /// A line at the very top of a game, where nothing fits above it, so it's written anew.
    fn scene(jp: &str, said: Vec<Said>) -> Scene {
        let n = jp.chars().count();
        let r = Rect::new(20.0, 2.0, 20.0 + n as f32 * H, 2.0 + H);
        let mut p = Picture::new(900, 200);
        p.px.chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&[60, 40, 30, 255]));
        for (i, y) in (0..n).flat_map(|i| (6..26).map(move |y| (i, y))) {
            for x in [8, 9, 10, 18, 19, 20] {
                let at = (y * p.w + 20 + i * H as usize + x) * 4;
                p.px[at..at + 3].fill(240);
            }
        }
        let para = Para {
            rect: r,
            lines: vec![r],
            kind: Kind::Prose,
            units: vec![jp.into()],
            has_cursor: false,
            tall: false,
            over: vec![],
            rows: vec![n],
        };
        let mut it = Item::new(para);
        it.patch = yumemiru_core::paint::erase(&p, &r, &[r]);
        assert!(it.patch.is_some());
        it.en = vec![Some("This is what it says.".into())];
        it.said = Some((jp.into(), vec![0], said));
        Scene { items: vec![it], w: p.w, h: p.h, content: Rect::new(0.0, 0.0, p.w as f32, p.h as f32), ..Default::default() }
    }

    fn drawn(s: &Scene) -> usize {
        let mut p = Painter::new(&Settings { output: Output::Learn, ..Default::default() }).unwrap();
        p.draw(s, false, "", None, "", s.w as i32, s.h as i32).unwrap();
        let placed = p.learn(s).unwrap();
        assert!(placed.len() == 1 && !placed[0].1.bare, "it should have been written anew");
        placed[0].1.bits.len()
    }

    #[test]
    fn lines_with_narrow_and_wide_signs_are_drawn() {
        if !crate::readings::there() {
            // Only right on a PC without the Japanese part of Windows.
            eprintln!("NOT TESTED: Windows gives no readings here");
            return;
        }
        for (jp, starts) in [
            ("行くぞ!もう待てない！", "行 も 待"),
            ("3時に来て。いや、３時半だ。", "3 来 い ３"),
            ("え!?まさか、お前が犯人だったのか！", "え ま お 犯"),
            ("本当?それは大変だ。みんなに知らせないと。どうしよう？", "本 そ 大 み 知 ど"),
            ("(まずいな…)と思った。（どうする？）", "( 思 ど"),
        ] {
            let said = phrases(jp, &crate::readings::words(jp, &[]), &[0]);
            let letters: Vec<char> = jp.chars().collect();
            let first: Vec<String> = said.iter().map(|s| letters[s.from].to_string()).collect();
            assert_eq!(first.join(" "), starts, "{jp}");
            assert_eq!(drawn(&scene(jp, said.clone())), 2 * said.len(), "{jp}");
        }
    }

    #[test]
    fn a_line_that_got_shorter_is_still_drawn() {
        let said = [(0, 3, "Mada"), (3, 4, "nagai"), (40, 5, "desu.")].map(|(from, n, r)| Said { from, n, romaji: r.into() });
        assert_eq!(drawn(&scene("短い。", said.to_vec())), 6);
    }
}
