//! Starts, warms up and stops the llama.cpp engines. If the app closes or crashes, Windows stops them too.

use crate::{local, log};
use serde_json::{json, Value};
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::*;
use yumemiru_core::picture::Picture;
use yumemiru_core::prompt::{Ask, Style};
use yumemiru_reader::StrongReader;

type Error = Box<dyn std::error::Error + Send + Sync>;
const SERVER: &str = "runtime/llama-vulkan/llama-server.exe";
const NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL: u32 = 0x0000_4000;

/// Which graphics chip to use.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Chip {
    /// The dedicated graphics card.
    Main,
    /// The one built into the processor.
    Side,
    /// None: the processor does the work itself.
    Processor,
}

/// A graphics chip, as the engine sees it.
#[derive(Clone, Debug, PartialEq)]
struct Card {
    /// The engine's name for it, like "Vulkan0".
    id: String,
    name: String,
    /// Part of the processor, sharing the PC's normal memory.
    built_in: bool,
    /// In MiB.
    memory: u32,
}

pub struct Chips {
    cards: Vec<Card>,
    /// For tests: where the translator and the careful reader go, instead of the usual place.
    pub forced: (Option<Chip>, Option<Chip>),
}

/// Which chips the player wants for the translator and the careful reader. `None` is the usual place.
pub type Wanted = (Option<Chip>, Option<Chip>);

pub fn wanted(s: &crate::settings::Settings) -> Wanted {
    let one = |c: &str| match c {
        "main" => Some(Chip::Main),
        "side" => Some(Chip::Side),
        "processor" => Some(Chip::Processor),
        _ => None,
    };
    (one(&s.translator_chip), one(&s.reader_chip))
}

/// A card needs this much memory in MiB for the larger translator. Cards sold with 8 GB show a little less.
const ROOM_FOR_BEST: u32 = 7400;
/// And this much for the lighter one, which takes about 4900, so that a game still fits next to it.
const ROOM_FOR_LIGHT: u32 = 5500;
/// A chip in the processor may take at most half of the PC's own memory, and with 8 GB that's too little for it.
const ROOM_BUILT_IN: u32 = 4900;
/// And this much for a translator, the careful reader and a game. On a card with 8 GB that has to hold all of them, a line
/// takes up to 20 seconds.
const ROOM_FOR_BOTH: u32 = 10_000;

/// The chips in what the engine prints about itself:
/// `ggml_vulkan: 0 = Some Card (its driver) | uma: 0 | ...` and `Vulkan0: Some Card (8192 MiB, 7000 MiB free)`.
fn cards(text: &str) -> Vec<Card> {
    let shares = |n: &str| {
        let line = text.lines().find_map(|l| l.split_once("ggml_vulkan: ")?.1.strip_prefix(&format!("{n} = ")));
        line.map(|l| l.contains("| uma: 1"))
    };
    text.lines()
        .filter_map(|l| {
            let (id, rest) = l.trim().split_once(": ")?;
            let n = id.strip_prefix("Vulkan").filter(|n| n.parse::<u8>().is_ok())?;
            let (name, memory) = rest.rsplit_once(" (")?;
            let memory = memory.split(' ').next()?.parse().ok()?;
            Some(Card { id: id.into(), name: name.trim().into(), built_in: shares(n).unwrap_or(false), memory })
        })
        .collect()
}

