//! Reads a game's own files for the story in them, so that the next lines can be translated before they're on the screen.
//! Only reads, only where the player asked for it, and never next to an anti-cheat or in a game that's played online.

use std::path::{Path, PathBuf};
use std::time::Instant;
use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use yumemiru_core::script::Script;

/// Pictures, sound, video, fonts and programs. The text is never in these.
const MEDIA: [&str; 34] = [
    "png", "jpg", "jpeg", "bmp", "webp", "tga", "dds", "psd", "ogg", "wav", "mp3", "m4a", "opus", "flac", "aac", "bank", "wem", "bnk",
    "mp4", "webm", "avi", "wmv", "mpg", "ogv", "ttf", "otf", "ttc", "dll", "exe", "pdb", "ress", "resource", "log", "sav",
];
/// No script is larger than this, and nobody wants to wait for more in all.
const LARGEST: u64 = 100 << 20;
const MOST: u64 = 600 << 20;
/// Fewer sentences than this are menus and messages, not a story.
const STORY: usize = 400;

/// Engines that often keep the story where it can be read. A star stands for the program's own name.
const OPEN: [&str; 14] = [
    "RPG_RT.ldb",
    "Data/Map001.rxdata",
    "Data/Map001.rvdata",
    "Data/Map001.rvdata2",
    "Data/BasicData/Game.dat",
    "data/startup.tjs",
    "0.txt",
    "www/js/rpg_core.js",
    "js/rpg_core.js",
    "js/rmmz_core.js",
    "www/js/rmmz_core.js",
    "*_Data",
    "data/scenario",
    "resources/app/data/scenario",
];
/// Add-ons of RPG Maker games with one of these in their name are for playing with others, or watch over the game.
const TOGETHER: [&str; 7] = ["mmo", "multiplayer", "online", "socket.io", "anticheat", "anti-cheat", "netplay"];
/// The same for Unity, which lists the parts a game is made of. "multiplayer" says nothing there: every new project has one.
const TOGETHER_UNITY: [&str; 5] = ["photon", "\"mirror.dll", "netcode", "fishnet", "anticheat"];

/// The files of this game are left alone: it has an anti-cheat, or is played with other people.
pub fn barred(exe: &str) -> bool {
    let p = Path::new(exe);
    let d = p.parent().unwrap_or(Path::new(""));
    let data = format!("{}_Data", p.file_stem().unwrap_or_default().to_string_lossy());
    // Older ones have no list, but the parts themselves.
    let parts = std::fs::read_dir(d.join(&data).join("Managed")).into_iter().flatten().flatten().any(|f| {
        let n = format!("\"{}", f.file_name().to_string_lossy().to_ascii_lowercase());
        TOGETHER_UNITY.iter().any(|w| n.contains(w))
    });
    let lists = |f: &str, words: &[&str]| {
        std::fs::read(d.join(f)).is_ok_and(|b| {
            let s = String::from_utf8_lossy(&b).to_ascii_lowercase();
            words.iter().any(|w| s.contains(w))
        })
    };
    crate::offer::guarded(exe)
        || lists("www/js/plugins.js", &TOGETHER)
        || lists("js/plugins.js", &TOGETHER)
        || parts
        || lists(&format!("{data}/ScriptingAssemblies.json"), &TOGETHER_UNITY)
}

/// Worth asking the player about. Goes by the names of files, and doesn't open them.
pub fn promising(exe: &str) -> bool {
    let p = Path::new(exe);
    let (Some(d), Some(stem)) = (p.parent(), p.file_stem()) else { return false };
    OPEN.iter().any(|f| d.join(f.replace('*', &stem.to_string_lossy())).exists()) && !barred(exe)
}

fn files(d: &Path, deep: usize, out: &mut Vec<(PathBuf, u64)>) {
    let mut v: Vec<_> = std::fs::read_dir(d).into_iter().flatten().flatten().collect();
    v.sort_by_key(|e| e.file_name());
    for e in v {
        // A link could lead anywhere.
        let Ok(t) = e.file_type() else { continue };
        let p = e.path();
        if t.is_dir() && deep > 0 && out.len() < 50_000 {
            files(&p, deep - 1, out);
        } else if t.is_file() && !p.extension().is_some_and(|x| MEDIA.contains(&&x.to_string_lossy().to_ascii_lowercase()[..])) {
            out.push((p, e.metadata().map_or(0, |m| m.len())));
        }
    }
}

