#![windows_subsystem = "windows"]

mod ahead;
mod brain;
mod capture;
mod clock;
mod covers;
mod engine;
mod eyes;
mod files;
mod games;
mod hidden;
mod japan;
mod journal;
mod keeper;
mod local;
mod log;
mod meters;
mod offer;
mod overlay;
mod parts;
mod readings;
mod rec;
mod saved;
mod scene;
mod settings;
mod share;
mod shortcut;
mod startup;
mod trial;
mod ui;
mod vault;
mod window;

use engine::{Careful, Job};
use overlay::Painter;
use scene::{Shared, WM_REDRAW};
use settings::{key_code, Book, Look, Mode, Settings};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT,
    MOD_NOREPEAT, VIRTUAL_KEY,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

const WM_TRAY: u32 = WM_APP + 2;
/// Sent by a second YumeMiru.exe: show the window of this one.
const WM_SHOW: u32 = WM_APP + 3;
const KEY_RESCAN: i32 = 1;
const KEY_TOGGLE: i32 = 2;
const KEY_HISTORY: i32 = 3;
const KEY_OLDER: i32 = 4;
const KEY_NEWER: i32 = 5;
const KEY_PAUSE: i32 = 6;
const KEY_COPY: i32 = 7;
const KEY_MODE: i32 = 8;
const KEY_BIGGER: i32 = 9;
const KEY_SMALLER: i32 = 10;
const KEY_SWAP: i32 = 11;
const PICK_HISTORY: usize = 15;
const PICK_HIDE: usize = 16;
const PICK_PAUSE: usize = 10;
const PICK_LOOK: usize = 11;
const PICK_LIGHT: usize = 17;
const PICK_AUTO: usize = 19;
const PICK_BEST: usize = 20;
const PICK_OPEN: usize = 12;
const PICK_INCOGNITO: usize = 18;
const PICK_QUIT: usize = 14;
const PICK_WINDOW: usize = 100;
const PICK_FORGET: usize = 1000;

/// YumeMiru's own folder: it holds `runtime`, `models` and `data`. That's the one the program is in. Looking further up
/// could find another YumeMiru, and use its data.
fn root_of(exe: &Path) -> Option<PathBuf> {
    let own = exe.parent()?;
    let called = |d: &Path, names: &[&str]| d.file_name().is_some_and(|n| names.iter().any(|x| n.eq_ignore_ascii_case(x)));
    // Cargo puts it into target\release. Before the setup has run, there's no runtime folder yet.
    let built = own.parent().filter(|t| called(own, &["release", "debug"]) && called(t, &["target"])).and_then(Path::parent);
    let ours = |d: &&Path| d.join("runtime").is_dir() || d.join("setup/parts.json").is_file();
    Some(built.filter(ours).unwrap_or(own).to_path_buf())
}

/// This many slow lines in a row, or fewer very slow ones, and the game gets the lighter translator.
const SLOW_LINES: u32 = 4;

struct App {
    root: PathBuf,
    sh: Arc<Shared>,
    keeper: keeper::Keeper,
    book: Book,
    /// The settings as they apply to the game being played.
    set: Arc<Settings>,
    painter: Painter,
    window: HWND,
    tray: NOTIFYICONDATAW,
    menu_windows: Vec<games::Window>,
    /// The last game window we attached to, and its profile name.
    target: Option<(isize, String)>,
    /// Looks out for games that aren't known yet.
    watch: offer::Watch,
    in_front: bool,
    visible: bool,
    topmost: bool,
    /// Follow a window with this in its title, whatever its program is (for tests).
    forced: Option<String>,
    place: RECT,
    keys_on: bool,
    /// Page Up and Page Down belong to the history panel while it's open, and to the game otherwise.
    paging: bool,
    game: Arc<Mutex<Option<String>>>,
    /// Since when a game is in front, and the ones asked about reading ahead since YumeMiru was started.
    front_since: Option<(String, std::time::Instant)>,
    asked_ahead: Vec<String>,
}

static TASKBAR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Marks that Windows and other programs look for on the clipboard. The first keeps the text on this PC: Windows can send
/// what's copied to the player's other devices. The others keep it out of the list of what was copied before.
fn marks(private: bool) -> &'static [&'static str] {
    const ALL: [&str; 3] = ["CanUploadToCloudClipboard", "CanIncludeInClipboardHistory", "ExcludeClipboardContentFromMonitorProcessing"];
    if private {
        &ALL
    } else {
        &ALL[..1]
    }
}

/// Memory the way the clipboard wants it.
fn block(b: &[u8]) -> windows::core::Result<HGLOBAL> {
    unsafe {
        let m = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
        let p = GlobalLock(m) as *mut u8;
        if p.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        let _ = GlobalUnlock(m);
        Ok(m)
    }
}