impl Chips {
    /// Asks the engine, which takes a moment. No chips at all is an answer too: then everything runs on the processor.
    pub fn find(root: &Path, job: &Job) -> Result<Chips, Error> {
        let text = told(&root.join(SERVER), &["-v", "--list-devices"], job, Duration::from_secs(20))?;
        let args: Vec<String> = std::env::args().collect();
        let forced = |n: &str| {
            args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).map(|v| match v.as_str() {
                "main" => Chip::Main,
                "side" => Chip::Side,
                _ => Chip::Processor,
            })
        };
        let mut cards = cards(&text);
        // `--only-chip Radeon` acts as if this PC had no other chip, and `--only-chip none` as if it had none at all.
        if let Some(only) = args.iter().position(|a| a == "--only-chip").and_then(|i| args.get(i + 1)) {
            cards.retain(|c| c.name.contains(only.as_str()));
        }
        for c in &cards {
            log!("graphics chip {}: {}, {} MiB{}", c.id, c.name, c.memory, if c.built_in { ", built in" } else { "" });
        }
        Ok(Chips { cards, forced: (forced("--translator-chip"), forced("--reader-chip")) })
    }

    /// As long as the engine hasn't been asked.
    pub fn unknown() -> Chips {
        Chips { cards: vec![], forced: (None, None) }
    }

    /// On a PC with one chip, both are the same.
    fn card(&self, c: Chip) -> Option<&Card> {
        let own = |c: &&Card| !c.built_in;
        let main = self.cards.iter().filter(own).max_by_key(|c| c.memory);
        let side = self.cards.iter().find(|c| c.built_in);
        match c {
            Chip::Main => main.or(side),
            Chip::Side => side.or(main),
            Chip::Processor => None,
        }
    }

    /// The engine's name for it. With "none" it works on the processor.
    fn name(&self, c: Chip) -> &str {
        self.card(c).map_or("none", |c| &c.id)
    }

    /// For a model of the player's own: every graphics card there is, since it may be too large for one.
    fn all_for(&self, c: Chip) -> String {
        let cards: Vec<&str> = self.cards.iter().filter(|x| !x.built_in).map(|x| &x.id[..]).collect();
        if c == Chip::Main && !cards.is_empty() {
            cards.join(",")
        } else {
            self.name(c).into()
        }
    }

    /// Do both of these mean the same place on this PC?
    pub fn same(&self, a: Chip, b: Chip) -> bool {
        self.name(a) == self.name(b)
    }

    fn title(&self, c: Chip) -> String {
        // The Advanced page puts "on the" before it.
        let name = self.card(c).map_or("processor", |c| &c.name);
        name.split(" (").next().unwrap_or_default().trim().to_string()
    }

    /// There's a card that can hold the larger translator.
    pub fn fit_for_best(&self) -> bool {
        self.card(Chip::Main).is_some_and(|c| !c.built_in && c.memory >= ROOM_FOR_BEST)
    }

    /// Where a translator goes that was meant for this chip. A card that's too small for either of them leaves it to the
    /// chip in the processor, or else to the processor itself.
    pub fn with_room(&self, c: Chip) -> Chip {
        let fits = |c: &Chip| self.card(*c).is_some_and(|c| c.memory >= if c.built_in { ROOM_BUILT_IN } else { ROOM_FOR_LIGHT });
        [c, Chip::Side].into_iter().find(fits).unwrap_or(Chip::Processor)
    }

    /// There's one card for everything, and it can't hold both engines.
    pub fn tight(&self) -> bool {
        self.cards.iter().all(|c| !c.built_in) && self.card(Chip::Main).is_some_and(|c| c.memory < ROOM_FOR_BOTH)
    }

    /// Whether each one is built in, and its memory.
    #[cfg(test)]
    pub fn made_up(all: &[(bool, u32)]) -> Chips {
        let card = |(n, &(built_in, memory)): (usize, &(bool, u32))| Card { id: n.to_string(), name: String::new(), built_in, memory };
        Chips { cards: all.iter().enumerate().map(card).collect(), forced: (None, None) }
    }

    /// Neither a card nor a built-in chip can hold a translator.
    pub fn none(&self) -> bool {
        self.with_room(Chip::Main) == Chip::Processor
    }
}

