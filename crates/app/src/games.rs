//! Finds which window belongs to a game.

use std::path::Path;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Window {
    pub handle: isize,
    pub title: String,
    pub exe: String,
}

pub fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}

pub fn exe_of(h: HWND) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid(h)).ok()?;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}

pub fn title(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

fn browser(exe: &str) -> Option<&'static str> {
    let known = [
        ("firefox", "Firefox"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("vivaldi", "Vivaldi"),
        ("zen", "Zen"),
        ("librewolf", "LibreWolf"),
        ("waterfox", "Waterfox"),
        ("arc", "Arc"),
    ];
    let stem = Path::new(exe).file_stem()?.to_string_lossy().to_ascii_lowercase();
    known.iter().find(|k| k.0 == stem).map(|k| k.1)
}

unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
    unsafe {
        let v = &mut *(l.0 as *mut Vec<Window>);
        let mut hidden = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as _, 4);
        let tool = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let big = r.right - r.left > 200 && r.bottom - r.top > 150;
        // Minimised windows are tiny, but still worth listing.
        if IsWindowVisible(h).as_bool() && hidden == 0 && !tool && (big || IsIconic(h).as_bool()) && pid(h) != std::process::id() {
            let t = title(h);
            if let Some(exe) = exe_of(h).filter(|e| !t.is_empty() && !e.to_ascii_lowercase().ends_with("\\explorer.exe")) {
                // The page that's open in a browser is nobody's business, not even in a list.
                let t = browser(&exe).map_or(t, |b| format!("{b} (web pages)"));
                v.push(Window { handle: h.0 as isize, title: t, exe });
            }
        }
        true.into()
    }
}

/// Windows a person would recognise as open programs.
pub fn open_windows() -> Vec<Window> {
    let mut v: Vec<Window> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// Show the window of a game that's running already.
pub fn bring_to_front(exe: &str) -> bool {
    let Some(w) = open_windows().into_iter().find(|w| w.exe.eq_ignore_ascii_case(exe)) else { return false };
    let h = HWND(w.handle as _);
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
    true
}

/// A name for the game's files, taken from its program name.
pub fn file_name(exe: &str) -> String {
    let p = Path::new(exe);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "game".into());
    // Many games are just called game.exe, so add the folder for those.
    let vague = ["game", "start", "launcher", "main", "nw", "app", "play", "player", "krkr", "rpg_rt", "siglusengine", "bgi"];
    let folder = p.parent().and_then(|d| d.file_name()).map(|s| s.to_string_lossy().into_owned());
    match folder {
        Some(f) if vague.contains(&stem.to_ascii_lowercase().as_str()) => format!("{f} - {stem}"),
        _ => stem,
    }
}

/// The same, for a game that needs another name because this one is `taken`: many games are built with the same engine, and
/// their programs are called alike.
pub fn free_name(exe: &str, taken: impl Fn(&str) -> bool) -> String {
    let usual = file_name(exe);
    let p = Path::new(exe);
    let folder = p.parent().and_then(|d| d.file_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let longer = format!("{folder} - {stem}");
    let more = (2..).map(|n| format!("{longer} {n}"));
    [usual, longer.clone()].into_iter().chain(more).find(|n| !taken(n)).unwrap_or(longer)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_that_is_taken_gets_the_folder_in_front() {
        let name = |exe, taken: &[&str]| super::free_name(exe, |n| taken.contains(&n));
        assert_eq!(name(r"D:\Games\Snow\RealLive.exe", &[]), "RealLive");
        assert_eq!(name(r"D:\Games\Snow\RealLive.exe", &["RealLive"]), "Snow - RealLive");
        assert_eq!(name(r"D:\Games\Snow\RealLive.exe", &["RealLive", "Snow - RealLive"]), "Snow - RealLive 2");
        assert_eq!(name(r"D:\Games\Snow\Game.exe", &["Snow - Game"]), "Snow - Game 2");
    }

    #[test]
    fn names() {
        assert_eq!(super::file_name(r"D:\Games\Summer\SummerEp01.exe"), "SummerEp01");
        assert_eq!(super::file_name(r"D:\Games\夏の日\Game.exe"), "夏の日 - Game");
    }
}
