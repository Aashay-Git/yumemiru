//! Japanese spelled in English letters. Names in hiragana are always read as written, so no model is needed. For whole
//! lines, Windows says how the kanji are read (see `readings.rs` in the app), and this spells them.

const KANA: &str = "あa いi うu えe おo かka きki くku けke こko さsa しshi すsu せse そso たta ちchi つtsu てte とto なna にni ぬnu ねne のno はha ひhi ふfu へhe ほho まma みmi むmu めme もmo やya ゆyu よyo らra りri るru れre ろro わwa をo んn がga ぎgi ぐgu げge ごgo ざza じji ずzu ぜze ぞzo だda ぢji づzu でde どdo ばba びbi ぶbu べbe ぼbo ぱpa ぴpi ぷpu ぺpe ぽpo ゔvu";

/// Everyday words that also turn up where a name goes. They need translating, not spelling.
const WORDS: [&str; 16] = [
    "みんな",
    "おれ",
    "ぼく",
    "わたし",
    "あたし",
    "あなた",
    "きみ",
    "おとな",
    "こども",
    "だれか",
    "おんな",
    "おとこ",
    "ふたり",
    "じぶん",
    "いぬ",
    "ねこ",
];

/// Could this be a Japanese name in English letters? "Minase Moeka" is, "Shopkeeper" isn't.
pub fn looks_romaji(en: &str) -> bool {
    let s: String = en
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'ō' => 'o',
            'ū' => 'u',
            c => c,
        })
        .collect();
    !s.is_empty()
        && s.split([' ', '-']).all(|w| {
            let c: Vec<char> = w.chars().collect();
            let vowel = |i: usize| c.get(i).is_some_and(|c| "aiueo".contains(*c));
            let mut i = 0;
            while i < c.len() {
                // A doubled letter: Kippei.
                if i + 1 < c.len() && c[i] == c[i + 1] && !vowel(i) && c[i] != 'n' {
                    i += 1;
                }
                let start = ["ch", "sh", "ts", "ky", "gy", "ny", "hy", "by", "py", "my", "ry"]
                    .iter()
                    .find(|p| c[i..].iter().take(2).collect::<String>() == **p)
                    .map(|_| 2);
                let n = start.unwrap_or(!vowel(i) as usize);
                i += match () {
                    _ if vowel(i + n) && (n != 1 || "kgsztdnhbpmyrwfj".contains(c[i])) => n + 1,
                    _ if c[i] == 'n' => 1,
                    _ => return false,
                };
            }
            !c.is_empty()
        })
}

/// さくら is Sakura. `None` when it isn't a plain hiragana name.
pub fn name(jp: &str) -> Option<String> {
    let n = jp.chars().count();
    // おばあちゃん and the like are words for people, not names.
    if !(2..=6).contains(&n) || WORDS.contains(&jp) || ["さん", "ちゃん", "くん", "さま", "たち"].iter().any(|e| jp.ends_with(e))
    {
        return None;
    }
    spelled(jp).map(|s| capital(&s))
}

pub fn capital(s: &str) -> String {
    s.chars().take(1).flat_map(char::to_uppercase).chain(s.chars().skip(1)).collect()
}

/// Furigana is tiny, and ろ easily becomes う. Where the usual reading has another letter between the same neighbours, it's
/// that one: くうえこはる over a name that's usually read くろえしんはる is くろえこはる.
pub fn mend_furigana(kana: &str, usual: &str) -> String {
    let mut k: Vec<char> = hiragana(kana).chars().collect();
    let u: Vec<char> = usual.chars().collect();
    for i in 1..k.len().saturating_sub(1) {
        let same = |j: usize| j > 0 && j + 1 < u.len() && u[j - 1] == k[i - 1] && u[j + 1] == k[i + 1];
        if let Some(j) = (i - 1..i + 2).find(|&j| same(j)) {
            k[i] = u[j];
        }
    }
    k.into_iter().collect()
}

/// The reading of a full name was kuroekoharu, and the translation says "Kuroe Koharu": where to cut it.
pub fn halves<'a>(reading: &'a str, en: &str) -> Option<(&'a str, &'a str)> {
    let words: Vec<String> = en
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.len() > 1 && w.starts_with(char::is_uppercase))
        .map(str::to_lowercase)
        .collect();
    words.iter().find_map(|a| {
        let rest = reading.strip_prefix(a.as_str()).filter(|r| words.iter().any(|b| b == r))?;
        Some((&reading[..reading.len() - rest.len()], rest))
    })
}

/// Hiragana in small English letters. `None` when there's anything else in it.
fn spelled(jp: &str) -> Option<String> {
    let mut out = String::new();
    let mut double = false;
    for c in jp.chars() {
        if c == 'っ' {
            double = true;
            continue;
        }
        if let Some(v) = match c {
            'ゃ' => Some('a'),
            'ゅ' => Some('u'),
            'ょ' => Some('o'),
            _ => None,
        } {
            // き + ゃ is kya, but し + ゃ is sha.
            if out.pop() != Some('i') {
                return None;
            }
            if !out.ends_with("sh") && !out.ends_with("ch") && !out.ends_with('j') {
                out.push('y');
            }
            out.push(v);
            continue;
        }
        let r = KANA.split(' ').find_map(|k| k.strip_prefix(c))?;
        if std::mem::take(&mut double) {
            out.push(if r.starts_with("ch") { 't' } else { r.chars().next()? });
        }
        out.push_str(r);
    }
    (!double && !out.is_empty()).then_some(out)
}

