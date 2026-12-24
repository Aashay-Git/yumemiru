//! The picture and the full name of a game, for the Games page. Steam keeps the covers of installed games on the PC, so
//! nothing has to be looked up online. Other games get a cover made from the icon of their program, or a picture the player chose.

use crate::{files, hidden, log, saved, vault};
use std::io::{Error, ErrorKind, Result as Done};
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use yumemiru_core::picture::Picture;

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Cover(PathBuf),
    /// No cover: made from the icon of this program.
    Icon(String),
}

fn steam_folder() -> Option<PathBuf> {
    let mut b = [0u16; 1024];
    let mut n = size_of_val(&b) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Valve\\Steam"),
            w!("SteamPath"),
            RRF_RT_REG_SZ,
            None,
            Some(b.as_mut_ptr() as _),
            Some(&mut n),
        )
    }
    .ok()
    .ok()?;
    let end = b.iter().position(|c| *c == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&b[..end])))
}

/// `"key"   "value"` in Steam's own files.
fn field<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.lines().find_map(|l| {
        let mut p = l.split('"');
        (p.nth(1)?.eq_ignore_ascii_case(key)).then(|| p.nth(1)).flatten()
    })
}

/// The number and name of an installed Steam game.
fn steam_game(exe: &str) -> Option<(String, String)> {
    let parts: Vec<_> = Path::new(exe).components().collect();
    let at = parts
        .windows(2)
        .position(|p| p[0].as_os_str().eq_ignore_ascii_case("steamapps") && p[1].as_os_str().eq_ignore_ascii_case("common"))?;
    let folder = parts.get(at + 2)?.as_os_str();
    let apps: PathBuf = parts[..=at].iter().collect();
    for f in std::fs::read_dir(apps).ok()?.flatten() {
        let n = f.file_name().to_string_lossy().to_string();
        if !n.starts_with("appmanifest_") {
            continue;
        }
        let Ok(s) = std::fs::read_to_string(f.path()) else { continue };
        if field(&s, "installdir").is_some_and(|d| folder.eq_ignore_ascii_case(d)) {
            return Some((field(&s, "appid")?.into(), field(&s, "name")?.into()));
        }
    }
    None
}

/// Steam has moved these around over the years, so look for them by name.
fn steam_cover(steam: &Path, id: &str) -> Option<PathBuf> {
    let cache = steam.join("appcache/librarycache");
    let mut found: Vec<PathBuf> = [cache.join(format!("{id}_library_600x900.jpg"))].into_iter().filter(|p| p.is_file()).collect();
    let mut look = vec![(cache.join(id), 0)];
    while let Some((d, deep)) = look.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()) {
            if e.is_dir() && deep < 1 {
                look.push((e, deep + 1));
            } else if e.is_file() {
                found.push(e);
            }
        }
    }
    let named = |n: &str| found.iter().find(|p| p.file_name().is_some_and(|f| f.to_string_lossy().contains(n))).cloned();
    named("library_600x900").or(named("library_capsule"))
}

/// Start a game: through Steam when it's one of Steam's, otherwise its program, in its own folder like a double click.
/// `japan` starts the program itself, as if this PC were in Japan, and says whether Locale Emulator may look for updates.
pub fn play(root: &Path, exe: &str, japan: Option<bool>) -> Result<(), String> {
    if crate::games::bring_to_front(exe) {
        return Ok(());
    }
    if !Path::new(exe).is_file() {
        return Err("The program of this game isn't where it was. Start it yourself once, then add it again.".into());
    }
    if let Some(updates) = japan {
        return crate::japan::start(root, exe, updates);
    }
    let steam = steam_folder().filter(|f| f.join("steam.exe").is_file()).and_then(|_| steam_game(exe));
    let what = HSTRING::from(steam.map_or(exe.to_string(), |s| format!("steam://rungameid/{}", s.0)));
    let folder = HSTRING::from(Path::new(exe).parent().unwrap_or(Path::new("")).as_os_str());
    // Anything up to 32 is an error.
    let r = unsafe { ShellExecuteW(None, w!("open"), &what, None, &folder, SW_SHOWNORMAL) };
    if r.0 as usize <= 32 {
        Err("Windows couldn't start this game.".into())
    } else {
        Ok(())
    }
}

/// Where the player's own picture for a game is kept. For a hidden game it's locked: it would show which game that is.
pub fn own(root: &Path, game: &str) -> PathBuf {
    root.join(format!("data/games/{game}.cover{}", if hidden::is_code(game) { ".bin" } else { "" }))
}

/// Where earlier versions kept it for a hidden game, too.
pub fn plain(root: &Path, game: &str) -> PathBuf {
    root.join(format!("data/games/{game}.cover"))
}

