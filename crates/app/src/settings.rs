//! The settings: what there is to set, the file `data/settings.toml`, and what each game does differently.
//! `DEFS` lists every setting once. The file's notes, the checks and the settings window all come from it.

use crate::files;
use crate::hidden::{is_code, Private};
use crate::log;
use crate::ui::THEMES;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use toml::{Table, Value};
use yumemiru_core::picture::Rect;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Best quality until a game turns out to need the graphics card itself.
    Auto,
    /// The same, for a game that did.
    AutoLight,
    Quality,
    GameFirst,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    Natural,
    Box,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum WhenFull {
    Ask,
    Oldest,
    Stop,
}

/// What Japanese is turned into.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Output {
    English,
    /// The Japanese stays, with romaji and English in small letters above it.
    Learn,
    Romaji,
}

/// Name endings like -san and -kun.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Endings {
    Natural,
    Keep,
    Drop,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Weight {
    Normal,
    SemiBold,
    Bold,
}

/// Where lines of story text stand.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Align {
    Game,
    Left,
    Centre,
    Right,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Corners {
    Round,
    Square,
}

/// What's written small above the English of story text.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Above {
    Nothing,
    Japanese,
    Romaji,
}

/// Which part of a Japanese full name comes first.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum NameOrder {
    Natural,
    FamilyFirst,
    GivenFirst,
}

/// The settings as the rest of the app uses them, for one game.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    /// Only ever different for one game: off keeps it in the library and leaves it alone.
    pub translate: bool,
    /// Look for the next lines in the game's own files.
    pub ahead: bool,
    pub mode: Mode,
    /// A model of the player's own, which takes the place of the best translator. Empty for none.
    pub own_model: String,
    pub output: Output,
    pub endings: Endings,
    pub name_order: NameOrder,
    pub strong_reader: bool,
    pub look: Look,
    pub box_opacity: u32,
    pub font: String,
    pub text_size: u32,
    pub weight: Weight,
    pub italic: bool,
    pub line_spacing: u32,
    pub align: Align,
    pub text_colour: String,
    pub outline_colour: String,
    pub outline: u32,
    pub shadow: u32,
    pub box_colour: String,
    pub box_corners: Corners,
    pub above: Above,
    pub patience: u32,
    pub ignore: String,
    pub instruction: String,
    pub translator_chip: String,
    pub reader_chip: String,
    pub rescan_key: String,
    pub toggle_key: String,
    pub pause_key: String,
    pub history_key: String,
    pub older_key: String,
    pub newer_key: String,
    pub copy_key: String,
    pub mode_key: String,
    pub swap_key: String,
    pub bigger_key: String,
    pub smaller_key: String,
    pub start_paused: bool,
    pub idle_unload_minutes: u32,
    pub translate_in_background: bool,
    pub ask_new: bool,
    pub double_click: bool,
    pub history: bool,
    pub records: bool,
    /// Started in Japanese locale.
    pub japan: bool,
    /// With Locale Emulator's own updater, which goes online.
    pub japan_updates: bool,
    pub incognito: bool,
    pub space_mb: u32,
    pub when_full: WhenFull,
    pub theme: String,
    pub accent: String,
}

impl Settings {
    /// The small line above the English. The key turns it off, or on when none was chosen.
    pub fn above_now(&self, swapped: bool) -> Above {
        match (self.output, self.above) {
            (Output::English, Above::Nothing) if swapped => {
                if crate::readings::there() {
                    Above::Romaji
                } else {
                    Above::Japanese
                }
            }
            (Output::English, _) if swapped => Above::Nothing,
            (_, a) => a,
        }
    }
    /// Which of the two translators runs. A model of the player's own may be slow, and they know that, so Auto keeps it.
    pub fn runs(&self) -> Mode {
        if self.mode == Mode::GameFirst || self.mode == Mode::AutoLight && self.own_model.is_empty() {
            Mode::GameFirst
        } else {
            Mode::Quality
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            translate: true,
            mode: Mode::Auto,
            own_model: String::new(),
            output: Output::English,
            endings: Endings::Keep,
            name_order: NameOrder::FamilyFirst,
            strong_reader: true,
            look: Look::Natural,
            box_opacity: 85,
            font: "Segoe UI Semibold".into(),
            text_size: 100,
            weight: Weight::SemiBold,
            italic: false,
            line_spacing: 100,
            align: Align::Game,
            text_colour: "game".into(),
            outline_colour: "game".into(),
            outline: 100,
            shadow: 0,
            box_colour: "#10101a".into(),
            box_corners: Corners::Round,
            above: Above::Nothing,
            patience: 0,
            ignore: String::new(),
            instruction: String::new(),
            translator_chip: "auto".into(),
            reader_chip: "auto".into(),
            rescan_key: "Alt+1".into(),
            toggle_key: "Alt+2".into(),
            pause_key: "Alt+3".into(),
            history_key: "Alt+4".into(),
            older_key: "Alt+PageUp".into(),
            newer_key: "Alt+PageDown".into(),
            copy_key: "Alt+5".into(),
            mode_key: String::new(),
            swap_key: "Alt+6".into(),
            bigger_key: String::new(),
            smaller_key: String::new(),
            start_paused: false,
            idle_unload_minutes: 5,
            translate_in_background: true,
            ask_new: true,
            double_click: true,
            history: true,
            records: false,
            ahead: false,
            japan: false,
            japan_updates: false,
            incognito: false,
            space_mb: 500,
            when_full: WhenFull::Ask,
            theme: "night".into(),
            accent: "theme".into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Look,
    Translation,
    Keys,
    General,
    Advanced,
}

pub enum Kind {
    Toggle,
    /// What the file says, and what the window says.
    Choice(&'static [(&'static str, &'static str)]),
    /// The same, shown with little squares of colour.
    Theme(&'static [(&'static str, &'static str)]),
    Number {
        min: i64,
        max: i64,
        step: i64,
        unit: &'static str,
    },
    Font,
    /// "#rrggbb", or "game" for the game's own.
    Colour,
    /// Parts of the game's screen, see `areas`.
    Areas,
    /// The path of a language model.
    Model,
    /// Words of the player's own, at most this many letters.
    Text(usize),
    Key,
}

pub struct Def {
    pub key: &'static str,
    pub page: Page,
    pub title: &'static str,
    pub help: &'static str,
    pub kind: Kind,
    /// Can be different for one game.
    pub per_game: bool,
    /// What to warn about before a change to this value, if anything.
    pub risk: fn(&Value) -> Option<&'static str>,
}

fn safe(_: &Value) -> Option<&'static str> {
    None
}

const fn def(key: &'static str, page: Page, title: &'static str, help: &'static str, kind: Kind, per_game: bool) -> Def {
    Def { key, page, title, help, kind, per_game, risk: safe }
}

const fn risky(d: Def, risk: fn(&Value) -> Option<&'static str>) -> Def {
    Def { key: d.key, page: d.page, title: d.title, help: d.help, kind: d.kind, per_game: d.per_game, risk }
}

/// Romaji and the order of names need the Japanese part of Windows.
fn needs_readings(v: &Value, plain: &str) -> Option<&'static str> {
    (v.as_str() != Some(plain) && !crate::readings::there()).then_some("This needs the Japanese part of Windows, which isn't on this PC. Add Japanese in Windows Settings, Time and language, Language. Until then this setting does nothing.")
}

/// "#ffcc00" to 0xffcc00. `None` for the game's own colour.
pub fn colour(s: &str) -> Option<u32> {
    s.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok())
}

/// Areas of the screen as "left,top,right,bottom; ...", in thousandths of its size.
pub fn areas(s: &str) -> Vec<Rect> {
    let one = |a: &str| {
        let v: Vec<f32> = a.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).map(|n| n.min(1000) as f32 / 1000.0).collect();
        (v.len() == 4 && v[0] < v[2] && v[1] < v[3]).then(|| Rect::new(v[0], v[1], v[2], v[3]))
    };
    s.split(';').filter_map(one).take(40).collect()
}

