//! The story as it stands in a game's own files. Only finds Japanese text in them, whatever the engine, and knows which line
//! comes after which. That way the next lines can be translated while the player still reads this one.

use crate::text::{digits_differ, distance, ends_sentence, is_japanese, key, sentences};
use std::collections::HashMap;

const OPENERS: &str = "「『（(【〈《“…‥―ー〜～♪";

fn kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}')
}

/// Where a tag for the engine ends, like `\C[2]`, `<color=red>`, `[r]` or `{0}`, if one starts here.
fn tag(c: &[char]) -> Option<usize> {
    let group = |from: usize, close: char| {
        c[from..].iter().take(40).position(|x| *x == close).filter(|n| c[from..from + n].iter().all(char::is_ascii)).map(|n| from + n + 1)
    };
    match c[0] {
        '\\' => {
            // Two of them, where the file writes them twice.
            let s = c.iter().take_while(|x| **x == '\\').count();
            let n = s + c[s..].iter().take_while(|x| x.is_ascii_alphabetic()).count().min(if c.get(s) == Some(&'n') { 1 } else { 8 });
            Some(if c.get(n) == Some(&'[') { group(n + 1, ']').unwrap_or(n) } else { n.max(2).min(c.len()) })
        }
        '<' => group(1, '>'),
        '[' => group(1, ']'),
        '{' => group(1, '}'),
        _ => None,
    }
}

/// The Japanese texts in a file, in order. True for one that starts a new paragraph.
fn pieces(bytes: &[u8]) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut take = |s: &str| {
        // Most of any file isn't text at all.
        if !s.chars().any(kana) {
            return;
        }
        let c: Vec<char> = s.chars().collect();
        let (mut t, mut i) = (String::new(), 0);
        while i < c.len() {
            match tag(&c[i..]) {
                Some(n) => i += n,
                None => {
                    t.push(c[i]);
                    i += 1;
                }
            }
        }
        // Some files are one single line, so this is only looked at once.
        let indented = t.contains('\u{3000}') && t.trim_start_matches(|c: char| c.is_ascii()).starts_with('\u{3000}');
        for q in t.split(['"', '\t', ',', '|', ';', '\'']).filter(|q| q.chars().any(kana)) {
            let inside = |c: char| is_japanese(c) || OPENERS.contains(c);
            let from = q.find(inside).unwrap_or(0);
            let q = &q[from..];
            let end = q
                .char_indices()
                .rev()
                .find(|(_, c)| inside(*c) || ends_sentence(&c.to_string()) || *c == '、')
                .map_or(0, |(i, c)| i + c.len_utf8());
            let new = q.starts_with('\u{3000}') || indented;
            let q = q[..end].trim_matches(|c: char| c.is_whitespace());
            if q.is_empty() {
                continue;
            }
            // A comment with the same words often stands before the line itself.
            if let Some(last) = out.last_mut().filter(|l| same(&l.0, q)) {
                *last = (q.into(), new);
            } else {
                out.push((q.into(), new));
            }
        }
    };
    for part in bytes.split(|b| *b < 0x20 && *b != b'\t').filter(|p| p.len() >= 6 && p.contains(&0xE3)) {
        for c in part.utf8_chunks() {
            take(c.valid());
        }
    }
    out
}

/// Speech that hasn't been closed yet.
fn speaking(s: &str) -> bool {
    s.matches(['「', '『']).count() > s.matches(['」', '』']).count() && s.chars().count() < 200
}

/// The same line, apart from marks.
fn same(a: &str, b: &str) -> bool {
    let (n, m) = (a.chars().count(), b.chars().count());
    n.abs_diff(m) <= 3 && (key(a) == key(b) || n >= 6 && !digits_differ(a, b) && distance(a, b) <= 0.12)
}

#[derive(Default)]
pub struct Script {
    /// Sentences in the order of the files, cut the way they're cut on the screen. Empty between two files.
    lines: Vec<String>,
    places: HashMap<String, Vec<u32>>,
}

