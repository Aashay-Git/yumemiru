//! Names and terms for one game. A plain text file, one `Japanese = English` per line, so it can be edited by hand.

#[derive(Default, Clone)]
pub struct Glossary {
    terms: Vec<(String, String)>,
    /// Names the app wrote down itself and the player hasn't changed. Translations made before they were written are fine.
    guessed: Vec<String>,
    /// Whether a name, in Japanese, is a he, a she or a they, when the player said so.
    who: Vec<(String, &'static str)>,
}

/// What can stand behind an English name in the list: `リナ = Rina (she)`.
pub const WHO: [&str; 3] = ["he", "she", "they"];

/// "Rina (she)" to "Rina" and "she".
fn split_who(en: &str) -> (&str, Option<&'static str>) {
    let en = en.trim();
    for w in WHO {
        if let Some(n) = en.strip_suffix(')').and_then(|e| e.strip_suffix(w)).and_then(|e| e.strip_suffix('(')) {
            return (n.trim(), Some(w));
        }
    }
    (en, None)
}

/// Follows a name that the app wrote into the file by itself.
const GUESS: &str = "# YumeMiru's guess:";

pub fn guess_line(jp: &str, en: &str) -> String {
    format!("{jp} = {en}    {GUESS} {en}\n")
}

/// One line of the list for the settings window: Japanese, English, and whether it's still the app's own guess.
pub fn entries(s: &str) -> Vec<(String, String, bool)> {
    let one = |l: &str| {
        let g = Glossary::parse(l);
        g.terms.first().map(|t| (t.0.clone(), t.1.clone(), !g.guessed.is_empty()))
    };
    s.lines().filter_map(one).collect()
}

/// Without what has a meaning of its own in the list, and with plain single spaces.
fn clean(t: &str) -> String {
    t.replace(['=', '＝', '#', '\n', '\r'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Is it the same name? A list written by hand can have a wide space or a # in one.
fn same(a: &str, b: &str) -> bool {
    clean(a) == clean(b)
}

/// Whether this name is a he, a she or a they, if it says so in the list.
pub fn who_in(s: &str, jp: &str) -> Option<&'static str> {
    Glossary::parse(s).who.into_iter().find(|w| same(&w.0, jp)).map(|w| w.1)
}

/// What YumeMiru wrote for this name at first. It stays in the list as a note, also after the player changed the name.
pub fn guess_in(s: &str, jp: &str) -> Option<String> {
    let l = s.lines().find(|l| l.contains(GUESS) && l.split_once(['=', '＝']).is_some_and(|(a, _)| same(a, jp)))?;
    l.split_once(GUESS).map(|g| g.1.trim().to_string()).filter(|g| !g.is_empty())
}

/// The list with he, she, they or nothing behind this name.
pub fn with_who(s: &str, jp: &str, who: Option<&str>) -> String {
    let one = |l: &str| {
        let Some((a, b)) = l.split_once(['=', '＝']).filter(|(a, _)| same(a, jp) && !l.trim_start().starts_with('#')) else {
            return l.to_string();
        };
        let (en, note) = b.find('#').map_or((b, ""), |i| b.split_at(i));
        let name = split_who(en).0;
        let who = who.map_or(String::new(), |w| format!(" ({w})"));
        format!("{} = {name}{who}{}{note}", a.trim(), if note.is_empty() { "" } else { "    " })
    };
    s.lines().map(one).collect::<Vec<_>>().join("\n") + "\n"
}

/// The list with this name set to this English, or taken out. Everything else, notes included, stays as it is.
pub fn with_entry(s: &str, jp: &str, en: Option<&str>) -> String {
    let (jp, new) = (clean(jp), en.map(clean).filter(|e| !e.is_empty()));
    let who = who_in(s, &jp).map_or(String::new(), |w| format!(" ({w})"));
    let note = guess_in(s, &jp).map_or(String::new(), |g| format!("    {GUESS} {g}"));
    let mut rest = new.filter(|_| !jp.is_empty()).map(|en| format!(" = {en}{who}{note}"));
    let mut out = Vec::new();
    for l in s.lines() {
        match entries(l).first().filter(|e| same(&e.0, &jp)) {
            // The Japanese stays as it's written there, because that's how the game has it.
            Some(e) => out.extend(rest.take().map(|r| e.0.clone() + &r)),
            None => out.push(l.to_string()),
        }
    }
    out.extend(rest.map(|r| jp + &r));
    out.join("\n") + "\n"
}

/// The names of another list added to this one. A name that the player wrote here stays, a guess gives way to one from there
/// that isn't. Also says how many were added or changed, and how many stayed although the other list has something else.
pub fn merged(now: &str, new: &str) -> (String, usize, usize) {
    let (mut s, mut added, mut kept) = (now.to_string(), 0, 0);
    if !s.is_empty() && !s.ends_with('\n') {
        s.push('\n');
    }
    for (jp, en, guess) in entries(new.trim_start_matches('\u{feff}')) {
        let who = who_in(new, &jp);
        match entries(&s).into_iter().find(|e| same(&e.0, &jp)) {
            Some((_, old, false)) if old != en => {
                kept += usize::from(!guess);
                continue;
            }
            Some((_, old, _)) if guess || old == en => {
                if who.is_none() || who_in(&s, &jp).is_some() {
                    continue;
                }
            }
            None if guess => s += &guess_line(&jp, &en),
            _ => s = with_entry(&s, &jp, Some(&en)),
        }
        if who.is_some() {
            s = with_who(&s, &jp, who);
        }
        added += 1;
    }
    (s, added, kept)
}

impl Glossary {
    pub fn parse(s: &str) -> Self {
        let (mut guessed, mut who) = (Vec::new(), Vec::new());
        let mut terms: Vec<(String, String)> = s
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .filter_map(|l| l.split_once(['=', '＝']))
            .map(|(a, b)| {
                let (b, guess) = b.split_once(GUESS).map_or((b, None), |(b, g)| (b, Some(g.trim())));
                let (b, w) = split_who(b);
                who.extend(w.map(|w| (a.trim().to_string(), w)));
                if guess == Some(b.trim()) {
                    guessed.push(a.trim().to_string());
                }
                (a.trim().to_string(), b.trim().to_string())
            })
            .filter(|(a, b)| !a.is_empty() && !b.is_empty())
            .collect();
        terms.sort_by_key(|t| std::cmp::Reverse(t.0.chars().count()));
        Self { terms, guessed, who }
    }

    /// The Japanese of every term that was added, changed or taken out by the player since `old`.
    pub fn changed(&self, old: &Glossary) -> Vec<String> {
        let own = |g: &Glossary| {
            g.terms
                .iter()
                .filter(|t| !g.guessed.contains(&t.0) || g.who_of(&t.0).is_some())
                .map(|t| (t.0.clone(), t.1.clone(), g.who_of(&t.0)))
                .collect::<Vec<_>>()
        };
        let (a, b) = (own(self), own(old));
        let mut v: Vec<String> =
            a.iter().filter(|t| !b.contains(t)).chain(b.iter().filter(|t| !a.contains(t))).map(|t| t.0.clone()).collect();
        v.sort();
        v.dedup();
        v
    }

    fn who_of(&self, jp: &str) -> Option<&'static str> {
        self.who.iter().find(|w| w.0 == jp).map(|w| w.1)
    }

    /// Everyone the player said it of: "Rina (she), Kenta (he)".
    pub fn people(&self) -> String {
        let mut v: Vec<String> = Vec::new();
        for (jp, w) in &self.who {
            let Some(en) = self.exact(jp) else { continue };
            let one = format!("{en} ({w})");
            if !v.contains(&one) && v.len() < 24 {
                v.push(one);
            }
        }
        v.join(", ")
    }

    /// The terms that appear in `text`. Longer names win over shorter ones inside them.
    pub fn used_in(&self, text: &str) -> Vec<(String, String)> {
        let mut left = text.to_string();
        let mut out = Vec::new();
        for (j, e) in &self.terms {
            if left.contains(j.as_str()) {
                left = left.replace(j.as_str(), "\u{0}");
                out.push((j.clone(), e.clone()));
            }
        }
        out
    }

    /// Changes when the terms that matter for `text` change, so old translations aren't reused after an edit.
    pub fn stamp(&self, text: &str) -> i64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for (a, b) in self.used_in(text).into_iter().filter(|t| !self.guessed.contains(&t.0) || self.who_of(&t.0).is_some()) {
            for c in a.bytes().chain([0]).chain(b.bytes()).chain([1]).chain(self.who_of(&a).unwrap_or_default().bytes()) {
                h = (h ^ c as u64).wrapping_mul(0x100000001b3);
            }
        }
        h as i64
    }

    /// The names the player hasn't touched.
    pub fn guesses(&self) -> impl Iterator<Item = &(String, String)> {
        self.terms.iter().filter(|t| self.guessed.contains(&t.0))
    }

    pub fn exact(&self, text: &str) -> Option<&str> {
        self.terms.iter().find(|(a, _)| a == text).map(|(_, b)| b.as_str())
    }
    /// For titles and headings in decorative lettering: forgive a wrong letter or two in a long name.
    pub fn nearly(&self, text: &str) -> Option<&str> {
        let n = text.chars().count();
        let t = self.terms.iter().filter(|(a, _)| a.chars().count() >= 6 && a.chars().count().abs_diff(n) <= 1);
        t.map(|(a, b)| (crate::text::distance(a, text), b)).filter(|x| x.0 <= 0.23).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1.as_str())
    }
    pub fn len(&self) -> usize {
        self.terms.len()
    }
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_lists_become_one() {
        let mine = format!("# note\n健太 = Ken\n{}{}", guess_line("リナ", "Lina"), guess_line("美月", "Mizuki"));
        let theirs =
            format!("健太 = Kenta\nリナ = Rina (she)\n美月 = Mizuki (she)\n{}{}", guess_line("陽子", "Youko"), guess_line("海", "Umi"));
        let (s, added, kept) = merged(&mine, &theirs);
        assert_eq!((added, kept), (4, 1));
        assert!(s.starts_with("# note\n健太 = Ken\n"));
        assert_eq!(
            entries(&s).iter().map(|e| (&e.1[..], e.2)).collect::<Vec<_>>(),
            [("Ken", false), ("Rina", false), ("Mizuki", true), ("Youko", true), ("Umi", true)]
        );
        assert_eq!((who_in(&s, "リナ"), who_in(&s, "美月"), guess_in(&s, "リナ").as_deref()), (Some("she"), Some("she"), Some("Lina")));
        assert_eq!(merged(&s, &theirs), (s.clone(), 0, 1));
    }

