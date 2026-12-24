//! Turns the lines OCR found into paragraphs and labels, the pieces that get translated and drawn.

use crate::paint::Tone;
use crate::picture::Rect;
use crate::text::{ends_sentence, garbled, is_japanese, is_kanji, japanese_count, looks_like_label, mend, sentences};

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub rect: Rect,
    pub text: String,
    pub sure: f32,
    pub tone: Option<Tone>,
}

impl Line {
    fn clashes(&self, o: &Line) -> bool {
        matches!((&self.tone, &o.tone), (Some(a), Some(b)) if a.clashes(b))
    }
}

/// A short line right above speech is the speaker's name.
fn names_speaker(a: &Line, b: &Line) -> bool {
    a.text.chars().count() <= 10 && looks_like_label(&a.text) && b.text.starts_with(['「', '『', '（', '('])
}

/// A label that carries on from the one above: "前の画面" + "に戻る", or a list that ended in a comma.
fn carries_on(a: &Line, b: &Line) -> bool {
    let h = b.rect.h();
    let (ca, cb) = (a.rect.x0 + a.rect.x1, b.rect.x0 + b.rect.x1);
    let lined_up = (ca - cb).abs() < 1.4 * h || (a.rect.x0 - b.rect.x0).abs() < 0.6 * h;
    let mut c = b.text.chars();
    let particle = match (c.next(), c.next()) {
        (Some('を'), Some(_)) => true,
        (Some('に' | 'へ' | 'の' | 'が' | 'で' | 'と' | 'は'), Some(k)) => matches!(k, '\u{4E00}'..='\u{9FFF}'),
        _ => false,
    };
    lined_up && (particle || a.text.trim_end().ends_with(['、', '，', ',']))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A button, heading or name.
    Label,
    /// Dialogue or narration.
    Prose,
}

/// Furigana: small kana over a word that tell how it's read.
#[derive(Clone, Debug, PartialEq)]
pub struct Over {
    pub rect: Rect,
    /// The word below it, if it's clear which one.
    pub word: String,
    pub kana: String,
}

/// Small and right above a bigger line, within its width: how the words of that line are read, if both turn out to be
/// the right kind of letters.
pub fn small_over(r: &Rect, q: &Rect) -> bool {
    let (gap, h) = (q.y0 - r.y1, q.h());
    r.h() < 0.68 * h && gap > -0.5 * h && gap < 0.3 * h && r.x0 > q.x0 - 0.5 * h && r.x1 < q.x1 + 0.5 * h
}

/// Takes the furigana out of `lines`. Each comes with the line it belongs to.
fn furigana(lines: &mut Vec<Line>) -> Vec<(Rect, Over)> {
    let mut out = Vec::new();
    let all = lines.clone();
    lines.retain(|a| {
        let r = &a.rect;
        let kana = |c: char| matches!(c, '\u{3041}'..='\u{30FC}');
        if a.text.chars().any(|c| is_kanji(c) || c.is_ascii_alphanumeric()) || !a.text.chars().any(kana) {
            return true;
        }
        let belongs = |b: &&Line| {
            // A small heading in katakana can stand over a menu word.
            let sort = !looks_like_label(&b.text) || !a.text.chars().any(|c| matches!(c, '\u{30A1}'..='\u{30FA}'));
            sort && small_over(r, &b.rect) && b.text.chars().any(is_kanji)
        };
        let Some(b) = all.iter().filter(belongs).min_by(|x, y| x.rect.y0.total_cmp(&y.rect.y0)) else { return true };
        let cs: Vec<char> = b.text.chars().collect();
        let pitch = b.rect.w() / cs.len() as f32;
        let middle = ((r.x0 + r.x1) / 2.0 - b.rect.x0) / pitch;
        // The run of kanji whose middle is right below.
        let (mut i, mut best) = (0, None);
        while i < cs.len() {
            let n = cs[i..].iter().take_while(|c| is_kanji(**c) || **c == '々').count();
            let off = (i as f32 + n as f32 / 2.0 - middle).abs();
            if n > 0 && off < 0.8 && best.as_ref().is_none_or(|b: &(f32, String)| off < b.0) {
                best = Some((off, cs[i..i + n].iter().collect::<String>()));
            }
            i += n.max(1);
        }
        out.push((
            b.rect,
            Over { rect: *r, word: best.map_or(String::new(), |b| b.1), kana: a.text.chars().filter(|c| kana(*c)).collect() },
        ));
        false
    });
    out
}