/// ハルカ is Haruka, but the model may bend it into Halka. An L with a vowel missing next to it means that it took a
/// Japanese name for a foreign one.
pub fn unbent(jp: &str, en: &str) -> String {
    let Some(plain) = name(&hiragana(jp)) else { return en.into() };
    let (p, e) = (plain.to_lowercase(), en.to_lowercase());
    if !e.contains('l') || e.len() >= p.len() {
        return en.into();
    }
    // Everything that's missing has to be a vowel.
    let e = e.replace('l', "r");
    let mut rest = e.chars().peekable();
    for c in p.chars() {
        if rest.peek() == Some(&c) {
            rest.next();
        } else if !"aiueo".contains(c) {
            return en.into();
        }
    }
    if rest.next().is_none() {
        plain
    } else {
        en.into()
    }
}

/// Everyday foreign words that games like to write with a capital: a mode or a class, not a person.
const THINGS: &str = "クラス モード ゲーム ステージ レベル スキル アイテム ボス ギルド クエスト ミッション チーム グループ ホテル センター カード コース セット テスト ルール ポイント ランク ルート ダンジョン モンスター ドラゴン スライム ゴブリン メニュー ショップ マップ ページ ボタン システム データ バトル ターン ダメージ ポーション マスター リーダー プレイヤー キャラクター ヒロイン メンバー パーティー クラブ レストラン カフェ バー ホール ルーム タワー ゲート エリア ゾーン フロア ステータス イベント ニュース テレビ ラジオ カメラ ロボット ロック パス コード キー ドア ベッド テーブル";

/// The katakana words of a line that may be names: ガーレット, but not アメリカ人.
pub fn foreign_words(line: &str) -> Vec<String> {
    let katakana = |c: char| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー');
    let cs: Vec<char> = line.chars().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < cs.len() {
        let n = cs[i..].iter().take_while(|c| katakana(**c)).count();
        if (3..=10).contains(&n) && !cs.get(i + n).is_some_and(|c| "人語風系式製".contains(*c)) {
            let w: String = cs[i..i + n].iter().collect();
            if !THINGS.split(' ').any(|t| t == w) {
                out.push(w);
            }
        }
        i += n.max(1);
    }
    out
}

/// How a word sounds, without its vowels. L and R are the same letter in Japanese, and so on.
fn sound(roman: &str) -> Vec<char> {
    let cs: Vec<char> = roman.to_lowercase().chars().filter(|c| c.is_ascii_alphabetic()).collect();
    let mut out: Vec<char> = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let next = cs.get(i + 1).copied().unwrap_or(' ');
        let (s, n) = match (cs[i], next) {
            ('a' | 'e' | 'i' | 'o' | 'u' | 'y', _) if i == 0 => ('a', 1),
            ('c', 'h') => ('c', 2),
            ('t', 'c') => (' ', 1),
            ('t', 's' | 'h') | ('s', 'h') => ('s', 2),
            ('p', 'h') => ('h', 2),
            ('c', 'e' | 'i' | 'y') | ('s' | 'z' | 'j', _) => ('s', 1),
            ('c' | 'q' | 'k', _) => ('k', 1),
            ('l' | 'r', _) => ('r', 1),
            ('v', _) => ('b', 1),
            ('f', _) => ('h', 1),
            ('m', 'b' | 'p') => ('n', 1),
            ('h', 'a' | 'e' | 'i' | 'o' | 'u') => ('h', 1),
            ('b' | 'd' | 'g' | 'm' | 'n' | 'p' | 't' | 'w', _) => (cs[i], 1),
            _ => (' ', 1),
        };
        if s != ' ' && !(n == 1 && i > 0 && cs[i - 1] == cs[i]) {
            out.push(s);
        }
        i += n;
    }
    out
}

/// How each foreign name of a line came out in its English: ガーレット and "Garrett". The next line may spell it another
/// way unless it's told. Only words with a capital inside a sentence count, because a gate or an item is no name.
pub fn names_heard(jp: &str, en: &str) -> Vec<(String, String)> {
    let mut start = true;
    let mut capitals: Vec<&str> = Vec::new();
    for w in en.split([' ', '-', '—', '\n']) {
        let word = w.trim_matches(|c: char| !c.is_alphanumeric());
        let word = word.strip_suffix("'s").or(word.strip_suffix("’s")).unwrap_or(word);
        let mut cs = word.chars();
        if !start
            && !w.starts_with(['"', '“', '(', '\'', '‘'])
            && cs.next().is_some_and(char::is_uppercase)
            && cs.next().is_some_and(char::is_lowercase)
            && word.chars().all(char::is_alphabetic)
        {
            capitals.push(word);
        }
        start = w.is_empty() && start || w.trim_end_matches(['"', '”', ')', '\'']).ends_with(['.', '!', '?', '…', ':']);
    }
    foreign_words(jp)
        .into_iter()
        .filter_map(|w| {
            let a = sound(&letters(&hiragana(&w)));
            let far = |b: &str| {
                let b = sound(b);
                let off = if a.first() == b.first() {
                    crate::text::distance(&a.iter().collect::<String>(), &b.iter().collect::<String>())
                } else {
                    1.0
                };
                if a.len() < 3 && off > 0.0 {
                    1.0
                } else {
                    off
                }
            };
            let best = capitals.iter().min_by(|x, y| far(x).total_cmp(&far(y)))?;
            (a.len() >= 2 && far(best) < 0.35).then(|| (w, best.to_string()))
        })
        .collect()
}

