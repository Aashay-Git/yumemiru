//! Small cards in the corner that ask something while a game is in front. "There's no room for saved files", and
//! "Translate this game?", which comes up once when a game that isn't known yet is in front. What counts as a
//! game is decided by the program's folder and files. The screen of something the player didn't add is never looked at.

use crate::settings::Book;
use crate::ui::{ink, palette, Ui};
use crate::{games, with_app};
use std::cell::RefCell;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, ValidateRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::*;
use yumemiru_core::picture::Rect;

/// Launchers and loading windows come and go before this.
const STAYS: Duration = Duration::from_secs(4);
/// Without an answer the card goes, and the question comes back the next time the game is started.
const SHOWN: Duration = Duration::from_secs(25);
/// The one about room waits longer. Without an answer nothing is deleted, and nothing new is saved.
const ROOM_SHOWN: Duration = Duration::from_secs(90);
/// The question about reading ahead comes when the game has been in front this long.
pub const PLAYED: Duration = Duration::from_secs(12);
/// How much the limit can go up at once, in MB, and the highest it goes.
pub const MORE: i64 = 500;
const MOST: i64 = 5000;

/// Files that give away what a game was made with. A star stands for the program's own name.
const ENGINES: [&str; 22] = [
    "UnityPlayer.dll",
    "*_Data",
    "RPG_RT.ldb",
    "RPG_RT.exe",
    "Game.rgssad",
    "Game.rgss2a",
    "Game.rgss3a",
    "RGSS301.dll",
    "www/js/rpg_core.js",
    "js/rpg_core.js",
    "js/rmmz_core.js",
    "data.xp3",
    "plugin/krmovie.dll",
    "SiglusEngine.exe",
    "BGI.exe",
    "Data.wolf",
    "Data/BasicData.wolf",
    "nscript.dat",
    "renpy",
    "data.win",
    "*.pck",
    "Engine/Binaries",
];
/// Games with these are played online under a watch that could take an overlay for cheating.
const GUARDS: [&str; 18] = [
    "EasyAntiCheat",
    "EasyAntiCheat_EOS",
    "EasyAntiCheat_x86.dll",
    "EasyAntiCheat_x64.dll",
    "BattlEye",
    "AntiCheatExpert",
    "start_protected_game.exe",
    "anticheat",
    "GameGuard",
    "GameGuard.des",
    "XIGNCODE",
    "xigncode.log",
    "pbsvc.exe",
    "PunkBuster",
    "pb",
    "EAAntiCheat.GameServiceLauncher.exe",
    "equ8_conf.json",
    "HShield",
];
const TOOLS: [&str; 5] =
    ["wallpaper_engine", "steamvr", "steamworks shared", "steam controller configs", "steamworks common redistributables"];

/// Does something lie next to the game, or in the folders above it, that watches for cheats?
pub fn guarded(exe: &str) -> bool {
    // Elsewhere than in Steam nothing says where the game's own folders end.
    let far = if exe.to_ascii_lowercase().replace('/', "\\").contains("\\steamapps\\common\\") { 4 } else { 2 };
    let up = Path::new(exe).ancestors().skip(1).take(far).take_while(|a| a.file_name().is_some_and(|n| !n.eq_ignore_ascii_case("common")));
    up.into_iter().any(|d| GUARDS.iter().any(|g| d.join(g).exists()))
}

/// Is this program a game that's worth asking about?
pub fn is_game(exe: &str) -> bool {
    let p = Path::new(exe);
    let (Some(folder), Some(stem)) = (p.parent(), p.file_stem().map(|s| s.to_string_lossy())) else { return false };
    let low = exe.to_ascii_lowercase().replace('/', "\\");
    let steam = low.split_once("\\steamapps\\common\\").map(|s| s.1.split('\\').next().unwrap_or("").to_string());
    if steam.as_deref().is_some_and(|s| TOOLS.contains(&s)) {
        return false;
    }
    // The program may lie a few folders down in the game's own.
    let up: Vec<&Path> =
        folder.ancestors().take(4).take_while(|a| a.file_name().is_some_and(|n| !n.eq_ignore_ascii_case("common"))).collect();
    if up.iter().take(if steam.is_some() { 4 } else { 1 }).any(|d| GUARDS.iter().any(|g| d.join(g).exists())) {
        return false;
    }
    steam.is_some() || ENGINES.iter().any(|e| folder.join(e.replace('*', &stem)).exists())
}