#[derive(Clone, Debug)]
pub struct Para {
    pub rect: Rect,
    pub lines: Vec<Rect>,
    pub kind: Kind,
    /// Sentences, each translated and remembered on its own.
    pub units: Vec<String>,
    /// True when a trailing 1-char waiting-for-click icon was stripped from the text.
    pub has_cursor: bool,
    /// Written from top to bottom. `lines` are its columns then, the first one at the right.
    pub tall: bool,
    /// Isn't translated, but has to go when the line does.
    pub over: Vec<Over>,
    /// How many letters were read in each line. Empty when that isn't known.
    pub rows: Vec<usize>,
}

impl Para {
    pub fn line_h(&self) -> f32 {
        self.lines.iter().map(|l| if self.tall { l.w() } else { l.h() }).sum::<f32>() / self.lines.len().max(1) as f32
    }
    pub fn text(&self) -> String {
        self.units.concat()
    }
    /// Which letter of the text each line starts with. Mending the text can change its length a little, and where the letters
    /// weren't counted, a longer line has more of them.
    pub fn starts(&self) -> Vec<usize> {
        let long: Vec<f32> = if self.rows.len() == self.lines.len() {
            self.rows.iter().map(|n| *n as f32).collect()
        } else {
            self.lines.iter().map(|l| if self.tall { l.h() } else { l.w() }).collect()
        };
        let (n, all) = (self.text().chars().count() as f32, long.iter().sum::<f32>().max(1.0));
        let k = if (n - all).abs() < 0.5 { 1.0 } else { n / all };
        long.iter()
            .scan(0.0, |at, l| {
                let a = *at;
                *at += l;
                Some((a * k).round() as usize)
            })
            .collect()
    }
}

pub fn paragraphs(mut lines: Vec<Line>) -> Vec<Para> {
    let over = furigana(&mut lines);
    let mut rows = join_rows(lines.into_iter().filter(worth_reading).collect());
    rows.sort_by(|a, b| a.rect.y0.total_cmp(&b.rect.y0).then(a.rect.x0.total_cmp(&b.rect.x0)));
    let mut blocks: Vec<Vec<Line>> = Vec::new();
    for l in rows {
        let h = l.rect.h();
        let home = blocks.iter_mut().rev().find(|b| {
            let above = &b[b.len() - 1];
            if above.clashes(&l) || names_speaker(above, &l) {
                return false;
            }
            let p = &above.rect;
            let left = b.iter().map(|x| x.rect.x0).fold(f32::MAX, f32::min);
            let gap = l.rect.y0 - p.y1;
            let ratio = h / p.h().max(1.0);
            gap > -0.5 * h
                && gap < 0.95 * h
                && (0.65..1.5).contains(&ratio)
                && (l.rect.x0 - left).abs() < 2.6 * h
                && l.rect.x0 < p.x1
                && p.x0 < l.rect.x1 + 2.0 * h
        });
        match home {
            // A full stop can wrap onto its own line, but not after a sentence that already has one. Left of all the text
            // it's a piece of the portrait.
            Some(b)
                if l.text.chars().all(|c| "。、…".contains(c))
                    && b.last().is_some_and(|x| ends_sentence(&x.text))
                    && b.iter().all(|x| l.rect.x0 < x.rect.x0 - 0.6 * h) => {}
            Some(b) => b.push(l),
            None => blocks.push(vec![l]),
        }
    }
    let mut all: Vec<Para> = blocks.into_iter().flat_map(split_block).collect();
    for (line, o) in over {
        if let Some(q) = all.iter_mut().find(|q| q.lines.iter().any(|l| l.iou(&line) > 0.3 || l.overlap(&line) > 0.6 * line.area())) {
            q.over.push(o);
        }
    }
    all
}