pub fn areas_text(v: &[Rect]) -> String {
    let n = |x: f32| (x * 1000.0).round() as u32;
    v.iter().map(|r| format!("{},{},{},{}", n(r.x0), n(r.y0), n(r.x1), n(r.y1))).collect::<Vec<_>>().join("; ")
}

const CHIPS: Kind = Kind::Choice(&[
    ("auto", "Best for most PCs"),
    ("main", "The graphics card"),
    ("side", "The chip in the processor"),
    ("processor", "The processor"),
]);

/// The choices for the translator, which the moon's menu has too.
pub const BEST: (&str, &str) = ("quality", "Always best quality");
pub const LIGHT: (&str, &str) = ("game-first", "Always lighter, for 3D games");
/// Auto, after a game turned out to be heavy. Nobody chooses this one, so it isn't in the list.
pub const AUTO_LIGHT: (&str, &str) = ("auto-light", "Auto: lighter for this game");

pub static DEFS: [Def; 53] = [
    def("look", Page::Look, "Style", "Natural draws English in the game's own colours. Box puts white text on a dark box.", Kind::Choice(&[("natural", "Natural"), ("box", "Dark box")]), true),
    def("font", Page::Look, "Font", "The font for the English text.", Kind::Font, true),
    risky(def("text_size", Page::Look, "Text size", "100 % is the size that fits the Japanese it replaces.", Kind::Number { min: 40, max: 250, step: 5, unit: "%" }, true), |v| match v.as_integer() {
        Some(n) if n > 150 => Some("Text this large often doesn't fit where the Japanese was, and can cover other parts of the game."),
        Some(n) if n < 70 => Some("Text this small is hard to read in most games."),
        _ => None,
    }),
    def("weight", Page::Look, "Thickness", "How thick the letters are. Some fonts only have one or two.", Kind::Choice(&[("normal", "Normal"), ("semi-bold", "A little bold"), ("bold", "Bold")]), true),
    def("italic", Page::Look, "Italic", "Slanted letters.", Kind::Toggle, true),
    def("line_spacing", Page::Look, "Space between lines", "", Kind::Number { min: 80, max: 180, step: 5, unit: "%" }, true),
    def("align", Page::Look, "Alignment", "Where lines of story text stand. Names and menus stay where the game has them.", Kind::Choice(&[("game", "As in the game"), ("left", "Left"), ("centre", "Middle"), ("right", "Right")]), true),
    def("text_colour", Page::Look, "Text colour", "As in the game, or always the same colour.", Kind::Colour, true),
    def("outline_colour", Page::Look, "Outline colour", "The thin line around the letters.", Kind::Colour, true),
    risky(def("outline", Page::Look, "Outline", "How thick the line around the letters is.", Kind::Number { min: 0, max: 300, step: 10, unit: "%" }, true), |v| {
        v.as_integer().filter(|n| *n < 40).map(|_| "Without an outline, text on a busy picture is hard to read.")
    }),
    def("shadow", Page::Look, "Shadow", "A soft shadow behind the letters.", Kind::Number { min: 0, max: 100, step: 10, unit: "%" }, true),
    risky(def("above", Page::Look, "Above the English", "Shows the original in small letters too, for learning Japanese. Only for story text, where there's room.", Kind::Choice(&[("nothing", "Nothing"), ("japanese", "Japanese"), ("romaji", "Romaji")]), true), |v| (v.as_str() == Some("romaji")).then(|| needs_readings(v, "nothing")).flatten()),
    def("box_colour", Page::Look, "Box colour", "", Kind::Colour, true),
    def("box_corners", Page::Look, "Box corners", "", Kind::Choice(&[("round", "Round"), ("square", "Square")]), true),
    risky(def("box_opacity", Page::Look, "Box strength", "At 0 % you see straight through the box.", Kind::Number { min: 0, max: 100, step: 5, unit: "%" }, true), |v| {
        v.as_integer().filter(|n| *n < 50).map(|_| "The Japanese will show through the box, which makes the English hard to read.")
    }),
    def("translate", Page::Translation, "Translate this game", "Off leaves the game alone. It stays in your library, and can still be started from there.", Kind::Toggle, true),
    def("mode", Page::Translation, "Translator", "Auto is best quality, and changes to lighter for a game that needs the graphics card itself. Lighter is a little less natural. Choose Auto again to let it try anew.", Kind::Choice(&[("auto", "Auto"), BEST, LIGHT, AUTO_LIGHT]), true),
    risky(def("own_model", Page::Translation, "Your own model", "A language model you downloaded yourself, as a .gguf file. It takes the place of the best translator.", Kind::Model, true), |v| {
        v.as_str().filter(|s| !s.is_empty()).map(|_| "YumeMiru was only tested with its own two translators. Another model may translate worse, answer instead of translating, or refuse some lines. One that doesn't fit on the graphics card is slow. Reset brings back the usual one.")
    }),
    def("ahead", Page::Translation, "Read ahead", "Finds the story in the game's own files and translates the next lines while you read, so they're there at once. It only reads, and changes nothing in the game. Not used in learning mode.", Kind::Toggle, true),
    risky(def("output", Page::Translation, "Show the text in", "Learning keeps the Japanese, with the romaji above each line and the English above that. Romaji shows only that, without a translator.", Kind::Choice(&[("english", "English"), ("learn", "Japanese, for learning"), ("romaji", "Romaji")]), true), |v| needs_readings(v, "english")),
    def("endings", Page::Translation, "Name endings", "Endings like -san and -kun. Keeping them also keeps words like sensei, senpai, aniki and onii-chan.", Kind::Choice(&[("keep", "Keep them"), ("drop", "Leave them out"), ("natural", "As it sounds best")]), true),
    risky(def("name_order", Page::Translation, "Full names", "In these examples Tachibana is the family name, which comes first in Japanese. Names in your names list stay as you wrote them.", Kind::Choice(&[("family-first", "Family first: Tachibana Hinano"), ("given-first", "Given first: Hinano Tachibana"), ("natural", "As the translator writes it")]), true), |v| needs_readings(v, "natural")),
    risky(def("strong_reader", Page::Translation, "Careful reader", "Reads unusual fonts and hard letters a second time. Uses about 1.4 GB of memory.", Kind::Toggle, true), |v| {
        (v.as_bool() == Some(false)).then_some("More letters will be misread, mostly in unusual fonts, and that makes wrong translations.")
    }),
    def("rescan_key", Page::Keys, "Read again", "Reads the screen again and makes new translations.", Kind::Key, false),
    def("toggle_key", Page::Keys, "Show or hide English", "Hides the English without stopping anything.", Kind::Key, false),
    def("pause_key", Page::Keys, "Pause", "Stops translating and frees the graphics card.", Kind::Key, false),
    def("history_key", Page::Keys, "History", "Opens and closes the list of earlier lines, on the game.", Kind::Key, false),
    def("older_key", Page::Keys, "Scroll to older lines", "Only while the list is open.", Kind::Key, false),
    def("newer_key", Page::Keys, "Scroll to newer lines", "Only while the list is open.", Kind::Key, false),
    def("copy_key", Page::Keys, "Copy the last line", "Copies the last Japanese line and its English.", Kind::Key, false),
    def("swap_key", Page::Keys, "Romaji on or off", "Shows or hides a small line with the romaji (or the Japanese, if you chose that) above the English. In learning mode: changes between romaji and English in menus with space for only one.", Kind::Key, false),
    def("mode_key", Page::Keys, "Switch translator", "Goes from Auto to always lighter to always best quality, for the game you're playing.", Kind::Key, false),
    def("bigger_key", Page::Keys, "Larger text", "", Kind::Key, false),
    def("smaller_key", Page::Keys, "Smaller text", "", Kind::Key, false),
    def("start_paused", Page::General, "Start paused", "YumeMiru opens, but waits until you resume it.", Kind::Toggle, false),
    risky(def("idle_unload_minutes", Page::General, "Free the memory when idle", "Unloads the translator after this long without new text. It comes back by itself. 0 keeps it loaded.", Kind::Number { min: 0, max: 120, step: 1, unit: "min" }, false), |v| {
        (v.as_integer() == Some(0)).then_some("The translator will keep 4 to 7 GB of graphics memory for as long as the game is open.")
    }),
    def("ask_new", Page::General, "Ask about new games", "Asks once whether a game that was just opened should be translated. It goes by the program's folder and never looks at the screen.", Kind::Toggle, false),
    def("double_click", Page::General, "Double click starts a game", "In the library. When it's off, a game starts with its Play button.", Kind::Toggle, false),
    def("japan", Page::General, "Start in Japanese locale", "For older games that show nonsense like ƒQ[ƒ€ instead of Japanese, or don't start. Works when you start the game from the library.", Kind::Toggle, true),
    risky(def("japan_updates", Page::General, "Locale Emulator looks for updates", "Its updater is in runtime\\locale-emulator. When this is off, YumeMiru leaves it out.", Kind::Toggle, true), |v| {
        (v.as_bool() == Some(true)).then_some("Locale Emulator then goes online each time you start a game in Japanese locale. Everything else in YumeMiru stays offline.")
    }),
    def("translate_in_background", Page::General, "Translate behind other windows", "Keeps going while the game is visible but not in front.", Kind::Toggle, true),
    def("incognito", Page::General, "Incognito", "Saves nothing about the game. Switching it on also deletes what was saved since the game was opened. Older files stay.", Kind::Toggle, true),
    def("history", Page::General, "Keep a history", "Saves the lines you've read, for the history page. Only your Windows account can read them.", Kind::Toggle, true),
    def("records", Page::General, "Keep detailed records", "Saves everything the translator was asked and answered on this PC. Only useful for finding out why a translation went wrong.", Kind::Toggle, true),
    risky(def("space_mb", Page::General, "Room for saved files", "The most that history, saved translations and records may take up. 0 means no limit.", Kind::Number { min: 0, max: 5000, step: 50, unit: "MB" }, false), |v| {
        (v.as_integer() == Some(0)).then_some("Saved files can then keep growing until the drive is full. Detailed records grow fastest.")
    }),
    risky(def("when_full", Page::General, "When there's no room left", "A small card asks you when it happens, unless you decide here.", Kind::Choice(&[("ask", "Ask me"), ("oldest", "Delete the oldest"), ("stop", "Save nothing new")]), false), |v| {
        (v.as_str() == Some("oldest")).then_some("The oldest history, saved translations and records will be deleted without asking, with the lines you corrected in them. Files of the game you're playing are never deleted.")
    }),
    def("patience", Page::Advanced, "Wait longer before translating", "For games that show a line bit by bit with pauses. Every line is then translated this much later.", Kind::Number { min: 0, max: 3000, step: 100, unit: "ms" }, true),
    def("ignore", Page::Advanced, "Areas to leave alone", "Parts of the screen that are never translated, like a score or a chat.", Kind::Areas, true),
    risky(def("instruction", Page::Advanced, "Your own instruction", "One sentence in English for the translator, like: The narrator is a girl. It's sent along with every line.", Kind::Text(200), true), |v| {
        v.as_str().filter(|s| !s.trim().is_empty()).map(|_| "The translator can take an instruction the wrong way, and some make every line worse. Look at a few lines after this, and empty it again if they got worse.")
    }),
    risky(def("translator_chip", Page::Advanced, "Where the translator runs", "", CHIPS, false), |v| {
        (v.as_str() != Some("auto")).then_some("On the wrong chip lines take many seconds, or the translator doesn't fit and won't start. If that happens, come back here and press Reset.")
    }),
    risky(def("reader_chip", Page::Advanced, "Where the careful reader runs", "", CHIPS, false), |v| {
        (v.as_str() != Some("auto")).then_some("The translator and the careful reader may not fit on the same chip. If translations stop or get slow, come back here and press Reset.")
    }),
    def("theme", Page::General, "Window colours", "The colours of this window. The game isn't changed by them.", Kind::Theme(&[THEMES[0].0, THEMES[1].0, THEMES[2].0, THEMES[3].0, THEMES[4].0, THEMES[5].0, THEMES[6].0, THEMES[7].0, THEMES[8].0, THEMES[9].0, THEMES[10].0, THEMES[11].0, THEMES[12].0, THEMES[13].0, THEMES[14].0, THEMES[15].0, THEMES[16].0, THEMES[17].0, THEMES[18].0, THEMES[19].0]), false),
    def("accent", Page::General, "Accent colour", "Buttons and switches in this window.", Kind::Theme(&[("theme", "From the window colours"), ("moon", "Moon"), ("sky", "Sky"), ("teal", "Teal"), ("mint", "Mint"), ("orange", "Orange"), ("red", "Red"), ("rose", "Rose"), ("violet", "Violet"), ("grey", "Grey")]), false),
];