/// The player's own picture, if there is one.
pub fn chosen(root: &Path, game: &str) -> Option<PathBuf> {
    [own(root, game), plain(root, game)].into_iter().find(|p| p.is_file())
}

/// A picture as its file was, before it was locked.
pub fn read(p: &Path) -> Done<Vec<u8>> {
    let b = match std::fs::read(p) {
        // It may have been locked a moment ago, see `lock_old`.
        Err(e) if e.kind() == ErrorKind::NotFound && !saved::locked(p) => return read(&saved::beside(p, ".bin")).map_err(|_| e),
        b => b?,
    };
    if saved::locked(p) {
        vault::lock().show_bytes(&b).ok_or(ErrorKind::InvalidData.into())
    } else {
        Ok(b)
    }
}

/// Locked, if the name of the file says so. What was there before stays when it fails.
pub fn write(p: &Path, picture: &[u8]) -> Done<()> {
    if !saved::locked(p) {
        return files::write(p, picture);
    }
    let lock = vault::lock();
    let b = lock.hide_bytes(picture);
    if lock.show_bytes(&b).as_deref() != Some(picture) {
        return Err(Error::other("it couldn't be locked"));
    }
    files::write(p, &b)
}

/// Keep a copy of a picture as the cover of a game, which may never have been played yet.
pub fn keep(root: &Path, game: &str, picture: &Path) -> Done<()> {
    let b = std::fs::read(picture)?;
    let _one = saved::hold_names();
    std::fs::create_dir_all(root.join("data/games"))?;
    // Otherwise the old one would come back at the next start.
    lock_plain(root, game)?;
    write(&own(root, game), &b)
}

/// Back to the usual picture.
pub fn forget(root: &Path, game: &str) -> Done<()> {
    let _one = saved::hold_names();
    for p in [plain(root, game), own(root, game)] {
        std::fs::remove_file(p).or_else(|e| if e.kind() == ErrorKind::NotFound { Ok(()) } else { Err(e) })?;
    }
    Ok(())
}

/// Lock the picture of a hidden game that an earlier version left readable. That one only goes once the locked one is there.
fn lock_plain(root: &Path, game: &str) -> Done<()> {
    let p = plain(root, game);
    if !hidden::is_code(game) || !vault::lasts() || !p.try_exists()? {
        return Ok(());
    }
    let (b, to) = (std::fs::read(&p)?, own(root, game));
    write(&to, &b)?;
    if read(&to)? != b {
        return Err(Error::other("it can't be read back"));
    }
    log!("locked the picture of a hidden game");
    std::fs::remove_file(p)
}

/// Lock all pictures of hidden games that earlier versions left readable.
pub fn lock_old(root: &Path) {
    for f in std::fs::read_dir(root.join("data/games")).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        let Some(game) = name.strip_suffix(".cover") else { continue };
        let _one = saved::hold_names();
        if let Err(e) = lock_plain(root, game) {
            log!("couldn't lock the picture of a hidden game: {e}");
        }
    }
}

/// `name` is what the game's files are called.
pub fn find(root: &Path, exe: &str, name: &str) -> (String, Look) {
    let steam = steam_game(exe);
    let cover = chosen(root, name).or_else(|| steam.as_ref().and_then(|s| steam_cover(&steam_folder()?, &s.0)));
    (steam.map_or_else(|| crate::games::file_name(exe), |s| s.1), cover.map_or(Look::Icon(exe.into()), Look::Cover))
}

