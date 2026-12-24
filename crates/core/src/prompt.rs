//! What to say to each translation model, and how to tidy its answers.

use crate::text::japanese_count;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Sugoi,
    Hy,
    /// Any other model, chosen by the player.
    Other,
}

pub struct Ask {
    pub messages: Vec<(&'static str, String)>,
    pub temperature: f32,
    pub repeat_penalty: f32,
    pub max_tokens: usize,
    /// Keep going until `max_tokens`, for warming up.
    pub ignore_end: bool,
}

const SYSTEM: &str = "You are a professional localizer whose primary goal is to translate Japanese to English. Match the tone of the original: plain and natural for neutral lines, and colloquial, slang, vulgar or nsfw vocabulary wherever the Japanese is. Always respond in English. Output only the translation.";

type Pairs<'a> = &'a [(String, String)];

fn terms(g: Pairs, sep: &str) -> String {
    g.iter().map(|(a, b)| format!("{a}{sep}{b}")).collect::<Vec<_>>().join("\n")
}

/// Some models don't know system messages and give an error for them. The first message says it just as well.
fn without_system(m: &mut Vec<(&'static str, String)>) {
    if m.first().is_some_and(|f| f.0 == "system") {
        let rules = m.remove(0).1;
        if let Some(f) = m.first_mut() {
            f.1 = format!("{rules}\n\n{}", f.1);
        }
    }
}

impl Style {
    /// `wish` is how the player wants it, in one sentence, or empty. `people` is who's a he or a she: "Rina (she), Kenta (he)".
    pub fn prose(self, text: &str, context: Pairs, gloss: Pairs, wish: &str, people: &str) -> Ask {
        let max_tokens = (text.chars().count() * 3 + 40).min(400);
        match self {
            Style::Sugoi | Style::Other => {
                let who = if people.is_empty() { String::new() } else { format!(" Characters: {people}.") };
                let mut m = vec![("system", format!("{SYSTEM}{who}"))];
                for (j, e) in context {
                    m.push(("user", j.clone()));
                    m.push(("assistant", e.clone()));
                }
                // The terms go next to the line, not in the system message, so the earlier messages stay
                // identical between lines and the engine can reuse its work on them.
                let mut t = if gloss.is_empty() {
                    String::new()
                } else {
                    format!("[Use these names: {}]\n", terms(gloss, " = ").replace('\n', "; "))
                };
                if !wish.is_empty() {
                    t += &format!("[{wish}]\n");
                }
                t += text;
                m.push(("user", t));
                if self == Style::Other {
                    without_system(&mut m);
                }
                Ask { messages: m, temperature: 0.1, repeat_penalty: 1.1, max_tokens, ignore_end: false }
            }
            Style::Hy => {
                let mut p = String::new();
                if !context.is_empty() || !people.is_empty() {
                    p += "[Background Information]\n";
                    if !people.is_empty() {
                        p += &format!("Characters: {people}.\n");
                    }
                    if !context.is_empty() {
                        p += &format!("Earlier lines of this scene:\n{}\n", terms(context, " => "));
                    }
                    p += "\n";
                }
                if !gloss.is_empty() {
                    p += &format!("Reference the following translations:\n{}\n\n", terms(gloss, " translates to "));
                }
                p += &format!("Please translate the following text into English, taking the provided background information into consideration. {wish}{}Only output the translated result.\n\n[Source Text]\n{text}", if wish.is_empty() { "" } else { " " });
                Ask { messages: vec![("user", p)], temperature: 0.0, repeat_penalty: 1.05, max_tokens, ignore_end: false }
            }
        }
    }

    /// The name over a line of speech. Told that it's a name, the model stops translating what the name means.
    pub fn name(self, jp: &str) -> Ask {
        let mut messages = Vec::new();
        if self != Style::Hy {
            messages.push(("system", SYSTEM.to_string()));
        }
        messages.push(("user", format!("Who is speaking, in a video game's dialogue box:\n{jp}\nWrite only the name in English letters.")));
        if self == Style::Other {
            without_system(&mut messages);
        }
        Ask { messages, temperature: 0.0, repeat_penalty: 1.0, max_tokens: 20, ignore_end: false }
    }

    pub fn labels(self, items: &[String], gloss: Pairs) -> Ask {
        let mut p = String::from("These are buttons, headings or names on one video game screen. Translate each into the English normally used in games, short but in full words, never abbreviated. Keep one per line, same order, same numbers. Output only the translations.\n");
        if !gloss.is_empty() {
            p += &format!("Use these names: {}\n", terms(gloss, " = ").replace('\n', "; "));
        }
        for (i, t) in items.iter().enumerate() {
            p += &format!("\n{}. {t}", i + 1);
        }
        let mut messages = Vec::new();
        if self != Style::Hy {
            messages.push(("system", SYSTEM.to_string()));
        }
        messages.push(("user", p));
        if self == Style::Other {
            without_system(&mut messages);
        }
        Ask { messages, temperature: 0.0, repeat_penalty: 1.0, max_tokens: items.len() * 24 + 20, ignore_end: false }
    }
}

/// Read back a numbered list. `None` for any item the model skipped.
pub fn numbered(answer: &str, n: usize) -> Vec<Option<String>> {
    let mut out = vec![None; n];
    let lines: Vec<&str> = answer.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    for l in &lines {
        let digits: String = l.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let (Ok(i), rest) = (digits.parse::<usize>(), &l[digits.len()..]) {
            let t = rest.trim_start_matches(['.', ')', ':', ' ']).trim();
            if (1..=n).contains(&i) && !t.is_empty() && rest.starts_with(['.', ')', ':']) {
                out[i - 1] = Some(t.to_string());
            }
        }
    }
    // Some models drop the numbers but keep the order.
    if out.iter().all(Option::is_none) && lines.len() == n {
        return lines.iter().map(|l| Some(l.to_string())).collect();
    }
    out
}

/// Is the model talking to us instead of translating? It does that when the text makes no sense to it.
/// Not when the Japanese itself is about these things.
pub fn chatty(source: &str, t: &str) -> bool {
    const TEXT: &[&str] = &["文", "訳", "テキスト", "日本語"];
    const GIVE: &[&str] = &["提供", "提出", "提示", "用意", "差し出", "差出"];
    const HELP: &[&str] = &["助", "手伝", "協力", "手を貸", "力に", "力を貸", "援"];
    const SIGNS: [(&str, &[&str]); 18] = [
        ("more context", &["文脈"]),
        ("provide the", GIVE),
        ("provide more", GIVE),
        ("source text", TEXT),
        ("the text you", TEXT),
        ("to translate", &["訳", "日本語"]),
        ("translation", &["訳", "日本語"]),
        ("translate this", &["訳", "日本語"]),
        ("as an ai", &["AI", "ＡＩ", "人工知能"]),
        ("i'm sorry, but i", &["ごめ", "すみま", "すまな", "すまん", "悪い", "申し訳", "申しわけ", "残念", "失礼", "恐れ入"]),
        ("i cannot assist", HELP),
        ("i can't assist", HELP),
        ("original text", TEXT),
        ("incomplete sentence", TEXT),
        ("japanese text", &["日本語", "和文"]),
        ("japanese character", &["日本", "和風"]),
        ("the phrase", &["言葉", "フレーズ", "文句", "言い回し", "言い方", "一言", "ひとこと", "セリフ", "台詞", "せりふ", "句", "語"]),
        ("please provide", GIVE),
    ];
    let t = t.to_lowercase();
    SIGNS.iter().any(|(s, about)| t.contains(s) && !about.iter().any(|a| source.contains(a)))
}

/// Tidy one answer. `None` means it's unusable and should be asked again.
pub fn tidy(source: &str, answer: &str) -> Option<String> {
    let mut t = answer.trim().replace('\n', " ");
    for tag in ["[Source Text]", "Translation:", "English:"] {
        if let Some(r) = t.strip_prefix(tag) {
            t = r.trim().to_string();
        }
    }
    let quoted = source.contains('「') || source.contains('『') || source.contains('"') || source.contains('“');
    if !quoted && t.len() > 2 && (t.starts_with('"') || t.starts_with('“')) && (t.ends_with('"') || t.ends_with('”')) {
        t = t.trim_matches(['"', '“', '”']).to_string();
    }
    // Japanese quote marks look out of place in English.
    let t = t.replace(['「', '」', '`'], "\"").replace(['『', '』'], if t.contains('「') { "'" } else { "\"" }).replace("\"\"", "\"");
    let t = t.trim().to_string();
    let n = t.chars().count();
    let too_long = n > source.chars().count() * 6 + 36;
    if t.is_empty() || chatty(source, &t) || too_long || japanese_count(&t) * 4 > n {
        return None;
    }
    Some(right_day(source, t))
}

/// The model sometimes slips by a day of the week. When both sides name just one, the Japanese one counts.
pub fn right_day(source: &str, t: String) -> String {
    const DAYS: [(&str, &str); 7] = [
        ("月曜", "Monday"),
        ("火曜", "Tuesday"),
        ("水曜", "Wednesday"),
        ("木曜", "Thursday"),
        ("金曜", "Friday"),
        ("土曜", "Saturday"),
        ("日曜", "Sunday"),
    ];
    // Often it's only the first sign: 7月30日(木)
    let short = source
        .split_once('日')
        .and_then(|(_, r)| r.trim_start_matches([' ', '　', '(', '（', '、', '，', ',', '.', '・', '…', '。']).chars().next())
        .filter(|_| source.contains('月') && !source.contains("曜"));
    let jp: Vec<_> = DAYS.iter().filter(|d| source.contains(d.0) || d.0.chars().next() == short).collect();
    let en: Vec<_> = DAYS.iter().filter(|d| t.contains(d.1)).collect();
    match (&jp[..], &en[..]) {
        ([a], [b]) if a.1 != b.1 => t.replace(b.1, a.1),
        _ => t,
    }
}

/// Measured on both models: each did what it says in 8 or 9 of 9 lines.
pub const KEEP_ENDINGS: &str =
    "Keep the name endings of the Japanese: さん is -san, くん is -kun, ちゃん is -chan, 様 is -sama, 先輩 is -senpai, 先生 is -sensei.";
pub const DROP_ENDINGS: &str = "Leave out Japanese honorifics such as -san, -kun and -chan; put it the way an English speaker would.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_about_translating_or_saying_sorry_isnt_an_excuse() {
        assert!(!chatty("ごめん、でも行けない。", "I'm sorry, but I can't go."));
        assert!(!chatty("その言葉、覚えておくよ。", "I'll remember the phrase."));
        assert!(!chatty("証拠を提出してください。", "Please provide evidence."));
        assert!(!chatty("この翻訳は変だ。", "This translation is odd."));
        // One sign that fits doesn't excuse another.
        assert!(chatty("ごめん……", "I'm sorry, but I need more context."));
        assert!(chatty("はい。", "Please provide the Japanese text."));
        assert!(chatty("行こう！", "Translation: Let's go!"));
    }