/// What a program says, if it ends well and in time.
fn told(program: &Path, args: &[&str], job: &Job, limit: Duration) -> Result<String, Error> {
    let mut c = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(NO_WINDOW)
        .spawn()?;
    job.hold(&mut c)?;
    fn all(from: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = from.map(|mut f| f.read_to_end(&mut b));
            b
        })
    }
    let (out, err) = (all(c.stdout.take()), all(c.stderr.take()));
    let t = Instant::now();
    let end = loop {
        match c.try_wait()? {
            Some(s) => break s,
            None if t.elapsed() > limit => {
                let _ = c.kill();
                let _ = c.wait();
                return Err("the engine didn't answer in time".into());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    if !end.success() {
        return Err(format!("the engine stopped with an error ({end})").into());
    }
    let text = |b: std::thread::JoinHandle<Vec<u8>>| String::from_utf8_lossy(&b.join().unwrap_or_default()).into_owned();
    Ok(text(out) + "\n" + &text(err))
}

/// How much of a model goes on the graphics card, and how many threads help. Ours goes there whole. The engine finds out how
/// much fits of any other one, and the processor does the rest. Those also shouldn't think aloud before they answer.
/// `alone` is for ours when the processor does all of the translating.
fn effort(own: bool, alone: bool) -> Vec<String> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(4, 16).to_string();
    if own {
        ["-ngl", "auto", "--fit", "on", "--reasoning-budget", "0", "-t", &cores].map(String::from).into()
    } else {
        ["-ngl", "99", "-t", if alone { &cores } else { "4" }].map(String::from).into()
    }
}

/// How the engine is started, all but where its output goes.
fn server(root: &Path, chip: &str, model: &Path, own: bool, alone: bool, context: u32, port: u16, key: &str) -> Result<Command, Error> {
    // It starts in its own folder, so a path that's only right in this one's would lead nowhere.
    let program = std::path::absolute(root.join(SERVER))?;
    let mut c = Command::new(&program);
    c.arg("-m")
        .arg(std::path::absolute(model)?)
        .args(["--device", chip, "-c", &context.to_string(), "-np", "1"])
        .args(effort(own, alone))
        .args(["--host", "127.0.0.1", "--port", &port.to_string(), "--offline", "--no-ui", "--cache-ram", "0", "--load-mode", "dio"])
        // Every program can read the command line of another one, so the key isn't in it.
        .env("LLAMA_API_KEY", key)
        // Without this, part of the model ends up outside the graphics card when a game is running, even with room
        // to spare, and writes only 8 tokens a second instead of 27.
        .env("GGML_VK_DISABLE_HOST_VISIBLE_VIDMEM", "1")
        .current_dir(program.parent().unwrap_or(root));
    Ok(c)
}

/// The careful reader, once it's loaded. It's swapped when the mode changes.
pub type Careful = std::sync::Arc<std::sync::RwLock<Option<std::sync::Arc<Engine>>>>;

/// Everything in the job stops when the app does.
pub struct Job(HANDLE);
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    pub fn new() -> windows::core::Result<Job> {
        unsafe {
            let j = CreateJobObjectW(None, None)?;
            let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(j, JobObjectExtendedLimitInformation, &i as *const _ as _, size_of_val(&i) as u32)?;
            Ok(Job(j))
        }
    }

    /// Stop everything in it now.
    pub fn end(&self) {
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }

    /// A program that can't be held would go on when the app is gone, so it's ended.
    fn hold(&self, c: &mut Child) -> Result<(), Error> {
        let r = unsafe { AssignProcessToJobObject(self.0, HANDLE(c.as_raw_handle())) };
        if r.is_err() {
            let _ = c.kill();
            let _ = c.wait();
        }
        Ok(r?)
    }
}

/// Is it no use to wait any longer? A large model on a slow disk takes minutes, and meanwhile the engine says so.
fn hopeless(since_start: Duration, since_answer: Duration) -> bool {
    since_answer > Duration::from_secs(180) || since_start > Duration::from_secs(15 * 60)
}

/// What the translator said.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    /// It came to an end by itself. Otherwise it ran into the limit, and the rest is missing.
    pub whole: bool,
}

/// An answer that comes in piece by piece.
#[derive(Default)]
struct Coming {
    text: String,
    /// Why it ended, once it has.
    end: Option<String>,
    problem: Option<String>,
}

impl Coming {
    /// Take in a line of what the engine sends. Says whether there's more text now.
    fn take(&mut self, line: &str) -> bool {
        // An error can also come in the middle of an answer.
        let said = line.strip_prefix("data: ").or(line.strip_prefix("error: ")).unwrap_or(line);
        let v: Value = serde_json::from_str(said).unwrap_or_default();
        if !v["error"].is_null() {
            self.problem = Some(said.to_string());
        }
        let c = &v["choices"][0];
        if let Some(why) = c["finish_reason"].as_str() {
            self.end = Some(why.into());
        }
        let new = c["delta"]["content"].as_str().unwrap_or_default();
        self.text.push_str(new);
        !new.is_empty()
    }