/// Put text on the clipboard. `private` is for incognito and hidden games.
fn copy(owner: HWND, s: &str, private: bool) -> windows::core::Result<()> {
    let t: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    unsafe {
        OpenClipboard(Some(owner))?;
        let r = (|| {
            EmptyClipboard()?;
            // 13 is text in Unicode. Windows owns the memory from here on.
            SetClipboardData(13, Some(HANDLE(block(&t)?.0)))?;
            for m in marks(private) {
                // The number 0 stands for no. Without these the text is still copied.
                let _ = block(&[0; 4]).and_then(|b| SetClipboardData(RegisterClipboardFormatW(&HSTRING::from(*m)), Some(HANDLE(b.0))));
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        r
    }
}

fn rect_covers(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left && outer.top <= inner.top && outer.right >= inner.right && outer.bottom >= inner.bottom
}

/// True when an opaque visible window above `target` completely covers its client area.
fn is_covered(target: HWND, overlay: HWND, client: &RECT) -> bool {
    let mut cur = target;
    for _ in 0..2000 {
        let Ok(prev) = (unsafe { GetWindow(cur, GW_HWNDPREV) }) else { break };
        if prev.is_invalid() {
            break;
        }
        cur = prev;
        if cur == overlay {
            continue;
        }
        unsafe {
            if !IsWindowVisible(cur).as_bool() || IsIconic(cur).as_bool() {
                continue;
            }
            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(cur, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, size_of::<u32>() as u32).is_ok() && cloaked != 0 {
                continue;
            }
            let ex = GetWindowLongW(cur, GWL_EXSTYLE);
            if ex & (WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0) as i32 != 0 {
                continue;
            }
            let mut r = RECT::default();
            if DwmGetWindowAttribute(cur, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).is_err()
                && GetWindowRect(cur, &mut r).is_err()
            {
                continue;
            }
            if rect_covers(&r, client) {
                return true;
            }
        }
    }
    false
}

impl App {
    fn is_game(&self, h: HWND) -> Option<String> {
        if let Some(t) = &self.forced {
            // `exe:My Game` goes by where the program is, so a browser page about the game doesn't count.
            let hit = match t.strip_prefix("exe:") {
                Some(e) => games::exe_of(h).is_some_and(|x| x.to_lowercase().contains(&e.to_lowercase())),
                None => games::title(h).contains(t.as_str()),
            };
            return hit.then(|| "practice".to_string());
        }
        let exe = games::exe_of(h)?;
        self.book.name(&exe).filter(|n| self.book.translated(n))
    }

    fn sync_z_order(&mut self, target: HWND) {
        unsafe {
            if self.in_front {
                let _ =
                    SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                self.topmost = true;
                return;
            }
            if self.topmost {
                let _ = SetWindowPos(self.window, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                self.topmost = false;
            }
            if IsWindowVisible(self.window).as_bool() && GetWindow(target, GW_HWNDPREV).is_ok_and(|w| w == self.window) {
                return;
            }
            let mut cur = target;
            let mut above = HWND_TOP;
            for _ in 0..2000 {
                let Ok(prev) = GetWindow(cur, GW_HWNDPREV) else { break };
                if prev.is_invalid() {
                    break;
                }
                cur = prev;
                if cur == self.window || !IsWindowVisible(cur).as_bool() {
                    continue;
                }
                if GetWindowLongW(cur, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as i32 != 0 {
                    continue;
                }
                above = cur;
                break;
            }
            let _ = SetWindowPos(self.window, Some(above), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    /// Runs a few times a second: follows the game window, keeping it translated while visible behind other windows.
    fn follow(&mut self) {
        let over = self.sh.flash.lock().unwrap().take_if(|f| f.1.elapsed() > Duration::from_millis(1600)).is_some();
        if over {
            self.redraw();
        }
        let f = unsafe { GetForegroundWindow() };
        // With nothing else open, a minimised window stays the one in front.
        let fg_game = if f.is_invalid() || unsafe { IsIconic(f) }.as_bool() { None } else { self.is_game(f).map(|n| (f.0 as isize, n)) };
        let mut next_front = false;
        let mut next_visible = false;
        if let Some((h, name)) = fg_game {
            self.target = Some((h, name));
            next_front = true;
            next_visible = true;
            offer::close_offer();
            if self.sh.ask_room.swap(false, Ordering::Relaxed) {
                offer::ask_room(HWND(h as _), &self.book);
            }
        } else if let Some((t_raw, _)) = self.target.as_ref() {
            let t = HWND(*t_raw as _);
            let alive = unsafe { IsWindow(Some(t)) }.as_bool() && self.is_game(t).is_some();
            if !alive {
                self.target = None;
                self.sh.target.store(0, Ordering::Relaxed);
            } else if self.set.translate_in_background && unsafe { IsWindowVisible(t) }.as_bool() && !unsafe { IsIconic(t) }.as_bool() {
                if let Some(r) = capture::client_area(t) {
                    next_visible = !is_covered(t, self.window, &r);
                }
            }
        }
        self.clear_up();
        self.story(f, next_front);
        if !next_front && self.forced.is_none() && !f.is_invalid() && !self.sh.paused.load(Ordering::Relaxed) {
            self.watch.look(f, &self.book);
        }
        if next_front && self.sh.slow.load(Ordering::Relaxed) >= SLOW_LINES {
            self.lighten();
        }
        let changed = next_front != self.in_front || next_visible != self.visible;
        self.in_front = next_front;
        self.visible = next_visible;
        if let Some((t_raw, ref name)) = self.target {
            if next_visible {
                if self.game.lock().unwrap().as_deref() != Some(name.as_str()) {
                    let name = name.clone();
                    // Its settings first, so nothing of it is written down that shouldn't be.
                    self.apply(Some(&name));
                    self.sh.new_game(&name);
                    self.page_keys(false);
                    if self.set.incognito {
                        log!("a game is visible");
                        self.sh.flash("Incognito: nothing is saved");
                    } else {
                        log!("game visible: {name}");
                    }
                    self.sh.slow.store(0, Ordering::Relaxed);
                    self.stays(&name);
                    *self.game.lock().unwrap() = Some(name);
                }
                self.sh.target.store(t_raw, Ordering::Relaxed);
            }
        }
        self.sh.visible.store(next_visible, Ordering::Relaxed);
        // Hotkeys only apply while the game itself is in front.
        self.keys(next_front);
        if !next_visible {
            if changed {
                unsafe {
                    let _ = ShowWindow(self.window, SW_HIDE);
                }
                self.place = RECT::default();
            }
            return;
        }
        if let Some((t_raw, _)) = self.target {
            let t = HWND(t_raw as _);
            if let Some(r) = capture::client_area(t) {
                if r != self.place || changed {
                    self.place = r;
                    self.redraw();
                } else {
                    self.sync_z_order(t);
                }
            }
        }
    }

    fn keys(&mut self, on: bool) {
        if on == self.keys_on {
            return;
        }
        self.keys_on = on;
        self.page_keys(on && self.sh.history_at.load(Ordering::Relaxed) >= 0);
        let k = self.set.clone();
        for (id, name) in [
            (KEY_RESCAN, &k.rescan_key),
            (KEY_TOGGLE, &k.toggle_key),
            (KEY_HISTORY, &k.history_key),
            (KEY_PAUSE, &k.pause_key),
            (KEY_COPY, &k.copy_key),
            (KEY_MODE, &k.mode_key),
            (KEY_BIGGER, &k.bigger_key),
            (KEY_SMALLER, &k.smaller_key),
        ] {
            self.key(id, name, on, false);
        }
        // Nothing to change when everything is romaji, so the game keeps that key.
        self.key(KEY_SWAP, &k.swap_key, on && k.output != settings::Output::Romaji, false);
    }

    fn key(&self, id: i32, name: &str, on: bool, repeat: bool) {
        unsafe {
            if !on {
                let _ = UnregisterHotKey(Some(self.window), id);
            } else if let Some((held, k)) = key_code(name) {
                let how = HOT_KEY_MODIFIERS(held) | if repeat { HOT_KEY_MODIFIERS(0) } else { MOD_NOREPEAT };
                if let Err(e) = RegisterHotKey(Some(self.window), id, how, k) {
                    log!("the {name} key is taken by another program: {e}");
                    self.sh.flash(&format!(
                        "{name} is used by another program. Click the moon in the system tray and choose another one under Keys."
                    ));
                }
            }
        }
    }

    fn page_keys(&mut self, on: bool) {
        if on != self.paging {
            self.paging = on;
            for (id, name) in [(KEY_OLDER, &self.set.older_key), (KEY_NEWER, &self.set.newer_key)] {
                self.key(id, name, on, true);
            }
        }
    }

    fn history(&mut self, step: Option<isize>) {
        let at = self.sh.history_at.load(Ordering::Relaxed);
        let last = self.sh.history.lock().unwrap().len() as isize - 1;
        let to = match step {
            None if at >= 0 => -1,
            None => 0,
            Some(d) => (at + d).clamp(0, last.max(0)),
        };
        self.sh.history_at.store(to, Ordering::Relaxed);
        self.page_keys(to >= 0 && self.keys_on);
        self.redraw();
    }

    fn redraw(&mut self) {
        let (w, h) = (self.place.right - self.place.left, self.place.bottom - self.place.top);
        if !self.visible || w <= 0 || h <= 0 {
            return;
        }
        let mut note = self.sh.note.lock().unwrap().clone();
        // A warning (see `Shared::warn`) also comes before what's said all the time.
        if let Some((f, _)) = self.sh.flash.lock().unwrap().as_ref().filter(|f| note.is_empty() || f.1 > Instant::now()) {
            note = f.clone();
        }
        let hint = format!("{} / {} to scroll · {} to close", self.set.older_key, self.set.newer_key, self.set.history_key);
        let s = self.sh.scene.lock().unwrap();
        let at = self.sh.history_at.load(Ordering::Relaxed);
        let past = self.sh.history.lock().unwrap();
        let hide = self.sh.hidden.load(Ordering::Relaxed);
        let r = self.painter.draw(&s, hide, &note, (at >= 0).then(|| (past.as_slice(), at as usize)), &hint, w, h);
        drop(past);
        drop(s);
        if let Err(e) = r.and_then(|_| self.painter.present(self.window, self.place.left, self.place.top)) {
            log!("drawing failed: {e}");
        }
        if let Some((t_raw, _)) = self.target {
            self.sync_z_order(HWND(t_raw as _));
        }
    }

    fn toggle_hide(&mut self) {
        let h = !self.sh.hidden.load(Ordering::Relaxed);
        self.sh.hidden.store(h, Ordering::Relaxed);
        log!("{}", if h { "hidden" } else { "shown" });
        self.sh.flash(if h { "English hidden" } else { "English shown" });
        self.redraw();
    }

    fn swap(&mut self) {
        let en = {
            let mut s = self.sh.scene.lock().unwrap();
            s.swapped = !s.swapped;
            s.swapped
        };
        self.sh.flash(match (self.set.output, self.set.above_now(en)) {
            (settings::Output::Learn, _) if en => "Tight menus: English",
            (settings::Output::Learn, _) => "Tight menus: romaji",
            (_, settings::Above::Nothing) => "Only English",
            (_, settings::Above::Romaji) => "Romaji above the English",
            _ => "Japanese above the English",
        });
        self.sh.news.notify_all();
        self.redraw();
    }

    fn toggle_pause(&mut self) {
        let p = !self.sh.paused.load(Ordering::Relaxed);
        self.sh.paused.store(p, Ordering::Relaxed);
        log!("{}", if p { "paused" } else { "resumed" });
        self.sh.flash(&if p { format!("Paused. {} to resume", self.set.pause_key) } else { "Resumed".into() });
        if p {
            self.sh.scene.lock().unwrap().items.clear();
        }
        self.sh.news.notify_all();
        self.redraw();
    }

    /// Use the settings as they are for this game, or for all games.
    fn apply(&mut self, game: Option<&str>) {
        let new = Arc::new(self.book.settings(game));
        // Records are one file for all games, so hidden ones stay out of them.
        log::RECORDS.store(new.records && !new.incognito && !game.is_some_and(hidden::is_code), Ordering::Relaxed);
        if new == self.set {
            // The same, but for this game now.
            self.sh.use_settings(game, new);
            return;
        }
        let on = self.keys_on;
        // The keys may have changed.
        self.keys(false);
        // What the key changed was meant for the way it was.
        if (new.output, new.above) != (self.set.output, self.set.above) {
            self.sh.scene.lock().unwrap().swapped = false;
        }
        self.sh.use_settings(game, new.clone());
        self.painter.restyle(&new);
        self.set = new;
        self.keys(on);
        self.sh.news.notify_all();
        self.redraw();
    }

    /// Save after a change, and use it straight away.
    fn changed(&mut self) {
        self.save();
        let g = self.game.lock().unwrap().clone();
        self.apply(g.as_deref());
    }

    /// Change a setting from the menu or with a key. When the game being played has its own value, that's the one to change.
    fn choose(&mut self, key: &str, v: impl Into<toml::Value>) {
        let g = self.game.lock().unwrap().clone().filter(|g| self.book.changed(key, Some(g)));
        self.book.set(key, g.as_deref(), v.into());
        self.changed();
    }

    fn switch_mode(&mut self) {
        self.set_mode(match self.set.mode {
            Mode::Auto | Mode::AutoLight => "game-first",
            Mode::GameFirst => "quality",
            Mode::Quality => "auto",
        });
        let (mode, name) = match self.set.mode {
            Mode::GameFirst => (settings::LIGHT.0, "Translator: always lighter"),
            Mode::Quality => (settings::BEST.0, "Translator: always best quality"),
            _ => ("auto", "Translator: Auto"),
        };
        self.sh.flash(parts::translators(&self.root).lacks(mode).unwrap_or(name));
    }

    /// For the game that's being played, or for all when there's none.
    fn set_mode(&mut self, m: &str) {
        log!("mode: {m}");
        let g = self.game.lock().unwrap().clone();
        self.book.set("mode", g.as_deref(), m.into());
        self.changed();
    }

    /// The game needs the graphics card itself. A choice the player made for this game stays.
    fn lighten(&mut self) {
        self.sh.slow.store(0, Ordering::Relaxed);
        let Some(g) = self.game.lock().unwrap().clone() else { return };
        if self.set.mode != Mode::Auto || !self.keeper.lighter_helps(&self.set) {
            return;
        }
        log!("the graphics card is busy with the game: lighter translator from now on");
        self.book.set("mode", Some(&g), settings::AUTO_LIGHT.0.into());
        self.changed();
        self.sh.flash("This game needs the graphics card: lighter translator from now on");
    }

    fn resize_text(&mut self, by: i64) {
        self.choose("text_size", self.set.text_size as i64 + by);
        self.sh.flash(&format!("Text size {} %", self.set.text_size));
    }

    /// Is it a hidden game, or one with incognito on?
    fn is_private(&self, game: Option<&str>) -> bool {
        game.is_some_and(hidden::is_code) || self.book.settings(game).incognito
    }

    fn copy_last(&self) {
        let last = self.sh.history.lock().unwrap().last().cloned();
        let Some((jp, en)) = last else { return self.sh.flash("Nothing to copy yet") };
        let game = self.game.lock().unwrap().clone();
        self.sh.flash(match copy(self.window, &format!("{jp}\r\n{en}"), self.is_private(game.as_deref())) {
            Ok(()) => "Copied the last line",
            Err(_) => "Couldn't copy: another program is using the clipboard",
        });
    }

    fn open_file(p: &Path) {
        let p = HSTRING::from(format!("\"{}\"", p.display()));
        unsafe { ShellExecuteW(None, w!("open"), w!("notepad.exe"), &p, None, SW_SHOWNORMAL) };
    }

    fn open_as_windows_does(p: &Path) {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(p), None, None, SW_SHOWNORMAL) };
    }

    fn pick(&mut self, n: usize) {
        match n {
            PICK_HIDE => self.toggle_hide(),
            PICK_PAUSE => self.toggle_pause(),
            PICK_LOOK => {
                let l = if self.set.look == Look::Natural { "box" } else { "natural" };
                self.choose("look", l);
            }
            PICK_AUTO => self.set_mode("auto"),
            PICK_BEST => self.set_mode("quality"),
            PICK_LIGHT => self.set_mode("game-first"),
            PICK_INCOGNITO => {
                let on = !self.set.incognito;
                self.choose("incognito", on);
                self.sh.flash(if on { "Incognito on. This session was deleted" } else { "Incognito off" });
            }
            PICK_OPEN => {}
            PICK_HISTORY => {
                // The window asks the app for its state, so it has to wait until this is done.
                let _ = unsafe { PostMessageW(Some(self.window), WM_SHOW, WPARAM(1), LPARAM(0)) };
            }
            n if n >= PICK_FORGET && n - PICK_FORGET < self.book.games.len() => {
                if let Some(g) = self.book.name(&self.book.games[n - PICK_FORGET]) {
                    if self.book.translated(&g) {
                        self.book.set("translate", Some(&g), false.into());
                    } else {
                        self.book.reset("translate", Some(&g));
                    }
                }
                self.changed();
            }
            n if n >= PICK_WINDOW && n - PICK_WINDOW < self.menu_windows.len() => {
                let g = self.menu_windows.swap_remove(n - PICK_WINDOW);
                self.add_game(&g.exe);
                unsafe {
                    if IsIconic(HWND(g.handle as _)).as_bool() {
                        let _ = ShowWindow(HWND(g.handle as _), SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(HWND(g.handle as _));
                }
            }
            _ => {}
        }
        // Look at the active window again: the list of games may have changed.
        self.place = RECT::default();
        self.follow();
    }

    /// The answer to "Translate this game?".
    fn answered(&mut self, exe: &str, yes: bool) {
        if yes {
            self.add_game(exe);
            self.follow();
        } else {
            self.not_a_game(exe);
            self.changed();
        }
    }

    /// Reading ahead: look for the story of the game being played, or let it go. Asks once where it could work.
    fn story(&mut self, h: HWND, front: bool) {
        let game = self.target.as_ref().map(|t| t.1.clone()).filter(|_| self.forced.is_none());
        let english = self.set.output == settings::Output::English;
        let known = self.game.lock().unwrap().clone();
        let want = game.clone().filter(|g| known.as_ref() == Some(g) && self.set.ahead && english);
        if want.is_some() || game.is_none() || known == game {
            let mut s = self.sh.script.lock().unwrap();
            if s.0 != want {
                *s = (want.clone(), None);
                drop(s);
                let exe = self.target.as_ref().and_then(|t| games::exe_of(HWND(t.0 as _)));
                if let (Some(g), Some(exe)) = (want, exe) {
                    ahead::begin(self.sh.clone(), g, exe);
                }
            }
        }
        let Some(g) = game.filter(|_| front) else { return self.front_since = None };
        if self.front_since.as_ref().is_none_or(|f| f.0 != g) {
            self.front_since = Some((g.clone(), std::time::Instant::now()));
        }
        let waited = self.front_since.as_ref().is_some_and(|f| f.1.elapsed() >= offer::PLAYED);
        if !waited
            || !english
            || self.asked_ahead.contains(&g)
            || self.book.changed("ahead", Some(&g))
            || offer::open()
            || self.sh.paused.load(Ordering::Relaxed)
        {
            return;
        }
        self.asked_ahead.push(g.clone());
        if games::exe_of(h).is_some_and(|e| ahead::promising(&e)) {
            offer::ask_ahead(h, g, &self.book);
        }
    }

    /// The answer to "Read ahead in this game?".
    fn read_ahead(&mut self, game: &str, yes: bool) {
        self.book.set("ahead", Some(game), yes.into());
        self.changed();
    }

    /// The answer to "There's no room". With `always` it's also the answer from now on.
    fn make_room(&mut self, a: offer::Room, always: bool) {
        use offer::Room::*;
        match a {
            Oldest | Stop if always => {
                self.book.set("when_full", None, if a == Oldest { "oldest" } else { "stop" }.into());
                self.changed();
            }
            More => {
                self.book.set("space_mb", None, (self.set.space_mb as i64 + offer::MORE).into());
                self.changed();
            }
            _ => {}
        }
        if a != Stop {
            let g = self.game.lock().unwrap().clone();
            saved::make_room(&self.root, self.set.space_mb, a == Oldest, g.as_deref());
        }
        self.sh.flash(match a {
            Oldest => "The oldest saved files were deleted",
            Stop => "Nothing new is saved",
            More => "More room for saved files",
        });
    }

    /// Don't ask about this one again.
    fn not_a_game(&mut self, exe: &str) {
        if !self.book.not_games.iter().any(|x| x.eq_ignore_ascii_case(exe)) {
            self.book.not_games.push(exe.into());
        }
    }

    fn take_settings(&mut self, s: &str) -> Result<(), String> {
        self.book.take(s)?;
        self.changed();
        Ok(())
    }

    /// Is a game open?
    fn playing(&self) -> bool {
        self.target.is_some()
    }

    /// Put a game behind the PIN, or take it out again. Its files get another name.
    fn hide(&mut self, exe: &str, on: bool) -> Result<(), String> {
        let Some(old) = self.book.name(exe) else { return Ok(()) };
        if on == hidden::is_code(&old) {
            return Ok(());
        }
        let before = self.book.clone();
        let new = if on {
            let code = hidden::Private::new_code();
            self.book.drop_game(exe);
            self.book.private.games.push(hidden::Hidden { exe: exe.into(), code: code.clone() });
            code
        } else {
            self.book.private.games.retain(|h| h.code != old);
            self.book.add_game(exe);
            self.book.name(exe).unwrap_or_else(|| games::file_name(exe))
        };
        self.book.renamed(&old, &new);
        // The new name has to be on the disk before the files have it, or nobody would know whose they are.
        let saved = self.book.save().map_err(|e| {
            log!("couldn't save the settings: {e}");
            "YumeMiru couldn't save its settings, so nothing was changed. Try again in a moment.".to_string()
        });
        if let Err(e) = saved.and_then(|_| hidden::rename(&self.root, &old, &new)) {
            self.book = before;
            if let Err(e) = self.book.save() {
                log!("couldn't save the settings: {e}");
            }
            return Err(e);
        }
        if on {
            log::forget(&self.root, &old);
            self.book.forget_repair();
        }
        self.sh.renamed.lock().unwrap().push((old.clone(), new.clone()));
        self.book.private.leaving.push(old.clone());
        self.stays(&new);
        // It may be running. Then it goes on under the new name.
        if let Some((_, n)) = self.target.as_mut().filter(|t| t.1 == old) {
            *n = new;
        }
        let mut g = self.game.lock().unwrap();
        if g.as_ref() == Some(&old) {
            *g = None;
        }
        drop(g);
        self.changed();
        Ok(())
    }

    /// Delete the files of games that have another name now, or are gone, as soon as nothing uses them. Those that are left
    /// are remembered for the next start.
    fn clear_up(&mut self) {
        let all = &mut self.book.private.leaving;
        let n = all.len();
        all.retain(|n| !hidden::erase(&self.root, n));
        if all.len() < n {
            self.save();
        }
    }

    /// The files of this name are in use again, so they aren't deleted.
    fn stays(&mut self, name: &str) {
        let all = &mut self.book.private.leaving;
        let n = all.len();
        all.retain(|l| !l.eq_ignore_ascii_case(name));
        if all.len() < n {
            self.save();
        }
    }

    fn save(&self) {
        if let Err(e) = self.book.save() {
            log!("couldn't save the settings: {e}");
            self.sh.flash("Couldn't save the settings");
        }
    }

    /// Delete everything of a game. While it runs its file is in use and can only be emptied.
    fn erase_all(&mut self, code: &str) {
        self.with_saved(code, "couldn't delete what was saved", |s| s.clear_all());
        let mut g = self.game.lock().unwrap();
        if g.as_deref() == Some(code) {
            *g = None;
            self.sh.history.lock().unwrap().clear();
        }
        drop(g);
        hidden::erase(&self.root, code);
        // Its empty file may still be open.
        self.book.private.leaving.push(code.into());
    }

    fn add_game(&mut self, exe: &str) {
        if self.book.private.code_of(exe).is_some() {
            return;
        }
        self.book.not_games.retain(|x| !x.eq_ignore_ascii_case(exe));
        let new = !self.book.games.iter().any(|x| x.eq_ignore_ascii_case(exe));
        self.book.add_game(exe);
        let Some(name) = self.book.name(exe) else { return };
        self.stays(&name);
        // Choosing it again also means translating it again.
        if !self.book.translated(&name) {
            self.book.reset("translate", Some(&name));
            self.changed();
        }
        if new {
            self.changed();
        }
    }

    /// What the settings window needs to know.
    fn view(&self) -> window::View {
        // One after the other: both look at the game's name.
        let (state, game) = (self.state(), self.game.lock().unwrap().clone());
        window::View { book: self.book.clone(), game, state, paused: self.sh.paused.load(Ordering::Relaxed), root: self.root.clone() }
    }

    fn with_saved(&self, game: &str, wrong: &str, f: impl FnOnce(&yumemiru_core::store::Store) -> yumemiru_core::store::R<()>) {
        if !saved::lines(&self.root, game).exists() {
            return;
        }
        let r = saved::open(&self.root, game).and_then(|s| Ok(f(&s)?));
        if let Err(e) = r {
            log!("{wrong}: {e}");
        }
    }

    /// Something decided in the settings window.
    fn act(&mut self, a: window::Act) {
        use window::Act::*;
        let current = |a: &App, g: &str| a.game.lock().unwrap().as_deref() == Some(g);
        match a {
            Set(k, g, v) => {
                self.book.set(k, g.as_deref(), v);
                self.changed();
            }
            Reset(k, g) => {
                self.book.reset(k, g.as_deref());
                self.changed();
            }
            SaveLook(n, g) => {
                self.book.save_look(&n, g.as_deref());
                self.changed();
            }
            UseLook(n, g) => {
                self.book.use_look(&n, g.as_deref());
                self.changed();
            }
            DropLook(n) => {
                self.book.looks.remove(&n);
                self.changed();
            }
            RemoveGame(exe, erase) => {
                let name = self.book.name(&exe).unwrap_or_else(|| games::file_name(&exe));
                self.book.drop_game(&exe);
                // The same game may be there twice, from two folders. Those share their files.
                if erase && !self.book.games.iter().any(|g| self.book.name(g).as_deref() == Some(&name)) {
                    self.erase_all(&name);
                    self.book.forget_game(&name);
                }
                self.not_a_game(&exe);
                self.book.forget_repair();
                self.changed();
            }
            SetPin(p) => {
                self.book.private.set_pin(&p);
                self.changed();
            }
            ForgetHidden(code) => {
                self.erase_all(&code);
                self.book.private.games.retain(|h| h.code != code);
                self.book.forget_game(&code);
                self.book.forget_repair();
                self.changed();
            }
            ResetHidden => {
                for h in std::mem::take(&mut self.book.private.games) {
                    self.erase_all(&h.code);
                    self.book.forget_game(&h.code);
                }
                let leaving = std::mem::take(&mut self.book.private.leaving);
                self.book.private = Default::default();
                self.book.private.leaving = leaving;
                self.book.forget_repair();
                self.changed();
            }
            ClearHistory(g) => {
                if current(self, &g) {
                    self.sh.history.lock().unwrap().clear();
                }
                self.with_saved(&g, "couldn't delete a history", |s| s.clear_history());
            }
            ClearSaved(g) => {
                self.with_saved(&g, "couldn't delete saved translations", |s| s.clear());
            }
            ClearAll(g) => {
                let playing = current(self, &g);
                if playing {
                    self.sh.history.lock().unwrap().clear();
                }
                if let Err(e) = saved::clear(&self.root, &g, playing) {
                    log!("couldn't delete what was saved: {e}");
                }
            }
            Fix(g, jp, en) => {
                self.with_saved(&g, "couldn't keep your words", |s| s.fix(&jp, &en));
                if current(self, &g) {
                    self.sh.fixed.lock().unwrap().push((jp, en));
                    self.sh.news.notify_all();
                }
            }
            Unfix(g, jp) => {
                self.with_saved(&g, "couldn't undo a correction", |s| s.unfix(&jp));
                if current(self, &g) {
                    // Nothing to show, only that the list has changed.
                    self.sh.fixed.lock().unwrap().push((jp, String::new()));
                }
            }
            Copy(g, s) => {
                if let Err(e) = copy(self.window, &s, self.is_private(Some(&g))) {
                    log!("couldn't copy: {e}");
                }
            }
            ClearRecords => {
                journal::clear();
                log::clear(&self.root);
            }
            Pause => self.toggle_pause(),
            Open(p) => Self::open_file(&p),
            Folder => Self::open_as_windows_does(&self.root),
            Setup => Self::open_as_windows_does(&self.root.join(parts::SETUP)),
            Nothing => {}
            AddGame(..) | Browse(_) | Startup(_) | Shortcut(_) | OwnModel(_) | Picture(_) | Play(_) | Export(_) | ShareOut(..)
            | ShareIn(..) | SecretsOut | SecretsIn | Hide(..) | SettingsOut | SettingsIn => {}
        }
        self.place = RECT::default();
        self.follow();
    }

    fn state(&self) -> String {
        let note = self.sh.note.lock().unwrap().clone();
        let paused = self.sh.paused.load(Ordering::Relaxed);
        let loaded = self.sh.engine_loaded.load(Ordering::Relaxed);
        match self.game.lock().unwrap().as_ref() {
            _ if !note.is_empty() => note,
            _ if paused => "Paused".into(),
            _ if !loaded && !parts::missing(&self.root, parts::own_model(&self.set).is_some()).needed.is_empty() => {
                "Some files are still missing. The Library page says which.".into()
            }
            _ if self.book.games.is_empty() => "Ready. Start your game, then choose it.".into(),
            _ if saved::full() && !self.set.incognito => "No room for saved files. Delete some under General.".into(),
            None => "Ready. Start your game.".into(),
            Some(_) if self.set.incognito => "Incognito: nothing is saved.".into(),
            Some(_) if !loaded => "Sleeping (will wake when needed)".into(),
            Some(g) if hidden::is_code(g) => "Ready.".into(),
            Some(g) => format!("Ready. Last game: {}", self.book.title(g)),
        }
    }

    fn menu(&mut self) -> Option<HMENU> {
        unsafe {
            let m = CreatePopupMenu().ok()?;
            let add = |m: HMENU, id: usize, s: &str, f: MENU_ITEM_FLAGS| {
                let _ = AppendMenuW(m, MF_STRING | f, id, &HSTRING::from(s.replace('&', "&&")));
            };
            let tick = |on: bool| if on { MF_CHECKED } else { MF_ENABLED };
            let game = self.game.lock().unwrap().clone();
            let state = self.state();
            add(m, PICK_OPEN, "Open YumeMiru", MF_ENABLED);
            // Bold: it's also what a plain click does.
            let _ = SetMenuDefaultItem(m, PICK_OPEN as u32, 0);
            add(m, 0, &state, MF_GRAYED);
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            self.menu_windows = games::open_windows();
            let sub = CreatePopupMenu().ok()?;
            for (i, w) in self.menu_windows.iter().enumerate() {
                let t: String = w.title.chars().take(60).collect();
                add(sub, PICK_WINDOW + i, &t, tick(self.book.games.iter().any(|g| g.eq_ignore_ascii_case(&w.exe))));
            }
            let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, w!("Translate this window"));
            if !self.book.games.is_empty() {
                let sub = CreatePopupMenu().ok()?;
                for (i, g) in self.book.games.iter().enumerate() {
                    let name = self.book.name(g).unwrap_or_default();
                    add(sub, PICK_FORGET + i, &self.book.title(&name), tick(self.book.translated(&name)));
                }
                let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, w!("Library: which games to translate"));
            }
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            add(m, PICK_HIDE, &format!("Hide English ({} in game)", self.set.toggle_key), tick(self.sh.hidden.load(Ordering::Relaxed)));
            add(m, PICK_PAUSE, &format!("Pause ({} in game)", self.set.pause_key), tick(self.sh.paused.load(Ordering::Relaxed)));
            add(m, PICK_LOOK, "Text on a dark box", tick(self.set.look == Look::Box));
            let sub = CreatePopupMenu().ok()?;
            add(sub, PICK_AUTO, "Auto", tick(matches!(self.set.mode, Mode::Auto | Mode::AutoLight)));
            add(sub, PICK_BEST, settings::BEST.1, tick(self.set.mode == Mode::Quality));
            add(sub, PICK_LIGHT, settings::LIGHT.1, tick(self.set.mode == Mode::GameFirst));
            let have = parts::translators(&self.root);
            // Before one is chosen too: the menu closes with the choice.
            for lacks in [settings::BEST.0, settings::LIGHT.0].iter().filter_map(|m| have.lacks(m)) {
                add(sub, 0, lacks, MF_GRAYED);
            }
            let _ = AppendMenuW(
                m,
                MF_POPUP,
                sub.0 as usize,
                if game.is_some() { w!("Translator for this game") } else { w!("Translator for all games") },
            );
            add(m, PICK_INCOGNITO, "Incognito: save nothing", tick(self.set.incognito));
            if game.as_ref().is_some_and(|g| !hidden::is_code(g)) && !self.set.incognito {
                add(m, PICK_HISTORY, &format!("History of this game ({} in game)", self.set.history_key), MF_ENABLED);
            }
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            add(m, PICK_QUIT, "Quit YumeMiru", MF_ENABLED);
            Some(m)
        }
    }
}

/// Run something on the app's state. Windows can call back while that's already happening; those calls are skipped,
/// and the timer catches up.
fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

/// Everything on the screen goes at once. What's left to finish behind it isn't the player's concern.
fn quit(window: HWND) {
    window::close();
    unsafe {
        let _ = ShowWindow(window, SW_HIDE);
        let _ = DestroyWindow(window);
    }
}

fn tray_menu(window: HWND) {
    let Some(Some(m)) = with_app(|a| a.menu()) else { return };
    // The menu runs its own message loop, so the app's state must not be held while it's open.
    let picked = unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu wouldn't close when clicking elsewhere.
        let _ = SetForegroundWindow(window);
        let n = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, p.x, p.y, None, window, None);
        let _ = DestroyMenu(m);
        n.0 as usize
    };
    if picked == PICK_QUIT {
        quit(window);
    } else if picked == PICK_OPEN {
        window::open();
    } else if picked != 0 {
        with_app(|a| a.pick(picked));
    }
}

/// Windows opens a program's menu bar when Alt is pressed and let go alone, and the game never sees the key that was
/// pressed with it. An unused key in between stops that.
fn keep_alt_quiet(lp: LPARAM) {
    if lp.0 as u32 & MOD_ALT.0 == 0 {
        return;
    }
    let press = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, ..Default::default() } },
    };
    unsafe { SendInput(&[press(Default::default()), press(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn on_message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_TIMER => {
            with_app(|a| a.follow());
        }
        WM_REDRAW => {
            // Several changes can arrive together. Draw once.
            let mut q = MSG::default();
            while unsafe { PeekMessageW(&mut q, Some(h), WM_REDRAW, WM_REDRAW, PM_REMOVE) }.as_bool() {}
            with_app(|a| a.redraw());
        }
        WM_HOTKEY => {
            keep_alt_quiet(lp);
            with_app(|a| match wp.0 as i32 {
                KEY_RESCAN => {
                    a.sh.deep_scan.store(true, Ordering::Relaxed);
                    a.sh.flash(if a.sh.paused.load(Ordering::Relaxed) {
                        "Paused, so there's nothing to rescan"
                    } else {
                        "Reading the screen again…"
                    });
                }
                KEY_TOGGLE => a.toggle_hide(),
                KEY_PAUSE => a.toggle_pause(),
                KEY_HISTORY => a.history(None),
                KEY_COPY => a.copy_last(),
                KEY_MODE => a.switch_mode(),
                KEY_SWAP => a.swap(),
                KEY_BIGGER => a.resize_text(10),
                KEY_SMALLER => a.resize_text(-10),
                KEY_OLDER => a.history(Some(4)),
                KEY_NEWER => a.history(Some(-4)),
                _ => {}
            });
        }
        WM_TRAY if lp.0 as u32 == WM_LBUTTONUP => window::open(),
        WM_TRAY if lp.0 as u32 == WM_RBUTTONUP => tray_menu(h),
        WM_SHOW => {
            if wp.0 == 1 {
                window::open_history()
            } else {
                window::open()
            }
        }
        WM_CLOSE => quit(h),
        // Windows' own taskbar has started again, or only now while the PC is starting: the moon has to be put back.
        m if m == TASKBAR.load(Ordering::Relaxed) => {
            with_app(|a| unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &a.tray);
            });
        }
        WM_DESTROY => {
            with_app(|a| {
                a.sh.quit.store(true, Ordering::Relaxed);
                a.sh.news.notify_all();
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &a.tray);
                }
            });
            unsafe { PostQuitMessage(0) };
        }
        _ => return unsafe { DefWindowProcW(h, m, wp, lp) },
    }
    LRESULT(0)
}

