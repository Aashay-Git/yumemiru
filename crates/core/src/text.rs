//! Small text helpers for Japanese.

pub fn is_japanese(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}' | '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々')
}

pub fn japanese_count(s: &str) -> usize {
    s.chars().filter(|&c| is_japanese(c)).count()
}

/// Decorative lettering that was misread tends to come out as Japanese sprinkled with stray Latin letters and symbols.
/// A face like (>_<) before or after the words is no such thing, if there's a proper piece of Japanese.
pub fn garbled(s: &str) -> bool {
    let mut cs: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    // A whole face in brackets after proper words.
    if let Some((a, b)) = cs.iter().position(|c| "(（".contains(*c)).zip(cs.iter().rposition(|c| ")）".contains(*c))) {
        let words = cs[..a.min(b)].iter().filter(|c| is_japanese(**c)).count();
        if a < b && b - a <= 8 && words >= 3 && !cs[a..b].iter().any(|c| is_japanese(*c)) {
            cs.drain(a..=b);
        }
    }
    // Where two letters or more stand together. ノ and the like are also arms of a face.
    let runs: Vec<(usize, usize)> = (0..cs.len())
        .filter(|&i| is_japanese(cs[i]) && (i == 0 || !is_japanese(cs[i - 1])))
        .map(|i| (i, i + cs[i..].iter().take_while(|c| is_japanese(**c)).count()))
        .filter(|r| r.1 - r.0 >= 2)
        .collect();
    let words = if runs.iter().any(|r| r.1 - r.0 >= 5) { runs[0].0..runs[runs.len() - 1].1 } else { 0..cs.len() };
    let odd = cs.iter().enumerate().filter(|(i, _)| words.contains(i)).filter(|(i, c)| {
        let near = |j: Option<usize>| j.and_then(|j| cs.get(j)).is_some_and(|&c| is_japanese(c));
        matches!(c, '=' | '_' | '|' | '\\' | '{' | '}' | '<' | '>' | '^' | '`')
            || (c.is_ascii_lowercase() && near(i.checked_sub(1)) && near(Some(i + 1)))
    });
    odd.count() >= 2 && cs.len() < 30
}