    fn done(self, status: u16) -> Result<Answer, Error> {
        match self {
            Coming { problem: Some(p), .. } => Err(format!("engine answered {status}: {p}").into()),
            Coming { end: Some(why), text, .. } if status == 200 => Ok(Answer { text, whole: why == "stop" }),
            _ if status == 200 => Err("the engine stopped in the middle of an answer".into()),
            _ => Err(format!("engine answered {status}").into()),
        }
    }
}

pub struct Engine {
    child: std::sync::Mutex<Child>,
    port: u16,
    key: String,
    /// How long it may be silent. The processor alone needs a while before the first word.
    patience: Duration,
}

impl Engine {
    /// `go_on` is asked while the model loads. When it says no, that's an error like any other.
    pub fn start(
        root: &Path,
        job: &Job,
        chips: &Chips,
        chip: Chip,
        model: &Path,
        own: bool,
        context: u32,
        extra: &[&str],
        log: &str,
        go_on: &dyn Fn() -> bool,
    ) -> Result<Engine, Error> {
        if !model.exists() {
            return Err(format!("{} isn't there.", model.display()).into());
        }
        let port = local::free_port()?;
        // Only this app knows the key, so nothing else on the PC (like a web page) can use the engine.
        let key: String = crate::vault::random_bytes::<16>().iter().map(|b| format!("{b:02x}")).collect();
        std::fs::create_dir_all(root.join("data"))?;
        let out = std::fs::File::create(root.join("data").join(log))?;
        let device = if own { chips.all_for(chip) } else { chips.name(chip).into() };
        let translator = log.contains("translate");
        let alone = translator && device == "none";
        let mut child = server(root, &device, model, own, alone, context, port, &key)?
            .args(extra)
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(out)
            .creation_flags(NO_WINDOW | BELOW_NORMAL)
            .spawn()?;
        job.hold(&mut child)?;
        crate::meters::ENGINES.lock().unwrap().push(crate::meters::Running { pid: child.id(), translator, chip: chips.title(chip) });
        let e = Engine { child: child.into(), port, key, patience: Duration::from_secs(if alone { 300 } else { 60 }) };
        let t = Instant::now();
        let mut answered = t;
        loop {
            // It answers this one without the key, which nobody else may get.
            match local::ask(e.port, "", "GET", "/health", "", Duration::from_secs(3), |_| true) {
                Ok(200) if local::owner(e.port) == Some(e.child.lock().unwrap().id()) => return Ok(e),
                Ok(200) => return Err("another program took its place".into()),
                // It's still loading.
                Ok(503) => answered = Instant::now(),
                _ => {}
            }
            if let Some(s) = e.child.lock().unwrap().try_wait()? {
                return Err(format!("the engine stopped while starting ({s}). See data\\{log}").into());
            }
            if !go_on() {
                return Err("it isn't needed any more".into());
            }
            if hopeless(t.elapsed(), answered.elapsed()) {
                return Err("the engine took too long to start".into());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    pub fn alive(&self) -> bool {
        matches!(self.child.lock().unwrap().try_wait(), Ok(None))
    }

    /// Ask for a translation. `part` gets the text so far as it grows. Return `false` from it to give up.
    pub fn translate(&self, a: &Ask, mut part: impl FnMut(&str) -> bool) -> Result<Option<Answer>, Error> {
        let m: Vec<Value> = a.messages.iter().map(|(r, c)| json!({"role": r, "content": c})).collect();
        let b = json!({"messages": m, "temperature": a.temperature, "repeat_penalty": a.repeat_penalty, "top_k": 40, "top_p": 0.95, "min_p": 0.05,
            "max_tokens": a.max_tokens, "ignore_eos": a.ignore_end, "stream": true, "cache_prompt": true});
        let (mut coming, mut stopped) = (Coming::default(), false);
        let s = local::ask(self.port, &self.key, "POST", "/v1/chat/completions", &b.to_string(), self.patience, |l| {
            stopped = coming.take(l) && !part(&coming.text);
            !stopped
        })?;
        if stopped {
            return Ok(None);
        }
        coming.done(s).map(Some)
    }

    /// The first use compiles graphics programs, which is slow. Do it before it's needed. True when writing goes so slowly
    /// that a game must be keeping the graphics card busy.
    pub fn warm_up(&self, style: Style) -> Result<bool, Error> {
        let c: Vec<(String, String)> = (0..6)
            .map(|_| ("今日はいい天気だね。散歩にでも行こうか。".to_string(), "Nice weather today. Want to go for a walk?".to_string()))
            .collect();
        for ask in [style.prose("「こんにちは」", &c, &[], "", ""), style.labels(&["はじめから".into(), "つづきから".into()], &[])]
        {
            // From the first word on, so that the compiling doesn't count.
            let mut first = None;
            let quick = |s: &str| crate::scene::slowness(first.get_or_insert_with(Instant::now).elapsed().as_secs_f32(), s.len()) == 0;
            if self.translate(&ask, quick)?.is_none() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let mut c = self.child.lock().unwrap();
        let _ = c.kill();
        let _ = c.wait();
        crate::meters::ENGINES.lock().unwrap().retain(|e| e.pid != c.id());
    }
}

impl StrongReader for Engine {
    fn read(&self, p: &Picture) -> Option<String> {
        let url = format!("data:image/bmp;base64,{}", local::base64(&p.to_bmp()));
        // A line is short. A block of columns can be a whole paragraph.
        let most = if p.h * 3 > p.w { 256 } else { 96 };
        let b = json!({"temperature": 0, "max_tokens": most, "messages": [{"role": "user", "content": [{"type": "image_url", "image_url": {"url": url}}, {"type": "text", "text": "OCR:"}]}]});
        let mut all = String::new();
        local::ask(self.port, &self.key, "POST", "/v1/chat/completions", &b.to_string(), Duration::from_secs(40), |l| {
            all.push_str(l);
            true
        })
        .ok()?;
        let v: Value = serde_json::from_str(&all).ok()?;
        let t = v["choices"][0]["message"]["content"].as_str()?.trim().to_string();
        (!t.is_empty()).then_some(t)
    }
}

pub fn strong_reader_files(root: &Path) -> (PathBuf, String) {
    let d = root.join("runtime/ocr/paddle-vl-manga");
    // The engine starts in another folder.
    let d = std::path::absolute(&d).unwrap_or(d);
    (d.join("PaddleOCR-VL-manga-Q4_K_M.gguf"), d.join("mmproj-Q8_0.gguf").display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "0.1 D ggml_vulkan: Found 2 Vulkan devices:
0.2 D ggml_vulkan: 0 = AMD Radeon(TM) Graphics (AMD proprietary driver) | uma: 1 | fp16: 1
0.3 D ggml_vulkan: 1 = NVIDIA GeForce RTX 4070 (NVIDIA) | uma: 0 | fp16: 1
Available devices:
  Vulkan0: AMD Radeon(TM) Graphics (8083 MiB, 7679 MiB free)
  Vulkan1: NVIDIA GeForce RTX 4070 (12282 MiB, 11000 MiB free)
";

    #[test]
    fn only_an_answer_that_came_to_its_end_counts() {
        let come = |lines: &[&str]| {
            let mut c = Coming::default();
            lines.iter().for_each(|l| {
                c.take(l);
            });
            c
        };
        const WORD: &str = r#"data: {"choices":[{"finish_reason":null,"delta":{"content":"Good"}}]}"#;
        const STOP: &str = r#"data: {"choices":[{"finish_reason":"stop","delta":{}}]}"#;
        const LIMIT: &str = r#"data: {"choices":[{"finish_reason":"length","delta":{}}]}"#;
        let good = |whole| Answer { text: "Good".into(), whole };
        assert_eq!(come(&[WORD, "", STOP, "data: [DONE]"]).done(200).unwrap(), good(true));
        assert_eq!(come(&[WORD, LIMIT]).done(200).unwrap(), good(false));
        assert!(come(&[WORD]).done(200).is_err());
        for e in ["data: ", "error: ", ""] {
            assert!(come(&[WORD, &format!(r#"{e}{{"error":{{"code":500}}}}"#), STOP]).done(200).is_err());
        }
        assert!(come(&[r#"{"error":{"code":401}}"#]).done(401).unwrap_err().to_string().contains("401"));
        assert!(come(&[]).done(503).is_err());
    }

    fn chips(text: &str) -> Chips {
        Chips { cards: cards(text), forced: (None, None) }
    }

    #[test]
    fn the_key_of_the_engine_is_not_on_its_command_line() {
        let c = server(Path::new("here"), "Vulkan1", Path::new("here/a.gguf"), false, false, 2048, 1234, "secret").unwrap();
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy()).collect();
        assert!(!args.iter().any(|a| a.contains("secret") || a.contains("api-key")), "{args:?}");
        let env: Vec<_> = c.get_envs().filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?))).collect();
        assert_eq!(env, [("GGML_VK_DISABLE_HOST_VISIBLE_VIDMEM", "1"), ("LLAMA_API_KEY", "secret")]);
        // It runs in its own folder, so all paths have to be whole.
        let own = c.get_current_dir().unwrap();
        assert!(own.is_absolute() && Path::new(c.get_program()).parent() == Some(own));
        assert!(Path::new(&*args[1]).is_absolute() && args[1].ends_with("a.gguf"));
        let (model, eye) = strong_reader_files(Path::new("here"));
        assert!(model.is_absolute() && Path::new(&eye).is_absolute());
    }

    #[test]
    fn the_card_is_the_main_chip_and_the_built_in_one_the_side() {
        let c = chips(TWO);
        assert_eq!((c.name(Chip::Main), c.name(Chip::Side)), ("Vulkan1", "Vulkan0"));
        assert_eq!(c.title(Chip::Side), "AMD Radeon(TM) Graphics");
        assert!(c.fit_for_best());
    }

    fn windows(program: &str) -> PathBuf {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join(program)
    }

    #[test]
    fn only_a_program_that_ends_well_and_in_time_has_told_something() {
        let job = Job::new().unwrap();
        let ask = |a: &str| told(&windows("cmd.exe"), &["/d", "/c", a], &job, Duration::from_secs(5));
        assert!(ask("echo one& echo two>&2").unwrap().split_whitespace().eq(["one", "two"]));
        assert_eq!(ask("exit 0").unwrap().trim(), "");
        assert!(ask("echo one& exit 3").is_err());
        assert!(told(&windows("no-such-program.exe"), &[], &job, Duration::from_secs(5)).is_err());
        let t = Instant::now();
        assert!(told(&windows("ping.exe"), &["-n", "30", "127.0.0.1"], &job, Duration::from_millis(300)).is_err());
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_program_that_cant_be_held_is_ended() {
        let mut c = Command::new(windows("ping.exe"))
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        assert!(Job(HANDLE::default()).hold(&mut c).is_err());
        assert!(c.try_wait().unwrap().is_some());
    }

    #[test]
    fn everything_in_a_job_can_be_stopped_at_once() {
        let job = Job::new().unwrap();
        let mut c = Command::new(windows("ping.exe"))
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        job.hold(&mut c).unwrap();
        assert!(c.try_wait().unwrap().is_none());
        job.end();
        // Ping itself would end with 0.
        assert_eq!(c.wait().unwrap().code(), Some(1));
    }

    #[test]
    fn a_slow_disk_gets_time_but_silence_doesnt() {
        let m = |n: u64| Duration::from_secs(n * 60);
        assert!(!hopeless(m(14), m(0)) && !hopeless(m(2), m(2)));
        assert!(hopeless(m(4), m(4)) && hopeless(m(16), m(0)));
    }

    #[test]
    fn one_chip_does_both_and_none_is_the_processor() {
        let card = chips("  Vulkan0: NVIDIA GeForce GTX 1060 (6144 MiB, 5000 MiB free)");
        assert_eq!((card.name(Chip::Main), card.name(Chip::Side), card.fit_for_best()), ("Vulkan0", "Vulkan0", false));
        // It has the memory, but it's the PC's own and slow.
        let built_in = chips(
            "ggml_vulkan: 0 = Intel(R) Arc(TM) Graphics (Intel) | uma: 1 |\nVulkan0: Intel(R) Arc(TM) Graphics (16000 MiB, 15000 MiB free)",
        );
        assert_eq!((built_in.name(Chip::Main), built_in.fit_for_best()), ("Vulkan0", false));
        let nothing = chips("Available devices:\n");
        assert_eq!((nothing.name(Chip::Main), nothing.none(), nothing.fit_for_best()), ("none", true, false));
        assert_eq!(nothing.title(Chip::Main), "processor");
    }
}