/// What people call each other, for players who like to keep it. The longer ones come first.
const TITLES: [(&str, &str); 21] = [
    ("ご主人様", "goshujin-sama"),
    ("お兄ちゃん", "onii-chan"),
    ("お姉ちゃん", "onee-chan"),
    ("お兄さん", "onii-san"),
    ("お姉さん", "onee-san"),
    ("お嬢様", "ojou-sama"),
    ("旦那様", "danna-sama"),
    ("お兄様", "onii-sama"),
    ("お姉様", "onee-sama"),
    ("兄ちゃん", "nii-chan"),
    ("姉ちゃん", "nee-chan"),
    ("兄さん", "nii-san"),
    ("姉さん", "nee-san"),
    ("兄貴", "aniki"),
    ("姉貴", "aneki"),
    ("姉御", "anego"),
    ("先輩", "senpai"),
    ("後輩", "kouhai"),
    ("先生", "sensei"),
    ("師匠", "shishou"),
    ("親分", "oyabun"),
];

/// The ones in a line. Handed to the model like names: only asked to keep them, it still wrote "big bro" for お兄ちゃん.
pub fn titles_in(text: &str) -> Vec<(String, String)> {
    let mut left = text.to_string();
    TITLES
        .iter()
        .filter(|t| {
            let there = left.contains(t.0);
            left = left.replace(t.0, "\u{0}");
            there
        })
        .map(|t| (t.0.into(), t.1.into()))
        .collect()
}

/// 先生 over a line of speech is Sensei.
pub fn title(jp: &str) -> Option<String> {
    TITLES.iter().find(|t| t.0 == jp).map(|t| t.1[..1].to_uppercase() + &t.1[1..])
}

/// One word as Windows splits it: how it's written, how it's read, and whether a new phrase starts here.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub written: String,
    pub reading: String,
    pub start: bool,
}

pub fn hiragana(s: &str) -> String {
    s.chars().map(|c| if ('ァ'..='ヶ').contains(&c) { char::from_u32(c as u32 - 0x60).unwrap_or(c) } else { c }).collect()
}

/// Kana to letters. Anything else stays as it is.
pub fn letters(kana: &str) -> String {
    let mut out = String::new();
    let mut double = false;
    for c in hiragana(kana).chars() {
        if c == 'っ' {
            double = true;
            continue;
        }
        if c == 'ー' {
            out.extend(out.chars().last().filter(|v| "aiueo".contains(*v)));
            continue;
        }
        if let Some(v) = match c {
            'ゃ' => Some('a'),
            'ゅ' => Some('u'),
            'ょ' => Some('o'),
            _ => None,
        } {
            if out.ends_with('i') {
                out.pop();
                if !out.ends_with("sh") && !out.ends_with("ch") && !out.ends_with('j') {
                    out.push('y');
                }
            }
            out.push(v);
            continue;
        }
        if let Some(v) = "ぁぃぅぇぉ".chars().zip("aiueo".chars()).find(|x| x.0 == c).map(|x| x.1) {
            // ティ is ti and ファ is fa, but ああぁ only gets longer. A lone う before it is a w.
            let vowel = out.pop();
            let before = out.chars().last().is_some_and(|c| c.is_ascii_alphabetic() && !"aiueo".contains(c));
            if vowel == Some('u') && !before && v != 'u' {
                out.push('w');
            } else if !before || vowel == Some(v) {
                out.extend(vowel);
            }
            out.push(v);
            continue;
        }
        let r = KANA.split(' ').find_map(|k| k.strip_prefix(c));
        if std::mem::take(&mut double) {
            out.extend(r.and_then(|r| if r.starts_with("ch") { Some('t') } else { r.chars().next() }).filter(|c| !"aiueo".contains(*c)));
        }
        match r {
            Some(r) => {
                if out.ends_with('n') && r.starts_with(['a', 'i', 'u', 'e', 'o', 'y']) {
                    out.push('\'');
                }
                out.push_str(r);
            }
            None => out.push(c),
        }
    }
    out
}

/// Small words that stand on their own, and how they sound.
fn particle(w: &str) -> Option<&'static str> {
    const LIST: &str = "は:wa へ:e を:o には:ni wa では:de wa とは:to wa へは:e wa からは:kara wa までは:made wa のは:no wa へと:e to へも:e mo が:ga に:ni で:de と:to も:mo の:no から:kara まで:made より:yori ね:ne よ:yo か:ka な:na ぞ:zo ぜ:ze わ:wa や:ya だ:da です:desu だけ:dake しか:shika でも:demo ので:node のに:noni けど:kedo だろう:darou でしょう:deshou はず:hazu よう:you こと:koto もの:mono とき:toki まま:mama ため:tame など:nado なんて:nante くらい:kurai ぐらい:gurai さえ:sae";
    // The sounds have spaces in them, so an entry goes on until the next Japanese letter.
    let at = LIST.match_indices(&format!("{w}:")).map(|m| m.0).find(|i| *i == 0 || LIST[..*i].ends_with(' '))? + w.len() + 1;
    let end = LIST[at..].find(|c: char| !c.is_ascii()).map_or(LIST.len(), |i| at + i);
    Some(LIST[at..end].trim())
}