/// Text from top to bottom: takes the columns out of `found` and puts those that belong together into blocks, each from
/// right to left. `high` is the height of the picture.
pub fn columns(found: &mut Vec<(Rect, f32)>, high: f32) -> Vec<Vec<Rect>> {
    let is_column = |r: &Rect, sure: f32| sure > 0.35 && r.w() >= 10.0 && r.h() > 2.6 * r.w() && r.w() < 0.09 * high;
    let mut cols: Vec<Rect> = Vec::new();
    found.retain(|(r, s)| {
        let c = is_column(r, *s);
        if c {
            cols.push(*r);
        }
        !c
    });
    if cols.is_empty() {
        return vec![];
    }
    let beside = |a: &Rect, b: &Rect| {
        let w = a.w().max(b.w());
        let gap = a.x0.max(b.x0) - a.x1.min(b.x1);
        gap > -0.3 * w && gap < 1.05 * w && a.w().min(b.w()) > 0.65 * w && (a.y0 - b.y0).abs() < 2.4 * w
    };
    // The last column may be a letter or two, which isn't tall by itself.
    loop {
        let n = found.len();
        found.retain(|(r, s)| {
            // A word of two letters in a menu of columns: 設定.
            let twin = |c: &Rect| r.h() > 1.6 * r.w() && (0.75..1.33).contains(&(r.w() / c.w())) && (c.y0 - r.y0).abs() < 1.5 * c.w();
            let c = *s > 0.3 && r.h() > 0.6 * r.w() && cols.iter().any(|c| c.x0 >= r.x1 - 0.3 * r.w() && beside(c, r) || twin(c));
            if c {
                cols.push(*r);
            }
            !c
        });
        if n == found.len() {
            break;
        }
    }
    cols.sort_by(|a, b| b.x0.total_cmp(&a.x0));
    let mut blocks: Vec<Vec<Rect>> = Vec::new();
    for c in cols {
        match blocks.iter_mut().find(|b| b.last().is_some_and(|l| beside(l, &c))) {
            Some(b) => b.push(c),
            None => blocks.push(vec![c]),
        }
    }
    blocks
}

/// A block of columns with what was read in it. `None` when that isn't Japanese text.
pub fn tall_para(cols: Vec<Rect>, text: &str) -> Option<Para> {
    let text =
        text.replace(['\n', ' ', '　'], "").replace("...", "…").replace('?', "？").replace('!', "！").replace('(', "（").replace(')', "）");
    let text = mend(&text);
    if japanese_count(&text) < 2 || garbled(&text) {
        return None;
    }
    let rect = cols.iter().skip(1).fold(*cols.first()?, |r, c| r.union(c));
    let label = cols.len() == 1 && looks_like_label(&text);
    Some(Para {
        rect,
        lines: cols,
        kind: if label { Kind::Label } else { Kind::Prose },
        units: if label { vec![text] } else { sentences(&text) },
        has_cursor: false,
        tall: true,
        over: vec![],
        rows: vec![],
    })
}

/// Where the words of a column start, if this one starts about one letter further in and nothing is in between.
/// Two others have to share that edge. A word that lines up with another one is where it belongs.
pub fn shared_edge(r: &Rect, all: &[Rect]) -> Option<f32> {
    let h = r.h();
    let near = |o: &&Rect| {
        (0.65..1.5).contains(&(o.h() / h))
            && (o.y0 >= r.y1 - 0.4 * h && o.y0 - r.y1 < 4.0 * h || o.y1 <= r.y0 + 0.4 * h && r.y0 - o.y1 < 4.0 * h)
    };
    let edges: Vec<f32> = all.iter().filter(near).map(|o| o.x0).collect();
    if edges.iter().any(|x| (x - r.x0).abs() < 0.3 * h) {
        return None;
    }
    let x = edges
        .iter()
        .copied()
        .filter(|x| (0.5 * h..2.2 * h).contains(&(r.x0 - x)))
        .find(|x| edges.iter().filter(|e| (*e - x).abs() < 0.3 * h).count() >= 2)?;
    let free = !all.iter().any(|o| o != r && o.y0 < r.y1 - 0.3 * h && o.y1 > r.y0 + 0.3 * h && o.x1 > x && o.x0 < r.x0 - 1.0);
    free.then_some(x - 1.0)
}

/// Could this faint box be punctuation that wrapped onto a line of its own? These are so small that the detector is
/// hardly sure of them, so they're recognised by where they sit: just below the start of a long line.
pub fn could_be_stray(f: &Rect, sure: &[Rect]) -> bool {
    line_above(f, sure).is_some()
}