/// `text` with the numbers `pp` has. PP-OCR read 7 of 360 lines with numbers wrong, meiki 117: it takes a 0 with a stroke
/// through it for an 8, or a 14 for 儲. `None` if they don't even have equally many.
pub fn numbers_of(text: &str, pp: &str) -> Option<String> {
    let plain = |c: char| if ('０'..='９').contains(&c) { char::from_u32(c as u32 - 0xFEE0).unwrap_or(c) } else { c };
    let runs = |s: &str| s.split(|c: char| !plain(c).is_ascii_digit()).filter(|r| !r.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let (a, b) = (runs(text), runs(pp));
    if a.len() != b.len() {
        return None;
    }
    let (mut out, mut next, mut inside) = (String::new(), b.into_iter(), false);
    for c in text.chars() {
        let digit = plain(c).is_ascii_digit();
        if digit && !inside {
            out.push_str(&next.next().unwrap_or_default());
        } else if !digit {
            out.push(c);
        }
        inside = digit;
    }
    Some(out)
}

/// Letters that differ only in size or by a hair.
fn alike(a: char, b: char) -> bool {
    const PAIRS: [&str; 14] =
        ["一ー", "口ロ", "へヘ", "べベ", "ぺペ", "カ力", "ニ二", "ハ八", "タ夕", "エ工", "りリ", "ト卜", "才オ", "ぜゼ"];
    let small = |x: char, y: char| "ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮ".contains(x) && x as u32 + 1 == y as u32;
    small(a, b) || small(b, a) || PAIRS.iter().any(|p| a != b && p.contains(a) && p.contains(b))
}

/// A letter, and how sure its reader is of it.
pub type Seen = (char, f32);

/// Joins what PP-OCR (`a`) and meiki (`b`) see in a sentence, letter by letter: where they differ, the surer one is right.
/// meiki is the better reader, but less sure of itself, above all when it comes to letters that look alike. Marks like 、 are
/// PP-OCR's. Also tells whether it was a close call, so that the careful reader should look too.
pub fn merge(a: &[Seen], b: &[Seen]) -> (String, bool) {
    // Measured on 1300 lines in 20 fonts.
    let lead = |x: char, y: char| if alike(x, y) { 0.25 } else { 0.07 };
    const CLOSE: f32 = 0.2;
    let plain = |v: &[Seen]| v.iter().map(|x| fold(x.0.encode_utf8(&mut [0; 4])).first().copied().unwrap_or(' ')).collect::<Vec<_>>();
    let (pa, pb) = (plain(a), plain(b));
    let letter = |c: char| c.is_alphanumeric();
    let (n, w) = (a.len(), b.len() + 1);
    let change = |i: usize, j: usize| {
        if pa[i] == pb[j] {
            0u16
        } else if letter(a[i].0) == letter(b[j].0) {
            1
        } else {
            2
        }
    };
    let mut d = vec![0u16; (n + 1) * w];
    for i in (0..=n).rev() {
        for j in (0..w).rev() {
            d[i * w + j] = match (i == n, j + 1 == w) {
                (true, _) => (w - 1 - j) as u16,
                (_, true) => (n - i) as u16,
                _ => (d[(i + 1) * w + j + 1] + change(i, j)).min(d[(i + 1) * w + j] + 1).min(d[i * w + j + 1] + 1),
            };
        }
    }
    let (mut i, mut j, mut both) = (0, 0, Vec::with_capacity(n.max(w)));
    while i < n || j + 1 < w {
        let here = d[i * w + j];
        if i < n && j + 1 < w && here == d[(i + 1) * w + j + 1] + change(i, j) {
            both.push((Some(i), Some(j)));
            (i, j) = (i + 1, j + 1);
        } else if i < n && here == d[(i + 1) * w + j] + 1 {
            both.push((Some(i), None));
            i += 1;
        } else {
            both.push((None, Some(j)));
            j += 1;
        }
    }
    let alone = |x: &&(Option<usize>, Option<usize>)| x.0.is_none();
    let (head, tail) = (both.iter().take_while(alone).count(), b.len() - both.iter().rev().take_while(alone).count());
    let (mut out, mut close) = (String::with_capacity(n * 3 + 12), false);
    for run in both.chunk_by(|x, y| x.1.is_none() && y.1.is_none()) {
        // meiki stops after 48 letters, and a longer piece isn't made up.
        let alone: Vec<f32> =
            run.iter().filter(|x| x.1.is_none()).filter_map(|x| x.0).filter(|&i| letter(a[i].0)).map(|i| a[i].1).collect();
        let many = alone.len() >= 3 && alone.iter().sum::<f32>() / alone.len() as f32 >= 0.7;
        for x in run {
            match *x {
                (Some(i), Some(j)) => {
                    let (x, y) = (a[i].0, b[j].0);
                    let more = a[i].1 - b[j].1 - lead(x, y);
                    let differ = x != y && letter(x) && letter(y);
                    close |= differ && pa[i] != pb[j] && more.abs() < CLOSE;
                    // The dots of … come out as all kinds of small marks.
                    let dots = y == '…' && "'\"*·•-.’‘′″".contains(x);
                    let number = pa[i].is_ascii_digit() && pb[j].is_ascii_digit();
                    out.push(if differ && more <= 0.0 && !number || dots { y } else { x });
                }
                (Some(i), None) => {
                    let (c, sure) = a[i];
                    close |= letter(c) && !many && (sure - 0.9).abs() < CLOSE;
                    if !letter(c) || many || sure >= 0.9 {
                        out.push(c);
                    }
                }
                (None, Some(j)) => {
                    // At the ends it's often the arrow of the text box.
                    let end = j < head || j >= tail;
                    let least = if end { 0.8 } else { 0.4 };
                    let (c, sure) = b[j];
                    // Marks it's sure of are there. Brackets never are: it sees them in all kinds of edges.
                    if ("…!?".contains(c) && sure >= 0.6) || ("、,，。".contains(c) && sure >= if end { 0.75 } else { 0.4 }) {
                        out.push(c);
                    } else if letter(c) && (is_japanese(c) || !end) {
                        close |= (sure - least).abs() < CLOSE;
                        if sure >= least {
                            out.push(c);
                        }
                    }
                }
                (None, None) => {}
            }
        }
    }
    (out, close)
}

/// Is `new` most likely the same text as `old`, read a little differently? More text, or other numbers, isn't.
pub fn same_but_misread(old: &str, new: &str) -> bool {
    let (a, b) = (key(old), key(new));
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let trim = |s: &str| s.trim_start_matches('…').to_string();
    let (a, b) = (trim(&a), trim(&b));
    // A finished sentence doesn't grow, so a mark or two extra is something in the picture, unless it's at the end.
    let (na, nb) = (a.chars().count(), b.chars().count());
    let tail = |s: &str| s.chars().rev().take(3).collect::<String>();
    let extra = ends_sentence(old) && nb <= na + 2 && tail(&a) == tail(&b) && (b.ends_with(&a) || distance(&a, &b) <= 0.15);
    digits(&a) == digits(&b) && (extra || nb <= na && distance(&a, &b) <= 0.3)
}

/// The same text with the parts that vary between readings taken out: spaces, commas and the length of dots.
/// Used to recognise a line that has been translated before.
pub fn key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|c| !c.is_whitespace() && !matches!(c, '、' | '，' | ',')) {
        let c = match c {
            '・' | '･' | '.' | '‥' => '…',
            '!' => '！',
            '?' => '？',
            '～' | '~' => '〜',
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            _ => c,
        };
        if c != '…' || !out.ends_with('…') {
            out.push(c);
        }
    }
    out
}