/// A cover made from a program's icon (premultiplied BGRA): the whole icon, over a soft blur of its own colours.
/// Icons are square and covers are tall, so filling one with the icon would cut its sides off.
pub fn from_icon(icon: &Picture) -> Picture {
    const W: usize = 256;
    const H: usize = 384;
    const CELLS: (usize, usize) = (4, 6);
    let seen = |x: usize, y: usize| icon.px[(y * icon.w + x) * 4 + 3];
    // Small icons come in the middle of a large empty picture.
    let (mut x0, mut y0, mut x1, mut y1, mut solid) = (icon.w, icon.h, 0, 0, 0);
    for y in 0..icon.h {
        for x in 0..icon.w {
            if seen(x, y) > 16 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                solid += (seen(x, y) > 200) as usize;
            }
        }
    }
    let mut out = Picture::new(W, H);
    if x0 >= x1 {
        return out;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    // A picture with straight sides goes from edge to edge, a shape keeps some air around it.
    let most = if solid * 100 >= w * h * 97 { W } else { W * 3 / 4 };
    let k = ((w.max(h) * 3 / 2).clamp(W * 45 / 100, most)) as f32 / w.max(h) as f32;

    // The blur: a few averages of the middle of the icon, faded into each other.
    let mean = |ax: f32, bx: f32, ay: f32, by: f32| {
        let (mut s, mut n) = ([0f32; 4], 0);
        for y in (y0 as f32 + h as f32 * ay) as usize..(y0 as f32 + h as f32 * by) as usize {
            for x in (x0 as f32 + w as f32 * ax) as usize..(x0 as f32 + w as f32 * bx) as usize {
                let i = (y * icon.w + x) * 4;
                (0..4).for_each(|c| s[c] += icon.px[i + c] as f32);
                n += 255;
            }
        }
        (s[3] > 0.0).then(|| ([s[0], s[1], s[2]].map(|c| c / s[3] * 255.0), s[3] / n as f32))
    };
    let all = mean(0.0, 1.0, 0.0, 1.0).unwrap_or_default().0;
    let cells: Vec<[f32; 3]> = (0..CELLS.0 * CELLS.1)
        .map(|i| {
            let (x, y) = ((i % CELLS.0) as f32 / CELLS.0 as f32, (i / CELLS.0) as f32 / CELLS.1 as f32);
            let here = mean(1.0 / 6.0 + x * 2.0 / 3.0, 1.0 / 6.0 + (x + 1.0 / CELLS.0 as f32) * 2.0 / 3.0, y, y + 1.0 / CELLS.1 as f32);
            // Where the icon has only an edge or a glow, its own colour counts little.
            here.map_or(all, |(c, much)| [0, 1, 2].map(|i| all[i] + (c[i] - all[i]) * much * much))
        })
        .collect();
    let (left, top) = ((W as f32 - w as f32 * k) / 2.0, (H as f32 - h as f32 * k) / 2.0);
    // Between four neighbours: where they start, and how far along.
    let between = |v: f32, n: usize| {
        let v = v.clamp(0.0, (n - 1) as f32);
        (v as usize, (v as usize + 1).min(n - 1), v.fract())
    };
    for y in 0..H {
        let (cy, dy, fy) = between((y as f32 + 0.5) / H as f32 * CELLS.1 as f32 - 0.5, CELLS.1);
        let v = (y as f32 + 0.5 - top) / k;
        for x in 0..W {
            let (cx, dx, fx) = between((x as f32 + 0.5) / W as f32 * CELLS.0 as f32 - 0.5, CELLS.0);
            let u = (x as f32 + 0.5 - left) / k;
            let inside = u >= 0.0 && v >= 0.0 && u < w as f32 && v < h as f32;
            let ((ux, uz, ug), (vy, vz, vg)) = (between(u - 0.5, w), between(v - 0.5, h));
            let o = (y * W + x) * 4;
            let from = |x: usize, y: usize, c: usize| icon.px[((y + y0) * icon.w + x + x0) * 4 + c] as f32;
            let four = |a: f32, b: f32, c: f32, d: f32, g: f32, f: f32| (a * (1.0 - g) + b * g) * (1.0 - f) + (c * (1.0 - g) + d * g) * f;
            let front =
                |c: usize| if inside { four(from(ux, vy, c), from(uz, vy, c), from(ux, vz, c), from(uz, vz, c), ug, vg) } else { 0.0 };
            let through = 1.0 - front(3) / 255.0;
            for c in 0..3 {
                let cell = |x: usize, y: usize| cells[y * CELLS.0 + x][c];
                // Darker, so the icon stands out.
                let back = four(cell(cx, cy), cell(dx, cy), cell(cx, dy), cell(dx, dy), fx, fy) * 0.6;
                out.px[o + c] = (front(c) + back * through).round().min(255.0) as u8;
            }
            out.px[o + 3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    /// The files of all games, and whether one of them shows this.
    fn games(d: &Path, what: &[u8]) -> (Vec<String>, bool) {
        let all: Vec<_> = std::fs::read_dir(d.join("data/games")).unwrap().flatten().collect();
        let mut names: Vec<_> = all.iter().map(|f| f.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        (names, all.iter().any(|f| std::fs::read(f.path()).unwrap().windows(what.len()).any(|w| w == what)))
    }

    #[test]
    fn the_picture_of_a_hidden_game_is_locked() {
        let d = Temp::new("cover-locked");
        let code = "hidden-00000001";
        let p = d.join("a.png");
        // A picture isn't text.
        std::fs::write(&p, b"\xFF\xD8picture").unwrap();
        keep(&d, code, &p).unwrap();
        assert_eq!(games(&d, b"picture"), (vec![format!("{code}.cover.bin")], false));
        assert_eq!(find(&d, "x.exe", code).1, Look::Cover(own(&d, code)));
        assert_eq!(read(&own(&d, code)).unwrap(), b"\xFF\xD8picture");
        forget(&d, code).unwrap();
        assert_eq!((games(&d, b"picture").0.len(), chosen(&d, code)), (0, None));
        forget(&d, code).unwrap();
    }

    #[test]
    fn the_picture_that_an_earlier_version_left_readable_is_locked_too() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = Temp::new("cover-old");
        let code = "hidden-00000001";
        let old = plain(&d, code);
        for p in [&old, &plain(&d, "a")] {
            std::fs::write(p, "picture").unwrap();
        }
        // While another program has it open it can't be deleted, so it stays and is still shown.
        let h = std::fs::OpenOptions::new().read(true).share_mode(1).open(&old).unwrap();
        saved::lock_old(&d);
        assert!(old.exists() && read(&chosen(&d, code).unwrap()).unwrap() == b"picture");
        drop(h);
        saved::lock_old(&d);
        assert_eq!(games(&d, b"-").0, ["a.cover".to_string(), format!("{code}.cover.bin")]);
        // The window may still have the old name.
        assert_eq!((read(&old).unwrap(), std::fs::read(own(&d, "a")).unwrap()), (b"picture".to_vec(), b"picture".to_vec()));
        // An older version was used again, and another picture chosen there.
        std::fs::write(&old, "newer").unwrap();
        saved::lock_old(&d);
        assert_eq!(read(&own(&d, code)).unwrap(), b"newer");
        // Not locked yet when another one is chosen, or when it goes.
        let p = d.join("b.png");
        std::fs::write(&p, "third").unwrap();
        std::fs::write(&old, "picture").unwrap();
        keep(&d, code, &p).unwrap();
        assert!(!old.exists() && read(&own(&d, code)).unwrap() == b"third");
        std::fs::write(&old, "picture").unwrap();
        forget(&d, code).unwrap();
        assert_eq!(chosen(&d, code), None);
    }

    #[test]
    fn a_game_can_get_a_picture_before_it_was_played() {
        let d = std::env::temp_dir().join(format!("yumemiru-picture-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("a.png");
        std::fs::write(&p, "one").unwrap();
        keep(&d, "My Game", &p).unwrap();
        std::fs::write(&p, "two").unwrap();
        keep(&d, "My Game", &p).unwrap();
        assert!(keep(&d, "My Game", &d.join("b.png")).is_err());
        assert_eq!(std::fs::read(own(&d, "My Game")).unwrap(), b"two");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn an_icon_becomes_a_whole_cover() {
        let mut full = Picture::new(256, 256);
        full.px
            .chunks_exact_mut(4)
            .enumerate()
            .for_each(|(i, p)| p.copy_from_slice(if i % 256 < 128 { &[0, 0, 200, 255] } else { &[200, 0, 0, 255] }));
        let c = from_icon(&full);
        assert_eq!((c.w, c.h), (256, 384));
        // Both sides of the icon are there, and the space above is a darker blur, not empty.
        assert_eq!((c.at(1, 192), c.at(254, 192)), ([0, 0, 200], [200, 0, 0]));
        assert!(c.at(1, 5)[2] > 80 && c.at(1, 5)[2] < 160);
        // A small icon in a large empty picture is made larger, but not blown up all the way.
        let mut small = Picture::new(256, 256);
        (112..144).for_each(|y| (112..144).for_each(|x| small.px[(y * 256 + x) * 4..][..4].copy_from_slice(&[0, 250, 0, 255])));
        let c = from_icon(&small);
        let wide = (0..256).filter(|x| c.at(*x, 192)[1] > 240).count();
        assert!((100..130).contains(&wide), "{wide}");
        assert_eq!(from_icon(&Picture::new(32, 32)).px[3], 0);
    }

    #[test]
    fn a_steam_game_is_known_by_its_folder() {
        let d = std::env::temp_dir().join(format!("yumemiru-steam-{}", std::process::id()));
        let apps = d.join("steamapps");
        std::fs::create_dir_all(apps.join("common/My Game/bin")).unwrap();
        std::fs::write(
            apps.join("appmanifest_12.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"12\"\n\t\"name\"\t\t\"My Game: The Best\"\n\t\"installdir\"\t\t\"my game\"\n}\n",
        )
        .unwrap();
        let exe = apps.join("common/My Game/bin/Game.exe");
        assert_eq!(steam_game(&exe.to_string_lossy()), Some(("12".into(), "My Game: The Best".into())));
        assert_eq!(steam_game(r"D:\Games\Other\Game.exe"), None);
        let c = d.join("appcache/librarycache/12/abc");
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join("library_600x900.jpg"), "x").unwrap();
        assert_eq!(steam_cover(&d, "12"), Some(c.join("library_600x900.jpg")));
        std::fs::remove_dir_all(d).unwrap();
    }
}