fn line_above<'a>(f: &Rect, sure: &'a [Rect]) -> Option<&'a Rect> {
    let m = sure
        .iter()
        .filter(|m| {
            let h = m.h();
            m.w() > 6.0 * h
                && f.w() < 1.9 * h
                && f.h() < 0.95 * h
                && f.w() > 0.12 * h
                && f.x0 < m.x0 + 2.2 * h
                && f.x0 > m.x0 - 2.5 * h
                && f.y0 > m.y1 - 0.1 * h
                && f.y1 < m.y1 + 1.6 * h
        })
        .min_by(|a, b| (f.y0 - a.y1).total_cmp(&(f.y0 - b.y1)))?;
    let h = m.h();
    // Something else is already on that line.
    let taken = sure.iter().any(|o| o.y0 < f.y1 - 0.2 * h && o.y1 > f.y1 - 0.6 * h && o.x0 < f.x1 + 2.0 * h);
    (!taken).then_some(m)
}

/// Turn faint boxes, and what was read in them, into lines holding just the punctuation.
pub fn stray_marks(faint: &[(Rect, String)], sure: &[Rect]) -> Vec<Line> {
    let mut out: Vec<(Rect, Line)> = Vec::new();
    for (f, t) in faint {
        let Some(m) = line_above(f, sure) else { continue };
        let h = m.h();
        let late = f.x0 > m.x0 + 0.6 * h;
        let long = late || f.w() > 0.75 * h;
        let dot = t.chars().next().is_some_and(|c| "。0OoO〇○°".contains(c));
        let text = if long {
            "…。"
        } else if dot {
            "。"
        } else {
            "、"
        };
        let x0 = if late { m.x0.min(f.x0) } else { f.x0 };
        let rect = Rect::new(x0 - 3.0, f.y0.min(f.y1 - 0.85 * h), (f.x1 + 3.0).max(x0 + 0.7 * h), f.y1 + 0.15 * h);
        match out.iter_mut().find(|o| o.0 == *m) {
            Some((_, l)) => {
                l.rect = l.rect.union(&rect);
                l.text = "…。".into();
            }
            None => out.push((*m, Line { rect, text: text.into(), sure: 1.0, tone: None })),
        }
    }
    out.into_iter().map(|o| o.1).collect()
}

/// Games draw a small arrow or page icon after the text while they wait for a click. It can be read as a letter.
fn without_cursor(mut units: Vec<String>) -> (Vec<String>, bool) {
    let is_symbol = |c: char| {
        !matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}' | '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々')
            && !c.is_alphanumeric()
            && !c.is_whitespace()
            && !"。、！？!?…‥」』）)】”\"♪♥♡☆★～〜・ー".contains(c)
    };
    let is_closer = |c: char| matches!(c, '」' | '』' | '。' | '！' | '？' | '!' | '?');
    let is_icon_char =
        |c: char| !matches!(c, '\u{3041}'..='\u{3096}' | 'ー') && !c.is_whitespace() && !"。、！？!?…‥」』）)】”\"♪♥♡☆★～〜・".contains(c);

    let mut had = units.len() > 1
        && units.last().is_some_and(|u| {
            let t = u.trim();
            let n = t.chars().count();
            n == 1 || (n == 2 && t.chars().all(is_symbol))
        });
    if had {
        units.pop();
    }
    if let Some(last) = units.last_mut() {
        let t = last.trim_end();
        let mut it = t.chars().rev();
        let (c1, c2, c3) = (it.next(), it.next(), it.next());
        let drop_len = match (c1, c2, c3) {
            (Some(a), Some(b), _) if is_closer(b) && is_icon_char(a) => a.len_utf8(),
            (Some(a), Some(b), Some(c)) if is_closer(c) && is_symbol(b) && is_symbol(a) => a.len_utf8() + b.len_utf8(),
            _ => 0,
        };
        if drop_len > 0 {
            last.truncate(t.len() - drop_len);
            had = true;
        }
    }
    (units, had)
}

fn only_mark(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| matches!(c, '。' | '、' | '」' | '』' | '…'))
}

fn worth_reading(l: &Line) -> bool {
    if only_mark(&l.text) {
        return true;
    }
    let jp = japanese_count(&l.text);
    // Punctuation says nothing either way: 「うわッ——！！？」 is Japanese even though most of it is marks.
    let all = l.text.chars().filter(|&c| is_japanese(c) || c.is_alphanumeric() && c != 'ー').count().max(1);
    match jp {
        0 => false,
        1 if all <= 2 => l.sure > 0.85 && l.rect.h() > 14.0,
        _ => jp as f32 / all as f32 > 0.3 && l.sure > 0.35,
    }
}

