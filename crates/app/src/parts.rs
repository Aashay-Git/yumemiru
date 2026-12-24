//! The files that YumeMiru needs besides itself. `setup/parts.json` lists them, for the setup and for this program, which
//! only looks whether they're there.

use crate::settings::Settings;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::core::{w, HSTRING};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};

#[derive(Deserialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Use {
    All,
    Best,
    Light,
}

#[derive(Deserialize)]
struct Part {
    id: String,
    #[serde(default)]
    file: String,
    /// For a part that comes as an archive: the files in it that YumeMiru can't do without.
    #[serde(default)]
    needs: Vec<String>,
    size: u64,
    #[serde(rename = "for")]
    used: Use,
}

fn list() -> &'static [Part] {
    static LIST: OnceLock<Vec<Part>> = OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(include_str!("../../../setup/parts.json")).expect("parts.json is checked by a test"))
}

const MODELS: &str = "models";
/// The engine and the quick readers are built with it. Most PCs have it from some other program.
const RUNTIME: &str = "Visual C++ Runtime from Microsoft, version 14.40 or newer (a part of Windows)";
/// Starts the setup, which fetches what's missing.
pub const SETUP: &str = "Setup.cmd";

/// A file by this name in the folder or in one of its folders, down to the third.
fn below(folder: &Path, name: &str, deep: u32) -> Option<PathBuf> {
    let here = folder.join(name);
    if here.is_file() {
        return Some(here);
    }
    let inside = std::fs::read_dir(folder).ok().filter(|_| deep > 0)?;
    inside.flatten().filter(|e| e.path().is_dir()).find_map(|e| below(&e.path(), name, deep - 1))
}

fn find(root: &Path, p: &Part) -> Option<PathBuf> {
    match p.file.strip_prefix("models/") {
        Some(name) => below(&root.join(MODELS), name, 3),
        None => Some(root.join(&p.file)).filter(|f| f.is_file()),
    }
}

/// A download that was cut off is as bad as none.
fn whole(f: &Path, p: &Part) -> bool {
    f.metadata().is_ok_and(|m| m.len() >= p.size)
}

/// The first two numbers of a program file's version.
fn version(f: &Path) -> Option<(u32, u32)> {
    let mut b = [0u32; 1024];
    let (mut at, mut size) = (std::ptr::null_mut(), 0);
    unsafe {
        GetFileVersionInfoW(&HSTRING::from(f), None, size_of_val(&b) as u32, b.as_mut_ptr() as _).ok()?;
        if !VerQueryValueW(b.as_ptr() as _, w!("\\"), &mut at, &mut size).as_bool() || at.is_null() {
            return None;
        }
        let v = (*(at as *const VS_FIXEDFILEINFO)).dwFileVersionMS;
        Some((v >> 16, v & 0xffff))
    }
}

fn runtime_there() -> bool {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32");
    ["msvcp140.dll", "vcruntime140_1.dll"].iter().all(|f| version(&system.join(f)).is_some_and(|v| v >= (14, 40)))
}

/// Which of the two translators are there, and where.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Translators {
    pub best: Option<PathBuf>,
    pub light: Option<PathBuf>,
}

impl Translators {
    /// What to say when the translator that this choice of the setting "mode" asks for isn't there.
    pub fn lacks(&self, mode: &str) -> Option<&'static str> {
        match mode {
            "game-first" if self.light.is_none() && self.best.is_some() => {
                Some("The lighter translator isn't there, so the other one is used. Setup.cmd fetches it.")
            }
            "quality" if self.best.is_none() && self.light.is_some() => {
                Some("The best translator isn't there, so the lighter one is used. Setup.cmd fetches it.")
            }
            _ => None,
        }
    }
}

pub fn translators(root: &Path) -> Translators {
    let one = |u: Use| list().iter().find(|p| p.used == u).and_then(|p| find(root, p).filter(|f| whole(f, p)));
    Translators { best: one(Use::Best), light: one(Use::Light) }
}

/// The model that the player chose instead of the best translator, as long as its file is there.
pub fn own_model(set: &Settings) -> Option<PathBuf> {
    Some(PathBuf::from(&set.own_model)).filter(|f| f.is_file())
}

/// The engine's files, by size and time, so that new ones are noticed. `None` when one is missing.
pub fn engine(root: &Path) -> Option<Vec<(u64, std::time::SystemTime)>> {
    let needs = &list().iter().find(|p| p.id == "engine")?.needs;
    needs.iter().map(|n| root.join(n).metadata().ok().filter(|m| m.is_file()).and_then(|m| Some((m.len(), m.modified().ok()?)))).collect()
}

/// Files that aren't there, or only in part, as they'd be named in the folder.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Missing {
    /// Nothing can be translated without these.
    pub needed: Vec<String>,
    /// Without these it works, but reads hard letters less well.
    pub helpful: Vec<String>,
}

impl Missing {
    pub fn nothing(&self) -> bool {
        self.needed.is_empty() && self.helpful.is_empty()
    }
}