pub fn find(key: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.key == key)
}

impl Def {
    /// The value if it makes sense for this setting, moved into range where needed.
    pub fn check(&self, v: &Value) -> Option<Value> {
        match (&self.kind, v) {
            (Kind::Toggle, Value::Boolean(_)) => Some(v.clone()),
            (Kind::Choice(c) | Kind::Theme(c), Value::String(s)) => c.iter().any(|x| x.0 == s).then(|| v.clone()),
            (Kind::Number { min, max, .. }, Value::Integer(n)) => Some(Value::Integer(*n.clamp(min, max))),
            (Kind::Colour, Value::String(s)) => (s == "game" || colour(s).is_some()).then(|| v.clone()),
            (Kind::Areas, Value::String(s)) => Some(areas_text(&areas(s)).into()),
            (Kind::Text(most), Value::String(s)) => {
                Some(s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(*most).collect::<String>().into())
            }
            (Kind::Model, Value::String(s)) => (s.is_empty() || on_a_drive(s) && s.to_lowercase().ends_with(".gguf")).then(|| v.clone()),
            (Kind::Font, Value::String(s)) => (!s.trim().is_empty()).then(|| v.clone()),
            (Kind::Key, Value::String(s)) => (s.is_empty() || key_code(s).is_some()).then(|| v.clone()),
            _ => None,
        }
    }
}

pub fn file(root: &Path) -> PathBuf {
    root.join("data/settings.toml")
}

/// What was in it before a repair.
fn before_repair(root: &Path) -> PathBuf {
    root.join("data/settings.before-repair.toml")
}

/// Everything in the settings file.
#[derive(Clone)]
pub struct Book {
    pub root: PathBuf,
    /// Only what differs from the defaults.
    all: Table,
    per_game: BTreeMap<String, Table>,
    /// The programs that count as games.
    pub games: Vec<String>,
    /// What the files of a game are called, where another one with the same program name was there first.
    called: BTreeMap<String, String>,
    /// Games the player said no to, so they aren't asked about again.
    pub not_games: Vec<String>,
    /// Games behind a PIN. Kept in a file of its own.
    pub private: Private,
    /// Looks the player saved under a name: all settings of the Look page.
    pub looks: BTreeMap<String, Table>,
    /// From the command line, for tests. Never saved.
    pub forced: Table,
    /// What was wrong with the file, in plain words.
    pub notes: Vec<String>,
}