const ENDINGS: [(&str, &str); 7] =
    [("さん", "san"), ("くん", "kun"), ("君", "kun"), ("ちゃん", "chan"), ("さま", "sama"), ("様", "sama"), ("たん", "tan")];

fn kana(c: char) -> bool {
    ('ぁ'..='ヺ').contains(&c) || c == 'ー'
}

/// A phrase of a line: which letter it starts with, how many it has, and how it sounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub from: usize,
    pub n: usize,
    pub romaji: String,
}

/// Half-width kana and their signs, from U+FF61 on, and what they are in full width.
const HALF: &str =
    "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";

/// Windows gives Latin letters, digits, signs and half-width kana back in full width. This does the same to one letter.
fn full(c: char) -> char {
    let c = match c {
        '!'..='~' => char::from_u32(c as u32 + 0xFEE0).unwrap_or(c),
        '｡'..='ﾝ' => HALF.chars().nth(c as usize - '｡' as usize).unwrap_or(c),
        c => c,
    };
    match c {
        ' ' => '\u{3000}',
        '＂' | '“' | '″' => '”',
        '＇' | '‘' | '｀' | '´' | '′' => '’',
        '＼' | '¥' => '￥',
        '〜' => '～',
        c => c,
    }
}

/// The first letter of `text` in full width, and how many letters it takes: ﾊﾟ are two, but come back as one パ.
fn first_full(text: &[char]) -> Option<(char, usize)> {
    let c = full(*text.first()?);
    let more = match text.get(1) {
        Some('ﾞ' | '\u{3099}') if c == 'ウ' => 'ヴ' as u32 - c as u32,
        Some('ﾞ' | '\u{3099}') if ('か'..='ほ').contains(&c) || ('カ'..='ホ').contains(&c) => 1,
        Some('ﾟ' | '\u{309A}') if ('は'..='ほ').contains(&c) || ('ハ'..='ホ').contains(&c) => 2,
        _ => return Some((c, 1)),
    };
    Some((char::from_u32(c as u32 + more)?, 2))
}

/// How many letters this word has at the start of `text`, if it's there.
fn there(text: &[char], word: &[char]) -> Option<usize> {
    let mut n = 0;
    for w in word {
        let same = |f: &(char, usize)| f.0 == full(*w);
        // Sometimes a letter and its mark stay apart.
        n += first_full(&text[n..]).filter(same).or_else(|| Some((full(*text.get(n)?), 1)).filter(same))?.1;
    }
    Some(n)
}

/// A word is looked for this many letters further on. Windows gives nearly everything back, and a word from far behind
/// would push all that follow it off their places.
const FURTHER: usize = 3;

/// The phrases of a text one by one, to write each over its Japanese. One that goes on in the next line is cut there: `starts`
/// has the first letter of each line.
pub fn phrases(text: &str, words: &[Word], starts: &[usize]) -> Vec<Said> {
    let all: Vec<char> = text.chars().collect();
    let row = |i: usize| starts.iter().rposition(|s| *s <= i).unwrap_or(0);
    let signs = |w: &Word| !w.written.chars().any(|c| c.is_alphanumeric() || c == 'ー' || c == '々');
    let mut groups: Vec<(usize, usize, Vec<Word>)> = Vec::new();
    // Where the next word should be, and how many letters before it weren't found.
    let (mut at, mut lost) = (0, 0);
    for w in words {
        let c: Vec<char> = w.written.chars().collect();
        if c.is_empty() {
            continue;
        }
        // Windows leaves out some spaces.
        let gap = if c[0].is_whitespace() { 0 } else { all[at..].iter().take_while(|c| c.is_whitespace()).count() };
        let last = (at + gap + lost + FURTHER).min(all.len());
        // One that isn't there takes no letters. They go to it when the next one is found.
        let (from, n) = (at..=last).find_map(|i| Some((i, there(&all[i..], &c)?))).unwrap_or((at, 0));
        lost = if n == 0 { lost + c.len() } else { 0 };
        let mid = row(from + n / 2);
        match groups.last_mut() {
            Some((a, b, g)) if row((*a + *b) / 2) == mid && (!w.start || signs(w) || g.iter().all(signs)) => {
                *b = from + n;
                g.push(w.clone());
            }
            _ => groups.push((from, from + n, vec![w.clone()])),
        }
        at = from + n;
    }
    let mut up = true;
    let mut out = Vec::new();
    for (from, to, g) in groups {
        let romaji = spell(&g, up);
        if romaji.chars().any(char::is_alphanumeric) {
            up = false;
        }
        up |= romaji.trim_end_matches(['"', ')']).ends_with(['.', '!', '?']) && !romaji.ends_with("...");
        // Signs alone, like a full stop that went on to the next line, make no sound.
        if romaji.chars().any(char::is_alphanumeric) {
            out.push(Said { from, n: to - from, romaji });
        }
    }
    out
}

/// A whole line in romaji.
pub fn line(words: &[Word]) -> String {
    spell(words, true)
}