/// Which window was in front, since when, and whether it has been dealt with.
#[derive(Default)]
pub struct Watch {
    window: isize,
    since: Option<Instant>,
    done: bool,
    /// Asked about since YumeMiru was started, by process: switching back and forth doesn't ask again.
    asked: Vec<u32>,
}

impl Watch {
    /// Called many times a second with the window in front, which isn't a known game.
    pub fn look(&mut self, h: HWND, book: &Book) {
        if h.0 as isize != self.window {
            (self.window, self.since, self.done) = (h.0 as isize, Some(Instant::now()), false);
        }
        if self.done || self.since.is_none_or(|t| t.elapsed() < STAYS) {
            return;
        }
        self.done = true;
        let pid = games::pid(h);
        let Some(exe) = games::exe_of(h).filter(|_| pid != std::process::id() && !self.asked.contains(&pid)) else { return };
        if !book.settings(None).ask_new
            || book.name(&exe).is_some()
            || book.not_games.iter().any(|g| g.eq_ignore_ascii_case(&exe))
            || !is_game(&exe)
        {
            return;
        }
        self.asked.push(pid);
        ask(h, exe, book);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Room {
    Oldest,
    Stop,
    More,
}

enum What {
    Game {
        exe: String,
        title: String,
    },
    /// The limit in MB, and whether "Don't ask again" is ticked.
    Room {
        limit: i64,
        always: bool,
    },
    /// Reading ahead in the files of this one, by its name in the settings.
    Ahead {
        game: String,
    },
}

impl What {
    fn size(&self) -> (f32, f32) {
        match self {
            What::Game { .. } => (370.0, 158.0),
            What::Room { .. } => (430.0, 246.0),
            What::Ahead { .. } => (430.0, 172.0),
        }
    }
}

enum Answer {
    Game(String, bool),
    Room(Room, bool),
    Ahead(String, bool),
}

struct Card {
    window: HWND,
    ui: Ui,
    dpi: f32,
    what: What,
    since: Instant,
}

thread_local!(static CARD: RefCell<Option<Card>> = const { RefCell::new(None) });

pub fn close() {
    if let Some(c) = CARD.take() {
        let _ = unsafe { DestroyWindow(c.window) };
    }
}

/// Only the question about a new game: one that's known is in front now.
pub fn close_offer() {
    if CARD.with(|c| c.try_borrow().is_ok_and(|c| c.as_ref().is_some_and(|c| matches!(c.what, What::Game { .. })))) {
        close();
    }
}

fn ask(game: HWND, exe: String, book: &Book) {
    let (title, _) = crate::covers::find(&book.root, &exe, "");
    show(game, What::Game { exe, title }, book);
}

pub fn ask_room(game: HWND, book: &Book) {
    let limit = book.value("space_mb", None).as_integer().unwrap_or(0);
    show(game, What::Room { limit, always: false }, book);
}

pub fn ask_ahead(at: HWND, game: String, book: &Book) {
    show(at, What::Ahead { game }, book);
}

/// Is a card on the screen?
pub fn open() -> bool {
    CARD.with(|c| c.try_borrow().map_or(true, |c| c.is_some()))
}

fn show(game: HWND, what: What, book: &Book) {
    close();
    let size = what.size();
    let made = unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: inst.into(),
            lpszClassName: w!("YumeMiruAsks"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class);
        // It never takes the keyboard away from the game.
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("YumeMiru asks"),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(inst.into()),
            None,
        )
    };
    let Ok(h) = made else { return };
    unsafe {
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(game, MONITOR_DEFAULTTONEAREST), &mut m);
        let a: RECT = m.rcWork;
        let _ = SetWindowPos(h, None, a.left, a.top, 10, 10, SWP_NOZORDER | SWP_NOACTIVATE);
        let dpi = GetDpiForWindow(h) as f32;
        let k = dpi / 96.0;
        let (w, hh, gap) = ((size.0 * k) as i32, (size.1 * k) as i32, (18.0 * k) as i32);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), a.right - w - gap, a.bottom - hh - gap, w, hh, SWP_NOACTIVATE);
        let s = book.settings(None);
        let Ok(ui) = Ui::new(h, w as u32, hh as u32, dpi, palette(&s.theme, &s.accent)) else {
            let _ = DestroyWindow(h);
            return;
        };
        // Some games hold on to the mouse. These only work while the card is there.
        for (id, key) in [(1, b'Y'), (2, b'N')] {
            let _ = RegisterHotKey(Some(h), id, MOD_ALT | MOD_NOREPEAT, key as u32);
        }
        CARD.set(Some(Card { window: h, ui, dpi, what, since: Instant::now() }));
        SetTimer(Some(h), 1, 500, None);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}