/// Quotes for the settings file.
fn quoted(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            c if c.is_control() => o.push_str(&format!("\\u{:04X}", c as u32)),
            c => o.push(c),
        }
    }
    o + "\""
}

fn written(v: &Value) -> String {
    match v {
        Value::String(s) => quoted(s),
        v => v.as_integer().map(|n| n.to_string()).or(v.as_bool().map(|b| b.to_string())).unwrap_or_default(),
    }
}

/// No settings file is larger than this, in bytes.
pub const LARGEST: u64 = 1 << 20;
/// Every mistake means reading the file once more, so there's an end to it. In a file to import one is too many already.
const MISTAKES: usize = 200;
const MISTAKES_IMPORTED: usize = 20;
/// How often to try where to cut a file with too many mistakes. Each time the file is read again, too.
const CUTS: usize = 100;

/// Where to cut before this line: right there, or before a line above that begins something. In between it would only be the
/// middle of a list or a long text. When there are very many, some further up are left out.
fn cuts(lines: &[&str], at: usize) -> Vec<usize> {
    let begins = |l: &str| l.starts_with('[') || l.contains('=') && !l.starts_with(['"', '\'', '#']);
    let all: Vec<usize> = std::iter::once(at).chain((0..at).rev().filter(|n| begins(lines[*n].trim_start()))).collect();
    let (near, far) = all.split_at(all.len().min(CUTS / 2));
    near.iter().chain(far.iter().step_by(far.len().div_ceil(CUTS / 2).max(1))).copied().collect()
}

/// Read as much as possible: a line with a mistake is left out, and the rest still counts. After too many mistakes only
/// what stands before the last one does. A file to import isn't used at all then.
fn read_what_works(s: &str, imported: bool) -> (Table, Vec<String>) {
    let most = if imported { MISTAKES_IMPORTED } else { MISTAKES };
    let mut lines: Vec<&str> = s.lines().collect();
    let mut notes = Vec::new();
    loop {
        let text = lines.join("\n");
        match text.parse::<Table>() {
            Ok(t) => return (t, notes),
            Err(e) => {
                let at = e.span().map_or(0, |r| text[..r.start.min(text.len())].matches('\n').count()).min(lines.len().saturating_sub(1));
                // The mistake can be noticed only on a later, empty line.
                let Some(at) = (0..=at).rev().find(|&i| !lines[i].trim().is_empty()) else { return (Table::new(), notes) };
                notes.push(format!("couldn't understand \"{}\"", lines[at].trim()));
                if notes.len() >= most {
                    notes.push("there were too many mistakes to read the rest".into());
                    if imported {
                        return (Table::new(), notes);
                    }
                    // It can be in the middle of a list. Then the list goes too.
                    let before = cuts(&lines, at).into_iter().find_map(|n| lines[..n].join("\n").parse().ok());
                    return (before.unwrap_or_default(), notes);
                }
                lines[at] = "";
            }
        }
    }
}

/// Is it a file on a drive of this PC, like D:\Game\game.exe? A file from somebody else could name one on a server, and
/// Windows would ask there for its icon.
fn on_a_drive(p: &str) -> bool {
    matches!(p.as_bytes(), [d, b':', b'\\', ..] if d.is_ascii_alphabetic())
}

impl Book {
    /// What can't be used falls back to its default, and the old file is kept next to the new one. `Err` is for the
    /// player: a file is there but can't be read, and nothing was written.
    pub fn load(root: &Path) -> Result<Book, String> {
        let raw = files::read(&file(root)).map_err(|e| files::held(&file(root), e))?;
        let mut b = Book {
            root: root.into(),
            all: Table::new(),
            per_game: BTreeMap::new(),
            games: vec![],
            called: BTreeMap::new(),
            not_games: vec![],
            looks: BTreeMap::new(),
            private: Private::default(),
            forced: Table::new(),
            notes: vec![],
        };
        b.read_private()?;
        let Some(raw) = raw else {
            let _ = b.save();
            return Ok(b);
        };
        // Some editors save it in the letters of a Japanese Windows.
        let s = files::text(&raw);
        let broken = s.is_none();
        b.read(s.unwrap_or_else(|| String::from_utf8_lossy(&raw).into_owned()).trim_start_matches('\u{feff}'), false);
        if broken {
            b.notes.push("some letters in it can't be read".into());
        }
        if !b.notes.is_empty() {
            let _ = files::write(&before_repair(root), &raw).and_then(|_| b.save());
        }
        Ok(b)
    }

    fn read_private(&mut self) -> Result<(), String> {
        self.private = Private::load(&self.root)?;
        for (code, v) in std::mem::take(&mut self.private.settings) {
            if let Value::Table(v) = v {
                self.per_game.insert(code, Self::checked(v, &mut Vec::new(), true));
            }
        }
        Ok(())
    }

    /// What this program is called here, if it's one of the games: the name of its files. Hidden games have a code name.
    pub fn name(&self, exe: &str) -> Option<String> {
        if let Some(c) = self.private.code_of(exe) {
            return Some(c.into());
        }
        self.games.iter().find(|g| g.eq_ignore_ascii_case(exe)).map(|g| self.file_name(g))
    }

    fn file_name(&self, exe: &str) -> String {
        let own = self.called.iter().find(|c| c.0.eq_ignore_ascii_case(exe));
        own.map_or_else(|| crate::games::file_name(exe), |c| c.1.clone())
    }

    /// Put a game in the library, if it isn't there yet. When another one has the same program name, it gets a name of its
    /// own for its files. Not when that one is gone: then it's the same game in another folder, and goes on with its files.
    pub fn add_game(&mut self, exe: &str) {
        if self.games.iter().any(|g| g.eq_ignore_ascii_case(exe)) {
            return;
        }
        let others: Vec<String> = self.games.iter().filter(|g| Path::new(g).exists()).map(|g| self.file_name(g)).collect();
        self.not_called(exe);
        let name = crate::games::free_name(exe, |n| others.iter().any(|o| o.eq_ignore_ascii_case(n)));
        if name != crate::games::file_name(exe) {
            self.called.insert(exe.into(), name);
        }
        self.games.push(exe.into());
    }

    pub fn drop_game(&mut self, exe: &str) {
        self.games.retain(|g| !g.eq_ignore_ascii_case(exe));
        self.not_called(exe);
    }

    fn not_called(&mut self, exe: &str) {
        self.called.retain(|e, _| !e.eq_ignore_ascii_case(exe));
    }

    /// The name to show for a game's files: the player's own, if there is one.
    pub fn title(&self, name: &str) -> String {
        let own = crate::saved::read_about(&self.root, name).name;
        if !own.is_empty() {
            return own;
        }
        self.private.exe_of(name).map_or(name.into(), crate::games::file_name)
    }

    /// The settings a game has for itself move along when its files get another name.
    pub fn renamed(&mut self, from: &str, to: &str) {
        if let Some(t) = self.per_game.remove(from) {
            self.per_game.insert(to.into(), t);
        }
    }

    /// The file from before a repair has the paths of all games in it. So it goes when one of them is hidden or removed.
    pub fn forget_repair(&self) {
        match std::fs::remove_file(before_repair(&self.root)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => log!("couldn't delete the settings from before the repair: {e}"),
            _ => {}
        }
    }

    pub fn forget_game(&mut self, name: &str) {
        self.per_game.remove(name);
    }