/// Too little to translate on its own, like one letter of a line that's still appearing.
pub fn too_short(s: &str) -> bool {
    let n = s.chars().filter(|&c| is_japanese(c) && c != 'ー').count();
    let said = s.contains(['「', '『', '！', '!', '？', '?', '…', '。']);
    // キー, バー
    let long = matches!(s.chars().collect::<Vec<_>>()[..], ['\u{30A1}'..='\u{30FA}', 'ー']);
    // 5秒, 3回: a number makes one letter enough.
    n == 0 || !long && (n == 1 && !said && !s.chars().any(|c| c.is_ascii_digit() || matches!(c, '０'..='９')))
}

pub fn is_kanji(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '々')
}

/// Fix lookalikes that the neighbouring characters give away: the long mark ー only follows kana,
/// and the kanji 一 (one) doesn't sit inside a katakana word. Small dots are read as a quote mark or a single dot.
pub fn mend(s: &str) -> String {
    // The arrow of a waiting text box can stand where the next line starts, and a menu marks its choice with one.
    let s = s.trim_start_matches(['▷', '▶', '►', '▸', '▹', ' ']);
    let mut cs: Vec<char> = s.chars().collect();
    dashes(&mut cs);
    // A mark between a comma and the next word was a line in the picture behind the text. え、!? stays.
    for i in (1..cs.len().saturating_sub(1)).rev() {
        if cs[i - 1] == '、' && matches!(cs[i], '!' | '！' | '?' | '？') && is_japanese(cs[i + 1]) {
            cs.remove(i);
        }
    }
    let kata = |c: Option<&char>| c.is_some_and(|c| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー'));
    let quote = |c: char| matches!(c, '\'' | '’' | '‘' | '′');
    // A pair around some words is a pair of quote marks.
    let pair = cs.split(|c| quote(*c)).filter(|w| w.iter().any(|c| is_japanese(*c))).count() > 2;
    let mut out: Vec<char> = Vec::with_capacity(cs.len());
    for (i, &c) in cs.iter().enumerate() {
        let before = out.last().copied();
        let next = cs[i + 1..].iter().find(|c| !quote(**c) && !matches!(c, '·' | '…' | ' '));
        if (quote(c) && !pair || c == '·') && next.is_some_and(|&n| is_japanese(n)) && !before.is_some_and(|b| b.is_ascii_alphanumeric()) {
            if c == '·' && kata(before.as_ref()) && kata(next) {
                out.push('・');
            } else if before != Some('…') {
                out.push('…');
            }
            continue;
        }
        if c == '.' && !next.is_some_and(|n| n.is_ascii_alphanumeric()) && !before.is_some_and(|b| b.is_ascii_alphanumeric()) {
            if before != Some('…') {
                out.push('…');
            }
            continue;
        }
        // A mark read twice.
        if c == '。' && before == Some('。')
            || c == '』' && before == Some('」') && !s.contains('『')
            || c == '」' && before == Some('』') && !s.contains('「')
        {
            continue;
        }
        out.push(match c {
            'ー' | '－' if before.is_some_and(is_kanji) => '一',
            'ー' if !kata(before.as_ref()) && cs.get(i + 1).is_some_and(|n| AFTER_ONE.contains(*n)) => '一',
            // ずーっと, うーん
            '一' if before.is_some_and(|b| matches!(b, '\u{3041}'..='\u{3096}')) && next.is_some_and(|n| "っん".contains(*n)) => 'ー',
            // オープニング, エリア. A small vowel can't start a word, except in a drawn out cry like うォォ.
            'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ'
                if !kata(before.as_ref())
                    && cs[i + 1..].iter().find(|c| **c != 'ー').is_some_and(|n| kata(Some(n)) && !"ァィゥェォッャュョン".contains(*n)) =>
            {
                char::from_u32(c as u32 + 1).unwrap()
            }
            '一' if before.is_some_and(|b| matches!(b, '\u{3041}'..='\u{3096}')) && i + 1 == cs.len() => 'ー',
            // ゲーム, ゲーって
            '一' | '－' if kata(before.as_ref()) && (kata(cs.get(i + 1)) || matches!(cs.get(i + 1), None | Some('っ'))) => 'ー',
            _ => c,
        });
    }
    for i in 0..out.len() {
        out[i] = twin(
            i.checked_sub(1).map(|b| out[b]),
            out[i],
            out[i + 1..].iter().copied().find(|&c| !TWINS.iter().any(|t| t.0 == c || t.1 == c)),
        );
    }
    out.into_iter().collect()
}

/// What often follows 一 in a word.
const AFTER_ONE: &str = "度番人つ日緒言歩瞬体切気先";

/// The long dash of ――待って and 冬の海―― looks like two 一 or ー. A drawn out あーー stays, and so does 一一七.
fn dashes(cs: &mut [char]) {
    let line = |c: char| matches!(c, '一' | 'ー' | '―' | '－' | '—' | '–');
    let kana = |c: char| matches!(c, '\u{3041}'..='\u{30FA}');
    let number = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_digit() || "二三四五六七八九十百千年月日号".contains(*c));
    let mut i = 0;
    while i < cs.len() {
        let n = cs[i..].iter().take_while(|c| line(**c)).count();
        let (before, after) = (i.checked_sub(1).map(|b| &cs[b]), cs.get(i + n));
        let drawn = before.is_some_and(|c| kana(*c)) && cs[i..i + n].contains(&'ー');
        // One at the very start is a dash too, unless a word like 一人 starts there.
        let first = n == 1 && i == 0 && cs[0] != '一' && after.is_some_and(|c| !AFTER_ONE.contains(*c));
        if n > 1 && !drawn && !number(before) && !number(after) || first {
            cs[i..i + n].fill('―');
        }
        i += n.max(1);
    }
}