/// Draw the card. Gives the answer, if there was one.
fn draw(c: &mut Card) -> Option<Answer> {
    let p = c.ui.pal;
    let (w, h) = c.what.size();
    unsafe {
        c.ui.target.BeginDraw();
        c.ui.target.Clear(Some(&crate::ui::colour(p.side, 1.0)));
    }
    c.ui.frame(&Rect::new(0.0, 0.0, w, h), 0.0, p.accent);
    let ui = &mut c.ui;
    let a = match &mut c.what {
        What::Game { exe, title } => {
            ui.text(&Rect::new(20.0, 14.0, w - 20.0, 38.0), "Translate this game?", ink(16.0, p.text).bold());
            ui.text(&Rect::new(20.0, 40.0, w - 20.0, 62.0), title, ink(13.5, p.dim));
            ui.text(&Rect::new(20.0, 62.0, w - 20.0, 82.0), "You can change this later in the library.", ink(12.0, p.dim));
            let y = h - 54.0;
            let yes = ui.button("yes", &Rect::new(20.0, y, 178.0, y + 36.0), "Yes (Alt+Y)", true);
            let no = ui.button("no", &Rect::new(192.0, y, w - 20.0, y + 36.0), "No (Alt+N)", false);
            (yes || no).then(|| Answer::Game(exe.clone(), yes))
        }
        What::Ahead { game } => {
            ui.text(&Rect::new(20.0, 14.0, w - 20.0, 38.0), "Read ahead in this game?", ink(16.0, p.text).bold());
            let text = "YumeMiru can look for the story in the game's files and translate the next lines while you read, so they show up at once. It only reads. You can change this later under Translation.";
            ui.text(&Rect::new(20.0, 42.0, w - 20.0, 106.0), text, ink(13.0, p.dim).wrap());
            let (y, m) = (h - 54.0, w / 2.0);
            let yes = ui.button("yes", &Rect::new(20.0, y, m - 5.0, y + 36.0), "Yes (Alt+Y)", true);
            let no = ui.button("no", &Rect::new(m + 5.0, y, w - 20.0, y + 36.0), "No (Alt+N)", false);
            (yes || no).then(|| Answer::Ahead(game.clone(), yes))
        }
        What::Room { limit, always } => {
            ui.text(&Rect::new(20.0, 14.0, w - 20.0, 38.0), "There's no room for saved files", ink(16.0, p.text).bold());
            let text = format!("Saved files have used up their {limit} MB. Delete the oldest, with the lines you corrected in them? What's saved for this game stays.");
            ui.text(&Rect::new(20.0, 42.0, w - 20.0, 92.0), &text, ink(13.0, p.dim).wrap());
            let m = w / 2.0;
            let yes = ui.button("oldest", &Rect::new(20.0, 98.0, m - 5.0, 134.0), "Delete oldest (Alt+Y)", true);
            let no = ui.button("stop", &Rect::new(m + 5.0, 98.0, w - 20.0, 134.0), "Stop saving (Alt+N)", false);
            if ui.tick("always", &Rect::new(20.0, 146.0, w - 20.0, 170.0), "Don't ask again, always do this", *always) {
                *always = !*always;
            }
            let more = *limit < MOST
                && ui.button(
                    "more",
                    &Rect::new(20.0, h - 54.0, w - 20.0, h - 18.0),
                    &format!("Or allow {} MB more", MORE.min(MOST - *limit)),
                    false,
                );
            let r = if yes {
                Some(Room::Oldest)
            } else if no {
                Some(Room::Stop)
            } else {
                more.then_some(Room::More)
            };
            r.map(|r| Answer::Room(r, *always))
        }
    };
    let _ = unsafe { c.ui.target.EndDraw(None, None) };
    c.ui.end();
    a
}