    fn read(&mut self, s: &str, imported: bool) {
        let (mut t, notes) = read_what_works(s, imported);
        // In older files "Auto" is a switch of its own.
        if t.remove("auto_light").is_some_and(|v| v.as_bool() != Some(false)) && t.get("mode").and_then(Value::as_str) == Some("quality") {
            t.remove("mode");
        }
        self.notes = notes;
        for (k, v) in t {
            match (k.as_str(), v) {
                ("games", Value::Array(a)) => self.games = a.into_iter().filter_map(|g| g.as_str().map(str::to_string)).collect(),
                ("not_games", Value::Array(a)) => self.not_games = a.into_iter().filter_map(|g| g.as_str().map(str::to_string)).collect(),
                ("called", Value::Table(t)) => {
                    // They become part of a path.
                    let good = t.into_iter().filter_map(|(exe, n)| Some((exe, n.as_str().filter(|n| crate::share::fits(n))?.to_string())));
                    self.called = good.collect();
                }
                ("per_game", Value::Table(g)) => {
                    for (name, v) in g {
                        let Value::Table(v) = v else { continue };
                        let v = Self::checked(v, &mut self.notes, true);
                        if !v.is_empty() {
                            self.per_game.insert(name, v);
                        }
                    }
                }
                ("looks", Value::Table(g)) => {
                    for (name, v) in g {
                        let Value::Table(v) = v else { continue };
                        let v = Self::checked(v, &mut self.notes, true);
                        self.looks.insert(name, v);
                    }
                }
                (_, v) => self.all.extend(Self::checked(Table::from_iter([(k, v)]), &mut self.notes, false)),
            }
        }
        // Older files have plain F keys, which browsers and games use themselves. Move over unless they were changed.
        let old = [("rescan_key", "F8"), ("toggle_key", "F9"), ("pause_key", "F11"), ("history_key", "F10")];
        if old.iter().all(|(k, v)| self.all.get(*k).and_then(Value::as_str) == Some(v)) {
            old.iter().for_each(|(k, _)| drop(self.all.remove(*k)));
        }
        let d = defaults();
        self.all.retain(|k, v| d.get(k) != Some(v));
    }

    fn checked(t: Table, notes: &mut Vec<String>, one_game: bool) -> Table {
        let mut good = Table::new();
        for (k, v) in t {
            match find(&k).filter(|d| d.per_game || !one_game).map(|d| d.check(&v)) {
                Some(Some(v)) => drop(good.insert(k, v)),
                Some(None) => notes.push(format!("{k} can't be {}", written(&v))),
                None => notes.push(format!("there's no setting called {k}")),
            }
        }
        good
    }

    pub fn save(&self) -> std::io::Result<()> {
        let mut s = String::from("# YumeMiru settings. The easy way to change them is YumeMiru's window: click the moon in the system tray.\n# Restart YumeMiru after editing this file by hand. A mistake in a line only resets that line.\n");
        for d in &DEFS {
            s += &format!("\n# {}. {}\n", d.title, d.help);
            if let Kind::Choice(c) | Kind::Theme(c) = d.kind {
                s += &format!("# One of: {}\n", c.iter().map(|x| x.0).collect::<Vec<_>>().join(", "));
            }
            s += &format!("{} = {}\n", d.key, written(&self.shared(d.key)));
        }
        s += "\n# The library.\ngames = [\n";
        self.games.iter().for_each(|g| s += &format!("    {},\n", quoted(g)));
        s += "]\n\n# Games not to ask about.\nnot_games = [\n";
        self.not_games.iter().for_each(|g| s += &format!("    {},\n", quoted(g)));
        s += "]\n";
        if !self.called.is_empty() {
            s += "\n# What the files of a game are called here, where another one has the same program name.\n[called]\n";
            self.called.iter().for_each(|(g, n)| s += &format!("{} = {}\n", quoted(g), quoted(n)));
        }
        for (g, t) in self.per_game.iter().filter(|g| !g.1.is_empty() && !is_code(g.0)) {
            s += &format!("\n# Only for this game.\n[per_game.{}]\n", quoted(g));
            t.iter().for_each(|(k, v)| s += &format!("{k} = {}\n", written(v)));
        }
        for (n, t) in &self.looks {
            s += &format!("\n# A saved look.\n[looks.{}]\n", quoted(n));
            t.iter().for_each(|(k, v)| s += &format!("{k} = {}\n", written(v)));
        }
        std::fs::create_dir_all(self.root.join("data"))?;
        let own =
            self.per_game.iter().filter(|g| is_code(g.0) && !g.1.is_empty()).map(|(g, t)| (g.clone(), Value::Table(t.clone()))).collect();
        let mut p = self.private.clone();
        p.settings = own;
        p.save(&self.root)?;
        files::write(&file(&self.root), s.as_bytes())
    }

    /// What a settings file would change that the player is otherwise warned about first.
    pub fn risks(&self, s: &str) -> Result<Vec<String>, String> {
        let mut new = self.clone();
        new.take(s)?;
        let games: Vec<Option<&str>> = std::iter::once(None).chain(new.per_game.keys().map(|g| Some(g.as_str()))).collect();
        let why = |d: &Def, g: &Option<&str>| Some(new.value(d.key, *g)).filter(|v| self.value(d.key, *g) != *v).and_then(|v| (d.risk)(&v));
        let mut all: Vec<String> = DEFS
            .iter()
            .filter_map(|d| games.iter().filter(|g| g.is_none() || d.per_game).find_map(|g| why(d, g)).map(|w| format!("{}: {w}", d.title)))
            .collect();
        let room = |b: &Book| Some(b.settings(None).space_mb).filter(|n| *n > 0).unwrap_or(u32::MAX);
        if new.settings(None).when_full == WhenFull::Oldest && room(&new) < room(self) {
            all.push("Room for saved files: There's less room than now, so the oldest files may be deleted straight away.".into());
        }
        Ok(all)
    }

    /// Settings from a file somebody chose. The games in it are added to those that are here.
    pub fn take(&mut self, s: &str) -> Result<(), String> {
        if s.len() as u64 > LARGEST {
            return Err("This file is too large to be a settings file of YumeMiru, so nothing was changed.".into());
        }
        let mut b = Book {
            root: self.root.clone(),
            all: Table::new(),
            per_game: BTreeMap::new(),
            games: vec![],
            called: BTreeMap::new(),
            not_games: vec![],
            looks: BTreeMap::new(),
            private: self.private.clone(),
            forced: Table::new(),
            notes: vec![],
        };
        b.read(s.trim_start_matches('\u{feff}'), true);
        if !b.notes.is_empty() {
            return Err(format!(
                "This doesn't look like a settings file of YumeMiru, so nothing was changed.\n\n{}",
                b.notes.iter().take(4).cloned().collect::<Vec<_>>().join("\n")
            ));
        }
        for v in [&mut b.games, &mut b.not_games] {
            v.retain(|g| on_a_drive(g));
        }
        b.per_game.retain(|g, _| !is_code(g));
        b.per_game.extend(self.per_game.iter().filter(|g| is_code(g.0)).map(|(g, t)| (g.clone(), t.clone())));
        let add = |to: &mut Vec<String>, from: &[String], not: &[String]| {
            for g in from {
                if !to.iter().chain(not).any(|x| x.eq_ignore_ascii_case(g)) {
                    to.push(g.clone());
                }
            }
        };
        let hidden: Vec<String> = self.private.games.iter().map(|h| h.exe.clone()).collect();
        b.games.retain(|g| !hidden.iter().any(|h| h.eq_ignore_ascii_case(g)));
        // What the files of the games here are called stays. New ones may keep the names from the file, if they're free.
        let (new, named) = (std::mem::replace(&mut b.games, self.games.clone()), std::mem::replace(&mut b.called, self.called.clone()));
        for g in new {
            let name = named.iter().find(|n| n.0.eq_ignore_ascii_case(&g)).map(|n| n.1);
            let known = b.games.iter().any(|x| x.eq_ignore_ascii_case(&g));
            match name.filter(|n| !b.games.iter().any(|x| b.file_name(x).eq_ignore_ascii_case(n))) {
                _ if known => {}
                Some(n) => {
                    b.called.insert(g.clone(), n.clone());
                    b.games.push(g);
                }
                None => b.add_game(&g),
            }
        }
        let games = b.games.clone();
        add(&mut b.not_games, &self.not_games, &games);
        *self = b;
        Ok(())
    }