    #[test]
    fn who_is_he_or_she_is_told_even_without_earlier_lines() {
        for style in [Style::Sugoi, Style::Hy, Style::Other] {
            let all = |people: &str| {
                style.prose("元気そうだった。", &[], &[], "", people).messages.iter().map(|m| m.1.clone()).collect::<String>()
            };
            assert!(all("Natsuki (she)").contains("Characters: Natsuki (she)."));
            assert!(!all("").contains("Characters") && !all("").contains("Background Information]"));
        }
    }

    #[test]
    fn an_unknown_model_gets_no_system_message() {
        let earlier = [("はい。".to_string(), "Yes.".to_string())];
        let o = Style::Other;
        for a in [o.prose("行こう。", &earlier, &[], "", "Rina (she)"), o.name("リナ"), o.labels(&["はい".into()], &[])] {
            assert!(a.messages.iter().enumerate().all(|(n, m)| m.0 == ["user", "assistant"][n % 2]), "{:?}", a.messages);
            assert!(a.messages[0].1.starts_with(SYSTEM));
        }
        assert!(o.prose("行こう。", &[], &[], "", "").messages[0].1.ends_with("行こう。"));
    }

    #[test]
    fn reads_numbered_answers() {
        assert_eq!(numbered("1. New Game\n2. Continue", 2), [Some("New Game".into()), Some("Continue".into())]);
        assert_eq!(numbered("New Game\nContinue", 2), [Some("New Game".into()), Some("Continue".into())]);
        assert_eq!(numbered("1. New Game\n3. Options", 3), [Some("New Game".into()), None, Some("Options".into())]);
        assert_eq!(numbered("sorry", 2), [None, None]);
    }