impl Script {
    pub fn len(&self) -> usize {
        self.places.len()
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Add what's in a file. Says how many sentences that were.
    pub fn add(&mut self, bytes: &[u8]) -> usize {
        let before = self.lines.len();
        let (mut open, mut held) = (String::new(), 0);
        for (p, new) in pieces(bytes) {
            // A sentence can go on in the next text, but not when that starts something new.
            if !open.is_empty() && (new && !speaking(&open) || p.starts_with(['「', '『', '（']) || held >= 8) {
                self.push(&std::mem::take(&mut open));
                held = 0;
            }
            open += &p;
            held += 1;
            // Speech goes on until it's closed: the whole of it is one line on the screen.
            if !speaking(&open) && (ends_sentence(&open) || !open.ends_with('、') && p.chars().count() < 8) {
                self.push(&std::mem::take(&mut open));
                held = 0;
            } else {
                // Many games show the first half, wait for a click, and then add the rest.
                self.push(&open);
            }
        }
        let n = self.lines.len() - before;
        if n > 0 {
            self.lines.push(String::new());
        }
        n
    }

    fn push(&mut self, s: &str) {
        for l in sentences(s) {
            self.places.entry(key(&l)).or_default().push(self.lines.len() as u32);
            self.lines.push(l);
        }
    }

    /// Where a line that was read from the screen stands. `last` is where the one before was: the story goes on from there,
    /// and the same words may stand in many places.
    pub fn find(&self, read: &str, last: Option<usize>) -> Option<usize> {
        let k = key(read);
        let after = |i: usize| last.map_or(i, |l| if i >= l { i - l } else { (l - i) * 4 });
        if let Some(v) = self.places.get(&k) {
            return v.iter().map(|i| *i as usize).min_by_key(|i| after(*i));
        }
        let n = k.chars().count();
        if n < 6 {
            return None;
        }
        // Misread by a letter or two.
        let close = |i: usize, most: f32| {
            let l = &self.lines[i];
            l.chars().count().abs_diff(n) as f32 <= 2.0 + most * n as f32 && !digits_differ(l, read) && distance(l, read) <= most
        };
        if let Some(i) = last.and_then(|l| (l..(l + 40).min(self.lines.len())).find(|i| close(*i, 0.2))) {
            return Some(i);
        }
        (0..self.lines.len()).filter(|i| close(*i, 0.15)).min_by_key(|i| after(*i))
    }

    /// This line or one that's soon to come, read from the screen with a letter or two wrong.
    pub fn nearly(&self, read: &str, last: usize) -> Option<&str> {
        if self.places.contains_key(&key(read)) || read.chars().count() < 6 {
            return None;
        }
        std::iter::once(self.line(last)).chain(self.after(last).take(12)).find(|l| !digits_differ(l, read) && distance(l, read) <= 0.2)
    }

    pub fn line(&self, i: usize) -> &str {
        &self.lines[i]
    }

    /// The lines after this one, until the end of its file.
    pub fn after(&self, i: usize) -> impl Iterator<Item = &str> {
        self.lines[(i + 1).min(self.lines.len())..].iter().map(String::as_str).take_while(|l| !l.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(s: &Script) -> Vec<&str> {
        s.lines.iter().map(String::as_str).filter(|l| !l.is_empty()).collect()
    }

    fn story(f: &str) -> Script {
        let mut s = Script::default();
        s.add(f.as_bytes());
        s
    }

    #[test]
    fn a_script_with_comments_and_commands() {
        let s = story("//　朝の空気は切るように冷たい＠\n\tOutputLine(NULL, \"　朝の空気は切るように冷たい。\",\n\t\tNULL, \"The air was cold.\", Line_Wait);\n\tOutputLine(NULL, \"「おはよう」\", NULL, \"Morning.\");\n");
        assert_eq!(all(&s), ["朝の空気は切るように冷たい。", "「おはよう」"]);
    }

    #[test]
    fn the_files_of_rpg_maker() {
        let s = story(
            r#"{"code":401,"parameters":["\\C[2]村長\\C[0]の家はどこですか？"]},{"code":401,"parameters":["あっちだよ。\n気をつけてね。"]}"#,
        );
        assert_eq!(all(&s), ["村長の家はどこですか？", "あっちだよ。", "気をつけてね。"]);
    }

    #[test]
    fn text_between_other_bytes() {
        let mut b = vec![0u8, 1, 200, 7, 0, 0, 0];
        b.extend("夜中に覗くと、".as_bytes());
        b.extend([0, 0, 12, 0, 0, 0]);
        b.extend("誰かがいた。".as_bytes());
        b.extend([0xE3, 0x81, 0, 0]);
        let mut s = Script::default();
        s.add(&b);
        // The first half can stand on the screen alone.
        assert_eq!(all(&s), ["夜中に覗くと、", "夜中に覗くと、誰かがいた。"]);
    }

    #[test]
    fn a_file_in_one_long_line_is_read_quickly() {
        let line = "{\"text\":\"朝が来た。\"},{\"text\":\"鳥が鳴いている。\"},".repeat(15_000) + "\"\u{3000}\"";
        let t = std::time::Instant::now();
        assert_eq!(pieces(line.as_bytes()).len(), 30_000);
        assert!(t.elapsed() < std::time::Duration::from_secs(8), "{:?}", t.elapsed());
        // An indented line starts something new with each of its texts.
        let new = |s: &str| pieces(s.as_bytes()).iter().map(|p| p.1).collect::<Vec<_>>();
        assert_eq!(new("\"\u{3000}朝が来て\",\"鳥が鳴いた\""), [true, true]);
        assert_eq!(new("\"朝が来て\",\"鳥が鳴いた\""), [false, false]);
    }

    #[test]
    fn speech_that_grows_with_every_click() {
        let s = story("「上手なの。すごいよね。\n　…かな？」\n　妹が笑った。\n");
        assert_eq!(all(&s), ["「上手なの。すごいよね。", "「上手なの。すごいよね。…かな？」", "妹が笑った。"]);
    }

    #[test]
    fn the_story_goes_on_from_the_last_line() {
        let s = story("「うん。」\n今日はとてもいい天気だった。\n「うん。」\n明日は雨が降るらしい。\n「うん。」\n");
        let day = s.find("今日はとてもいい天気だった。", None).unwrap();
        let yes = s.find("「うん。」", Some(day)).unwrap();
        assert_eq!((yes, s.after(yes).next()), (day + 1, Some("明日は雨が降るらしい。")));
        // One letter misread, and something that isn't there at all.
        assert_eq!(s.find("明日は雨が隆るらしい。", Some(yes)), Some(yes + 1));
        assert_eq!(s.nearly("明日は雨が隆るらしい。", yes), Some("明日は雨が降るらしい。"));
        assert_eq!(s.nearly("明日は雨が隆るらしい。", yes + 1), Some("明日は雨が降るらしい。"));
        assert_eq!(s.find("昨日は雪が降っていたのに。", Some(yes)), None);
        assert_eq!(s.nearly("昨日は雪が降っていたのに。", yes), None);
    }

    #[test]
    fn files_do_not_run_into_each_other() {
        let mut s = story("最初の章はここで終わる。\n");
        s.add("別の話がここから始まる。\n".as_bytes());
        let end = s.find("最初の章はここで終わる。", None).unwrap();
        assert_eq!(s.after(end).count(), 0);
    }
}