/// `up`: a sentence starts here.
fn spell(words: &[Word], up: bool) -> String {
    let mut out = String::new();
    // The kana of the word that's being put together: its pieces are only spelled as a whole, for 降 + って.
    let mut word = String::new();
    let mut last = '。';
    let close = |out: &mut String, word: &mut String| {
        if !word.is_empty() {
            let w = match word.as_str() {
                "こんにちは" => "konnichiwa".into(),
                "こんばんは" => "konbanwa".into(),
                w => letters(w),
            };
            if !out.is_empty() && !out.ends_with([' ', '-', '"', '(', '\n', '…']) {
                out.push(' ');
            }
            out.push_str(&w);
            word.clear();
        }
    };
    for (i, w) in words.iter().enumerate() {
        let next = words.get(i + 1).filter(|n| !n.start).map(|n| n.written.as_str());
        let signs = !w.written.chars().any(|c| c.is_alphanumeric() || c == 'ー' || c == '々');
        if signs {
            close(&mut out, &mut word);
            for c in w.written.chars() {
                let s = match c {
                    '。' | '．' => ".",
                    '、' | '，' => ",",
                    '！' => "!",
                    '？' => "?",
                    '…' | '‥' | '・' => "…",
                    '」' | '』' => "\"",
                    '）' => ")",
                    '：' => ":",
                    '「' | '『' | '（' => {
                        if !out.is_empty() && !out.ends_with([' ', '(', '"']) {
                            out.push(' ');
                        }
                        out.push(if c == '（' { '(' } else { '"' });
                        continue;
                    }
                    '〜' | '～' => {
                        out.push('~');
                        continue;
                    }
                    '―' | '─' => {
                        out.push('-');
                        continue;
                    }
                    '\u{3000}' => "",
                    c => {
                        out.push(c);
                        continue;
                    }
                };
                // These follow what's before them, and then comes a space. …… is one pause, not two.
                if s == "…" && out.trim_end().ends_with('…') {
                    continue;
                }
                out.truncate(out.trim_end().len());
                if s == "…" && (out.is_empty() || out.ends_with(['"', '(', ',', '.', '!', '?'])) {
                    // A pause before a word belongs to that word: "...a, arigato"
                    out.push_str(if out.is_empty() || out.ends_with(['"', '(']) { "…" } else { " …" });
                    continue;
                }
                if !(matches!(s, "…" | ".") && out.ends_with('…')) {
                    out.push_str(s);
                }
                out.push(' ');
            }
        } else if let Some(e) = ENDINGS.iter().find(|e| e.0 == w.written && !w.start).map(|e| e.1) {
            close(&mut out, &mut word);
            // What stands before it is a name.
            let at = out.rfind([' ', '"', '(']).map_or(0, |i| i + 1);
            if let Some(c) = out[at..].chars().next().filter(char::is_ascii_lowercase) {
                out.replace_range(at..at + 1, &c.to_ascii_uppercase().to_string());
            }
            out.push('-');
            out.push_str(e);
        } else if w.start || w.written == "ん" {
            close(&mut out, &mut word);
            word = w.reading.clone();
        } else {
            // 行 + か + ない: here か belongs to the verb.
            let verb = !last.is_ascii()
                && !kana(last)
                && matches!(w.written.as_str(), "か" | "わ" | "も" | "な" | "が" | "と" | "に")
                && next.is_some_and(|n| n.starts_with(['な', 'れ', 'せ', 'さ', 'う']));
            match particle(&w.written).filter(|_| !verb) {
                // ん + だ stays together.
                Some(p) if !(last == 'ん' && p.starts_with('d')) => {
                    close(&mut out, &mut word);
                    out.push(' ');
                    out.push_str(p);
                }
                _ => {
                    if w.written.starts_with('い') && matches!(last, 'て' | 'で') {
                        close(&mut out, &mut word);
                    } else if word.is_empty() && !out.is_empty() && !out.ends_with([' ', '…', '"', '(']) {
                        out.push(' ');
                    }
                    word.push_str(&w.reading);
                }
            }
        }
        last = w.written.chars().last().unwrap_or(last);
    }
    close(&mut out, &mut word);
    // Full-width letters and digits, and a capital at the start of each sentence.
    let (mut done, mut up) = (String::new(), up);
    for c in out.trim().chars() {
        let c = if ('！'..='～').contains(&c) { char::from_u32(c as u32 - 0xFEE0).unwrap_or(c) } else { c };
        if up && c.is_alphanumeric() {
            done.extend(c.to_uppercase());
            up = false;
        } else if c == '…' {
            done.push_str("...");
        } else {
            done.push(c);
        }
        up |= matches!(c, '.' | '!' | '?');
    }
    done
}

/// Full names in a line, family name first: 高橋 and 健太 as Takahashi and Kenta.
pub fn full_names(words: &[Word]) -> Vec<(String, String, String)> {
    let part =
        |w: &Word| (1..=3).contains(&w.written.chars().count()) && w.written.chars().all(|c| ('一'..='龥').contains(&c) || c == '々');
    let plain = |kana: &str| letters(kana).replace('\'', "");
    words
        .windows(2)
        .filter(|p| p[1].start && part(&p[0]) && part(&p[1]))
        .map(|p| (format!("{}{}", p[0].written, p[1].written), plain(&p[0].reading), plain(&p[1].reading)))
        .collect()
}