    #[test]
    fn longer_names_win_and_edits_change_the_stamp() {
        let g = Glossary::parse("# people\n高橋健太 = Takahashi Kenta\n健太 = Kenta\n月見沢=Tsukimizawa\n");
        assert_eq!(g.len(), 3);
        assert_eq!(g.used_in("高橋健太だ").len(), 1);
        assert_eq!(g.used_in("健太は月見沢にいる").len(), 2);
        let h = Glossary::parse("健太 = Ken");
        assert_ne!(g.stamp("健太"), h.stamp("健太"));
        assert_eq!(g.stamp("何もない"), h.stamp("何もない"));
    }

    #[test]
    fn a_name_the_app_wrote_only_counts_as_new_once_the_player_edits_it() {
        let line = guess_line("レオン", "Leon");
        let (none, wrote) = (Glossary::parse(""), Glossary::parse(&line));
        assert_eq!(wrote.exact("レオン"), Some("Leon"));
        assert_eq!(wrote.stamp("レオンだ"), none.stamp("レオンだ"));
        assert!(wrote.changed(&none).is_empty());
        let edited = Glossary::parse(&line.replacen("Leon", "Leonn", 1));
        assert_eq!(edited.exact("レオン"), Some("Leonn"));
        assert_ne!(edited.stamp("レオンだ"), wrote.stamp("レオンだ"));
        assert_eq!(edited.changed(&wrote), ["レオン"]);
    }