    /// The value for all games.
    fn shared(&self, key: &str) -> Value {
        self.all.get(key).cloned().unwrap_or_else(|| defaults()[key].clone())
    }

    pub fn value(&self, key: &str, game: Option<&str>) -> Value {
        let own = game.and_then(|g| self.per_game.get(g)).and_then(|t| t.get(key));
        self.forced.get(key).or(own).cloned().unwrap_or_else(|| self.shared(key))
    }

    /// Has it been changed, for all games or for this one? Then it can be reset.
    pub fn changed(&self, key: &str, game: Option<&str>) -> bool {
        match game {
            Some(g) => self.per_game.get(g).is_some_and(|t| t.contains_key(key)),
            None => self.all.contains_key(key),
        }
    }

    pub fn set(&mut self, key: &str, game: Option<&str>, v: Value) {
        let Some(v) = find(key).and_then(|d| d.check(&v)) else { return };
        self.forced.remove(key);
        match game {
            // Kept even when it's the same as for all games right now: that may change later.
            Some(g) => drop(self.per_game.entry(g.into()).or_default().insert(key.into(), v)),
            None if key == "mode" => {
                // A choice for all games also holds for those Auto had put aside.
                self.per_game.values_mut().for_each(|t| {
                    if t.get("mode").and_then(Value::as_str) == Some(AUTO_LIGHT.0) {
                        t.remove("mode");
                    }
                });
                self.all.insert(key.into(), v);
                self.all.retain(|k, v| defaults().get(k) != Some(v));
            }
            None if defaults().get(key) == Some(&v) => drop(self.all.remove(key)),
            None => drop(self.all.insert(key.into(), v)),
        }
    }

    pub fn reset(&mut self, key: &str, game: Option<&str>) {
        match game {
            Some(g) => {
                if let Some(t) = self.per_game.get_mut(g) {
                    t.remove(key);
                }
                self.per_game.retain(|_, t| !t.is_empty());
            }
            None => drop(self.all.remove(key)),
        }
    }

    /// The look as it is now, for everything or for this game.
    fn look(&self, game: Option<&str>) -> Table {
        DEFS.iter().filter(|d| d.page == Page::Look).map(|d| (d.key.to_string(), self.value(d.key, game))).collect()
    }

    /// Every look there is to choose from: the ones that come with the app, then the player's own.
    pub fn all_looks(&self) -> Vec<(String, bool)> {
        LOOKS.iter().map(|l| (l.0.to_string(), false)).chain(self.looks.keys().map(|n| (n.clone(), true))).collect()
    }

    fn look_called(&self, name: &str) -> Option<Table> {
        self.looks.get(name).cloned().or_else(|| LOOKS.iter().find(|l| l.0 == name).and_then(|l| l.1.parse().ok()))
    }

    pub fn save_look(&mut self, name: &str, game: Option<&str>) {
        let d = defaults();
        let t = self.look(game).into_iter().filter(|(k, v)| d.get(k) != Some(v)).collect();
        self.looks.insert(name.into(), t);
    }

    /// Settings a look doesn't mention go back to normal.
    pub fn use_look(&mut self, name: &str, game: Option<&str>) {
        let Some(t) = self.look_called(name) else { return };
        for d in DEFS.iter().filter(|d| d.page == Page::Look) {
            let v = t.get(d.key).cloned().unwrap_or_else(|| defaults()[d.key].clone());
            if self.value(d.key, game) != v {
                self.set(d.key, game, v);
            }
        }
    }

    /// The name of the look that's in use, if it's one of them.
    pub fn look_now(&self, game: Option<&str>) -> Option<String> {
        let (now, d) = (self.look(game), defaults());
        let same = |n: &str| self.look_called(n).is_some_and(|t| now.iter().all(|(k, v)| t.get(k).unwrap_or(&d[k]) == v));
        // The player's own come first, in case two are alike.
        self.all_looks().into_iter().rev().map(|l| l.0).find(|n| same(n))
    }

    /// Is this game translated, or only kept in the library?
    pub fn translated(&self, game: &str) -> bool {
        self.value("translate", Some(game)).as_bool() != Some(false)
    }

    /// How many settings are different for this game.
    pub fn own(&self, game: &str) -> usize {
        self.per_game.get(game).map_or(0, |t| t.iter().filter(|(k, v)| *k != "translate" && v.as_str() != Some(AUTO_LIGHT.0)).count())
    }

    /// Everything as it applies to this game.
    pub fn settings(&self, game: Option<&str>) -> Settings {
        let t: Table = DEFS.iter().map(|d| (d.key.to_string(), self.value(d.key, game))).collect();
        Value::Table(t).try_into().unwrap_or_default()
    }
}

/// Looks that come with the app. What they don't mention is as it always is.
const LOOKS: [(&str, &str); 5] = [
    ("Normal", ""),
    ("Dark box", "look = \"box\""),
    ("Subtitles", "align = \"centre\"\ntext_colour = \"#ffffff\"\noutline_colour = \"#000000\"\noutline = 150\nshadow = 60"),
    ("Yellow subtitles", "align = \"centre\"\ntext_colour = \"#ffe14d\"\noutline_colour = \"#000000\"\noutline = 150\nshadow = 60"),
    ("Paper", "look = \"box\"\ntext_colour = \"#3a2e26\"\noutline_colour = \"#f6eedd\"\nbox_colour = \"#f6eedd\"\nbox_opacity = 95\nfont = \"Georgia\"\nweight = \"normal\""),
];

pub fn defaults() -> Table {
    Table::try_from(Settings::default()).unwrap_or_default()
}

const KEYS: [(&str, u32); 24] = [
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Plus", 0xBB),
    ("Comma", 0xBC),
    ("Minus", 0xBD),
    ("Period", 0xBE),
    ("Num0", 0x60),
    ("Num1", 0x61),
    ("Num2", 0x62),
    ("Num3", 0x63),
    ("Num4", 0x64),
    ("Num5", 0x65),
    ("Num6", 0x66),
    ("Num7", 0x67),
    ("Num8", 0x68),
    ("Num9", 0x69),
];

/// "Alt+1" to the numbers Windows uses: which of Alt (1), Ctrl (2) and Shift (4) are held, and the key.
pub fn key_code(name: &str) -> Option<(u32, u32)> {
    let up = name.to_ascii_uppercase().replace(' ', "");
    let mut parts: Vec<&str> = up.split('+').collect();
    let key = parts.pop()?;
    let mut held = 0;
    for p in parts {
        held |= match p {
            "ALT" => 1,
            "CTRL" | "CONTROL" => 2,
            "SHIFT" => 4,
            _ => return None,
        };
    }
    let code = match key {
        "PGUP" => 0x21,
        "PGDN" => 0x22,
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => k.as_bytes()[0] as u32,
        k => match KEYS.iter().find(|x| x.0.eq_ignore_ascii_case(k)) {
            Some(x) => x.1,
            None => 0x6F + k.strip_prefix('F')?.parse::<u32>().ok().filter(|n| (1..=12).contains(n))?,
        },
    };
    Some((held, code))
}