/// What stands behind a name when someone is called or spoken of.
const CALLS: [&str; 9] = ["さん", "くん", "ちゃん", "さま", "君", "様", "先輩", "先生", "殿"];
/// These are called too, but they're words: 店員さん, 委員長さん, 王子様. The last letter gives most of them away.
const PEOPLE: &str = "長員者師士手婦官屋人様母父兄姉妹弟主家娘孫";
const PERSONS: &str = "世間 駐在 常連 皆 皆々 旦那 奥方 女将 親父 坊主 爺婆 女王 国王 大王 魔王 閣下 殿下 陛下 姫君 女神 巫女 勇者 刑事 警察 探偵 監督 教授 博士 社長 大将 大臣 貴族 兵隊 天使 悪魔 先生 先輩 後輩 生徒 学生 看護 運転手 赤子 双子 息子 王子 女子 男子 弟子 迷子 仏 神 地蔵 稲荷 仏陀 芸者 忍者 侍 将軍 殿 客 若旦那 若 嬢";
/// Names of one letter that Windows reads right. Most other single letters are words, or read in several ways.
const SHORT: &str = "葵彩楓桜凛隆誠恵瞳悠遥薫橘翼望忍梓茜渚舞司聡徹剛歩環潤亮涼翔樹碧昴晶林森堀関辻岡菅岸";

/// Windows gets these names wrong, out of 570 common ones.
const MISREAD: [(&str, &str); 12] = [
    ("七海", "Nanami"),
    ("美優", "Miyu"),
    ("真白", "Mashiro"),
    ("愛梨", "Airi"),
    ("彩花", "Ayaka"),
    ("朱里", "Akari"),
    ("一輝", "Kazuki"),
    ("秀一", "Shuuichi"),
    ("悠斗", "Yuuto"),
    ("秋生", "Akio"),
    ("一色", "Isshiki"),
    ("渋谷", "Shibuya"),
];

/// Could someone be called by name in this line? A quick look, before Windows is asked.
pub fn is_called(line: &str) -> bool {
    CALLS.iter().any(|c| line.contains(c)) && line.chars().any(crate::text::is_kanji)
}

/// The names in a line that's been split into words, by who is called 〜さん or 〜くん: 健太 as Kenta. The translators often
/// make up a reading (恵ちゃん as "Em-chan"), and another one in the next line. Names that Windows takes apart are left out,
/// because then it doesn't know them either.
pub fn called(words: &[Word]) -> Vec<(String, String)> {
    let kanji = |c: char| crate::text::is_kanji(c) || matches!(c, '々' | 'ヶ' | 'ノ');
    let plain = |w: &str| {
        let n = w.chars().count();
        let word = PERSONS.split(' ').any(|p| p == w) || w.chars().last().is_some_and(|c| PEOPLE.contains(c));
        w.chars().all(kanji) && w.chars().any(crate::text::is_kanji) && if n == 1 { SHORT.contains(w) } else { n <= 4 && !word }
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let title = words.get(i + 1).is_some_and(|t| CALLS.iter().any(|c| t.written.starts_with(c)));
        // Half of a name that was taken apart, or お客 and the like.
        let before = i.checked_sub(1).map_or("", |j| &words[j].written[..]);
        let cut =
            before.chars().count() == 1 && before.chars().all(kanji) || before.ends_with(['お', 'ご', '御']) && before.chars().count() == 1;
        if title && !cut && plain(&w.written) && !out.iter().any(|o| o.0 == w.written) {
            let known = MISREAD.iter().find(|m| m.0 == w.written).map(|m| m.1.to_string());
            // Jun'ichi is mostly written Junichi, and the translators do so too.
            let en = known.unwrap_or_else(|| capital(&letters(&w.reading).replace('\'', "")));
            if looks_romaji(&en) {
                out.push((w.written.clone(), en));
            }
        }
    }
    out
}