    #[test]
    fn he_or_she_can_be_said_of_a_name() {
        let s = format!("# Names\n{}リナ = Rina\n", guess_line("ミズキ", "Mizuki"));
        let t = with_who(&with_who(&s, "ミズキ", Some("she")), "リナ", Some("she"));
        assert_eq!(t, "# Names\nミズキ = Mizuki (she)    # YumeMiru's guess: Mizuki\nリナ = Rina (she)\n");
        let g = Glossary::parse(&t);
        assert_eq!((g.exact("ミズキ"), g.exact("リナ")), (Some("Mizuki"), Some("Rina")));
        assert_eq!(g.people(), "Mizuki (she), Rina (she)");
        assert_eq!(entries(&t), entries(&s));
        assert_eq!(g.changed(&Glossary::parse(&s)), ["ミズキ", "リナ"]);
        assert_ne!(g.stamp("リナ"), Glossary::parse(&s).stamp("リナ"));
        assert_eq!(who_in(&with_entry(&t, "リナ", Some("Lina")), "リナ"), Some("she"));
        assert_eq!(with_who(&with_who(&t, "ミズキ", None), "リナ", None), s);
        assert_eq!(split_who("The Old Man (they)"), ("The Old Man", Some("they")));
        assert_eq!(split_who("Shop (closed)"), ("Shop (closed)", None));
    }