/// The detector sometimes cuts one line of text in two. Put the halves back together.
fn join_rows(mut v: Vec<Line>) -> Vec<Line> {
    v.sort_by(|a, b| a.rect.x0.total_cmp(&b.rect.x0));
    let mut out: Vec<Line> = Vec::new();
    let all: Vec<Rect> = v.iter().map(|l| l.rect).collect();
    for l in v {
        // Text in another row that starts at the same place: that's a second column, not the other half.
        let h = l.rect.h();
        let column = all.iter().any(|r| {
            (r.x0 - l.rect.x0).abs() < 0.25 * h
                && (0.65..1.5).contains(&(r.h() / h))
                && (r.y0 > l.rect.y1 - 0.4 * h || r.y1 < l.rect.y0 + 0.4 * h)
        });
        let same = out.iter_mut().find(|o| {
            let shared = o.rect.y1.min(l.rect.y1) - o.rect.y0.max(l.rect.y0);
            let h = o.rect.h().min(l.rect.h());
            let gap = l.rect.x0 - o.rect.x1;
            !o.clashes(&l)
                && shared > 0.6 * h
                && gap < if column { 0.35 } else { 0.7 } * h
                && gap > -0.5 * h
                && o.rect.h().max(l.rect.h()) < 1.5 * h
        });
        match same {
            Some(o) => {
                o.rect = o.rect.union(&l.rect);
                o.text.push_str(&l.text);
                o.sure = o.sure.min(l.sure);
            }
            None => out.push(l),
        }
    }
    out
}