/// Shift-JIS, as older games have it. Between two control characters at a time: in files that aren't only text, one odd byte
/// would otherwise shift everything behind it.
fn from_shift_jis(b: &[u8]) -> String {
    let mut out = String::new();
    let mut wide = Vec::new();
    for part in b.split(|b| *b < 0x20 && *b != b'\t').filter(|p| p.len() >= 4 && p.windows(2).any(kana_jis)) {
        wide.resize(part.len(), 0);
        let n = unsafe { MultiByteToWideChar(932, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), part, Some(&mut wide)) };
        out += &String::from_utf16_lossy(&wide[..n.max(0) as usize]);
        out.push('\n');
    }
    out
}

/// Two bytes that are kana in Shift-JIS.
fn kana_jis(w: &[u8]) -> bool {
    w[0] == 0x82 && (0x9F..=0xF1).contains(&w[1]) || w[0] == 0x83 && (0x40..=0x96).contains(&w[1])
}

/// What's in a file as UTF-8, whichever way its Japanese is written.
fn as_utf8(b: Vec<u8>) -> Vec<u8> {
    let wide = |big: bool| {
        let v: Vec<u16> =
            b.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        String::from_utf16_lossy(&v).into_bytes()
    };
    match b.get(..2) {
        Some([0xFF, 0xFE]) => return wide(false),
        Some([0xFE, 0xFF]) => return wide(true),
        _ => {}
    }
    // Each of the three looks a little like the others, but there's far more of the right one. Packed data and pictures have
    // some of the last two by chance: 3 in 1000.
    let enough = |n: usize| n > 20 && n * 50 > b.len();
    let utf8 = b.windows(3).filter(|w| w[0] == 0xE3 && (0x81..=0x83).contains(&w[1]) && w[2] & 0xC0 == 0x80).count();
    let jis = b.windows(2).filter(|w| kana_jis(w)).count();
    let utf16 = b.chunks_exact(2).filter(|c| c[1] == 0x30 && (0x41..=0x96).contains(&c[0])).count();
    if enough(utf16) && utf16 > 4 * utf8.max(jis) {
        wide(false)
    } else if enough(jis) && jis > 4 * utf8 {
        from_shift_jis(&b).into_bytes()
    } else {
        b
    }
}

/// The story in the files of a game, if they can be read.
pub fn read(folder: &Path) -> Option<Script> {
    let (t, mut v, mut left, mut s) = (Instant::now(), Vec::new(), MOST, Script::default());
    files(folder, 8, &mut v);
    for (p, n) in v.iter().filter(|f| f.1 > 0 && f.1 <= LARGEST) {
        if *n > left {
            continue;
        }
        left -= n;
        if let Ok(b) = std::fs::read(p) {
            s.add(&as_utf8(b));
        }
    }
    crate::log!(
        "looked for the story in {} files, {} MB, {:.1}s: {} sentences",
        v.len(),
        (MOST - left) >> 20,
        t.elapsed().as_secs_f32(),
        s.len()
    );
    (s.len() >= STORY).then_some(s)
}