    #[test]
    fn a_name_can_be_changed_added_and_taken_out() {
        let s = format!("# Names\n{}リナ = Rina\n", guess_line("春樹", "Haruo"));
        assert_eq!(entries(&s), [("春樹".into(), "Haruo".into(), true), ("リナ".into(), "Rina".into(), false)]);
        let t = with_entry(&s, "春樹", Some("Natsuki"));
        assert_eq!(t, "# Names\n春樹 = Natsuki    # YumeMiru's guess: Haruo\nリナ = Rina\n");
        // The first guess stays as a note, and taking it back makes it a guess again.
        assert_eq!(guess_in(&t, "春樹").as_deref(), Some("Haruo"));
        assert_eq!(entries(&t)[0], ("春樹".into(), "Natsuki".into(), false));
        assert_eq!((with_entry(&t, "春樹", Some("Haruo")), guess_in(&t, "リナ")), (s, None));
        let t = "# Names\n春樹 = Natsuki\nリナ = Rina\n";
        assert_eq!(with_entry(t, "美月", Some("Mizuki # = x")), "# Names\n春樹 = Natsuki\nリナ = Rina\n美月 = Mizuki x\n");
        assert_eq!(with_entry(t, "リナ", None), "# Names\n春樹 = Natsuki\n");
    }

    #[test]
    fn a_name_with_a_wide_space_can_be_changed_too() {
        let s = "# Names\n月見沢　リナ = Rina\n海 = Sea\n";
        let jp = &entries(s)[0].0;
        assert_eq!(with_entry(s, jp, Some("Lina")), "# Names\n月見沢　リナ = Lina\n海 = Sea\n");
        assert_eq!(with_entry(s, jp, None), "# Names\n海 = Sea\n");
        let t = with_who(s, "月見沢 リナ", Some("she"));
        assert_eq!((t.as_str(), who_in(&t, jp)), ("# Names\n月見沢　リナ = Rina (she)\n海 = Sea\n", Some("she")));
        assert_eq!(with_entry(&t, jp, Some("Lina")), "# Names\n月見沢　リナ = Lina (she)\n海 = Sea\n");
        assert_eq!(with_entry("部屋#1 = Room 1\n", "部屋#1", Some("Room One")), "部屋#1 = Room One\n");
        // It isn't added a second time from another list.
        assert_eq!(merged(s, "月見沢 リナ = Rina\n"), (s.to_string(), 0, 0));
        let g = "月見沢　リナ = Rina    # YumeMiru's guess: Rina\n";
        assert_eq!(guess_in(g, "月見沢 リナ").as_deref(), Some("Rina"));
    }
}