fn split_block(b: Vec<Line>) -> Vec<Para> {
    let left = b.iter().map(|l| l.rect.x0).fold(f32::MAX, f32::min);
    let right = b.iter().map(|l| l.rect.x1).fold(0.0, f32::max);
    let all_labels = b.iter().all(|l| looks_like_label(&l.text));
    let mut groups: Vec<Vec<Line>> = Vec::new();
    let mut depth = 0i32;
    for l in b {
        let h = l.rect.h();
        let joins = groups.last().and_then(|g| g.last()).is_some_and(|p| {
            let full = p.rect.x1 >= right - 1.6 * h;
            let ended = ends_sentence(&p.text);
            let indented = l.rect.x0 > left + 0.6 * h && l.rect.x0 > p.rect.x0 - 0.3 * h;
            let new_para = !full && (indented || l.text.starts_with(['「', '『']));
            if all_labels {
                carries_on(p, &l)
            } else if new_para {
                false
            } else if depth > 0 {
                true
            } else if ended {
                full && !indented && !l.text.starts_with(['「', '『'])
            } else {
                true
            }
        });
        if !joins {
            depth = 0;
        }
        depth = (depth
            + l.text
                .chars()
                .map(|c| match c {
                    '「' | '『' => 1,
                    '」' | '』' => -1,
                    _ => 0,
                })
                .sum::<i32>())
        .max(0);
        match groups.last_mut() {
            Some(g) if joins => g.push(l),
            _ => groups.push(vec![l]),
        }
    }
    groups
        .into_iter()
        .filter(|g| !g.iter().all(|l| only_mark(&l.text)))
        .map(|g| {
            // Mended after joining, because words can wrap onto the next line.
            let text = mend(&g.iter().map(|l| l.text.trim()).collect::<String>());
            let rect = g.iter().skip(1).fold(g[0].rect, |r, l| r.union(&l.rect));
            // Dates need care: 昭和60年 is 1985, and menu-style translation gets that wrong.
            let date = text.contains(['年', '月', '日']) && text.chars().any(|c| c.is_numeric());
            let label = (g.len() == 1 || all_labels) && !date && (looks_like_label(&text) || all_labels);
            let (units, has_cursor) = if label { (vec![text], false) } else { without_cursor(sentences(&text)) };
            Para {
                rect,
                lines: g.iter().map(|l| l.rect).collect(),
                kind: if label { Kind::Label } else { Kind::Prose },
                units,
                has_cursor,
                tall: false,
                over: vec![],
                rows: g.iter().map(|l| l.text.trim().chars().count()).collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_of_a_table_arent_halves_of_a_line() {
        let l = |x0: f32, y0: f32, x1: f32, text: &str| Line {
            rect: Rect::new(x0, y0, x1, y0 + 18.0),
            text: text.into(),
            sure: 0.9,
            tone: None,
        };
        let (name, class) = (l(328.0, 156.0, 436.0, "アナスタシア"), l(448.0, 156.0, 486.0, "薬師"));
        assert_eq!(paragraphs(vec![name.clone(), class.clone()]).len(), 1);
        assert_eq!(paragraphs(vec![name, class, l(328.0, 58.0, 418.0, "ガーレット"), l(448.0, 58.0, 538.0, "魔法使い")]).len(), 4);
    }

    #[test]
    fn furigana_belongs_to_the_word_below() {
        let l = |x0: f32, y0: f32, x1: f32, y1: f32, text: &str| Line {
            rect: Rect::new(x0, y0, x1, y1),
            text: text.into(),
            sure: 0.9,
            tone: None,
        };
        let line = l(100.0, 200.0, 500.0, 232.0, "「心晴はもう朝だと言う」");
        let p = paragraphs(vec![l(140.0, 182.0, 210.0, 199.0, "こはる"), line.clone()]);
        assert_eq!((p.len(), p[0].units.len()), (1, 1));
        assert_eq!((p[0].over[0].word.as_str(), p[0].over[0].kana.as_str()), ("心晴", "こはる"));
        // The name of who's speaking is as big as the line, or at least not right on top of it.
        assert_eq!(paragraphs(vec![l(100.0, 165.0, 170.0, 193.0, "こはる"), line.clone()]).len(), 2);
        assert_eq!(paragraphs(vec![l(100.0, 160.0, 150.0, 180.0, "こはる"), line]).len(), 2);
    }

    #[test]
    fn dots_left_of_the_text_are_part_of_the_portrait() {
        let line = |x0: f32, y0: f32, x1: f32, text: &str| Line {
            rect: Rect::new(x0, y0, x1, y0 + 18.0),
            text: text.into(),
            sure: 0.9,
            tone: None,
        };
        let text = |third: Line| {
            let p = paragraphs(vec![
                line(172.0, 340.0, 440.0, "セーブと回復は何度もする基本行動だ。"),
                line(172.0, 365.0, 470.0, "試しに一回やっておくといいだろう。"),
                third,
            ]);
            p.iter().map(|p| p.text()).collect::<String>()
        };
        let t = text(line(130.0, 390.0, 156.0, "…。"));
        assert!(t.ends_with("いいだろう。"), "{t}");
    }

    #[test]
    fn a_menu_word_without_its_first_letter_is_noticed() {
        // A title screen: ニューゲーム was found without ニ.
        let (cut, b, c) =
            (Rect::new(276.0, 102.0, 365.0, 121.0), Rect::new(257.0, 127.0, 383.0, 146.0), Rect::new(258.0, 151.0, 384.0, 170.0));
        assert_eq!(shared_edge(&cut, &[cut, b, c]), Some(256.0));
        // Only one neighbour, one of the same start, or something in between.
        assert_eq!(shared_edge(&cut, &[cut, b]), None);
        assert_eq!(shared_edge(&cut, &[cut, b, c, Rect::new(275.0, 176.0, 380.0, 195.0)]), None);
        assert_eq!(shared_edge(&cut, &[cut, b, c, Rect::new(256.0, 103.0, 270.0, 120.0)]), None);
        assert_eq!(shared_edge(&b, &[cut, b, c]), None);
    }
    fn l(x: f32, y: f32, t: &str) -> Line {
        Line { rect: Rect::new(x, y, x + t.chars().count() as f32 * 30.0, y + 30.0), text: t.into(), sure: 0.9, tone: None }
    }

    #[test]
    fn wrapped_text_becomes_one_paragraph() {
        let p = paragraphs(vec![l(100.0, 100.0, "昨日の夜、森の奥で誰かの声を聞い"), l(100.0, 145.0, "た。")]);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].units, ["昨日の夜、森の奥で誰かの声を聞いた。"]);
        assert_eq!(p[0].kind, Kind::Prose);
    }

    #[test]
    fn columns_become_blocks_from_right_to_left() {
        let c = |x: f32, y: f32, n: f32| (Rect::new(x, y, x + 32.0, y + 32.0 * n), 0.9);
        // Three columns, the last one two letters long, next to a level line and a menu of its own.
        let mut f = vec![
            c(500.0, 100.0, 12.0),
            c(550.0, 100.0, 14.0),
            c(450.0, 100.0, 2.0),
            (Rect::new(100.0, 600.0, 700.0, 632.0), 0.9),
            c(100.0, 100.0, 5.0),
            c(180.0, 100.0, 4.0),
            c(20.0, 100.0, 2.0),
        ];
        let b = columns(&mut f, 720.0);
        assert_eq!(f.len(), 1);
        assert_eq!(
            b.iter().map(|b| b.iter().map(|r| r.x0 as i32).collect::<Vec<_>>()).collect::<Vec<_>>(),
            [vec![550, 500, 450], vec![180], vec![100], vec![20]]
        );
        let p = tall_para(b[0].clone(), "春の風が庭の桜を散らしていた。\n「もう帰るんですか?」").unwrap();
        assert_eq!(p.units, ["春の風が庭の桜を散らしていた。", "「もう帰るんですか？」"]);
        assert_eq!((p.kind, p.line_h()), (Kind::Prose, 32.0));
        assert_eq!(tall_para(b[1].clone(), "つづき").unwrap().kind, Kind::Label);
        assert!(tall_para(b[1].clone(), "|||").is_none());
        // Level text is left alone.
        let mut f = vec![(Rect::new(100.0, 600.0, 700.0, 632.0), 0.9), (Rect::new(100.0, 640.0, 132.0, 672.0), 0.9)];
        assert!(columns(&mut f, 720.0).is_empty() && f.len() == 2);
    }

    #[test]
    fn a_list_of_buttons_stays_separate() {
        let p = paragraphs(vec![l(100.0, 100.0, "はじめから"), l(100.0, 145.0, "つづきから"), l(100.0, 190.0, "環境設定")]);
        assert_eq!(p.len(), 3);
        assert!(p.iter().all(|x| x.kind == Kind::Label));
    }

    #[test]
    fn full_screen_novel_text() {
        let p = paragraphs(vec![
            l(130.0, 100.0, "子どものころに歩いた川沿いの細い道。"),
            l(130.0, 145.0, "夏になるとここで花火を見たことも今では懐かしかった。"),
        ]);
        assert_eq!(p.len(), 2);
    }

    #[test]
    fn art_and_english_are_ignored() {
        assert!(paragraphs(vec![l(0.0, 0.0, "START"), l(0.0, 200.0, "日")]).len() <= 1);
        assert!(paragraphs(vec![l(0.0, 0.0, "WHEN THE")]).is_empty());
    }

    #[test]
    fn a_lone_full_stop_joins_the_line_above() {
        let a = l(100.0, 100.0, "聞こえるのは波の音と風のささやき。そして、カモメたちの声");
        let s = stray_marks(&[(Rect::new(56.0, 165.0, 70.0, 176.0), "O".into())], &[a.rect]);
        let first = a.rect;
        let p = paragraphs([vec![a], s].concat());
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].units[1], "そして、カモメたちの声。");
        assert_eq!(p[0].lines.len(), 2);
        assert!(!could_be_stray(&Rect::new(900.0, 600.0, 914.0, 611.0), &[first]));
    }

    #[test]
    fn a_lone_ellipsis_joins_too() {
        let a = Rect::new(57.0, 341.0, 786.0, 375.0);
        let f = [(Rect::new(101.0, 395.0, 114.0, 405.0), "O".to_string()), (Rect::new(57.0, 378.0, 107.0, 395.0), "…".to_string())];
        let s = stray_marks(&f, &[a]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].text, "…。");
        assert!(s[0].rect.x0 < 58.0 && s[0].rect.x1 > 113.0);
    }

    #[test]
    fn the_waiting_icon_is_not_text() {
        let p = paragraphs(vec![l(100.0, 100.0, "ここには誰もいない。圖")]);
        assert_eq!(p[0].units, ["ここには誰もいない。"]);
        assert!(p[0].has_cursor);
    }

    #[test]
    fn a_waiting_icon_after_a_closing_quote_is_stripped() {
        let p1 = paragraphs(vec![l(100.0, 100.0, "「たぶん、…ええ……、」圖")]);
        assert_eq!(p1[0].units, ["「たぶん、…ええ……、」"]);
        assert!(p1[0].has_cursor);

        let p2 = paragraphs(vec![l(100.0, 100.0, "「…一方。▷")]);
        assert_eq!(p2[0].units, ["「…一方。"]);
        assert!(p2[0].has_cursor);

        let p3 = paragraphs(vec![l(100.0, 100.0, "「たぶん、…ええ……、」|>")]);
        assert_eq!(p3[0].units, ["「たぶん、…ええ……、」"]);
        assert!(p3[0].has_cursor);

        let q1 = paragraphs(vec![l(100.0, 100.0, "「さあ行くぞ！ううん？！」")]);
        assert_eq!(q1[0].units, ["「さあ行くぞ！ううん？！」"]);
        assert!(!q1[0].has_cursor);

        let q2 = paragraphs(vec![l(100.0, 100.0, "「帰れ」と")]);
        assert_eq!(q2[0].units, ["「帰れ」と"]);
        assert!(!q2[0].has_cursor);

        let q3 = paragraphs(vec![l(100.0, 100.0, "「待って！どこへ行くの？」彼は走った。")]);
        assert_eq!(q3[0].units, ["「待って！どこへ行くの？」彼は走った。"]);
        assert!(!q3[0].has_cursor);
    }

    #[test]
    fn dates_are_not_treated_as_buttons() {
        assert_eq!(paragraphs(vec![l(100.0, 100.0, "昭和60年　初夏")])[0].kind, Kind::Prose);
    }

    #[test]
    fn speech_over_two_lines_stays_whole() {
        let p = paragraphs(vec![l(100.0, 100.0, "「待って！"), l(100.0, 145.0, "どこへ行くの？」")]);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].units, ["「待って！どこへ行くの？」"]);
    }

    #[test]
    fn interrupted_quote_splits_before_next_speech_and_narration() {
        let p = paragraphs(vec![
            Line {
                rect: Rect::new(49.0, 46.0, 582.0, 72.0),
                text: "「リナもからかうなー！二人が夜の街へ出かけ".into(),
                sure: 0.95,
                tone: None,
            },
            Line { rect: Rect::new(34.0, 75.0, 228.0, 99.0), text: "たって言いふら、".into(), sure: 0.92, tone: None },
            Line {
                rect: Rect::new(48.0, 101.0, 586.0, 127.0),
                text: "「はいはい！リナ、今日は早く帰って夕飯の".into(),
                sure: 0.67,
                tone: None,
            },
            Line {
                rect: Rect::new(34.0, 129.0, 585.0, 155.0), text: "支度をするね…！明日が楽しみ～！じゃ".into(), sure: 0.88, tone: None
            },
            Line {
                rect: Rect::new(36.0, 156.0, 505.0, 181.0), text: "あね、健太くんに美月ちゃん！また明".into(), sure: 0.93, tone: None
            },
            Line { rect: Rect::new(36.0, 187.0, 122.0, 208.0), text: "日ぁ！」".into(), sure: 0.90, tone: None },
            Line {
                rect: Rect::new(61.0, 211.0, 583.0, 236.0),
                text: "まるで雲の上を歩くような軽い足取りで、リ".into(),
                sure: 0.94,
                tone: None,
            },
            Line { rect: Rect::new(34.0, 239.0, 283.0, 263.0), text: "ナは帰って行った。▷".into(), sure: 0.93, tone: None },
        ]);
        assert_eq!(p.len(), 3, "got {} paragraphs: {p:?}", p.len());
        assert_eq!(p[0].rect.y0, 46.0);
        assert_eq!(p[1].rect.y0, 101.0);
        assert_eq!(p[2].rect.y0, 211.0);
    }

    #[test]
    fn a_name_in_another_colour_is_not_part_of_the_line() {
        let ink = |c| Some(Tone { ink: c, rest: [20, 20, 20], ground: None });
        let mut v = vec![l(100.0, 100.0, "レオン"), l(100.0, 145.0, "はい、ただちに！")];
        (v[0].tone, v[1].tone) = (ink([200, 90, 250]), ink([240, 240, 240]));
        let p = paragraphs(v);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].kind, p[1].units[0].as_str()), (Kind::Label, "はい、ただちに！"));
        // The same colour, but followed by speech.
        assert_eq!(paragraphs(vec![l(100.0, 100.0, "春樹"), l(100.0, 145.0, "「くっ……ハァ、ハァ」")]).len(), 2);
    }

    #[test]
    fn a_button_over_two_lines_is_one_button() {
        let p = paragraphs(vec![l(100.0, 100.0, "前の画面"), l(115.0, 140.0, "に戻る")]);
        assert_eq!((p.len(), p[0].kind, p[0].units[0].as_str()), (1, Kind::Label, "前の画面に戻る"));
    }

    #[test]
    fn shouts_made_mostly_of_marks_are_read() {
        assert_eq!(paragraphs(vec![l(100.0, 100.0, "「うわッーー!!?」")]).len(), 1);
    }
}