/// Put full names in Japanese or English order. The two parts are known by how they're read, so other words that
/// happen to stand next to each other stay as they are.
pub fn order(en: &str, names: &[(String, String, String)], family_first: bool) -> String {
    let plain = |s: &str| s.to_lowercase().replace('ō', "o").replace('ū', "u").replace("ou", "o").replace("oo", "o").replace("uu", "u");
    let same = |a: &str, b: &str| {
        let (a, b) = (plain(a), plain(b));
        a == b || a.len().min(b.len()) >= 4 && crate::text::distance(&a, &b) <= 0.2
    };
    let mut out = en.to_string();
    for (_, family, given) in names {
        let (first, second) = if family_first { (given, family) } else { (family, given) };
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for (i, c) in out.char_indices() {
            match spans.last_mut() {
                Some(l) if c.is_alphabetic() && l.1 == i => l.1 += c.len_utf8(),
                _ if c.is_alphabetic() => spans.push((i, i + c.len_utf8())),
                _ => {}
            }
        }
        let hits: Vec<_> = spans
            .windows(2)
            .map(|p| (p[0], p[1]))
            .filter(|(a, b)| &out[a.1..b.0] == " " && same(&out[a.0..a.1], first) && same(&out[b.0..b.1], second))
            .collect();
        for (a, b) in hits.into_iter().rev() {
            let swapped = format!("{} {}", &out[b.0..b.1], &out[a.0..a.1]);
            out.replace_range(a.0..b.1, &swapped);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_is_called_has_a_name() {
        let w = |s: &str| {
            s.split(' ')
                .map(|p| {
                    let (a, b) = p.split_once('/').unwrap_or((p, p));
                    Word { written: a.into(), reading: b.into(), start: true }
                })
                .collect::<Vec<_>>()
        };
        let names = |s: &str| called(&w(s)).into_iter().map(|n| n.1).collect::<Vec<_>>().join(" ");
        assert_eq!(names("健太/けんた くん と 陽子/ようこ ちゃん 、 高橋/たかはし 健太/けんた さん"), "Kenta Youko");
        assert_eq!(names("恵/めぐみ ちゃん 、 おはよう"), "Megumi");
        assert_eq!(names("七海/ななうみ ちゃん"), "Nanami");
        assert_eq!(names("純一/じゅんいち さん"), "Junichi");
        for no in [
            "店員/てんいん さん",
            "お 客/きゃく さん",
            "王子/おうじ 様",
            "健太/けんた は 笑っ た",
            "陽/よう 菜/さい さん",
            "亜/あ 里沙/りさ さん",
            "母/はは さん",
            "リナ/りな ちゃん",
            "蓮/はす さん",
        ] {
            assert_eq!(names(no), "", "{no}");
        }
    }

    #[test]
    fn a_full_name_is_cut_where_the_translation_cuts_it() {
        assert_eq!(mend_furigana("くうえこはる", "くろえしんはる"), "くろえこはる");
        assert_eq!(mend_furigana("わけ", "りゆう"), "わけ");
        assert_eq!(letters("くろえこはる"), "kuroekoharu");
        assert_eq!(halves("kuroekoharu", "\"Um... I'm Haru-kun's friend, Koharu Kuroe.\""), Some(("kuroe", "koharu")));
        assert_eq!(halves("fuyunoumi", "The sea in winter."), None);
    }

    #[test]
    fn a_name_in_english_letters_is_told_from_a_word() {
        for n in ["Minase Moeka", "Natsuki", "Kyoko", "Kippei", "Jun", "Shion", "Ryuuji"] {
            assert!(looks_romaji(n), "{n}");
        }
        for w in ["Shopkeeper", "Old Man", "Class Rep", "Margaret", "Waiter", "???", ""] {
            assert!(!looks_romaji(w), "{w}");
        }
    }

    #[test]
    fn a_name_in_a_line_is_found_in_its_english() {
        let one = |jp: &str, en: &str| names_heard(jp, en).into_iter().map(|n| format!("{}={}", n.0, n.1)).collect::<Vec<_>>().join(" ");
        assert_eq!(one("ゲートはガーレットの魔力で開いてるから。", "The gate is opened by Gareth's mana."), "ガーレット=Gareth");
        assert_eq!(one("当然だがガーレット。", "Of course, Garrett."), "ガーレット=Garrett");
        assert_eq!(one("アナスタシアとアリスだ。", "It's Anastasia and Alice."), "アナスタシア=Anastasia アリス=Alice");
        // Things aren't names, and the first word always has a capital.
        assert_eq!(one("アイテムとゲートだ。", "It's an item and a gate."), "");
        assert_eq!(one("ゲートが開いた。", "Gates opened. Gates!"), "");
        assert_eq!(one("そのクラスだ。", "That's the Class."), "");
        assert_eq!(one("アメリカ人がいる。", "There's an American."), "");
        assert_eq!(one("ガーレットが行く。", "But Anastasia will go."), "");
    }

    /// "降=ふ って·": what's written, how it's read, and a dot when it belongs to what's before.
    fn words(s: &str) -> Vec<Word> {
        s.split(' ')
            .map(|w| {
                let (w, start) = w.strip_suffix('·').map_or((w, true), |w| (w, false));
                let (a, b) = w.split_once('=').unwrap_or((w, w));
                Word { written: a.into(), reading: b.into(), start }
            })
            .collect()
    }

    #[test]
    fn whole_lines_are_spelled_as_they_are_read() {
        for (jp, en) in [
            ("今日=きょう は· 朝=あさ から· 雨=あめ が· 降=ふ って· いる 。", "Kyou wa asa kara ame ga futte iru."),
            ("お 兄ちゃん=にいちゃん· 、 早=はや く· 起き=おき て· よ· ！", "Oniichan, hayaku okite yo!"),
            ("この 辺り=あたり に· 神社=じんじゃ が· あ る· はず· だ· 。", "Kono atari ni jinja ga aru hazu da."),
            ("月見沢=つきみざわ へ· ようこそ 、 健太=けんた くん· 。", "Tsukimizawa e youkoso, Kenta-kun."),
            ("俺=おれ は· 何も=なにも 知=し ら· なかった· ん· だ· 。", "Ore wa nanimo shiranakatta nda."),
            ("行=い か· ない· で· ！", "Ikanai de!"),
            ("「 ヴァイオレット=ヴぁいおれっと 、 ティー=てぃー カップ=かっぷ を· 取=と って· 」", "\"Vaioretto, tii kappu o totte\""),
            ("こんにちは 。 ご 注文=ちゅうもん· は· 何=なに に· し ます· か· ？", "Konnichiwa. Gochuumon wa nani ni shimasu ka?"),
            ("… … えっ ？ ちょっと 待=ま って· ！", "...E? Chotto matte!"),
            ("「 … わ 、 … あ 、 ありがとう … 。 」", "\"...Wa, ...a, arigatou...\""),
            ("でも … 薄々=うすうす 。 … だから 。", "Demo... usuusu. ...Dakara."),
        ] {
            assert_eq!(line(&words(jp)), en);
        }
    }

    #[test]
    fn the_longest_title_counts() {
        assert_eq!(
            titles_in("お兄ちゃん、先生が呼んでるよ。"),
            [("お兄ちゃん".into(), "onii-chan".into()), ("先生".into(), "sensei".into())]
        );
        assert!(titles_in("雨が降りそうだな。").is_empty());
        assert_eq!(title("兄貴").as_deref(), Some("Aniki"));
    }

    #[test]
    fn full_names_are_put_in_the_order_that_is_asked_for() {
        let n = full_names(&words("高橋=たかはし 健太=けんた です· 。"));
        assert_eq!(order("I'm Kenta Takahashi. Hi.", &n, true), "I'm Takahashi Kenta. Hi.");
        assert_eq!(order("Takahashi Kenta's here", &n, false), "Kenta Takahashi's here");
        assert_eq!(order("I'm Kenta Takahashi.", &n, false), "I'm Kenta Takahashi.");
        let n = full_names(&words("佐藤=さとう 美咲=みさき と· 鈴木=すずき 健太=けんた が· 来た=きた 。"));
        assert_eq!(order("Misaki Sato and Kenta Suzuki came.", &n, true), "Sato Misaki and Suzuki Kenta came.");
        // Not a name: nothing to match in the English.
        let n = full_names(&words("田中=たなか 先生=せんせい が· 来た=きた 。"));
        assert_eq!(order("Professor Tanaka came.", &n, true), "Professor Tanaka came.");
    }

    #[test]
    fn a_japanese_name_is_not_bent_into_a_foreign_one() {
        assert_eq!(unbent("ハルカ", "Halka"), "Haruka");
        for (jp, en) in
            [("サトミ", "Satomi"), ("リリー", "Lily"), ("ヘンリー", "Henry"), ("マイケル", "Michael"), ("リナ", "Rina"), ("店員", "Clerk")]
        {
            assert_eq!(unbent(jp, en), en);
        }
    }

    #[test]
    fn hiragana_names_are_spelled_as_they_are_read() {
        for (jp, en) in [
            ("さくら", "Sakura"),
            ("こはる", "Koharu"),
            ("りょう", "Ryou"),
            ("しゅん", "Shun"),
            ("てっぺい", "Teppei"),
            ("まっちゃ", "Matcha"),
            ("ゆうき", "Yuuki"),
        ] {
            assert_eq!(name(jp).as_deref(), Some(en));
        }
        for jp in ["おばあちゃん", "みんな", "レオン", "春樹", "さ", "あっ"] {
            assert_eq!(name(jp), None, "{jp}");
        }
    }

    #[test]
    fn phrases_know_their_place_and_end_with_the_line() {
        let w = |written: &str, reading: &str, start: bool| Word { written: written.into(), reading: reading.into(), start };
        let words = [
            w("「", "「", true),
            w("今日", "きょう", true),
            w("は", "は", false),
            w("いい", "いい", true),
            w("天気", "てんき", true),
            w("だ", "だ", false),
            w("。", "。", false),
            w("」", "」", false),
        ];
        let said = phrases("「今日は いい天気だ。」", &words, &[0, 9]);
        let v: Vec<_> = said.iter().map(|s| (s.from, s.n, s.romaji.as_str())).collect();
        assert_eq!(v, [(0, 4, "\"Kyou wa"), (5, 2, "ii"), (7, 2, "tenki"), (9, 3, "da.\"")]);
    }

    /// Each phrase with the Japanese it's written over.
    fn over(text: &str, words: &[Word]) -> Vec<String> {
        let all: Vec<char> = text.chars().collect();
        let said = phrases(text, words, &[0]);
        said.iter().map(|s| format!("{}={}", all[s.from..s.from + s.n].iter().collect::<String>(), s.romaji)).collect()
    }

    #[test]
    fn words_that_come_back_in_full_width_are_found() {
        // The first mark is a narrow one in the text, and there's a wide one further on.
        let w = words("行=い く· ぞ· ！ もう 待=ま て· ない· ！");
        assert_eq!(over("行くぞ!もう待てない！", &w), ["行くぞ!=Iku zo!", "もう=Mou", "待てない！=matenai!"]);
        let w = words("３ 時=じ に· 。 ３ 時半=じはん だ· 。");
        assert_eq!(over("3時に。３時半だ。", &w), ["3=3", "時に。=ji ni.", "３=3", "時半だ。=jihan da."]);
        // Two narrow letters can be one wide one.
        let w = words("パン=ぱん と· ガラス=がらす だ· 。");
        assert_eq!(over("ﾊﾟﾝと ｶﾞﾗｽだ｡", &w), ["ﾊﾟﾝと=Pan to", "ｶﾞﾗｽだ｡=garasu da."]);
        assert_eq!(HALF.chars().count(), 'ﾝ' as usize - '｡' as usize + 1);
    }

    #[test]
    fn a_phrase_never_reaches_past_the_text() {
        // Words that aren't in the text at all, and one from its end too early.
        for w in ["漢=かん 字=じ が· 違=ちが う· 。", "だ 。 そう だ· 。 そう だ· 。 そう だ· 。", "。 。 。 。 。 。 。"]
        {
            for text in ["", "そ", "そうだ。", "そうだ。 そうだ。"] {
                let n = text.chars().count();
                let said = phrases(text, &words(w), &[0, 2]);
                assert!(said.iter().all(|s| s.from + s.n <= n), "{text} {said:?}");
                assert!(said.windows(2).all(|p| p[0].from + p[0].n <= p[1].from), "{text} {said:?}");
            }
        }
        // One word that isn't as Windows says doesn't move the others.
        let w = words("彼=かれ は· 髙橋=たかはし だ· 。 また 明日=あした 。");
        assert_eq!(over("彼は高橋だ。また明日。", &w).last().unwrap(), "明日。=ashita.");
    }
}