const TWINS: [(char, char); 4] = [('り', 'リ'), ('へ', 'ヘ'), ('べ', 'ベ'), ('ぺ', 'ペ')];

/// り and リ, へ and ヘ look the same. The letters beside them tell which one it is. If they don't, it stays as it was read.
fn twin(before: Option<char>, c: char, after: Option<char>) -> char {
    let Some(&(hira, kata)) = TWINS.iter().find(|t| t.0 == c || t.1 == c) else { return c };
    let is_hira = |c: Option<char>| c.is_some_and(|c| matches!(c, '\u{3041}'..='\u{3096}'));
    let is_kata = |c: Option<char>| c.is_some_and(|c| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー'));
    let word = is_hira(before) || before.is_some_and(is_kanji);
    match (is_kata(before), is_kata(after)) {
        (true, true) => kata,
        (false, true) if !word => kata,
        (false, false) if word || is_hira(after) => hira,
        _ => c,
    }
}

/// Characters that OCR often swaps are folded together, so readings can be compared fairly.
pub fn fold(s: &str) -> Vec<char> {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '―' | '—' | '一' | '－' | '-' | '–' => 'ー',
            '!' => '！',
            '?' => '？',
            ',' => '、',
            '(' => '（',
            ')' => '）',
            '・' | '･' | '.' => '…',
            '～' | '~' => '〜',
            '『' => '「',
            '』' => '」',
            _ => c,
        })
        .collect()
}

pub fn edits(a: &[char], b: &[char]) -> usize {
    let mut d: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut p = d[0];
        d[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let t = d[j + 1];
            d[j + 1] = (t + 1).min(d[j] + 1).min(p + (x != y) as usize);
            p = t;
        }
    }
    d[b.len()]
}

/// Where the English for one word stands in a line, as it's written there. `None` when it isn't clear.
pub fn word_in(line: &str, word: &str) -> Option<String> {
    let low = |s: &str| s.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let mut want = low(word);
    for a in ["the ", "a ", "an "] {
        want = want.strip_prefix(a).unwrap_or(&want).to_string();
    }
    // Every word of the line, with where it starts and ends.
    let mut words: Vec<(usize, usize)> = Vec::new();
    for (i, c) in line.char_indices() {
        let part = c.is_alphanumeric() || matches!(c, '\'' | '’' | '-');
        match words.last_mut() {
            Some(w) if part && w.1 == i => w.1 = i + c.len_utf8(),
            _ if part => words.push((i, i + c.len_utf8())),
            _ => {}
        }
    }
    let parts: Vec<&str> = want.split_whitespace().collect();
    if parts.is_empty() {
        return None;
    }
    // key and keys, open and opened
    let same = |a: &str, b: &str| {
        let (a, b) = (low(a), low(b));
        let shared = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
        let (na, nb) = (a.chars().count(), b.chars().count());
        a == b || shared >= 3 && shared + 1 >= na.min(nb) && na.abs_diff(nb) <= 3
    };
    let at = |&(a, b): &(usize, usize)| &line[a..b];
    let whole: Vec<_> = words.windows(parts.len()).filter(|w| w.iter().zip(&parts).all(|(w, p)| same(at(w), p))).collect();
    if let Some(w) = whole.first() {
        return Some(line[w[0].0..w[w.len() - 1].1].to_string());
    }
    const SMALL: [&str; 14] =
        ["with", "from", "this", "that", "have", "your", "into", "will", "they", "them", "what", "when", "were", "been"];
    let mut hits = words.iter().filter(|w| parts.iter().any(|p| p.chars().count() >= 4 && !SMALL.contains(p) && same(at(w), p)));
    match (hits.next(), hits.next()) {
        (Some(w), None) => Some(at(w).to_string()),
        _ => None,
    }
}