/// The other way around, for a key the player pressed. `None` for keys that can't be used.
pub fn key_name(held: u32, code: u32) -> Option<String> {
    let key = match code {
        0x30..=0x39 | 0x41..=0x5A => (code as u8 as char).to_string(),
        0x70..=0x7B => format!("F{}", code - 0x6F),
        c => KEYS.iter().find(|x| x.1 == c)?.0.to_string(),
    };
    let mut s = String::new();
    for (bit, n) in [(2, "Ctrl+"), (1, "Alt+"), (4, "Shift+")] {
        if held & bit != 0 {
            s += n;
        }
    }
    Some(s + &key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_with_the_same_program_name_keep_apart() {
        let d = files::Temp::new("same-name");
        let exe = |folder: &str| {
            let p = d.join(folder).join("RealLive.exe");
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
            p.display().to_string()
        };
        let (snow, rain, fog) = (exe("Snow"), exe("Rain"), exe("Fog"));
        let mut b = book("");
        b.root = d.to_path_buf();
        b.add_game(&snow);
        b.add_game(&rain);
        b.add_game(&rain.to_uppercase());
        let names = |b: &Book, all: &[&String]| all.iter().map(|g| b.name(g).unwrap_or_default()).collect::<Vec<_>>();
        assert_eq!((names(&b, &[&snow, &rain]), b.games.len()), (vec!["RealLive".to_string(), "Rain - RealLive".into()], 2));
        // It stays that way: after a restart, and when the first one is removed.
        b.save().unwrap();
        let mut b = Book::load(&d).unwrap();
        assert!(b.notes.is_empty());
        b.drop_game(&snow);
        assert_eq!(names(&b, &[&snow, &rain]), ["", "Rain - RealLive"]);
        // The same game in another folder: the old one is gone.
        std::fs::remove_file(&rain).unwrap();
        b.drop_game(&rain);
        b.add_game(&snow);
        std::fs::remove_file(&snow).unwrap();
        b.add_game(&fog);
        assert_eq!(names(&b, &[&snow, &fog]), ["RealLive", "RealLive"]);
        // Settings from elsewhere change no names here, and can't lead out of the folder.
        let from = format!(
            "games = [{0}, {1}, {2}]\n[called]\n{0} = \"x\"\n{1} = \"RealLive\"\n{2} = \"..\\\\y\"\n",
            quoted(&fog),
            quoted(&exe("Rain")),
            quoted("D:\\Hail\\RealLive.exe")
        );
        b.take(&from).unwrap();
        assert_eq!(names(&b, &[&fog, &rain, &"D:\\Hail\\RealLive.exe".to_string()]), ["RealLive", "Rain - RealLive", "Hail - RealLive"]);
    }

    fn book(s: &str) -> Book {
        let mut b = Book {
            root: PathBuf::new(),
            all: Table::new(),
            per_game: BTreeMap::new(),
            games: vec![],
            called: BTreeMap::new(),
            not_games: vec![],
            looks: BTreeMap::new(),
            private: Private::default(),
            forced: Table::new(),
            notes: vec![],
        };
        b.read(s, false);
        b
    }

    #[test]
    fn reads_key_names() {
        assert_eq!(key_code("Alt+1"), Some((1, 0x31)));
        assert_eq!(key_code("ctrl + shift + r"), Some((6, 0x52)));
        assert_eq!(key_code("F8"), Some((0, 0x77)));
        assert_eq!(key_code("Alt+PageUp"), Some((1, 0x21)));
        assert_eq!(key_code("Banana"), None);
        assert_eq!(key_code("F13"), None);
        for n in ["Alt+1", "Ctrl+Alt+Shift+F12", "Num5", "Ctrl+Plus", "Alt+PageDown"] {
            let (h, c) = key_code(n).unwrap();
            assert_eq!(key_name(h, c).as_deref(), Some(n));
        }
    }

    #[test]
    fn every_setting_is_listed_once_with_a_default_that_fits() {
        let d = defaults();
        assert_eq!(d.len(), DEFS.len());
        for x in &DEFS {
            assert_eq!(x.check(&d[x.key]).as_ref(), Some(&d[x.key]), "{}", x.key);
            assert!((x.risk)(&d[x.key]).is_none(), "{} warns about its own default", x.key);
        }
    }

    #[test]
    fn looks_can_be_saved_and_used() {
        for (n, t) in LOOKS {
            let mut notes = vec![];
            let t: Table = t.parse().unwrap();
            assert_eq!(Book::checked(t.clone(), &mut notes, true), t, "{n}: {notes:?}");
        }
        let mut b = book("text_size = 120\n");
        assert_eq!(b.look_now(None), None);
        b.set("italic", Some("a"), true.into());
        b.save_look("mine", Some("a"));
        b.use_look("Paper", None);
        assert_eq!((b.settings(None).text_size, b.settings(None).box_opacity, b.look_now(None).as_deref()), (100, 95, Some("Paper")));
        b.use_look("mine", None);
        assert_eq!((b.settings(None).text_size, b.settings(None).italic, b.settings(None).look), (120, true, Look::Natural));
        assert_eq!(b.look_now(None).as_deref(), Some("mine"));
        b.use_look("Normal", None);
        assert_eq!(b.settings(None), Settings::default());
    }

    #[test]
    fn settings_can_come_from_a_file() {
        let mut b = book("text_size = 120\ngames = ['D:\\a.exe', '\\\\mine\\a.exe']\n[per_game.hidden-00000001]\ntext_size = 90\n");
        assert!(b.take("<html>nonsense").is_err());
        assert_eq!(b.settings(None).text_size, 120);
        b.take("italic = true\nignore = \"0,0,100,1000; 5,5,5,5\"\ngames = ['D:\\b.exe']\n").unwrap();
        let s = b.settings(None);
        assert_eq!((s.text_size, s.italic, s.ignore.as_str()), (100, true, "0,0,100,1000"));
        assert_eq!(b.games, ["D:\\a.exe", "\\\\mine\\a.exe", "D:\\b.exe"], "what the player added stays");
        assert_eq!(b.settings(Some("hidden-00000001")).text_size, 90);
    }

    #[test]
    fn a_settings_file_doesnt_get_around_the_warnings() {
        let b = book("japan_updates = true\n[per_game.a]\ntext_size = 200\n");
        let risks = |s: &str| b.risks(s).unwrap().iter().map(|r| r.split_once(':').unwrap().0.to_string()).collect::<Vec<_>>();
        assert!(risks("italic = true\njapan_updates = true\n[per_game.a]\ntext_size = 200\n").is_empty());
        assert_eq!(risks("[per_game.b]\njapan_updates = false\ntext_size = 200\n"), ["Text size"]);
        assert_eq!(risks("when_full = 'oldest'\nspace_mb = 50"), ["When there's no room left", "Room for saved files"]);
        assert!(b.risks("<html>").is_err());
        assert!(b.settings(None).japan_updates);
    }

    #[test]
    fn a_settings_file_in_the_letters_of_a_japanese_windows_is_read() {
        let d = files::Temp::new("sjis-settings");
        let (start, end) = (b"games = ['D:\\".as_slice(), b"\\a.exe']\n".as_slice());
        // \u{5922}, once in Shift-JIS and once broken off.
        std::fs::write(file(&d), [start, &[0x96, 0xb2], end].concat()).unwrap();
        let b = Book::load(&d).unwrap();
        assert_eq!((b.games, b.notes.len()), (vec!["D:\\夢\\a.exe".to_string()], 0));
        let raw = [start, "夢".as_bytes(), &[0xe5, 0xa4], end].concat();
        std::fs::write(file(&d), &raw).unwrap();
        assert_eq!(Book::load(&d).unwrap().notes.len(), 1);
        assert_eq!(std::fs::read(before_repair(&d)).unwrap(), raw);
    }

    #[test]
    fn a_file_from_somebody_else_cant_name_a_server() {
        let mut b = book("");
        let bad =
            r"'\\server\a.exe', '//server/a.exe', '\\?\UNC\server\a.exe', '\\.\x', 'a.exe', '\a.exe', 'D:a.exe', 'http://server/a.exe', ''";
        b.take(&format!(
            r"games = [{bad}, 'D:\夢\a.exe']
not_games = ['e:\b.exe', {bad}]"
        ))
        .unwrap();
        assert_eq!((b.games, b.not_games), (vec![r"D:\夢\a.exe".to_string()], vec![r"e:\b.exe".to_string()]));
    }

    #[test]
    fn a_mistake_only_resets_its_own_line() {
        let b =
            book("mode = \"game-first\"\nlook = box\"\ntext_size = 9000\nfont = 12\nbananas = 3\n\ngames = [\n    \"D:\\\\a.exe\",\n]\n");
        let s = b.settings(None);
        assert_eq!((s.mode, s.look, s.text_size, s.font.as_str()), (Mode::GameFirst, Look::Natural, 250, "Segoe UI Semibold"));
        assert_eq!(b.games, ["D:\\a.exe"]);
        assert_eq!(b.notes.len(), 3, "{:?}", b.notes);
        // An unfinished list at the end of the file.
        assert_eq!(book("text_size = 120\ngames = [\n").settings(None).text_size, 120);
    }

    #[test]
    fn a_wrong_file_is_refused_without_reading_all_of_it() {
        let mut b = book("text_size = 120\n");
        let wrong = "no settings here\n".repeat(20_000);
        let (t, notes) = read_what_works(&wrong, true);
        assert_eq!((t.len(), notes.len()), (0, MISTAKES_IMPORTED + 1));
        assert!(b.take(&wrong).unwrap_err().contains("nothing was changed"));
        assert!(b.take(&"#".repeat(LARGEST as usize + 1)).unwrap_err().contains("too large"));
        assert_eq!(b.settings(None).text_size, 120);
    }

    #[test]
    fn a_broken_list_goes_and_what_stands_before_it_stays() {
        // Long, and it never ends.
        let list = "text_size = 120\nitalic = true\ngames = [\n".to_string() + &"    'D:\\a=b.exe',\n".repeat(400);
        let broken = list.clone() + &"oh no\n".repeat(MISTAKES + 100);
        let (t, notes) = read_what_works(&broken, false);
        assert_eq!((t.len(), notes.len()), (2, MISTAKES + 1));
        assert!(read_what_works(&broken, true).0.is_empty());
        // Right there, and before each of the three settings.
        let lines: Vec<&str> = broken.lines().collect();
        assert_eq!(cuts(&lines, 500), [500, 2, 1, 0]);
        // A text that never ends, with many settings behind it.
        let many: Vec<&str> = std::iter::repeat_n("italic = true", 5000).collect();
        let c = cuts(&many, 4999);
        assert!(c.len() <= CUTS && c.is_sorted_by(|a, b| a > b) && c[..50] == *(4950..5000).rev().collect::<Vec<_>>());
        assert!(*c.last().unwrap() < 200);
        let text = format!("text_size = 120\nfont = '''Arial\n{}", "italic = true\n".repeat(60));
        assert_eq!(read_what_works(&text, false).0.get("text_size"), Some(&Value::Integer(120)));
    }

    #[test]
    fn a_very_broken_file_keeps_what_stands_before() {
        let d = std::env::temp_dir().join(format!("yumemiru-broken-{}", std::process::id()));
        std::fs::create_dir_all(d.join("data")).unwrap();
        let s = format!("text_size = 120\n{}italic = true\n{}", "oh no\n".repeat(30), "oh no\n".repeat(5000));
        std::fs::write(file(&d), &s).unwrap();
        let b = Book::load(&d).unwrap();
        assert_eq!((b.settings(None).text_size, b.settings(None).italic, b.notes.len()), (120, true, MISTAKES + 1));
        assert_eq!(std::fs::read_to_string(d.join("data/settings.before-repair.toml")).unwrap(), s);
        assert!(Book::load(&d).unwrap().notes.is_empty());
        // It would still tell of a game that was hidden or removed.
        b.forget_repair();
        assert!(!before_repair(&d).exists() && file(&d).exists());
        b.forget_repair();
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_game_can_differ_and_go_back() {
        let mut b = book("text_size = 120\n[per_game.\"My Game\"]\nmode = \"game-first\"\ntoggle_key = \"F2\"\n");
        assert_eq!(b.notes.len(), 1, "keys are the same for every game: {:?}", b.notes);
        let s = b.settings(Some("My Game"));
        assert_eq!((s.mode, s.text_size), (Mode::GameFirst, 120));
        assert_eq!(b.settings(Some("other")).mode, Mode::Auto);
        b.reset("mode", Some("My Game"));
        assert_eq!((b.settings(Some("My Game")).mode, b.own("My Game")), (Mode::Auto, 0));
        b.reset("text_size", None);
        assert_eq!(b.settings(None), Settings::default());
    }

    #[test]
    fn auto_stays_auto_until_somebody_chooses() {
        let m = |b: &Book, g| (b.settings(Some(g)).mode, b.settings(Some(g)).runs());
        // An older file, where everything is written down.
        assert_eq!(m(&book("mode = \"quality\"\nauto_light = true\n"), "a").0, Mode::Auto);
        assert_eq!(m(&book("mode = \"quality\"\nauto_light = false\n"), "a").0, Mode::Quality);
        let mut b = book("mode = \"game-first\"\nauto_light = true\n");
        assert_eq!((m(&b, "a").0, b.notes.len()), (Mode::GameFirst, 0));
        b.set("mode", None, "auto".into());
        b.set("mode", Some("heavy"), AUTO_LIGHT.0.into());
        b.set("mode", Some("own"), "game-first".into());
        assert_eq!((m(&b, "heavy"), b.own("heavy")), ((Mode::AutoLight, Mode::GameFirst), 0));
        b.set("mode", None, "quality".into());
        assert_eq!((m(&b, "heavy").1, m(&b, "own").1), (Mode::Quality, Mode::GameFirst));
    }

    #[test]
    fn what_is_saved_reads_back_the_same() {
        let d = std::env::temp_dir().join(format!("yumemiru-settings-{}", std::process::id()));
        let mut b = Book::load(&d).unwrap();
        b.games = vec!["D:\\夢 \"見る\"\\game.exe".into()];
        b.set("font", None, "Comic Sans MS".into());
        b.set("mode", Some("夢.game"), "game-first".into());
        b.save_look("夢 \"1\"", None);
        b.save().unwrap();
        let c = Book::load(&d).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
        assert!(c.notes.is_empty(), "{:?}", c.notes);
        assert_eq!(c.looks, b.looks);
        assert_eq!((&c.games, c.settings(Some("夢.game"))), (&b.games, b.settings(Some("夢.game"))));
    }

    #[test]
    fn settings_that_another_program_holds_are_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("yumemiru-settings-held-{}", std::process::id()));
        let mut b = Book::load(&d).unwrap();
        b.games = vec!["D:\\a.exe".into()];
        b.save().unwrap();
        let h = std::fs::OpenOptions::new().read(true).share_mode(0).open(file(&d)).unwrap();
        assert!(Book::load(&d).err().unwrap().contains("settings.toml"));
        drop(h);
        assert_eq!(Book::load(&d).unwrap().games, ["D:\\a.exe"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