/// With a model of the player's own, none of ours is needed.
pub fn missing(root: &Path, own: bool) -> Missing {
    let mut m = Missing::default();
    let shown = |s: &str| s.replace('/', "\\");
    for p in list().iter().filter(|p| p.used == Use::All) {
        let to = if p.id.starts_with("careful") { &mut m.helpful } else { &mut m.needed };
        let gone: Vec<_> = p.needs.iter().filter(|n| !root.join(n).is_file()).map(|n| shown(n)).collect();
        // When none of them is there, one name says enough.
        let most = if gone.len() == p.needs.len() { 1 } else { gone.len() };
        to.extend(gone.into_iter().take(most));
        if !p.file.is_empty() {
            match find(root, p) {
                None => to.push(shown(&p.file)),
                Some(f) if !whole(&f, p) => to.push(format!("{} (not complete)", shown(&p.file))),
                _ => {}
            }
        }
    }
    if !runtime_there() {
        m.needed.insert(0, RUNTIME.into());
    }
    if !own && translators(root) == Translators::default() {
        let names: Vec<String> = list().iter().filter(|p| p.used != Use::All).map(|p| shown(&p.file)).collect();
        m.needed.push(names.join(" or "));
    }
    m
}

/// Files with the names of the engine's, which do nothing.
#[cfg(test)]
pub fn pretend_engine(root: &Path) {
    for n in &list().iter().find(|p| p.id == "engine").unwrap().needs {
        std::fs::create_dir_all(root.join(n).parent().unwrap()).unwrap();
        std::fs::write(root.join(n), "nothing").unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, name: &str, size: u64) {
        let f = root.join(name);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        // Only as long as the real one: Windows doesn't write out the empty part.
        std::fs::File::create(f).unwrap().set_len(size).unwrap();
    }

    #[test]
    fn missing_and_half_files_are_named() {
        let dir = std::env::temp_dir().join(format!("yumemiru-parts-{}", std::process::id()));
        assert!(missing(&dir, false).needed.iter().any(|n| n == "runtime\\llama-vulkan\\llama-server.exe"));
        for p in list().iter().filter(|p| p.used == Use::All) {
            p.needs.iter().for_each(|n| put(&dir, n, 1));
            if !p.file.is_empty() {
                put(&dir, &p.file, 1);
            }
        }
        let m = missing(&dir, false);
        assert!(m.needed.contains(&"runtime\\ocr\\ppocr\\inference.onnx (not complete)".to_string()), "{m:?}");
        assert!(m.needed.last().unwrap().contains(" or "));
        assert_eq!(m.helpful.len(), 2);
        assert_eq!(missing(&dir, true).needed, m.needed[..m.needed.len() - 1]);
        assert_eq!(translators(&dir), Translators::default());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_engine_that_arrives_or_changes_is_noticed() {
        let dir = std::env::temp_dir().join(format!("yumemiru-engine-{}", std::process::id()));
        assert_eq!(engine(&dir), None);
        let needs = &list().iter().find(|p| p.id == "engine").unwrap().needs;
        needs[1..].iter().for_each(|n| put(&dir, n, 5));
        assert_eq!(engine(&dir), None);
        let engines = |m: Missing| m.needed.into_iter().filter(|n| n.contains("llama-vulkan")).collect::<Vec<_>>();
        assert_eq!(engines(missing(&dir, true)), ["runtime\\llama-vulkan\\llama-server.exe"]);
        put(&dir, &needs[0], 5);
        let half = engine(&dir);
        assert!(half.is_some() && half == engine(&dir));
        put(&dir, "runtime/llama-vulkan/ggml-vulkan.dll", 9);
        assert_ne!(engine(&dir), half);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_version_of_a_file_is_read() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        assert!(version(&system.join("kernel32.dll")).is_some_and(|v| v.0 >= 6));
        assert_eq!(version(&system.join("no-such-file.dll")), None);
    }

    #[test]
    fn a_chosen_translator_that_isnt_there_is_named() {
        let have = |best: bool, light: bool| Translators { best: best.then(PathBuf::new), light: light.then(PathBuf::new) };
        assert!(have(true, false).lacks("game-first").unwrap().starts_with("The lighter translator isn't there"));
        assert!(have(false, true).lacks("quality").unwrap().starts_with("The best translator isn't there"));
        assert_eq!((have(true, false).lacks("quality"), have(true, false).lacks("auto")), (None, None));
        // With none at all, the Library page says what's missing.
        assert_eq!((have(true, true).lacks("game-first"), have(false, false).lacks("game-first")), (None, None));
    }

    #[test]
    fn a_translator_may_lie_in_a_folder_of_its_own() {
        let dir = std::env::temp_dir().join(format!("yumemiru-models-{}", std::process::id()));
        put(&dir, "models/a/b/Some-Model.gguf", 10);
        assert_eq!(below(&dir.join(MODELS), "Some-Model.gguf", 3), Some(dir.join("models/a/b/Some-Model.gguf")));
        assert_eq!(below(&dir.join(MODELS), "Other.gguf", 3), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
