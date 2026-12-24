//! Common game menu words. They fix near-miss readings of decorative fonts, and translate with no wait. Usual items of old
//! games are here too: they're written in kana only, which the translator easily takes for something else.

use crate::text::distance;
use std::sync::OnceLock;

type Words = Vec<(&'static str, &'static str)>;

fn list(s: &'static str) -> Words {
    s.lines().filter_map(|l| l.split_once('=')).collect()
}

fn words() -> &'static Words {
    static W: OnceLock<Words> = OnceLock::new();
    W.get_or_init(|| list(include_str!("menu_words.txt")))
}

/// Only for words that are exactly the same. `snap` doesn't know them, because many everyday words are only a letter away:
/// やくそう is a herb, and やくそく a promise.
fn items() -> &'static Words {
    static W: OnceLock<Words> = OnceLock::new();
    W.get_or_init(|| list(include_str!("item_words.txt")))
}

pub fn english(jp: &str) -> Option<&'static str> {
    let j = jp.trim();
    words().iter().chain(items()).find(|(w, _)| *w == j).map(|(_, e)| *e)
}

pub struct Snap {
    pub word: &'static str,
    pub off: f32,
    /// How much better this word fits than the next best one.
    pub lead: f32,
}

/// The menu word closest to several imperfect readings of the same picture.
pub fn snap(readings: &[String]) -> Option<Snap> {
    let mut scored: Vec<(f32, &str)> = words()
        .iter()
        .map(|(w, _)| {
            let mut d: Vec<f32> = readings.iter().map(|r| distance(r, w)).collect();
            d.sort_by(f32::total_cmp);
            d.truncate(3);
            (d.iter().sum::<f32>() / d.len().max(1) as f32, *w)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (best, next) = (scored.first()?, scored.get(1)?);
    Some(Snap { word: best.1, off: best.0, lead: next.0 - best.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn decorated_letters_become_a_menu_word() {
        // Real readings of a menu in decorated letters.
        assert_eq!(snap(&s(&["アッハビカタ", "アソピカタ", "アソピカワ", "7/ビカA"])).unwrap().word, "アソビカタ");
        assert_eq!(snap(&s(&["デキイグ", "ランキノグ", "ランキング", "Tキ州"])).unwrap().word, "ランキング");
        assert_eq!(snap(&s(&["スカコ", "ズカコ", "スカフ", "ス九", "スカン"])).unwrap().word, "ズカン");
    }

    #[test]
    fn items_of_old_games_are_known() {
        let en = ["やくそう", "かわのたて", "どくけし", " ぬののふく "].map(|w| english(w).unwrap_or("?"));
        assert_eq!(en, ["Healing Herb", "Leather Shield", "Antidote", "Cloth Outfit"]);
        // The translator has to say what belongs to one game only.
        for w in ["フェニックスのお", "キメラのつばさ"] {
            assert_eq!(english(w), None, "{w}");
        }
        for (i, (jp, en)) in items().iter().enumerate() {
            assert!(!jp.is_empty() && en.is_ascii() && !en.is_empty(), "{jp}");
            assert!(!words().iter().chain(&items()[..i]).any(|w| w.0 == *jp), "{jp} is there twice");
        }
    }

    #[test]
    fn everyday_words_do_not_turn_into_items() {
        for w in [
            "やくそく",
            "やくしょ",
            "どくしょ",
            "どくけ",
            "かわのみず",
            "かわのうえ",
            "たいまん",
            "こんぼ",
            "せいかい",
            "めぐりあい",
            "ぬのの",
            "てつのは",
        ] {
            assert_eq!(english(w), None, "{w}");
            // The same word read a little differently each time doesn't become an item either.
            let end = w.chars().last().unwrap().len_utf8();
            let close = snap(&s(&[w, w, &w[..w.len() - end]])).unwrap();
            assert!(!items().iter().any(|i| i.0 == close.word), "{w}: {}", close.word);
        }
    }

    #[test]
    fn ordinary_words_are_not_close_to_anything() {
        let a = snap(&s(&["高橋健太", "高橋健太"])).unwrap();
        assert!(a.off > 0.5, "{} {}", a.word, a.off);
    }
}