    #[test]
    fn a_wrong_day_of_the_week_is_put_right() {
        assert_eq!(tidy("2026年7月30日、木曜日", "Wednesday, July 30, 2026").unwrap(), "Thursday, July 30, 2026");
        assert_eq!(tidy("2026年7月30日，木", "July 30, 2026, Wednesday").unwrap(), "July 30, 2026, Thursday");
        assert_eq!(tidy("7月30日の火事", "The Monday fire").unwrap(), "The Monday fire");
        assert_eq!(tidy("木曜か金曜だ。", "It's Wednesday or Friday.").unwrap(), "It's Wednesday or Friday.");
        assert_eq!(tidy("日曜日", "Sunday").unwrap(), "Sunday");
    }

    #[test]
    fn rejects_bad_answers() {
        assert!(tidy("走れ。", "走れ。走れ。").is_none());
        assert!(tidy("走れ。", &"run ".repeat(80)).is_none());
        assert!(tidy("レ", "Could you provide more context?").is_none());
        assert!(tidy("日本語に翻訳して。", "Give me a translation.").is_some());
        assert_eq!(tidy("走れ。", "\"Run.\"").unwrap(), "Run.");
        assert_eq!(tidy("「走れ」", "\"Run.\"").unwrap(), "\"Run.\"");
    }
}