/// Read them without holding anything up. The story is only taken if this game is still the one being played.
pub fn begin(sh: std::sync::Arc<crate::scene::Shared>, game: String, exe: String) {
    std::thread::spawn(move || {
        let s = if barred(&exe) { None } else { Path::new(&exe).parent().and_then(read) };
        let mut now = sh.script.lock().unwrap();
        if now.0.as_ref() != Some(&game) {
            return;
        }
        let found = s.is_some();
        now.1 = s.map(std::sync::Arc::new);
        drop(now);
        sh.flash(if found { "Reading ahead: on" } else { "This game's story can't be read ahead" });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes of a line in Shift-JIS: これは夜の話です。
    const JIS: [u8; 18] = [0x82, 0xB1, 0x82, 0xEA, 0x82, 0xCD, 0x96, 0xE9, 0x82, 0xCC, 0x98, 0x62, 0x82, 0xC5, 0x82, 0xB7, 0x81, 0x42];

    #[test]
    fn older_ways_to_write_japanese() {
        let line = "これは夜の話です。";
        let has = |b: Vec<u8>| String::from_utf8_lossy(&as_utf8(b)).matches(line).count();
        assert_eq!(has([&JIS[..], b"\r\n"].concat().repeat(9)), 9);
        // Between other bytes, with one in front that swallows a letter if nothing stops it.
        assert_eq!(has([&[0x95, 0x00, 0x12, 0x2E][..], &JIS[..], &[0x01, 0xFF, 0x8A]].concat().repeat(9)), 9);
        let wide =
            |b: bool| line.repeat(9).encode_utf16().flat_map(|u| if b { u.to_be_bytes() } else { u.to_le_bytes() }).collect::<Vec<u8>>();
        assert_eq!(
            (has([&[0xFF, 0xFE][..], &wide(false)].concat()), has([&[0xFE, 0xFF][..], &wide(true)].concat()), has(wide(false))),
            (9, 9, 9)
        );
        // Noise stays as it is.
        let mut n = 7u32;
        let noise: Vec<u8> = (0..200_000)
            .map(|_| {
                n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (n >> 24) as u8
            })
            .collect();
        assert!(noise.windows(2).filter(|w| kana_jis(w)).count() > 100 && as_utf8(noise.clone()) == noise);
        let plain = line.repeat(9).into_bytes();
        assert_eq!(as_utf8(plain.clone()), plain);
    }

    /// `YUMEMIRU_STORY=<folder> cargo test --release story_in -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn story_in_a_folder() {
        for d in std::env::var("YUMEMIRU_STORY").unwrap().split('|') {
            let t = Instant::now();
            println!("{:?} sentences, {:.2} s, {d}", read(Path::new(d)).map(|s| s.len()), t.elapsed().as_secs_f32());
        }
    }

    #[test]
    fn only_games_played_alone() {
        let d = std::env::temp_dir().join(format!("yumemiru-ahead-{}", std::process::id()));
        let game = |n: &str, plugins: &str| {
            let js = d.join(n).join("www/js");
            std::fs::create_dir_all(&js).unwrap();
            std::fs::write(js.join("rpg_core.js"), "").unwrap();
            std::fs::write(js.join("plugins.js"), plugins).unwrap();
            d.join(n).join("Game.exe").to_string_lossy().into_owned()
        };
        let (alone, together, watched) =
            (game("a", r#"[{"name":"YEP_CoreEngine"}]"#), game("b", r#"[{"name":"Alpha_MMO"}]"#), game("c", ""));
        std::fs::create_dir_all(d.join("c/EasyAntiCheat")).unwrap();
        assert!(promising(&alone) && !promising(&together) && !promising(&watched));
        let unity = |n: &str, parts: &str| {
            std::fs::create_dir_all(d.join(n).join("Game_Data")).unwrap();
            std::fs::write(d.join(n).join("Game_Data/ScriptingAssemblies.json"), parts).unwrap();
            d.join(n).join("Game.exe").to_string_lossy().into_owned()
        };
        assert!(promising(&unity("d", r#"{"names":["Assembly-CSharp.dll","Unity.Multiplayer.Center.Common.dll"]}"#)));
        assert!(!promising(&unity("e", r#"{"names":["Assembly-CSharp.dll","PhotonRealtime.dll"]}"#)));
        let old = unity("f", "");
        assert!(promising(&old));
        std::fs::create_dir_all(d.join("f/Game_Data/Managed")).unwrap();
        std::fs::write(d.join("f/Game_Data/Managed/Mirror.dll"), "").unwrap();
        assert!(!promising(&old));
        // Enough lines for a story, and none from a picture.
        let story: String = (0..500).map(|i| format!("これは物語の{i}番目の文です。\n")).collect();
        std::fs::write(d.join("a/www/Map001.json"), &story).unwrap();
        std::fs::write(d.join("b/face.png"), &story).unwrap();
        assert!(read(&d.join("a")).is_some_and(|s| s.len() == 500) && read(&d.join("b")).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }
}