/// Another number is another line, however alike the rest is.
pub fn digits_differ(a: &str, b: &str) -> bool {
    let d = |s: &str| key(s).chars().filter(char::is_ascii_digit).collect::<String>();
    d(a) != d(b)
}

/// Do two readings have different letters? Marks don't count, they hardly change a translation.
pub fn letters_differ(a: &str, b: &str) -> bool {
    let only = |s: &str| fold(s).into_iter().filter(|c| c.is_alphanumeric()).collect::<Vec<_>>();
    only(a) != only(b)
}

/// Lines `other` up with `base`: what it has in the place of every letter, and what it has before each of them.
fn beside(base: &[char], other: &[char]) -> (Vec<Option<char>>, Vec<String>) {
    let (n, w) = (base.len(), other.len() + 1);
    let mut d = vec![0usize; (n + 1) * w];
    for i in (0..=n).rev() {
        for j in (0..w).rev() {
            d[i * w + j] = match (i == n, j + 1 == w) {
                (true, _) => w - 1 - j,
                (_, true) => n - i,
                _ => (d[(i + 1) * w + j + 1] + (base[i] != other[j]) as usize).min(d[(i + 1) * w + j] + 1).min(d[i * w + j + 1] + 1),
            };
        }
    }
    let (mut at, mut before) = (vec![None; n], vec![String::new(); n + 1]);
    let (mut i, mut j) = (0, 0);
    while i < n || j + 1 < w {
        if i < n && j + 1 < w && d[i * w + j] == d[(i + 1) * w + j + 1] + (base[i] != other[j]) as usize {
            at[i] = Some(other[j]);
            (i, j) = (i + 1, j + 1);
        } else if i < n && d[i * w + j] == d[(i + 1) * w + j] + 1 {
            i += 1;
        } else {
            before[i].push(other[j]);
            j += 1;
        }
    }
    (at, before)
}

/// Settles a sentence that two readers see differently: the careful reader's letters, except where the other two both
/// see the same other thing. `None` if the careful reader saw something else altogether.
pub fn settle(careful: &str, a: &str, b: &str) -> Option<String> {
    if distance(careful, a).min(distance(careful, b)) > 0.34 {
        return None;
    }
    let plain = |s: &str| {
        fold(s)
            .into_iter()
            .map(|c| if ('！'..='～').contains(&c) && c.is_alphanumeric() { char::from_u32(c as u32 - 0xFEE0).unwrap_or(c) } else { c })
            .collect::<Vec<_>>()
    };
    let base: Vec<char> = careful.chars().filter(|c| !c.is_whitespace()).collect();
    let (seen, a, b) = (plain(careful), plain(a), plain(b));
    let ((a_at, a_before), (b_at, b_before)) = (beside(&seen, &a), beside(&seen, &b));
    let mut out = String::new();
    for i in 0..=base.len() {
        if a_before[i] == b_before[i] {
            out.push_str(&a_before[i]);
        }
        if i < base.len() {
            match a_at[i] {
                x if x != b_at[i] || x == Some(seen[i]) => out.push(base[i]),
                x => out.extend(x),
            }
        }
    }
    Some(out)
}

/// How different two readings are: 0 is the same, 1 is nothing in common.
pub fn distance(a: &str, b: &str) -> f32 {
    let (a, b) = (fold(a), fold(b));
    edits(&a, &b) as f32 / a.len().max(b.len()).max(1) as f32
}

const ENDERS: &str = "。！？!?…‥";
const CLOSERS: &str = "」』）)】”\"♪♥♡☆★～〜";

pub fn ends_sentence(s: &str) -> bool {
    s.trim_end().chars().last().is_some_and(|c| ENDERS.contains(c) || CLOSERS.contains(c))
}