fn answer(a: Answer) {
    close();
    with_app(|x| match a {
        Answer::Game(exe, yes) => x.answered(&exe, yes),
        Answer::Room(r, always) => x.make_room(r, always),
        Answer::Ahead(game, yes) => x.read_ahead(&game, yes),
    });
}

/// Alt+Y and Alt+N.
fn by_key(c: &Card, yes: bool) -> Answer {
    match &c.what {
        What::Game { exe, .. } => Answer::Game(exe.clone(), yes),
        What::Ahead { game } => Answer::Ahead(game.clone(), yes),
        What::Room { always, .. } => Answer::Room(if yes { Room::Oldest } else { Room::Stop }, *always),
    }
}

unsafe extern "system" fn on_message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let step = |f: &dyn Fn(&mut Card)| {
        let a = CARD.with(|c| {
            c.try_borrow_mut().ok().and_then(|mut c| {
                c.as_mut().and_then(|c| {
                    f(c);
                    draw(c)
                })
            })
        });
        if let Some(a) = a {
            answer(a);
        }
    };
    let spot = |c: &mut Card| {
        let k = 96.0 / c.dpi;
        c.ui.input.at = ((lp.0 & 0xffff) as i16 as f32 * k, (lp.0 >> 16 & 0xffff) as i16 as f32 * k);
    };
    unsafe {
        match m {
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                step(&|_| {});
            }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => step(&spot),
            WM_LBUTTONDOWN => step(&|c| {
                spot(c);
                c.ui.input.pressed = true;
            }),
            WM_LBUTTONUP => step(&|c| {
                spot(c);
                c.ui.input.released = true;
            }),
            WM_HOTKEY => {
                if let Some(a) = CARD.with(|c| c.try_borrow().ok().and_then(|c| c.as_ref().map(|c| by_key(c, wp.0 == 1)))) {
                    answer(a);
                }
            }
            WM_TIMER => {
                if CARD.with(|c| {
                    c.try_borrow().is_ok_and(|c| {
                        c.as_ref().is_some_and(|c| c.since.elapsed() > if matches!(c.what, What::Room { .. }) { ROOM_SHOWN } else { SHOWN })
                    })
                }) {
                    close();
                }
            }
            _ => return DefWindowProcW(h, m, wp, lp),
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_known_by_their_folders() {
        let d = std::env::temp_dir().join(format!("yumemiru-offer-{}", std::process::id()));
        let at = |s: &str| {
            let p = d.join(s);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
            p.to_string_lossy().into_owned()
        };
        let (rpg, tool, steam, online, wall) = (
            at("a/Game.exe"),
            at("b/Notes.exe"),
            at("steamapps/common/VN/bin/VN.exe"),
            at("steamapps/common/Shooter/x/Shooter.exe"),
            at("steamapps/common/wallpaper_engine/ui.exe"),
        );
        at("a/Game.rgss3a");
        at("steamapps/common/Shooter/EasyAntiCheat/x.dll");
        assert!(is_game(&rpg) && is_game(&steam));
        assert!(!is_game(&tool) && !is_game(&online) && !is_game(&wall));
        std::fs::remove_dir_all(d).unwrap();
    }
}
