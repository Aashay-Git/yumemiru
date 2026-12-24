//! How Japanese is read, asked from Windows itself. It comes with Windows' own Japanese support, works offline and takes
//! no model. The translation models were tried for this too, but they make up readings.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use windows::core::HSTRING;
use windows::Globalization::JapanesePhoneticAnalyzer;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use yumemiru_core::romaji::Word;

/// Windows gives nothing at all for more than 100 letters.
const MOST: usize = 90;

/// People are counted with sounds of their own, and Windows gets those wrong.
const COUNTS: [(&str, &str); 8] = [
    ("三人", "さんにん"),
    ("四人", "よにん"),
    ("五人", "ごにん"),
    ("六人", "ろくにん"),
    ("七人", "しちにん"),
    ("八人", "はちにん"),
    ("九人", "きゅうにん"),
    ("二十歳", "はたち"),
];

type Question = (String, Sender<Vec<Word>>);

/// Windows only answers on a thread that's set up as "single-threaded", which the ones that translate aren't. So this has a
/// thread of its own, started the first time it's needed.
fn ask(line: &str) -> Vec<Word> {
    static ASK: OnceLock<Mutex<Sender<Question>>> = OnceLock::new();
    let ask = ASK.get_or_init(|| {
        let (ask, asked) = channel::<Question>();
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            for (line, answer) in asked {
                let _ = answer.send(split(&line));
            }
        });
        Mutex::new(ask)
    });
    let (answer, answered) = channel();
    if ask.lock().unwrap().send((line.into(), answer)).is_err() {
        return vec![];
    }
    answered.recv().unwrap_or_default()
}

fn split(line: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut rest: Vec<char> = line.chars().filter(|c| *c != '\n').collect();
    while !rest.is_empty() {
        let n = rest.len().min(MOST);
        // Cut a long line after a sentence or a comma.
        let n = if n == rest.len() { n } else { rest[..n].iter().rposition(|c| "。、！？」　 ".contains(*c)).map_or(n, |i| i + 1) };
        let part: String = rest.drain(..n).collect();
        let v = match JapanesePhoneticAnalyzer::GetWords(&HSTRING::from(part)) {
            Ok(v) => v,
            Err(e) => {
                crate::log!("Windows can't give readings: {e}");
                return vec![];
            }
        };
        for w in v {
            if let (Ok(a), Ok(b), Ok(s)) = (w.DisplayText(), w.YomiText(), w.IsPhraseStart()) {
                out.push(Word { written: a.to_string_lossy(), reading: b.to_string_lossy(), start: s });
            }
        }
    }
    out
}

/// The words of a line. `known` are words whose reading is certain, like names from the names list.
pub fn words(line: &str, known: &[(String, String)]) -> Vec<Word> {
    // Windows sees the whole line first, because what's around a word helps it. Then the certain ones are put in.
    let mut v = ask(line);
    let counts = COUNTS.iter().map(|c| (c.0.to_string(), c.1.to_string()));
    for (jp, reading) in known.iter().cloned().chain(counts) {
        put_in(&mut v, &jp, &reading);
    }
    v
}

fn put_in(v: &mut Vec<Word>, jp: &str, reading: &str) {
    let mut from = 0;
    loop {
        let all: String = v.iter().map(|w| &w.written[..]).collect();
        let Some(a) = all.get(from..).and_then(|s| s.find(jp)).map(|i| i + from) else { return };
        let b = a + jp.len();
        from = b;
        let mut out = Vec::new();
        let mut at = 0;
        for w in v.drain(..) {
            let (s, e) = (at, at + w.written.len());
            at = e;
            if e <= a || s >= b {
                out.push(w);
                continue;
            }
            // The word may reach over an edge of it. What's outside is read on its own.
            if s < a {
                out.extend(ask(&w.written[..a - s]));
            }
            if s <= a {
                out.push(Word { written: jp.into(), reading: reading.into(), start: true });
            }
            if e > b {
                let mut rest = ask(&w.written[b - s..]);
                rest.iter_mut().for_each(|w| w.start = false);
                out.extend(rest);
            }
        }
        *v = out;
    }
}

/// Can this PC do it? Windows may have been set up without its Japanese part.
pub fn there() -> bool {
    static THERE: OnceLock<bool> = OnceLock::new();
    *THERE.get_or_init(|| ask("今日").iter().any(|w| w.reading == "きょう"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use yumemiru_core::romaji::line;

    #[test]
    fn lines_are_read_with_the_help_of_windows() {
        if !there() {
            // Only right on a PC without the Japanese part of Windows.
            eprintln!("NOT TESTED: Windows gives no readings here");
            return;
        }
        for (jp, en) in [
            ("彼女は窓の外を見ていた。", "Kanojo wa mado no soto o mite ita."),
            ("三人で力を合わせれば、きっと勝てる。", "Sannin de chikara o awasereba, kitto kateru."),
            ("二十歳の誕生日、おめでとう。", "Hatachi no tanjoubi, omedetou."),
            ("明日、学校で会おうね。", "Ashita, gakkou de aou ne."),
        ] {
            assert_eq!(line(&words(jp, &[])), en);
        }
        let names = [("月見沢".to_string(), "Tsukimizawa".to_string()), ("健太".to_string(), "Ken".to_string())];
        assert_eq!(line(&words("月見沢へようこそ、健太くん。健太は元気？", &names)), "Tsukimizawa e youkoso, Ken-kun. Ken wa genki?");
        let long = "これは、とても長い文章です。".repeat(12);
        assert_eq!(words(&long, &[]).iter().map(|w| w.written.chars().count()).sum::<usize>(), long.chars().count());
    }
}