/// Split running text into sentences. Quoted speech stays whole, because its pieces depend on each other.
pub fn sentences(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0i32);
    let cs: Vec<char> = s.chars().collect();
    for (i, &c) in cs.iter().enumerate() {
        match c {
            '「' | '『' => {
                // New speech starts a new piece, unless it is a quoted word in the middle of a sentence.
                if depth == 0 && ends_sentence(&cur) {
                    push(&mut out, &mut cur);
                }
                depth += 1;
            }
            '」' | '』' => depth = (depth - 1).max(0),
            _ => {}
        }
        cur.push(c);
        let next = cs.get(i + 1).copied();
        let more = next.is_some_and(|n| ENDERS.contains(n) || CLOSERS.contains(n));
        // "…" only ends a sentence at a closing mark, since it often sits in the middle of one.
        if depth == 0 && "。！？!?".contains(c) && !more {
            push(&mut out, &mut cur);
        }
    }
    push(&mut out, &mut cur);
    out
}

fn push(out: &mut Vec<String>, cur: &mut String) {
    let t = cur.trim_matches(|c: char| c.is_whitespace()).to_string();
    if !t.is_empty() {
        out.push(t);
    }
    cur.clear();
}

/// A question or remark on a button. It needs to be translated like speech, not like a button.
pub fn is_said(s: &str) -> bool {
    s.chars().count() >= 6 && s.trim_end().ends_with(['。', '？', '?', '！', '!']) && s.chars().any(|c| ('ぁ'..='ん').contains(&c))
}

/// Does `s` contain `word` on its own? ログ is not a word in カタログ.
pub fn has_word(s: &str, word: &str) -> bool {
    let kind = |c: char| match c {
        'ァ'..='ー' => 1,
        '一'..='龯' | '々' => 2,
        c if c.is_alphanumeric() && !('ぁ'..='ん').contains(&c) => 3,
        _ => 0,
    };
    let joined = |a: Option<char>, b: Option<char>| a.zip(b).is_some_and(|(a, b)| kind(a) != 0 && kind(a) == kind(b));
    word.chars().count() >= 2
        && s.match_indices(word).any(|(i, _)| {
            !joined(s[..i].chars().last(), word.chars().next()) && !joined(word.chars().last(), s[i + word.len()..].chars().next())
        })
}

/// The same letter or number again and again, like ああああ or 0000. Circles and squares are read as 〇, ○, ロ, 口 or O.
pub fn same_letters(s: &str) -> bool {
    let v: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let letter =
        |c: char| (c.is_ascii_alphanumeric() || matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}')) && !"ロOoへヘ".contains(c);
    v.iter().any(|&c| letter(c) && v.iter().filter(|o| **o == c).count() >= 3.max(v.len() * 2 / 3))
}