/// The moon that build.rs put into the program, in the size that's asked for.
fn icon(size: SYSTEM_METRICS_INDEX) -> HICON {
    unsafe {
        let n = GetSystemMetrics(size);
        let inst = GetModuleHandleW(None).unwrap_or_default();
        LoadImageW(Some(inst.into()), windows::core::PCWSTR(1 as _), IMAGE_ICON, n, n, LR_SHARED).map(|h| HICON(h.0)).unwrap_or_default()
    }
}

/// Only one YumeMiru at a time. When there's one already, it's asked to show its window, and this gives nothing.
fn only_one(quiet: bool) -> Result<Option<HANDLE>, Error> {
    let t = Instant::now();
    loop {
        unsafe {
            let m = CreateMutexW(None, false, w!("YumeMiru-one-at-a-time"))?;
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Ok(Some(m));
            }
            let _ = CloseHandle(m);
            if let Ok(h) = FindWindowW(w!("YumeMiruOverlay"), None) {
                if !quiet {
                    // Only the program that was just clicked may bring a window to the front, so pass that on.
                    let _ = AllowSetForegroundWindow(games::pid(h));
                    let _ = PostMessageW(Some(h), WM_SHOW, WPARAM(0), LPARAM(0));
                }
                return Ok(None);
            }
        }
        // It's just starting, or just closing.
        if t.elapsed() > Duration::from_secs(8) {
            return Err("YumeMiru is already running, but it doesn't answer. Close it in the Task Manager and try again.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn can_write(root: &Path) -> bool {
    let f = root.join("data").join("can-write");
    let ok = std::fs::create_dir_all(root.join("data")).is_ok() && std::fs::write(&f, "").is_ok();
    let _ = std::fs::remove_file(f);
    ok
}

/// Windows can have a setting for a program that scales it like a picture. Then places on the screen come out wrong.
fn check_scaling(root: &Path, asked: windows::core::Result<()>) {
    if let Err(e) = asked {
        log!("Windows kept its own scaling: {e}");
    }
    let told = root.join("data/scaling-told");
    if unsafe { GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) } == DPI_AWARENESS_PER_MONITOR_AWARE {
        let _ = std::fs::remove_file(told);
        return;
    }
    log!("Windows scales YumeMiru itself: a compatibility setting is on");
    // Once is enough, until it was right again.
    if !told.exists() && std::fs::write(told, "").is_ok() {
        std::thread::spawn(|| unsafe {
            let text = w!("Windows scales YumeMiru because of a compatibility setting. The English can be blurred or in the wrong place.\n\nTo change it, quit YumeMiru and right click YumeMiru.exe: Properties, Compatibility, Change high DPI settings. Take away both ticks there.");
            MessageBoxW(None, text, w!("YumeMiru"), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND)
        });
    }
}

fn run() -> Result<(), Error> {
    log::note_panics();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    // The log isn't open yet.
    let scaling = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let root = std::env::current_exe().ok().and_then(|e| root_of(&e)).ok_or("YumeMiru can't tell which folder it's in.")?;
    // Started by Windows it waits by the clock. Opened by the player it shows its window. Tests follow a window of their own.
    let quiet = args.iter().any(|a| a == startup::QUIET);
    let show = args.iter().any(|a| a == "--settings") || !quiet && value("--window").is_none();
    let Some(_only) = only_one(quiet)? else { return Ok(()) };
    if !can_write(&root) {
        return Err(format!("YumeMiru can't save anything in its folder, {}. Move the whole folder to a place of your own, like Documents, and start it from there.", root.display()).into());
    }
    log::open(&root);
    vault::open(&root)?;
    let plain = args.iter().any(|a| a == "--records");
    // Tests need the texts in the log.
    let trial = value("--image").or(value("--replay")).is_some();
    log::PLAIN.store(plain || trial, Ordering::Relaxed);
    journal::open(&root);
    let mut book = Book::load(&root)?;
    book.notes.iter().for_each(|n| log!("settings: {n}"));
    if let Some(m) = value("--mode") {
        book.forced.insert("mode".into(), m.into());
    }
    if let Some(l) = value("--look") {
        book.forced.insert("look".into(), l.into());
    }
    if trial || plain {
        book.forced.insert("records".into(), true.into());
    }
    if trial {
        book.forced.insert("incognito".into(), false.into());
    }
    let set = Arc::new(book.settings(None));
    log::RECORDS.store(set.records && !set.incognito, Ordering::Relaxed);
    let job = Arc::new(Job::new()?);
    if let Some(i) = value("--image") {
        let out = value("--out").ok_or("--image needs --out")?;
        return trial::run(&root, &set, &job, Path::new(&i), Path::new(&out), value("--game").as_deref().unwrap_or("practice"));
    }
    if let Some(i) = value("--replay") {
        let out = value("--out").ok_or("--replay needs --out")?;
        return trial::replay(
            &root,
            &set,
            job,
            Path::new(&i),
            Path::new(&out),
            value("--game").unwrap_or_else(|| "practice".into()),
            value("--ahead"),
        );
    }
    check_scaling(&root, scaling);
    let sh = Arc::new(Shared::default());
    sh.use_settings(None, set.clone());
    sh.paused.store(set.start_paused, Ordering::Relaxed);
    let game = Arc::new(Mutex::new(None));
    let window = unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        let class =
            WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: inst, lpszClassName: w!("YumeMiruOverlay"), ..Default::default() };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        CreateWindowExW(style, class.lpszClassName, w!("YumeMiru"), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst), None)?
    };
    let mut tray = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon(SM_CXSMICON),
        ..Default::default()
    };
    for (d, s) in tray.szTip.iter_mut().zip("YumeMiru".encode_utf16()) {
        *d = s;
    }
    unsafe {
        TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        let _ = Shell_NotifyIconW(NIM_ADD, &tray);
    }
    sh.main_window.store(window.0 as isize, Ordering::Relaxed);
    let painter = Painter::new(&set)?;
    let k = keeper::Keeper {
        sh: sh.clone(),
        root: root.clone(),
        job: job.clone(),
        chips: Default::default(),
        strong: Careful::default(),
        game: game.clone(),
        plan: Default::default(),
    };
    let strong = k.strong.clone();
    let (c, keeper) = (k.clone(), k.clone());
    std::thread::spawn(move || c.careful());
    let thinker = std::thread::spawn(move || k.think());
    // `--record file` keeps what the game shows, to replay with `--replay` later.
    let recorder = value("--record").and_then(|p| rec::Recorder::create(Path::new(&p)).map_err(|e| log!("can't record: {e}")).ok());
    let (s, r) = (sh.clone(), root.clone());
    let watcher = std::thread::spawn(move || {
        // The quick readers take 0.3 GB, so they wait for a game too.
        while s.target.load(Ordering::Relaxed) == 0 {
            if s.stopping() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let eyes = loop {
            match eyes::Eyes::open(&r) {
                Ok(e) => break e,
                Err(e) => {
                    log!("the reader couldn't start: {e}");
                    let why = if parts::missing(&r, true).needed.is_empty() {
                        e.to_string()
                    } else {
                        "The Library page says what's missing.".into()
                    };
                    s.say(&format!("The text reader couldn't start. {why}"));
                }
            }
            // The files may be on their way.
            for _ in 0..50 {
                if s.stopping() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        s.say("");
        eyes::run(s, eyes, strong, eyes::Live { recorder, cap: None })
    });
    let forced = value("--window");
    APP.set(Some(App {
        root,
        sh: sh.clone(),
        keeper,
        book,
        set,
        painter,
        window,
        tray,
        menu_windows: vec![],
        target: None,
        watch: offer::Watch::default(),
        in_front: false,
        visible: false,
        topmost: false,
        forced,
        place: RECT::default(),
        keys_on: false,
        paging: false,
        game,
        front_since: None,
        asked_ahead: vec![],
    }));
    startup::renew();
    shortcut::renew();
    if show {
        window::open();
    }
    unsafe {
        SetTimer(Some(window), 1, 120, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if window::takes(&m) {
                continue;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    sh.main_window.store(0, Ordering::Relaxed);
    let t = Instant::now();
    // Incognito may have been switched on a moment ago, and then this session still has to be deleted. That mustn't wait for
    // an engine.
    let incognito = sh.set().incognito;
    if incognito {
        job.end();
    }
    // A line that's being saved gets a moment. A model that's still loading doesn't. A new YumeMiru waits 8 seconds for this one.
    let most = |s: f32| t.elapsed() < Duration::from_secs_f32(s);
    while most(1.2) && !(thinker.is_finished() && watcher.is_finished()) || incognito && most(6.0) && !thinker.is_finished() {
        std::thread::sleep(Duration::from_millis(50));
    }
    with_app(App::clear_up);
    log!("closed");
    // The engines belong to a job that Windows ends together with this program.
    std::process::exit(0);
}

fn main() {
    if let Err(e) = run() {
        log!("{e}");
        unsafe { MessageBoxW(None, &HSTRING::from(e.to_string()), w!("YumeMiru"), MB_OK | MB_ICONINFORMATION) };
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_copied_stays_on_this_pc() {
        use windows::Win32::System::Memory::GlobalSize;
        assert_eq!(marks(false), ["CanUploadToCloudClipboard"]);
        // In a list of what was copied before, others would see a hidden game too.
        assert!(marks(true).starts_with(marks(false)) && marks(true).contains(&"CanIncludeInClipboardHistory"));
        let m = block(&[1, 0, 2, 0]).unwrap();
        unsafe {
            assert!(GlobalSize(m) >= 4);
            assert_eq!(std::slice::from_raw_parts(GlobalLock(m) as *const u8, 4), [1, 0, 2, 0]);
            let _ = GlobalUnlock(m);
            let _ = GlobalFree(Some(m));
        }
    }

    #[test]
    fn only_a_fresh_build_uses_a_folder_further_up() {
        let d = std::env::temp_dir().join(format!("yumemiru-root-{}", std::process::id()));
        let root = |p: &str| root_of(&d.join(p).join("YumeMiru.exe")).unwrap();
        // Nothing is there yet.
        assert_eq!(root("target/release"), d.join("target/release"));
        for sign in ["runtime", "setup"] {
            std::fs::create_dir_all(d.join(sign)).unwrap();
            if sign == "setup" {
                std::fs::write(d.join("setup/parts.json"), "[]").unwrap();
            }
            assert_eq!(root(""), d.join(""));
            assert_eq!(root("target/release"), d);
            assert_eq!(root("target/debug"), d);
            // Another copy inside this one, a test for example, is on its own.
            for other in ["copy", "release", "copy/release", "target", "target/release/deps", "target/other/release"] {
                assert_eq!(root(other), d.join(other), "{other}");
            }
            std::fs::remove_dir_all(d.join(sign)).unwrap();
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