/// Short text with no sentence marks: a button, a heading or a name.
pub fn looks_like_label(s: &str) -> bool {
    let n = s.chars().count();
    n <= 14 && !s.chars().any(|c| "。、「」『』…！？".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_again_and_again() {
        assert!(["ああああ", "ハハハ", "0000", "ああああっ"].iter().all(|s| same_letters(s)));
        assert!(["★★★☆☆", "○○○○", "ロロロ", "《《《》》", "甘さ", "はい", ""].iter().all(|s| !same_letters(s)));
    }

    #[test]
    fn a_word_is_found_in_its_line() {
        let l = "Take the silver keys to Tsukimizawa's old shrine, and don't lose the lamp.";
        for (w, want) in [
            ("Silver key", Some("silver keys")),
            ("key", Some("keys")),
            ("Tsukimizawa", Some("Tsukimizawa's")),
            ("The Shrine", Some("shrine")),
            ("Old lantern shrine", Some("shrine")),
            ("Sword", None),
            ("", None),
            ("Lamp", Some("lamp")),
        ] {
            assert_eq!(word_in(l, w).as_deref(), want, "{w}");
        }
    }

    // Real readings: careful reader, PP-OCR, meiki.
    #[test]
    fn three_readers_settle_a_sentence() {
        let s = |c, a, b| settle(c, a, b).unwrap();
        assert_eq!(
            s("駅前の喫茶店で待ち合わせしよう。", "駅前の喫菜店で特ち合わせしよう。", "駅前の映張店で待ち合わせしよう。"),
            "駅前の喫茶店で待ち合わせしよう。"
        );
        // Two against one, also when the one is the careful reader.
        assert_eq!(s("廊下の奥に何かづいる。", "廊下の奥に何かがいる。", "廊下の奧に何かがいる。"), "廊下の奥に何かがいる。");
        assert_eq!(
            s("昨日の夜、愛な言が聞こえたんだ。", "昨日の夜、変な音が間こえたんだ。", "昨日の夜、変な音が聞こえたんだ。"),
            "昨日の夜、変な音が聞こえたんだ。"
        );
        assert_eq!(s("電車がた。", "電車が来た。", "雷車が来た。"), "電車が来た。");
        assert_eq!(settle("ありがとうございました。", "青い髪の女の子を見なかった？", "書い髪の女の子を見なかった？"), None);
    }

    #[test]
    fn only_letters_make_readings_different() {
        assert!(letters_differ("半目前に通った駅", "半日前に通った駅"));
        assert!(!letters_differ("待っているんだから………。", "待っているんだから……。"));
        assert!(!letters_differ("よろしく、レオン。", "よろしくレオン"));
    }

    #[test]
    fn a_word_inside_another_does_not_count() {
        assert!(has_word("バリスタでよろしいですか？", "バリスタ"));
        assert!(has_word("名前は花子でいい？", "花子"));
        assert!(!has_word("カタログを見る？", "ログ"));
        assert!(!has_word("立花子爵ですか？", "花子"));
    }

    #[test]
    fn splits_sentences_and_keeps_speech_whole() {
        assert_eq!(sentences("聞こえるのは波の音。そして、カモメたちの声。"), ["聞こえるのは波の音。", "そして、カモメたちの声。"]);
        assert_eq!(sentences("「待って！どこへ行くの？」彼は走った。"), ["「待って！どこへ行くの？」彼は走った。"]);
        assert_eq!(sentences("ごめんなさい……。ごめんなさい……"), ["ごめんなさい……。", "ごめんなさい……"]);
        assert_eq!(sentences("何だって！？　嘘だ"), ["何だって！？", "嘘だ"]);
        assert_eq!(sentences("彼は言った。「帰れ」"), ["彼は言った。", "「帰れ」"]);
    }

    #[test]
    fn spots_garbled_readings() {
        assert!(garbled("さくこらlの_さeく丘頃-で"));
        assert!(!garbled("BGM音量"));
        assert!(!garbled("お金はもらってません \\(。> ᴗ"));
        assert!(!garbled("(>_<) もう疲れたよ"));
        assert!(!garbled("ごめん(>_<)") && !garbled("あと五分！ごめん(^_^;)"));
        assert!(garbled("くこ<_>") && garbled("さ_く^こら(>_<)"));
        assert!(garbled("さくこらなんl_く^丘頃"));
        assert!(!garbled("Tシャツとx軸"));
    }

    #[test]
    fn small_reading_differences_share_a_key() {
        assert_eq!(key("昭和60年　初夏"), key("昭和６０年、初夏"));
        assert_eq!(key("だけど………。"), key("だけど…。"));
        assert_ne!(key("行く。"), key("行くな。"));
        assert!(
            too_short("グ") && !too_short("キー") && too_short("ー") && too_short("圖") && !too_short("「え？」") && !too_short("はい")
        );
    }

    #[test]
    fn mends_lookalikes() {
        assert_eq!(mend("お友達の、!黒江です"), "お友達の、黒江です");
        assert_eq!(mend("え、!?"), "え、!?");
        assert_eq!(mend("誘うォープニング、ェリア"), "誘うオープニング、エリア");
        assert_eq!(mend("うォォォ、はァッ"), "うォォォ、はァッ");
        assert_eq!(mend("「健ー、起きなさい。」"), "「健一、起きなさい。」");
        assert_eq!(mend("スト一リ一"), "ストーリー");
        assert_eq!(mend("一番、ー先ず"), "一番、一先ず");
        assert_eq!(mend("冬の海ーー氷の世界。"), "冬の海――氷の世界。");
        assert_eq!(mend("ー待って……姉さんっ。"), "―待って……姉さんっ。");
        assert_eq!(mend("行かなくちゃいけないんだ一一"), "行かなくちゃいけないんだ――");
        assert_eq!(mend("「うわッーー!!?」"), "「うわッーー!!?」");
        assert_eq!(mend("二〇一一年、一人で一つ"), "二〇一一年、一人で一つ");
        assert_eq!(mend("曲がリ、帰リ道ヘ"), "曲がり、帰り道へ");
        assert_eq!(mend("へりコプター、ストーりー、リんご"), "ヘリコプター、ストーリー、りんご");
        // A name before the particle, or a word that begins right after one: only the reader can tell.
        assert_eq!(mend("ドアへ、そのリスト"), "ドアへ、そのリスト");
        assert_eq!(mend("ず一っと、う一ん。もう一度"), "ずーっと、うーん。もう一度");
        assert_eq!(mend("洋ゲ一って、クラス一の"), "洋ゲーって、クラス一の");
        assert_eq!(mend("'届くはずがない。"), "…届くはずがない。");
        assert_eq!(mend("'·それから何度も、'あの長い坂を。。"), "…それから何度も、…あの長い坂を。");
        assert_eq!(mend("風だけが·やけに冷たい。"), "風だけが…やけに冷たい。");
        assert_eq!(mend("ジャン·ポール"), "ジャン・ポール");
        assert_eq!(mend("これは'夢'という字"), "これは'夢'という字");
        assert_eq!(mend("Don'tと言う"), "Don'tと言う");
        assert_eq!(mend("「.わ、.あ、ありがと..。」"), "「…わ、…あ、ありがと…。」");
        assert_eq!(mend("「嘘。待ってるよ。」』"), "「嘘。待ってるよ。」");
        assert_eq!(mend("『「夢」』"), "『「夢」』");
        assert_eq!(mend("Lv.5の敵 1.5倍"), "Lv.5の敵 1.5倍");
        assert_eq!(mend("▷それからとき卵を"), "それからとき卵を");
        assert_eq!(mend("ついにー度も"), "ついに一度も");
    }

    #[test]
    fn labels() {
        assert!(looks_like_label("環境設定"));
        assert!(!looks_like_label("おはよう、リナ。"));
    }

    #[test]
    fn distance_ignores_lookalike_marks() {
        assert_eq!(distance("スト一リー", "ストーリー"), 0.0);
        assert!(distance("アソピカタ", "アソビカタ") < 0.25);
    }

    #[test]
    fn a_misreading_is_told_from_new_text() {
        assert!(same_but_misread("・雪が降っている。", "雪が降っている。"));
        assert!(same_but_misread("雪に埋もれた街を、僕たちは", "雪に埋もれた衝を僕たちは"));
        assert!(same_but_misread("雪が降っている。", "一、雪が降っている。"));
        assert!(same_but_misread("雪が降っている。こんな夜は、誰かと話したくなる。", "雪が降っている。・こんな夜は、誰かと話したくなる。"));
        assert!(!same_but_misread("雪に埋もれた街を", "雪に埋もれた街を、僕"));
        assert!(!same_but_misread("第1章", "第2章"));
        assert!(!same_but_misread("はい", "いいえ"));
    }

    #[test]
    fn numbers_are_the_first_readers() {
        let of = |a, b| numbers_of(a, b).unwrap_or_default();
        assert_eq!(of("2826年7月38日…木", "2026年7月30日，木"), "2026年7月30日…木");
        assert_eq!(of("所持金 １８円", "所持全 10円"), "所持金 10円");
        assert_eq!(of("はい", "はい"), "はい");
        assert_eq!(numbers_of("第儲", "第14話"), None);
    }

    #[test]
    fn the_surer_reader_is_right_letter_by_letter() {
        let v = |s: &str, sure: f32| s.chars().map(|c| (c, sure)).collect::<Vec<_>>();
        let join = |a: &str, x: f32, b: &str, y: f32| merge(&v(a, x), &v(b, y)).0;
        assert_eq!(join("記憶がれゆく今、新な思い出を", 0.95, "記憶が薄れゆく今、新たな思い出を", 0.9), "記憶が薄れゆく今、新たな思い出を");
        // Marks are the first one's, letters the surer one's. The second one is less sure of itself, even when it's right.
        assert_eq!(join("…書い髪の青年は、来とらんかね？", 0.85, "・青い髪の青年は来とらんかね?", 0.9), "…青い髪の青年は、来とらんかね？");
        assert_eq!(join("わしのような観光客に", 0.99, "わしのような観光容に", 0.8), "わしのような観光客に");
        assert_eq!(join("ぱ一っと笑う\"。", 0.95, "ぱーっと笑う…。", 0.8), "ぱーっと笑う…。");
        assert_eq!(join("抹茶ソイミルク", 0.9, "抹茶、ソイミルク」", 0.8), "抹茶、ソイミルク");
        // An arrow behind the text, read as a letter. A piece only one of them has.
        assert_eq!(join("はい。", 0.99, "はい。マ", 0.5), "はい。");
        assert_eq!(join("長い長いお話の終わり。", 0.8, "長い長いお", 0.9), "長い長いお話の終わり。");
        assert_eq!(join("はい。", 0.9, "", 0.0), "はい。");
        // Only a close call is worth asking the slow reader.
        assert!(merge(&v("書い髪", 0.9), &v("青い髪", 0.88)).1 && !merge(&v("書い髪", 0.6), &v("青い髪", 0.9)).1);
    }
}
