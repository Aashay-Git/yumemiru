//! The settings window. It only exists while it's open. Every setting comes from `settings::DEFS`; what's done with a
//! change is up to `App::act` in `main.rs`.

use crate::settings::{key_code, key_name, Book, Def, Kind, Page, DEFS};
use crate::ui::{colour, ink, inside, palette, Ui, UI_FONT};
#[path = "about.rs"]
mod about;
#[path = "advanced.rs"]
mod advanced;
#[path = "looks.rs"]
mod looks;
#[path = "past.rs"]
mod past;
#[path = "private.rs"]
mod private;

use crate::{covers, games, parts, saved, share, shortcut, startup, with_app};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use toml::Value;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, FOS_DONTADDTORECENT, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use yumemiru_core::glossary::{entries, guess_in, who_in, with_entry, with_who, WHO};
use yumemiru_core::picture::Rect;

/// Something the player decided here.
#[derive(Clone, Debug)]
pub enum Act {
    Set(&'static str, Option<String>, Value),
    Reset(&'static str, Option<String>),
    /// A look under a name: keep the one there is now, use it, or forget it.
    SaveLook(String, Option<String>),
    UseLook(String, Option<String>),
    DropLook(String),
    /// Put this program into the library, or straight behind the PIN.
    AddGame(String, bool),
    /// The same, after choosing its file.
    Browse(bool),
    /// Out of the library, and with `true` everything that's saved for it goes too.
    RemoveGame(String, bool),
    /// Delete the history text of a game, or its saved translations.
    ClearHistory(String),
    ClearSaved(String),
    ClearRecords,
    /// Both of a game.
    ClearAll(String),
    Startup(bool),
    Shortcut(bool),
    /// All settings to a file, or from one.
    SettingsOut,
    SettingsIn,
    SetPin(String),
    /// Put a game behind the PIN, or take it out.
    Hide(String, bool),
    /// Everything about one hidden game, by its code name, or about all of them and the PIN.
    ForgetHidden(String),
    ResetHidden,
    /// Start this game.
    Play(String),
    /// Let the player choose a language model, for this game or all.
    OwnModel(Option<String>),
    /// Let the player choose a picture for this game.
    Picture(String),
    /// The player's own English for a line of a game, and back to the translator's.
    Fix(String, String, String),
    Unfix(String, String),
    /// Of this game.
    Copy(String, String),
    /// The history of a game, or all records, as normal text.
    Export(Option<String>),
    /// Names and translations of a game or of all, to a file or from one. With `true` only the names.
    ShareOut(Option<String>, bool),
    ShareIn(Option<String>, bool),
    /// The same for all hidden games at once.
    SecretsOut,
    SecretsIn,
    Pause,
    Open(PathBuf),
    /// The folder YumeMiru is in, and the setup, which opens a window of its own.
    Folder,
    Setup,
    /// For a box that only says something.
    Nothing,
}

/// What the window shows of the app.
pub struct View {
    pub book: Book,
    pub game: Option<String>,
    pub state: String,
    pub paused: bool,
    pub root: PathBuf,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Games,
    /// All games with the hidden ones, after the PIN. Reached from the General page.
    Hidden,
    Names,
    History,
    Set(Page),
}

const TABS: [(Tab, &str, &str); 8] = [
    (Tab::Games, "Library", "\u{E7FC}"),
    (Tab::Set(Page::Look), "Look", "\u{E790}"),
    (Tab::Set(Page::Translation), "Translation", "\u{E8C1}"),
    (Tab::Names, "Names", "\u{E77B}"),
    (Tab::History, "History", "\u{E81C}"),
    (Tab::Set(Page::Keys), "Keys", "\u{E765}"),
    (Tab::Set(Page::General), "General", "\u{E713}"),
    (Tab::Set(Page::Advanced), "Advanced", "\u{E90F}"),
];

/// What lies over the page.
#[derive(Clone)]
enum Over {
    None,
    /// A list of choices for a setting, below this place.
    Choice(&'static Def, Rect),
    Theme(&'static Def, Rect),
    Font(Rect),
    Colour(&'static Def, Rect),
    Looks(Rect),
    Scope(Rect),
    Key(&'static Def),
    Pin(private::Ask),
    Areas,
    /// What can be done with a game, and adding one.
    Game(String, Rect),
    Add(Rect),
    /// The player's own name for a game, and a note.
    About,
    /// Taking a game out of the library, and whether its files go too.
    Remove(String, bool),
    /// A question before something that can't be taken lightly.
    Ask {
        title: String,
        text: String,
        yes: &'static str,
        no: &'static str,
        act: Act,
    },
}

/// Which text box is open. Windows' own, so that pasting and Japanese input work.
#[derive(Clone, PartialEq)]
enum Field {
    FontSearch,
    English(String),
    NewJapanese,
    NewEnglish,
    /// The search on the history page, and a line there that's being corrected.
    Find,
    Line(i64),
    LookName,
    Colour(&'static str),
    Pin,
    GameName,
    Note,
    Text(&'static str),
    /// Text that can be selected and copied but not changed: what it is, and its size.
    Read(String, f32),
}

struct Win {
    window: HWND,
    ui: Ui,
    dpi: f32,
    view: View,
    tab: Tab,
    /// Whose settings are shown: all games, or one.
    scope: Option<String>,
    at: f32,
    long: f32,
    over: Over,
    list_at: f32,
    fonts: Vec<(String, bool)>,
    /// What's under the mouse in a list, or a slider that's being moved: shown in the preview.
    trying: Option<(&'static str, Value)>,
    preview: looks::Preview,
    field: Option<(Field, HWND)>,
    field_font: HFONT,
    field_back: HBRUSH,
    new_name: (String, String),
    open: Vec<games::Window>,
    startup: bool,
    shortcut: bool,
    /// The full name and picture of each game.
    covers: HashMap<String, about::Shown>,
    draft: about::Draft,
    /// Each game with saved files: how much, and when last. Then all records together.
    kept: Vec<(String, u64, SystemTime)>,
    records: u64,
    past: past::Past,
    bench: advanced::Bench,
    /// Files that the setup would fetch, looked for while there are any.
    missing: parts::Missing,
    translators: parts::Translators,
    /// The PIN was typed, so hidden games are shown until the window closes.
    unlocked: bool,
    /// Which games the hidden page shows.
    show: private::Show,
    /// The game that was started last, so a third click doesn't start it again.
    started: Option<(String, Instant)>,
    /// Said in the box that waits for a key or a PIN.
    key_note: String,
    acts: Vec<Act>,
}

thread_local!(static WIN: RefCell<Option<Win>> = const { RefCell::new(None) });

fn mb(n: u64) -> String {
    format!("{:.1}", n as f64 / (1 << 20) as f64)
}

fn days_ago(t: SystemTime) -> String {
    match t.elapsed().map_or(0, |d| d.as_secs() / 86400) {
        0 => "Used today.".into(),
        1 => "Used yesterday.".into(),
        n => format!("Last used {n} days ago."),
    }
}

/// Let the player choose a file.
fn choose_file(title: PCWSTR, kind: PCWSTR, ends: PCWSTR) -> Option<PathBuf> {
    ask_file(None, title, kind, ends)
}

/// A name without what Windows doesn't allow in one.
fn plain_name(s: &str) -> String {
    s.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], " ")
}

/// What to call a file with the names or the history of a game, or with everything (when `what` is empty). The title of a
/// hidden game would stay in the player's folders for everyone to see.
fn file_name(game: &str, title: &str, what: &str) -> String {
    let hidden = crate::hidden::is_code(game);
    match what {
        "" if hidden => "game.yumemiru".into(),
        "" => format!("{}.yumemiru", plain_name(title)),
        _ if hidden => format!("{what}.txt"),
        _ => format!("{} {what}.txt", plain_name(title)),
    }
}

/// A file to open, or with a name for it a place to write a new one. Closing the box without choosing is an error to Windows,
/// not to us.
fn ask_file(save: Option<&str>, title: PCWSTR, kind: PCWSTR, ends: PCWSTR) -> Option<PathBuf> {
    let h = WIN.with(|w| w.borrow().as_ref().map(|w| w.window))?;
    unsafe {
        let ask = || -> windows::core::Result<PathBuf> {
            let d: IFileDialog = if save.is_some() {
                CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?.into()
            } else {
                CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?.into()
            };
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: kind, pszSpec: ends }])?;
            if let Some(name) = save {
                d.SetDefaultExtension(&HSTRING::from(name.rsplit('.').next().unwrap_or_default()))?;
                d.SetFileName(&HSTRING::from(name))?;
            }
            d.SetTitle(title)?;
            // Windows would list it under the files used last.
            d.SetOptions(d.GetOptions()? | FOS_DONTADDTORECENT)?;
            d.Show(Some(h))?;
            let n = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let p = PathBuf::from(n.to_string().unwrap_or_default());
            CoTaskMemFree(Some(n.0 as _));
            Ok(p)
        };
        ask().ok()
    }
}

/// A large model can come in several files, and the engine wants the first: x-00002-of-00003.gguf to x-00001-of-00003.gguf.
fn first_part(name: &str) -> String {
    let at = name.rfind("-of-").filter(|at| *at >= 6 && name.is_char_boundary(at - 6));
    match at.map(|at| (at, &name[at - 6..at])) {
        Some((at, n)) if n.starts_with('-') && n[1..].bytes().all(|b| b.is_ascii_digit()) => {
            format!("{}-00001{}", &name[..at - 6], &name[at..])
        }
        _ => name.into(),
    }
}

/// Ask for a language model, for one game or all.
fn choose_model(game: Option<String>) {
    let Some(p) = choose_file(w!("Choose a language model"), w!("Language models"), w!("*.gguf")) else { return };
    let v = Value::from(first_part(&p.to_string_lossy()));
    let Some(d) = crate::settings::find("own_model") else { return };
    if d.check(&v).is_none() {
        return say("YumeMiru can only use a .gguf file on a drive of this PC.");
    }
    with_win(|w| {
        if w.scope == game {
            w.change(d, v);
        }
    });
}

/// Ask for a picture file and keep a copy of it.
fn choose_picture(exe: &str) {
    let Some(p) = choose_file(w!("Choose a picture for this game"), w!("Pictures"), w!("*.jpg;*.jpeg;*.png;*.bmp;*.gif;*.webp")) else {
        return;
    };
    let Some(root) = WIN.with(|w| w.borrow().as_ref().map(|w| w.view.root.clone())) else { return };
    let Some(name) = WIN.with(|w| w.borrow().as_ref().and_then(|w| w.view.book.name(exe))) else { return };
    if let Err(e) = covers::keep(&root, &name, &p) {
        crate::log!("couldn't keep the picture: {e}");
        return say(&format!("The picture couldn't be copied. {e}"));
    }
    WIN.with(|w| {
        if let Some(w) = w.borrow_mut().as_mut() {
            w.covers.clear();
            w.ui.forget_pictures();
        }
    });
}

fn say(text: &str) {
    unsafe {
        MessageBoxW(WIN.with(|w| w.borrow().as_ref().map(|w| w.window)), &HSTRING::from(text), w!("YumeMiru"), MB_OK | MB_ICONINFORMATION)
    };
}

const SHARED: PCWSTR = w!("*.yumemiru");

fn share_out(game: Option<String>, names: bool) {
    let Some((root, title)) = WIN.with(|w| w.borrow().as_ref().map(|w| (w.view.root.clone(), game.as_ref().map(|g| w.title(g))))) else {
        return;
    };
    let title = title.unwrap_or("YumeMiru games".into());
    let name = file_name(game.as_deref().unwrap_or_default(), &title, if names && game.is_some() { "names" } else { "" });
    let r = match game.as_ref().filter(|_| names) {
        Some(g) => {
            ask_file(Some(&name), w!("Export the names"), w!("Text"), w!("*.txt")).map(|p| share::write_names(&root, g, &p).map(|_| 0))
        }
        None => ask_file(Some(&name), w!("Export to a file that anyone can read"), w!("YumeMiru names and translations"), SHARED)
            .map(|p| share::write(&root, game.as_deref(), &p)),
    };
    r.into_iter().for_each(exported);
}

/// Tell the player when a file wasn't written, or not with everything in it.
fn exported<E: std::fmt::Display>(r: Result<usize, E>) {
    match r {
        Ok(lost) => share::left_out(lost).iter().for_each(|s| say(s)),
        Err(e) => {
            crate::log!("couldn't export: {e}");
            say(&format!("The file wasn't written. {e}"));
        }
    }
}

/// All hidden games.
fn secrets(w: &Win) -> Vec<share::Secret> {
    let mut all: Vec<share::Secret> = Vec::new();
    for h in &w.view.book.private.games {
        let name = crate::games::free_name(&h.exe, |n| all.iter().any(|a| a.0.eq_ignore_ascii_case(n)));
        all.push((name, h.code.clone()));
    }
    all
}

fn secrets_out() {
    let shown = |w: &Win| w.unlocked.then(|| (w.view.root.clone(), secrets(w)));
    let Some((root, all)) = WIN.with(|w| w.borrow().as_ref().and_then(shown)) else { return };
    let to = ask_file(Some("games.yumemiru"), w!("Export to a file that anyone can read"), w!("YumeMiru names and translations"), SHARED);
    to.map(|p| share::write_hidden(&root, &all, &p)).into_iter().for_each(exported);
}

fn share_in(game: Option<String>, names: bool) {
    let Some((root, secret, unlocked)) = WIN.with(|w| w.borrow().as_ref().map(|w| (w.view.root.clone(), secrets(w), w.unlocked))) else {
        return;
    };
    // Its lines are in use, and an incognito session would take them out again.
    if !names && with_app(|a| a.playing()) == Some(true) {
        return say("Close the game first. Then YumeMiru can add to what's saved.");
    }
    let r = match game.as_ref().filter(|_| names) {
        Some(g) => ask_file(None, w!("Import names"), w!("Names, or a YumeMiru export"), w!("*.txt;*.yumemiru"))
            .map(|p| share::read_names(&root, g, &secret, &p)),
        None => ask_file(None, w!("Import names and translations"), w!("YumeMiru names and translations"), SHARED)
            .map(|p| share::read(&root, game.as_deref(), &secret, unlocked, &p)),
    };
    match r {
        Some(Ok(got)) => {
            WIN.with(|w| {
                if let Some(w) = w.borrow_mut().as_mut() {
                    w.covers.clear();
                    w.measure();
                }
            });
            say(&got.text());
        }
        Some(Err(e)) => {
            crate::log!("couldn't import: {e}");
            say(&format!("Nothing was imported. {e}"));
        }
        None => {}
    }
}

fn add_game(exe: &str, hidden: bool) {
    let r = with_app(|x| {
        x.add_game(exe);
        if hidden {
            x.hide(exe, true)
        } else {
            Ok(())
        }
    });
    if let Some(Err(e)) = r {
        say(&e);
    }
}

/// Close the window, if it's open.
pub fn close() {
    if let Some(h) = WIN.with(|w| w.try_borrow().ok().and_then(|w| w.as_ref().map(|w| w.window))) {
        let _ = unsafe { DestroyWindow(h) };
    }
}

/// Show the history of the game that's being played.
pub fn open_history() {
    open();
    with_win(|w| {
        w.finish(true);
        match w.view.game.clone() {
            Some(g) if !w.may_show(&g) => w.ask_pin(private::Then::History(g)),
            g => {
                (w.scope, w.tab, w.at) = (g, Tab::History, 0.0);
                w.refresh();
            }
        }
    });
}

/// Open the window, or bring it to the front.
pub fn open() {
    if let Some(h) = WIN.with(|w| w.try_borrow().ok().and_then(|w| w.as_ref().map(|w| w.window))) {
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    let Some(view) = with_app(|a| a.view()) else { return };
    let made = unsafe {
        // For the pictures of the games.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(inst) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(on_message),
            hInstance: inst.into(),
            lpszClassName: w!("YumeMiruSettings"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::icon(SM_CXICON),
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!("YumeMiru"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1000,
            720,
            None,
            None,
            Some(inst.into()),
            None,
        )
    };
    let Ok(h) = made else { return };
    unsafe {
        let dpi = GetDpiForWindow(h) as f32;
        let k = dpi / 96.0;
        // In the middle of the screen it's on.
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
        let a = m.rcWork;
        let (w, hh) = (((980.0 * k) as i32).min(a.right - a.left), ((720.0 * k) as i32).min(a.bottom - a.top));
        let _ = SetWindowPos(h, None, (a.left + a.right - w) / 2, (a.top + a.bottom - hh) / 2, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let s = view.book.settings(None);
        let ui = match Ui::new(h, r.right as u32, r.bottom as u32, dpi, palette(&s.theme, &s.accent)) {
            Ok(u) => u,
            Err(e) => {
                crate::log!("couldn't open the settings window: {e}");
                let _ = DestroyWindow(h);
                return;
            }
        };
        let mut win = Win {
            window: h,
            ui,
            dpi,
            view,
            tab: Tab::Games,
            scope: None,
            at: 0.0,
            long: 0.0,
            over: Over::None,
            list_at: 0.0,
            fonts: vec![],
            trying: None,
            preview: Default::default(),
            field: None,
            field_font: HFONT::default(),
            field_back: HBRUSH::default(),
            new_name: Default::default(),
            open: vec![],
            startup: startup::is_on(),
            shortcut: shortcut::is_on(),
            covers: HashMap::new(),
            draft: Default::default(),
            kept: vec![],
            records: 0,
            past: Default::default(),
            bench: Default::default(),
            missing: Default::default(),
            translators: Default::default(),
            unlocked: false,
            show: Default::default(),
            started: None,
            key_note: String::new(),
            acts: vec![],
        };
        win.measure();
        win.colours();
        WIN.set(Some(win));
        SetTimer(Some(h), 1, 700, None);
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(h);
    }
}

/// Enter and Escape in a text box belong to the window. Called for every message before it's delivered.
pub fn takes(m: &MSG) -> bool {
    if m.message != WM_KEYDOWN || !matches!(VIRTUAL_KEY(m.wParam.0 as u16), VK_RETURN | VK_ESCAPE | VK_TAB) {
        return false;
    }
    // In a note, Enter starts a new line.
    let theirs = |f: &Field| *f == Field::Note && m.wParam.0 as u16 == VK_RETURN.0;
    let ours = WIN.with(|w| {
        w.try_borrow()
            .ok()
            .and_then(|w| w.as_ref().and_then(|w| w.field.as_ref().filter(|f| f.1 == m.hwnd && !theirs(&f.0)).map(|_| w.window)))
    });
    match ours {
        Some(h) => {
            unsafe { SendMessageW(h, WM_KEYDOWN, Some(m.wParam), Some(m.lParam)) };
            true
        }
        None => false,
    }
}

/// Run something on the window, draw it again, then do what was decided. Doing it can call back into the window.
fn with_win(f: impl FnOnce(&mut Win)) {
    let Some(acts) = WIN.with(|w| {
        let mut w = w.try_borrow_mut().ok()?;
        let w = w.as_mut()?;
        f(w);
        w.draw();
        Some(std::mem::take(&mut w.acts))
    }) else {
        return;
    };
    if acts.is_empty() {
        return;
    }
    for a in acts {
        match a {
            Act::Startup(on) => startup::set(on),
            Act::Shortcut(on) => shortcut::set(on),
            Act::Play(exe) => {
                let japan = WIN.with(|w| {
                    w.borrow().as_ref().map(|w| {
                        let set = w.view.book.name(&exe).map(|g| w.view.book.settings(Some(&g)));
                        (w.view.root.clone(), set.filter(|s| s.japan).map(|s| s.japan_updates))
                    })
                });
                let (root, japan) = japan.unwrap_or_default();
                if let Err(e) = covers::play(&root, &exe, japan) {
                    crate::log!("couldn't start a game: {e}");
                    say(&e);
                }
            }
            Act::AddGame(exe, hidden) => add_game(&exe, hidden),
            Act::Browse(hidden) => {
                if let Some(p) = choose_file(w!("Choose the program that starts the game"), w!("Programs"), w!("*.exe;*.lnk")) {
                    add_game(&p.to_string_lossy(), hidden);
                }
            }
            Act::OwnModel(g) => choose_model(g),
            Act::Picture(exe) => choose_picture(&exe),
            Act::Hide(exe, on) => {
                if let Some(Err(e)) = with_app(|x| x.hide(&exe, on)) {
                    say(&e);
                }
            }
            Act::Export(g) => past::export(g),
            Act::ShareOut(g, names) => share_out(g, names),
            Act::ShareIn(g, names) => share_in(g, names),
            Act::SecretsOut => secrets_out(),
            Act::SecretsIn => share_in(None, false),
            Act::SettingsOut => advanced::settings_out(),
            Act::SettingsIn => advanced::settings_in(),
            a => drop(with_app(|x| x.act(a))),
        }
    }
    WIN.with(|w| {
        if let Some(w) = w.borrow_mut().as_mut() {
            w.refresh();
            w.colours();
            w.draw();
        }
    });
}

fn on_text(w: usize) -> char {
    char::from_u32(w as u32).unwrap_or('\0')
}

unsafe extern "system" fn on_message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let spot = || ((lp.0 & 0xffff) as i16 as f32, (lp.0 >> 16 & 0xffff) as i16 as f32);
    unsafe {
        match m {
            WM_PAINT => {
                let _ = ValidateRect(Some(h), None);
                with_win(|_| {});
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_SIZE => with_win(|w| {
                let (x, y) = spot();
                let _ = w.ui.target.Resize(&D2D_SIZE_U { width: (x as u32).max(1), height: (y as u32).max(1) });
                w.finish(true);
            }),
            WM_DPICHANGED => {
                let r = *(lp.0 as *const RECT);
                with_win(|w| {
                    w.dpi = (wp.0 & 0xffff) as f32;
                    w.ui.target.SetDpi(w.dpi, w.dpi);
                });
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_GETMINMAXINFO => {
                let k = GetDpiForWindow(h) as f32 / 96.0;
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (760.0 * k) as i32, y: (480.0 * k) as i32 };
            }
            WM_TIMER => {
                let new = with_app(|a| a.view());
                let same = WIN.with(|w| {
                    w.try_borrow().ok().and_then(|w| {
                        w.as_ref().map(|w| {
                            new.as_ref().is_none_or(|n| (&n.state, &n.game, n.paused) == (&w.view.state, &w.view.game, w.view.paused))
                                && (!matches!(w.tab, Tab::Games | Tab::Hidden) || !w.windows_changed())
                                && !w.past_moved_on()
                                && !w.missing_changed()
                        })
                    })
                });
                if same == Some(false) {
                    with_win(|w| w.refresh());
                }
                let busy = WIN.with(|w| {
                    w.try_borrow().ok().and_then(|w| w.as_ref().map(|w| (matches!(w.over, Over::Areas), w.tab == Tab::Set(Page::Advanced))))
                });
                match busy {
                    Some((true, _)) => with_win(|w| w.take_picture()),
                    Some((_, true)) => with_win(|w| w.measure_now()),
                    _ => {}
                }
            }
            WM_MOUSEMOVE => {
                let mut t =
                    TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                with_win(|w| w.mouse(spot()));
            }
            // WM_MOUSELEAVE
            0x02A3 => with_win(|w| {
                if !w.ui.holding() {
                    w.ui.input.at = (-1.0, -1.0);
                }
            }),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                SetCapture(h);
                let _ = SetFocus(Some(h));
                with_win(|w| {
                    w.mouse(spot());
                    // A click elsewhere finishes what was being typed. The search box stays with its list, and a PIN waits for OK.
                    match w.field.as_ref().map(|f| (&f.0, f.1)) {
                        Some((Field::Pin, f)) => {
                            let _ = SetFocus(Some(f));
                        }
                        None | Some((Field::FontSearch, _)) => {}
                        _ => w.finish(true),
                    }
                    w.ui.input.pressed = true;
                    w.ui.input.double = m == WM_LBUTTONDBLCLK;
                });
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                with_win(|w| {
                    w.mouse(spot());
                    w.ui.input.released = true;
                });
            }
            WM_RBUTTONUP => with_win(|w| {
                w.mouse(spot());
                w.ui.input.right = true;
            }),
            WM_MOUSEWHEEL => with_win(|w| w.ui.input.wheel = (wp.0 >> 16) as i16 as f32 * 0.6),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let mut used = false;
                with_win(|w| used = w.key(VIRTUAL_KEY(wp.0 as u16)));
                if !used {
                    return DefWindowProcW(h, m, wp, lp);
                }
            }
            // Alt with a letter would beep.
            WM_SYSCHAR if on_text(wp.0) != ' ' => {}
            WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => with_win(|w| w.list_at = 0.0),
            WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT && wp.0 == h.0 as usize => {
                let beam = WIN.with(|w| w.try_borrow().ok().and_then(|w| w.as_ref().map(|w| w.ui.beam))) == Some(true);
                SetCursor(LoadCursorW(None, if beam { IDC_IBEAM } else { IDC_ARROW }).ok());
                return LRESULT(1);
            }
            WM_CTLCOLORSTATIC => {
                if let Some(p) = WIN.with(|w| w.try_borrow().ok().and_then(|w| w.as_ref().map(|w| w.ui.pal))) {
                    let swap = |c: u32| COLORREF((c & 255) << 16 | c & 0xff00 | c >> 16);
                    let dc = HDC(wp.0 as _);
                    SetTextColor(dc, swap(p.text));
                    SetBkColor(dc, swap(p.card));
                    SetDCBrushColor(dc, swap(p.card));
                    return LRESULT(GetStockObject(DC_BRUSH).0 as isize);
                }
            }
            WM_CTLCOLOREDIT => {
                if let Some(b) = WIN.with(|w| w.try_borrow().ok().and_then(|w| w.as_ref().map(|w| (w.ui.pal, w.field_back)))) {
                    let swap = |c: u32| COLORREF((c & 255) << 16 | c & 0xff00 | c >> 16);
                    let dc = HDC(wp.0 as _);
                    SetTextColor(dc, swap(b.0.text));
                    SetBkColor(dc, swap(b.0.back));
                    return LRESULT(b.1 .0 as isize);
                }
            }
            WM_DESTROY => {
                let gone = WIN.take();
                if let Some(w) = gone {
                    let _ = DeleteObject(w.field_font.into());
                    let _ = DeleteObject(w.field_back.into());
                }
            }
            _ => return DefWindowProcW(h, m, wp, lp),
        }
    }
    LRESULT(0)
}

/// `r` made smaller by this much on each side.
fn inset(r: &Rect, x: f32, y: f32) -> Rect {
    Rect::new(r.x0 + x, r.y0 + y, r.x1 - x, r.y1 - y)
}

impl Win {
    fn mouse(&mut self, p: (f32, f32)) {
        let k = 96.0 / self.dpi;
        self.ui.input.at = (p.0 * k, p.1 * k);
    }

    fn refresh(&mut self) {
        if let Some(v) = with_app(|a| a.view()) {
            self.view = v;
        }
        self.startup = startup::is_on();
        self.shortcut = shortcut::is_on();
        self.measure();
        if self.scope.as_ref().is_some_and(|s| !self.shown_games().iter().any(|g| g.1 == *s)) {
            self.scope = None;
        }
        if matches!(self.tab, Tab::Games | Tab::Hidden) {
            self.open = games::open_windows();
        }
        // Text that's being selected stays where it is.
        if self.tab == Tab::History && self.field.is_none() {
            self.read_past();
        }
    }

    fn measure(&mut self) {
        let mut per: BTreeMap<String, (u64, SystemTime)> = BTreeMap::new();
        self.records = 0;
        for f in saved::files(&self.view.root) {
            match f.game {
                Some(g) => {
                    let e = per.entry(g).or_insert((0, f.time));
                    *e = (e.0 + f.size, e.1.max(f.time));
                }
                None => self.records += f.size,
            }
        }
        self.kept = per.into_iter().map(|(g, (n, t))| (g, n, t)).collect();
        // The one that hasn't been played for longest is the first to miss.
        self.kept.sort_by_key(|k| k.2);
        self.missing = parts::missing(&self.view.root, self.has_own());
        self.translators = parts::translators(&self.view.root);
    }

    fn windows_changed(&self) -> bool {
        let now = games::open_windows();
        now.len() != self.open.len() || now.iter().zip(&self.open).any(|(a, b)| a.exe != b.exe || a.title != b.title)
    }

    fn colours(&mut self) {
        let s = self.view.book.settings(None);
        self.ui.pal = palette(&s.theme, &s.accent);
        unsafe {
            let c = self.ui.pal.back;
            let _ = DeleteObject(self.field_back.into());
            self.field_back = CreateSolidBrush(COLORREF((c & 255) << 16 | c & 0xff00 | c >> 16));
            let dark = windows::core::BOOL::from(self.ui.pal.dark);
            let _ = DwmSetWindowAttribute(self.window, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, size_of_val(&dark) as u32);
        }
    }

    fn typed(&self) -> String {
        let Some((_, h)) = &self.field else { return String::new() };
        let mut b = [0u16; 2048];
        let n = unsafe { GetWindowTextW(*h, &mut b) };
        String::from_utf16_lossy(&b[..n.max(0) as usize])
    }

    fn type_in(&mut self, f: Field, r: &Rect, text: &str) {
        self.finish(true);
        let k = self.dpi / 96.0;
        let px = |v: f32| (v * k).round() as i32;
        unsafe {
            let (size, kind) = match f {
                Field::Read(_, s) => (s, ES_MULTILINE | ES_READONLY),
                Field::Pin => (14.0, ES_AUTOHSCROLL | ES_PASSWORD),
                Field::Note => (14.0, ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN),
                _ => (14.0, ES_AUTOHSCROLL),
            };
            let _ = DeleteObject(self.field_font.into());
            self.field_font = CreateFontW(
                -px(size),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(kind as u32);
            let Ok(e) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                &HSTRING::from(text),
                style,
                px(r.x0),
                px(r.y0),
                px(r.w()),
                px(r.h()),
                Some(self.window),
                None,
                None,
                None,
            ) else {
                return;
            };
            SendMessageW(e, WM_SETFONT, Some(WPARAM(self.field_font.0 as usize)), Some(LPARAM(1)));
            // EM_LIMITTEXT: no more than what's read back.
            SendMessageW(e, 0x00C5, Some(WPARAM(if f == Field::GameName { 100 } else { 2000 })), None);
            let _ = SetFocus(Some(e));
            if let Field::Read(..) = f {
                // The click that opened it goes on in it, so one drag selects.
                let at = |v: f32, from: f32| px(v - from).max(0) as isize;
                let (x, y) = self.ui.input.at;
                SendMessageW(e, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(LPARAM(at(y, r.y0) << 16 | at(x, r.x0))));
            } else {
                // EM_SETSEL: everything is selected.
                SendMessageW(e, 0x00B1, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
            self.field = Some((f, e));
        }
    }

    /// Close the text box, and use what was typed unless it's given up.
    fn finish(&mut self, keep: bool) {
        let text = self.typed();
        let Some((f, h)) = self.field.take() else { return };
        unsafe {
            let _ = DestroyWindow(h);
            let _ = SetFocus(Some(self.window));
        }
        if !keep {
            return;
        }
        match f {
            Field::FontSearch | Field::Pin | Field::Read(..) => {}
            Field::English(jp) => self.write_name(&jp, Some(&text)),
            Field::NewJapanese => self.new_name.0 = text.trim().into(),
            Field::NewEnglish => self.new_name.1 = text.trim().into(),
            Field::Find => self.past.find = text,
            Field::Line(id) => self.write_line(id, &text),
            Field::LookName => self.keep_look(&text),
            Field::GameName => self.typed_about(false, &text),
            Field::Note => self.typed_about(true, &text),
            Field::Colour(key) => self.typed_colour(key, &text),
            Field::Text(key) => {
                if let Some(d) = crate::settings::find(key) {
                    self.change(d, text.trim().into());
                }
            }
        }
    }

    fn names_file(&self) -> Option<PathBuf> {
        self.scope.as_ref().map(|g| saved::names_file(&self.view.root, g))
    }

    fn write_name(&mut self, jp: &str, en: Option<&str>) {
        let Some(p) = self.names_file() else { return };
        // An emptied box is a slip more often than a wish to remove the name; the bin is for that.
        if en.is_some_and(|e| e.trim().is_empty()) {
            return;
        }
        self.change_names(&p, |old| {
            let same = entries(old).iter().any(|e| e.0 == jp && Some(e.1.as_str()) == en);
            (!same).then(|| with_entry(old, jp, en))
        });
    }

    fn change_names(&mut self, p: &Path, change: impl FnOnce(&str) -> Option<String>) {
        if let Err(e) = saved::change_names(p, |s| change(s.unwrap_or_default())) {
            crate::log!("couldn't save the names list: {e}");
            self.over = Over::Ask {
                title: "That couldn't be saved".into(),
                text: saved::trouble(p, &e),
                yes: "OK",
                no: "Close",
                act: Act::Nothing,
            };
        }
    }

    fn cover(&mut self, o: Over) {
        self.finish(true);
        self.list_at = 0.0;
        self.key_note.clear();
        self.over = o;
    }

    fn uncover(&mut self) {
        self.finish(false);
        if matches!(self.over, Over::Theme(..)) {
            let s = self.view.book.settings(None);
            self.ui.pal = palette(&s.theme, &s.accent);
        }
        self.over = Over::None;
        self.trying = None;
    }

    fn key(&mut self, k: VIRTUAL_KEY) -> bool {
        if let Over::Key(d) = self.over {
            self.take_key(d, k);
            return true;
        }
        match k {
            VK_ESCAPE
                if self.field.as_ref().is_some_and(|f| !matches!(f.0, Field::FontSearch | Field::Pin | Field::GameName | Field::Note)) =>
            {
                self.finish(false)
            }
            VK_ESCAPE if !matches!(self.over, Over::None) => self.uncover(),
            VK_RETURN if matches!(self.over, Over::Pin(_)) => self.pin_typed(),
            VK_RETURN | VK_TAB if self.field.as_ref().is_some_and(|f| f.0 != Field::FontSearch) => self.finish(true),
            VK_PRIOR => (self.ui.input.wheel, self.ui.input.by_key) = (400.0, true),
            VK_NEXT => (self.ui.input.wheel, self.ui.input.by_key) = (-400.0, true),
            VK_UP => (self.ui.input.wheel, self.ui.input.by_key) = (60.0, true),
            VK_DOWN => (self.ui.input.wheel, self.ui.input.by_key) = (-60.0, true),
            _ => return false,
        }
        true
    }

    /// A key pressed while the box is waiting for one.
    fn take_key(&mut self, d: &'static Def, k: VIRTUAL_KEY) {
        let down = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) } < 0;
        let held = down(VK_MENU) as u32 | (down(VK_CONTROL) as u32) << 1 | (down(VK_SHIFT) as u32) << 2;
        match k {
            VK_MENU | VK_CONTROL | VK_SHIFT | VK_LWIN | VK_RWIN => return,
            VK_ESCAPE if held == 0 => return self.uncover(),
            VK_BACK if held == 0 => {
                self.uncover();
                return self.change(d, "".into());
            }
            _ => {}
        }
        let Some(name) = key_name(held, k.0 as u32) else {
            self.key_note = "That key can't be used. Try a letter, a number or F1 to F12.".into();
            return;
        };
        if let Some(o) =
            DEFS.iter().find(|o| o.key != d.key && matches!(o.kind, Kind::Key) && self.view.book.value(o.key, None).as_str() == Some(&name))
        {
            self.key_note = format!("{name} is already used for \"{}\".", o.title);
            return;
        }
        let Some((h, c)) = key_code(&name) else { return };
        let free = unsafe {
            let free = RegisterHotKey(Some(self.window), 99, HOT_KEY_MODIFIERS(h), c).is_ok();
            let _ = UnregisterHotKey(Some(self.window), 99);
            free
        };
        if !free {
            self.key_note = format!("Another program is using {name}.");
            return;
        }
        self.uncover();
        if h & 3 == 0 && !(0x70..=0x7B).contains(&c) {
            self.over = Over::Ask {
                title: format!("Use {name} on its own?"),
                text: format!(
                    "While YumeMiru runs, the game won't notice {name} any more. With Alt or Ctrl in front that isn't a problem."
                ),
                yes: "Use it anyway",
                no: "Choose another",
                act: Act::Set(d.key, None, name.into()),
            };
        } else {
            self.change(d, name.into());
        }
    }

    /// Change a setting, after a question if it could make things worse.
    fn change(&mut self, d: &'static Def, v: Value) {
        let game = self.scope.clone().filter(|_| d.per_game);
        if self.view.book.value(d.key, game.as_deref()) == v {
            return;
        }
        let act = Act::Set(d.key, game, v.clone());
        // Less room, or letting go of the oldest, can delete files right away.
        let set = |k: &str| if d.key == k { v.clone() } else { self.view.book.value(k, None) };
        let limit = (set("space_mb").as_integer().unwrap_or(0) as u64) << 20;
        let used = self.records + self.kept.iter().map(|k| k.1).sum::<u64>();
        let now = matches!(d.key, "space_mb" | "when_full") && set("when_full").as_str() == Some("oldest") && limit > 0 && used >= limit;
        let why = if now {
            Some("There's more saved than that already, so the oldest files will be deleted straight away, with the lines you corrected in them. This can't be undone.")
        } else {
            (d.risk)(&v)
        };
        match why {
            Some(why) => {
                self.over = Over::Ask {
                    title: format!("Change \"{}\"?", d.title),
                    text: why.into(),
                    yes: "Change it anyway",
                    no: "Keep it as it was",
                    act,
                }
            }
            None => self.acts.push(act),
        }
    }

    fn draw(&mut self) {
        unsafe {
            let size = self.ui.target.GetSize();
            let all = Rect::new(0.0, 0.0, size.width, size.height);
            self.ui.target.BeginDraw();
            self.ui.target.Clear(Some(&colour(self.ui.pal.back, 1.0)));
            self.ui.covered = !matches!(self.over, Over::None);
            self.ui.beam = false;
            let was_covered = self.ui.covered;
            self.sidebar(&Rect::new(0.0, 0.0, 212.0, all.y1));
            self.page(&Rect::new(212.0, 0.0, all.x1, all.y1));
            self.ui.covered = false;
            // One that has just been opened by this click waits for the next.
            if was_covered {
                self.over_page(&all);
            }
            let again = !was_covered && !matches!(self.over, Over::None);
            if self.ui.input.released {
                // A click may have changed what was already drawn.
                let _ = InvalidateRect(Some(self.window), None, false);
            }
            let bad = self.ui.target.EndDraw(None, None);
            self.ui.end();
            if bad.is_err() {
                let mut r = RECT::default();
                let _ = GetClientRect(self.window, &mut r);
                if let Ok(u) = Ui::new(self.window, r.right as u32, r.bottom as u32, self.dpi, self.ui.pal) {
                    self.ui = u;
                }
            }
            if again {
                self.draw();
            }
        }
    }

    fn sidebar(&mut self, r: &Rect) {
        let p = self.ui.pal;
        self.ui.fill(r, 0.0, p.side, 1.0);
        self.ui.circle(34.0, 36.0, 11.0, p.accent);
        self.ui.circle(39.0, 32.0, 9.0, p.side);
        self.ui.text(&Rect::new(56.0, 20.0, r.x1 - 8.0, 52.0), "YumeMiru", ink(18.0, p.text).bold());
        let label = self.scope.as_ref().map_or("All games".into(), |g| self.title(g));
        self.ui.text(&Rect::new(18.0, 68.0, r.x1 - 16.0, 84.0), "Settings for", ink(11.5, p.dim));
        let at = Rect::new(14.0, 88.0, r.x1 - 14.0, 122.0);
        if self.ui.opener("scope", &at, &label, UI_FONT) {
            self.cover(Over::Scope(at));
        }
        let mut y = 140.0;
        // Closer together in a low window, so that none is behind the button below.
        let step = ((r.y1 - 58.0 - y) / TABS.len() as f32).min(42.0);
        for (tab, name, sign) in TABS {
            let b = Rect::new(10.0, y, r.x1 - 10.0, y + step - 4.0);
            let (over, clicked) = self.ui.click(name, &b);
            let here = self.tab == tab;
            let on = here || self.tab == Tab::Hidden && tab == Tab::Set(Page::General);
            if on || over {
                self.ui.fill(&b, 8.0, if on { p.accent } else { p.hover }, if on { 0.16 } else { 1.0 });
            }
            self.ui.text(
                &Rect::new(b.x0 + 8.0, b.y0, b.x0 + 36.0, b.y1),
                sign,
                ink(15.0, if on { p.accent } else { p.dim }).font("Segoe MDL2 Assets").centre(),
            );
            self.ui.text(&Rect::new(b.x0 + 44.0, b.y0, b.x1, b.y1), name, if on { ink(14.0, p.text).bold() } else { ink(14.0, p.text) });
            if clicked && !here {
                self.finish(true);
                (self.tab, self.at) = (tab, 0.0);
                self.refresh();
            }
            y += step;
        }
        let b = Rect::new(14.0, r.y1 - 50.0, r.x1 - 14.0, r.y1 - 16.0);
        if b.y0 > y + 60.0 {
            let s = self.view.state.clone();
            self.ui.text(&Rect::new(18.0, b.y0 - 56.0, r.x1 - 16.0, b.y0 - 8.0), &s, ink(11.5, p.dim).wrap());
        }
        if self.ui.button("pause", &b, if self.view.paused { "Resume" } else { "Pause" }, false) {
            self.acts.push(Act::Pause);
        }
    }

    fn page(&mut self, r: &Rect) {
        let inner = Rect::new(r.x0 + 28.0, 0.0, r.x1 - 28.0, r.y1);
        self.ui.push_clip(r);
        let top = 24.0 - self.at;
        let end = match self.tab {
            Tab::Games => self.games(&inner, top),
            Tab::Hidden => self.hidden_page(&inner, top),
            Tab::Names => self.names(&inner, top),
            Tab::History => self.past(&inner, top),
            Tab::Set(p) => self.settings(&inner, top, p),
        };
        self.long = end - top + 48.0;
        let (long, mut at) = (self.long, self.at);
        self.ui.scroll("page", r, long, &mut at);
        if at != self.at {
            self.finish(true);
        }
        self.at = at;
        self.ui.pop_clip();
    }

    fn heading(&mut self, r: &Rect, y: f32, title: &str, text: &str) -> f32 {
        let p = self.ui.pal;
        self.ui.text(&Rect::new(r.x0, y, r.x1, y + 34.0), title, ink(23.0, p.text).bold());
        if text.is_empty() {
            return y + 46.0;
        }
        let h = self.ui.measure(text, ink(13.0, p.dim).wrap(), r.w()).1;
        self.ui.text(&Rect::new(r.x0, y + 38.0, r.x1, y + 40.0 + h), text, ink(13.0, p.dim).wrap());
        y + 38.0 + h + 16.0
    }

    fn section(&mut self, r: &Rect, y: f32, title: &str) -> f32 {
        let c = self.ui.pal.dim;
        self.ui.text(&Rect::new(r.x0, y + 10.0, r.x1, y + 32.0), title, ink(13.0, c).bold());
        y + 38.0
    }

    /// A card with a title and an explanation. Gives where its controls go, and where the next card starts.
    fn card(&mut self, r: &Rect, y: f32, title: &str, help: &str, room: f32) -> (Rect, f32) {
        let p = self.ui.pal;
        // With a gap to the controls.
        let w = r.w() - 48.0 - room;
        let h = if help.is_empty() { 0.0 } else { self.ui.measure(help, ink(12.5, p.dim).wrap(), w).1 };
        let b = Rect::new(r.x0, y, r.x1, y + (h + 44.0).max(56.0));
        self.ui.fill(&b, 10.0, p.card, 1.0);
        let t = if h == 0.0 { (b.y0 + b.y1) / 2.0 - 11.0 } else { b.y0 + 11.0 };
        self.ui.text(&Rect::new(b.x0 + 16.0, t, b.x0 + 16.0 + w, t + 22.0), title, ink(14.0, p.text).bold());
        self.ui.text(&Rect::new(b.x0 + 16.0, t + 23.0, b.x0 + 16.0 + w, b.y1), help, ink(12.5, p.dim).wrap());
        (Rect::new(b.x1 - 16.0 - room, b.y0, b.x1 - 16.0, b.y1), b.y1 + 8.0)
    }

    fn settings(&mut self, r: &Rect, y: f32, page: Page) -> f32 {
        let title = match page {
            Page::Look => "Look",
            Page::Translation => "Translation",
            Page::Keys => "Keys",
            Page::General => "General",
            Page::Advanced => "Advanced",
        };
        let text = match (&self.scope, page) {
            (_, Page::Keys) => "They only work while a game is in front, and are the same in every game.".to_string(),
            (None, Page::Advanced) => {
                "You don't need any of this to play. It's for special cases, and for looking under the hood.".to_string()
            }
            (Some(g), _) => format!("Only for {}. What you don't change here stays the same as for all games.", self.title(g)),
            (None, _) => "For all games. To make one game different, choose it at the top left.".to_string(),
        };
        let mut y = self.heading(r, y, title, &text);
        if page == Page::Look {
            let shown;
            (y, shown) = self.preview(r, y);
            // The rest goes by below it.
            self.ui.push_clip(&Rect::new(r.x0 - 4.0, shown, r.x1 + 4.0, r.y1));
            y = self.looks(r, y);
        }
        let one = self.scope.is_some() && page != Page::Keys;
        let boxed = self.view.book.value("look", self.scope.as_deref()).as_str() == Some("box");
        // Only shown where they can work.
        let exe = self.shown_games().into_iter().find(|g| Some(&g.1) == self.scope.as_ref()).map(|g| g.0).filter(|_| one);
        let japan = page == Page::General && exe.as_ref().is_some_and(|e| crate::japan::offered(&self.view.root, e));
        let updater = crate::japan::updater(&self.view.root).is_some();
        let ahead = page == Page::Translation && exe.as_ref().is_some_and(|e| !crate::ahead::barred(e));
        let here = |d: &&Def| {
            d.page == page
                && (d.key != "translate" || one)
                && (d.key != "japan" || japan)
                && (d.key != "japan_updates" || japan && updater)
                && (d.key != "ahead" || ahead)
                && (boxed || !d.key.starts_with("box_"))
        };
        for d in DEFS.iter().filter(here).filter(|d| d.per_game || !one) {
            y = self.setting(r, y, d);
        }
        if page == Page::Look {
            self.ui.pop_clip();
        }
        if page == Page::General && one {
            y = self.saved_here(r, y);
        }
        if one && matches!(page, Page::General | Page::Advanced) {
            y = self.section(r, y, "The same for every game");
            for d in DEFS.iter().filter(here).filter(|d| !d.per_game) {
                y = self.setting(r, y, d);
            }
        }
        if page == Page::General {
            y = self.extras(r, y);
        }
        if page == Page::Advanced {
            y = self.live(r, y);
            y = self.settings_files(r, y);
        }
        y
    }

    fn setting(&mut self, r: &Rect, y: f32, d: &'static Def) -> f32 {
        let p = self.ui.pal;
        let scope = self.scope.clone().filter(|_| d.per_game);
        let v = self.view.book.value(d.key, scope.as_deref());
        let changed = self.view.book.changed(d.key, scope.as_deref());
        let danger = (d.risk)(&v);
        // In a narrow window the words need the room more.
        let room = match d.kind {
            _ if r.w() > 640.0 => 326.0,
            Kind::Toggle => 130.0,
            _ => 250.0,
        };
        // The translator that was chosen may not have been fetched.
        let own = self.view.book.settings(scope.as_deref());
        let gone = !own.own_model.is_empty() && parts::own_model(&own).is_none();
        let lacks = match d.key {
            "japan" => crate::japan::unfinished(&self.view.root),
            "own_model" if gone => Some("That file isn't there any more, so the usual translator is used."),
            "mode" if own.own_model.is_empty() || gone || v.as_str() == Some("game-first") => {
                v.as_str().and_then(|m| self.translators.lacks(m))
            }
            _ => None,
        };
        let help = lacks.map_or(d.help.to_string(), |l| format!("{} {l}", d.help));
        let (c, next) = self.card(r, y, d.title, &help, room);
        let mid = (c.y0 + c.y1) / 2.0;
        // The reset is always in the same place, and only there when there's something to reset.
        let main = Rect::new(c.x0, mid - 17.0, c.x1 - 70.0, mid + 17.0);
        if changed {
            let b = Rect::new(c.x1 - 58.0, mid - 14.0, c.x1 + 4.0, mid + 14.0);
            if self.ui.link(&format!("reset {}", d.key), &b, "Reset") {
                self.acts.push(Act::Reset(d.key, scope.clone()));
            }
        }
        if danger.is_some() {
            self.ui.circle(r.x0 + 7.0, y + 22.0, 3.0, p.warn);
        }
        match &d.kind {
            Kind::Toggle => {
                let on = v.as_bool() == Some(true);
                if self.ui.toggle(d.key, &Rect::new(main.x1 - 46.0, mid - 12.0, main.x1, mid + 12.0), on) {
                    self.change(d, (!on).into());
                }
            }
            Kind::Choice(c) => {
                let label = c.iter().find(|x| Some(x.0) == v.as_str()).map_or("", |x| x.1);
                if self.ui.opener(d.key, &main, label, UI_FONT) {
                    self.cover(Over::Choice(d, main));
                }
            }
            Kind::Theme(c) => {
                let (id, label) = c.iter().find(|x| Some(x.0) == v.as_str()).copied().unwrap_or_default();
                if self.ui.opener(d.key, &main, label, UI_FONT) {
                    self.cover(Over::Theme(d, main));
                }
                self.squares(d, id, main.x1 - 34.0, mid);
            }
            Kind::Font => {
                let f = v.as_str().unwrap_or_default().to_string();
                if self.ui.opener(d.key, &main, &f, &f) {
                    if self.fonts.is_empty() {
                        self.fonts = self.ui.fonts();
                    }
                    self.cover(Over::Font(main));
                }
            }
            Kind::Text(_) => {
                let f = Field::Text(d.key);
                let text = v.as_str().unwrap_or_default().to_string();
                if self.cell(&main, &f, &text, "Nothing", false) {
                    self.type_in(f, &inset(&main, 10.0, 8.0), &text);
                }
            }
            Kind::Model => {
                let path = PathBuf::from(v.as_str().unwrap_or_default());
                let label = path.file_name().map_or("Choose a file…".into(), |f| f.to_string_lossy());
                if self.ui.opener(d.key, &main, &label, UI_FONT) {
                    self.acts.push(Act::OwnModel(scope.clone()));
                }
            }
            Kind::Areas => {
                let n = crate::settings::areas(v.as_str().unwrap_or_default()).len();
                let label = match (scope.is_some(), n) {
                    (false, _) => "Choose a game first".to_string(),
                    (_, 0) => "Mark areas…".into(),
                    (_, 1) => "1 area…".into(),
                    (_, n) => format!("{n} areas…"),
                };
                if self.ui.button(d.key, &Rect::new(main.x1 - 170.0, main.y0, main.x1, main.y1), &label, false) {
                    if scope.is_some() {
                        self.open_areas();
                    } else {
                        self.cover(Over::Scope(Rect::new(14.0, 72.0, 206.0, 106.0)));
                    }
                }
            }
            Kind::Colour => {
                let c = v.as_str().and_then(crate::settings::colour);
                let label = c.map_or("       As in the game".to_string(), |c| format!("       #{c:06x}"));
                if self.ui.opener(d.key, &main, &label, UI_FONT) {
                    self.cover(Over::Colour(d, main));
                }
                let dot = Rect::new(main.x0 + 10.0, mid - 8.0, main.x0 + 26.0, mid + 8.0);
                match c {
                    Some(c) => self.ui.fill(&dot, 4.0, c, 1.0),
                    None => self.ui.fill(&dot, 4.0, p.hover, 1.0),
                }
                self.ui.frame(&dot, 4.0, p.dim);
            }
            Kind::Number { min, max, step, unit } => {
                let n = v.as_integer().unwrap_or(*min);
                let bar = Rect::new(main.x0 + 8.0, main.y0, main.x1 - 76.0, main.y1);
                let got = self.ui.slider(d.key, &bar, (n - min) as f32 / (max - min) as f32);
                let shown = got.map_or(n, |g| min + ((g.0 * (max - min) as f32 / *step as f32).round() as i64 * step));
                self.ui.text(
                    &Rect::new(main.x1 - 58.0, main.y0, main.x1, main.y1),
                    &format!("{shown} {unit}"),
                    ink(13.5, p.text).bold().centre(),
                );
                if d.page == Page::Look {
                    if got.is_some_and(|g| !g.1) {
                        self.try_out(Some((d.key, shown.into())));
                    } else if self.trying.as_ref().is_some_and(|t| t.0 == d.key) {
                        self.try_out(None);
                    }
                }
                if got.is_some_and(|g| g.1) {
                    self.change(d, shown.into());
                }
            }
            Kind::Key => {
                let name = v.as_str().filter(|s| !s.is_empty()).map_or("None".to_string(), |s| s.replace('+', " + "));
                if self.ui.button(d.key, &Rect::new(main.x1 - 150.0, main.y0, main.x1, main.y1), &name, false) {
                    self.cover(Over::Key(d));
                }
            }
        }
        next
    }

    fn saved_here(&mut self, r: &Rect, y: f32) -> f32 {
        let Some(g) = self.scope.clone() else { return y };
        let y = self.section(r, y, "What's saved for this game");
        let (c, n) = self.card(r, y, "History", "The lines you've read.", 236.0);
        let m = (c.y0 + c.y1) / 2.0;
        let there = saved::lines(&self.view.root, &g).exists();
        if there && self.ui.button("history page", &Rect::new(c.x1 - 220.0, m - 16.0, c.x1 - 116.0, m + 16.0), "Open", false) {
            (self.tab, self.at) = (Tab::History, 0.0);
            self.read_past();
        }
        if there && self.ui.button("history gone", &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Delete", false) {
            self.over = Over::Ask {
                title: format!("Delete the history of {}?", self.title(&g)),
                text: "The lines you've read are removed from this PC. This can't be undone.".into(),
                yes: "Delete it",
                no: "Keep it",
                act: Act::ClearHistory(g.clone()),
            };
        }
        if !there {
            self.ui.text(&Rect::new(c.x1 - 104.0, c.y0, c.x1, c.y1), "Empty", ink(13.0, self.ui.pal.dim).centre());
        }
        let (c, n) = self.card(r, n, "Saved translations", "Lines that were translated before show up at once.", 236.0);
        let m = (c.y0 + c.y1) / 2.0;
        if self.ui.button("saved gone", &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Delete", false) {
            self.over = Over::Ask {
                title: format!("Delete the saved translations of {}?", self.title(&g)),
                text:
                    "Every line will be translated again the next time you see it. Lines you corrected yourself stay. This can't be undone."
                        .into(),
                yes: "Delete them",
                no: "Keep them",
                act: Act::ClearSaved(g.clone()),
            };
        }
        self.share_card(
            r,
            n,
            Some(g),
            "Its names, your own words, history and saved translations in one file, for a backup or another PC. Importing only adds.",
        )
    }

    fn share_card(&mut self, r: &Rect, y: f32, game: Option<String>, help: &str) -> f32 {
        let (c, n) = self.card(r, y, "Names and translations", help, 236.0);
        let m = (c.y0 + c.y1) / 2.0;
        if self.ui.button("share out", &Rect::new(c.x1 - 220.0, m - 16.0, c.x1 - 116.0, m + 16.0), "Export…", false) {
            self.acts.push(Act::ShareOut(game.clone(), false));
        }
        if self.ui.button("share in", &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Import…", false) {
            self.acts.push(Act::ShareIn(game, false));
        }
        n
    }

    fn extras(&mut self, r: &Rect, y: f32) -> f32 {
        let on = self.startup;
        let (c, n) = self.card(
            r,
            y,
            "Start with Windows",
            "YumeMiru waits in the system tray, next to the clock. Nothing is loaded until a game is open.",
            130.0,
        );
        let m = (c.y0 + c.y1) / 2.0;
        if self.ui.toggle("startup", &Rect::new(c.x1 - 116.0, m - 12.0, c.x1 - 70.0, m + 12.0), on) {
            self.acts.push(Act::Startup(!on));
        }
        let on = self.shortcut;
        let (c, n) = self.card(
            r,
            n,
            "In the Start menu",
            "Puts YumeMiru among your programs, so that Windows search finds it. It's only a shortcut.",
            130.0,
        );
        let m = (c.y0 + c.y1) / 2.0;
        if self.ui.toggle("shortcut", &Rect::new(c.x1 - 116.0, m - 12.0, c.x1 - 70.0, m + 12.0), on) {
            self.acts.push(Act::Shortcut(!on));
        }
        let (c, n) = self.card(r, n, "Hidden games", "Games that are only shown after a PIN. Hide a game there, or bring one back.", 236.0);
        let m = (c.y0 + c.y1) / 2.0;
        if self.ui.button("hidden games", &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Open…", false) {
            if self.unlocked {
                self.open_hidden();
            } else {
                self.ask_pin(private::Then::Show);
            }
        }
        let (c, n) = self.card(r, n, "Settings file", "Everything here is also in a text file.", 236.0);
        let m = (c.y0 + c.y1) / 2.0;
        if self.ui.button("file", &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Open", false) {
            self.acts.push(Act::Open(crate::settings::file(&self.view.root)));
        }
        let n = if self.scope.is_some() {
            n
        } else {
            self.share_card(r, n, None, "Names, your own words, history and saved translations of all games in one file, for a backup or another PC. Importing only adds. Hidden games are left out.")
        };
        let full = if saved::full() { ". Nothing new is saved until there's room" } else { "" };
        let used = self.records + self.kept.iter().map(|k| k.1).sum::<u64>();
        let most = self.view.book.value("space_mb", None).as_integer().unwrap_or(0);
        let mut n = self.section(
            r,
            n,
            &if most > 0 { format!("Saved files: {} of {most} MB{full}", mb(used)) } else { format!("Saved files: {} MB", mb(used)) },
        );
        let kept: Vec<_> = self.kept.iter().filter(|k| self.may_show(&k.0)).cloned().collect();
        for (g, size, time) in kept {
            let help = format!("{} MB of history and saved translations. {}", mb(size), days_ago(time));
            let (c, next) = self.card(r, n, &self.title(&g), &help, 236.0);
            let m = (c.y0 + c.y1) / 2.0;
            if self.ui.button(&format!("all gone {g}"), &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Delete", false) {
                self.over = Over::Ask {
                    title: format!("Delete what's saved for {}?", self.title(&g)),
                    text: "Its history, its saved translations and the lines you corrected are removed from this PC. Its names stay. This can't be undone.".into(),
                    yes: "Delete it",
                    no: "Keep it",
                    act: Act::ClearAll(g),
                };
            }
            n = next;
        }
        let help = format!("{} MB. Everything kept for finding mistakes, for every game.", mb(self.records));
        let (c, n) = self.card(r, n, "Detailed records", &help, 236.0);
        let m = (c.y0 + c.y1) / 2.0;
        if self.records > 0 && self.ui.button("records out", &Rect::new(c.x1 - 220.0, m - 16.0, c.x1 - 116.0, m + 16.0), "Export…", false)
        {
            self.acts.push(Act::Export(None));
        }
        if self.ui.button("records gone", &Rect::new(c.x1 - 104.0, m - 16.0, c.x1, m + 16.0), "Delete", false) {
            self.over = Over::Ask {
                title: "Delete all detailed records?".into(),
                text: "The records and the logs of every game are removed from this PC. This can't be undone.".into(),
                yes: "Delete them",
                no: "Keep them",
                act: Act::ClearRecords,
            };
        }
        n
    }

    /// The games as covers in rows, and a last place to add one.
    fn games(&mut self, r: &Rect, y: f32) -> f32 {
        let start = if self.view.book.settings(None).double_click {
            "Double click a game to start it"
        } else {
            "A game starts with its Play button"
        };
        let y = self.heading(r, y, "Library", &format!("YumeMiru only looks at the games shown here. {start}, and right click it for everything else. The game you click is the one whose settings, names and history the other pages show."));
        let y = self.missing_card(r, y);
        self.shelf(r, y, &self.view.book.games.clone(), false)
    }

    /// Is a model of the player's own used for all games?
    fn has_own(&self) -> bool {
        parts::own_model(&self.view.book.settings(None)).is_some()
    }

    fn missing_changed(&self) -> bool {
        let root = &self.view.root;
        !self.missing.nothing() && self.missing != parts::missing(root, self.has_own())
            || self.tab == Tab::Set(Page::Translation) && self.translators != parts::translators(root)
    }

    /// What has to be fetched before YumeMiru can work, and how.
    fn missing_card(&mut self, r: &Rect, y: f32) -> f32 {
        if self.missing.nothing() {
            return y;
        }
        let none = self.missing.needed.is_empty();
        let names = if none { &self.missing.helpful } else { &self.missing.needed };
        let title = if none { "The careful reader isn't there" } else { "Some files are still missing" };
        let why = if none {
            "YumeMiru works without it, but misreads more letters in unusual fonts."
        } else {
            "YumeMiru can't translate without them."
        };
        let setup = self.view.root.join(parts::SETUP);
        let how = if setup.is_file() {
            "Setup opens a window of its own, fetches them from the internet and checks them. This is the only part that goes online."
        } else {
            "The README on YumeMiru's page says where to get them and where they belong."
        };
        let help = format!("{why} {how}\n\nMissing in {}:\n{}", self.view.root.display(), names.join("\n"));
        let (c, n) = self.card(r, y, title, &help, 132.0);
        if setup.is_file() && self.ui.button("setup", &Rect::new(c.x0, c.y0 + 16.0, c.x1, c.y0 + 50.0), "Start setup", true) {
            self.acts.push(Act::Setup);
        }
        if self.ui.button("folder", &Rect::new(c.x0, c.y0 + 58.0, c.x1, c.y0 + 92.0), "Open the folder", false) {
            self.acts.push(Act::Folder);
        }
        n + 10.0
    }

    /// Covers next to each other. The last place is for adding a game.
    /// On the page of the hidden games (`secret`), the button hides or shows a game instead of starting it.
    fn shelf(&mut self, r: &Rect, y: f32, list: &[String], secret: bool) -> f32 {
        const GAP: f32 = 16.0;
        let p = self.ui.pal;
        let n = ((r.w() + GAP) / (148.0 + GAP)).floor().max(1.0);
        let w = (r.w() - GAP * (n - 1.0)) / n;
        let high = w * 1.5;
        // One more line under each game when there's a note somewhere.
        let notes = list.iter().any(|e| self.view.book.name(e).is_some_and(|g| !self.shown(e, &g).note.is_empty()));
        let below = if notes { 80.0 } else { 62.0 };
        let place = |i: usize| {
            let (row, col) = ((i as f32 / n).floor(), i as f32 % n);
            let (x, y) = (r.x0 + col * (w + GAP), y + row * (high + below));
            Rect::new(x, y, x + w, y + high)
        };
        // A click beside the games chooses none of them. What's drawn later goes before it.
        if self.ui.click("beside the games", &Rect::new(r.x0, y, r.x1, 9999.0)).1 {
            self.scope = None;
        }
        for (i, exe) in list.iter().enumerate() {
            let b = place(i);
            let g = self.view.book.name(exe).unwrap_or_default();
            let about::Shown { title, note, look, .. } = self.shown(exe, &g);
            let whole = Rect::new(b.x0, b.y0, b.x1, b.y1 + below - 16.0);
            let (over, clicked) = self.ui.click(&format!("game {exe}"), &whole);
            self.ui.fill(&b, 10.0, if over { p.hover } else { p.card }, 1.0);
            if !self.ui.picture(&b, 10.0, &look) {
                self.ui.text(&b, "\u{E7FC}", ink(40.0, p.dim).font("Segoe MDL2 Assets").centre());
            }
            let (hidden, on) = (crate::hidden::is_code(&g), self.view.book.translated(&g));
            if !on {
                self.ui.fill(&b, 10.0, p.back, 0.6);
            }
            let chosen = self.scope.as_ref() == Some(&g);
            self.ui.frame(&b, 10.0, if over || chosen { p.accent } else { p.line });
            if chosen {
                self.ui.frame(&inset(&b, 1.0, 1.0), 9.0, p.accent);
                self.ui.frame(&inset(&b, -1.0, -1.0), 11.0, p.accent);
            }
            let m = (b.x0 + b.x1) / 2.0;
            // The first line of a note stands under the game. Pointing at it shows the rest.
            let first = note.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().trim();
            if over && !note.is_empty() && (first != note.trim() || self.ui.measure(first, ink(12.0, p.dim), 9999.0).0 > b.w() - 4.0) {
                let t = Rect::new(b.x0 + 10.0, b.y0 + 8.0, b.x1 - 8.0, b.y1 - 54.0);
                self.ui.fill(&inset(&b, 1.0, 1.0), 9.0, p.back, 0.88);
                self.ui.push_clip(&t);
                self.ui.text(&t, &note, ink(12.5, p.text).wrap());
                self.ui.pop_clip();
            }
            let play = Rect::new(m - 46.0, b.y1 - 48.0, m + 46.0, b.y1 - 14.0);
            let on_play = over && inside(&play, self.ui.input.at);
            if over {
                self.ui.fill(&play, 17.0, p.accent, if on_play { 1.0 } else { 0.88 });
                let (sign, label) = match (secret, hidden) {
                    (false, _) => ("\u{E768}", "Play"),
                    (_, true) => ("\u{E7B3}", "Show"),
                    _ => ("\u{ED1A}", "Hide"),
                };
                self.ui.text(
                    &Rect::new(play.x0 + 16.0, play.y0, play.x0 + 36.0, play.y1),
                    sign,
                    ink(13.0, p.on_accent).font("Segoe MDL2 Assets"),
                );
                self.ui.text(&Rect::new(play.x0 + 38.0, play.y0, play.x1, play.y1), label, ink(14.0, p.on_accent).bold());
            }
            self.ui.text(&Rect::new(b.x0 + 2.0, b.y1 + 6.0, b.x1, b.y1 + 26.0), &title, ink(13.5, p.text).bold());
            let own = self.view.book.own(&g);
            let mut under = Vec::new();
            if secret && hidden {
                under.push("Hidden".to_string());
            }
            if !on {
                under.push("Not translated".to_string());
            } else if self.view.game.as_deref() == Some(&g) {
                under.push("Last played".to_string());
            }
            if own > 0 {
                under.push(format!("{own} own setting{}", if own == 1 { "" } else { "s" }));
            }
            self.ui.text(&Rect::new(b.x0 + 2.0, b.y1 + 26.0, b.x1, b.y1 + 44.0), &under.join(" · "), ink(12.0, p.dim));
            let line = b.y1 + if under.is_empty() { 26.0 } else { 44.0 };
            self.ui.text(&Rect::new(b.x0 + 2.0, line, b.x1, line + 18.0), first, ink(12.0, p.dim));
            if clicked && on_play && secret {
                self.acts.push(Act::Hide(exe.clone(), !hidden));
            } else if clicked && on_play || over && !on_play && self.ui.input.double && self.view.book.settings(None).double_click {
                self.start(exe);
            } else if clicked {
                self.scope = Some(g);
            } else if over && self.ui.input.right {
                self.scope = Some(g);
                let (x, y) = self.ui.input.at;
                self.cover(Over::Game(exe.clone(), Rect::new(x, y - 6.0, x, y - 6.0)));
            }
        }
        let b = place(list.len());
        let (over, clicked) = self.ui.click("add game", &b);
        self.ui.fill(&b, 10.0, if over { p.hover } else { p.back }, 1.0);
        self.ui.frame(&b, 10.0, if over { p.accent } else { p.line });
        let m = (b.y0 + b.y1) / 2.0;
        self.ui.text(&Rect::new(b.x0, m - 40.0, b.x1, m), "\u{E710}", ink(26.0, p.accent).font("Segoe MDL2 Assets").centre());
        self.ui.text(
            &Rect::new(b.x0, m + 2.0, b.x1, m + 26.0),
            if secret { "Add a hidden game" } else { "Add a game" },
            ink(13.5, p.text).bold().centre(),
        );
        if clicked {
            self.open = games::open_windows();
            self.cover(Over::Add(Rect::new(b.x0 + 12.0, b.y0 + 20.0, b.x1, b.y0 + 24.0)));
        }
        b.y1 + below
    }

    fn start(&mut self, exe: &str) {
        if !self.started.as_ref().is_some_and(|s| s.0 == exe && s.1.elapsed().as_secs() < 3) {
            self.started = Some((exe.into(), Instant::now()));
            self.acts.push(Act::Play(exe.into()));
        }
    }

    /// What can be done with one game.
    fn game_menu(&mut self, all: &Rect, exe: &str, at: &Rect) {
        let g = self.view.book.name(exe).unwrap_or_default();
        let hidden = crate::hidden::is_code(&g);
        let on = self.view.book.translated(&g);
        let mut v = vec!["Play", "Its settings", "Its names", "Its history", "Name and note…", "Choose a picture…"];
        if covers::chosen(&self.view.root, &g).is_some() {
            v.push("Use the usual picture");
        }
        if self.tab == Tab::Hidden {
            v.push(if hidden { "Show it again for everyone" } else { "Hide this game" });
        }
        v.push(if on { "Don't translate it" } else { "Translate it again" });
        v.push("Remove from the library…");
        let q = self.list(all, at, 200.0, v.len() as f32 * 34.0 + 12.0);
        for (i, label) in v.into_iter().enumerate() {
            let y = q.y0 + i as f32 * 34.0;
            if !self.row(label, &Rect::new(q.x0, y, q.x1, y + 34.0), label, UI_FONT, false).1 {
                continue;
            }
            self.uncover();
            match label {
                "Play" => self.start(exe),
                "Its settings" | "Its names" | "Its history" => {
                    self.scope = Some(g.clone());
                    (self.tab, self.at) = (match label { "Its settings" => Tab::Set(Page::Look), "Its names" => Tab::Names, _ => Tab::History }, 0.0);
                    self.refresh();
                }
                "Name and note…" => self.open_about(exe, &g),
                "Choose a picture…" => self.acts.push(Act::Picture(exe.into())),
                "Use the usual picture" => {
                    if let Err(e) = covers::forget(&self.view.root, &g) {
                        crate::log!("couldn't take away a picture: {e}");
                    }
                    self.covers.clear();
                    self.ui.forget_pictures();
                }
                "Show it again for everyone" => self.acts.push(Act::Hide(exe.into(), false)),
                "Hide this game" => self.acts.push(Act::Hide(exe.into(), true)),
                "Don't translate it" => self.acts.push(Act::Set("translate", Some(g.clone()), false.into())),
                "Translate it again" => self.acts.push(Act::Reset("translate", Some(g.clone()))),
                _ if hidden => self.over = Over::Ask { title: format!("Remove {}?", self.title(&g)), text: "It leaves the library, and its history, saved translations, corrections, names and settings are deleted, since they couldn't be found again. The game itself stays. This can't be undone.".into(), yes: "Remove it", no: "Keep it", act: Act::ForgetHidden(g.clone()) },
                _ => self.over = Over::Remove(exe.into(), false),
            }
        }
    }

    fn remove_box(&mut self, all: &Rect, exe: String, wipe: bool) {
        let p = self.ui.pal;
        let g = self.view.book.name(&exe).unwrap_or_default();
        let on = self.view.book.translated(&g);
        let text = format!(
            "The game itself isn't touched, and you can add it again at any time.{}",
            if on { " You can also keep it here to start it from, without translating it." } else { "" }
        );
        let h = self.ui.measure(&text, ink(13.5, p.dim).wrap(), 452.0).1;
        let b = self.dialog(all, 500.0, 186.0 + h);
        self.ui.text(
            &Rect::new(b.x0, b.y0, b.x1, b.y0 + 30.0),
            &format!("Remove {} from the library?", self.title(&g)),
            ink(16.0, p.text).bold(),
        );
        self.ui.text(&Rect::new(b.x0, b.y0 + 38.0, b.x1, b.y0 + 42.0 + h), &text, ink(13.5, p.dim).wrap());
        let size = self.kept.iter().find(|k| k.0 == g).map_or(0, |k| k.1);
        let y = b.y0 + 54.0 + h;
        if self.ui.tick(
            "wipe",
            &Rect::new(b.x0, y, b.x1, y + 40.0),
            &format!(
                "Also delete its history, saved translations, corrections, names and settings ({} MB). This can't be undone.",
                mb(size)
            ),
            wipe,
        ) {
            self.over = Over::Remove(exe.clone(), !wipe);
        }
        let y = b.y1 - 36.0;
        if self.ui.button("remove", &Rect::new(b.x0, y, b.x0 + 104.0, b.y1), "Remove it", false) {
            self.uncover();
            self.acts.push(Act::RemoveGame(exe, wipe));
        } else if on && self.ui.button("only stop", &Rect::new(b.x0 + 114.0, y, b.x0 + 338.0, b.y1), "Keep it, but don't translate", false)
        {
            self.uncover();
            self.acts.push(Act::Set("translate", Some(g), false.into()));
        } else if self.ui.button("remove not", &Rect::new(b.x1 - 104.0, y, b.x1, b.y1), "Go back", true) {
            self.uncover();
        }
    }

    /// The windows that are open now, to choose a game from.
    fn add_menu(&mut self, all: &Rect, at: &Rect) {
        let p = self.ui.pal;
        let open: Vec<(String, String)> =
            self.open.iter().filter(|w| self.view.book.name(&w.exe).is_none()).map(|w| (w.title.clone(), w.exe.clone())).collect();
        let (long, secret) = (open.len() as f32 * 34.0, self.tab == Tab::Hidden);
        let q = self.list(all, at, 340.0, (long + 80.0).min(434.0));
        if self.row("browse", &Rect::new(q.x0, q.y0, q.x1, q.y0 + 34.0), "Choose its program (.exe)…", UI_FONT, false).1 {
            self.uncover();
            self.acts.push(Act::Browse(secret));
        }
        self.ui.text(
            &Rect::new(q.x0 + 12.0, q.y0 + 36.0, q.x1, q.y0 + 66.0),
            if open.is_empty() { "Or start the game, and it's shown here." } else { "Or is it one of these, which are open now?" },
            ink(12.5, p.dim),
        );
        let v = Rect::new(q.x0, q.y0 + 68.0, q.x1, q.y1);
        self.ui.push_clip(&v);
        for (i, (title, exe)) in open.iter().enumerate() {
            let y = v.y0 + i as f32 * 34.0 - self.list_at;
            if self.row(&format!("add {exe}{title}"), &Rect::new(v.x0, y, v.x1 - 12.0, y + 34.0), title, UI_FONT, false).1 {
                self.uncover();
                self.acts.push(Act::AddGame(exe.clone(), secret));
            }
        }
        let mut at = self.list_at;
        self.ui.scroll("windows", &v, long, &mut at);
        self.list_at = at;
        self.ui.pop_clip();
    }

    fn names(&mut self, r: &Rect, top: f32) -> f32 {
        let (p, y) = (self.ui.pal, top);
        let y = self.heading(r, y, "Names", "How names and special words are written in English. YumeMiru adds the speakers it meets, with its own guess. Click an English name to change it, and Undo to get the first one back. For people, click the button beside it for he, she or they: Japanese often leaves that out, and the translator has to guess.");
        let Some(file) = self.names_file() else {
            let mut y = self.section(r, y, "Each game has its own names");
            for (_, g) in self.shown_games() {
                let text = saved::names_if_any(&saved::names_file(&self.view.root, &g));
                let unread = text.is_err();
                let list = entries(&text.ok().flatten().unwrap_or_default());
                let few: Vec<&str> = list.iter().take(6).map(|e| e.1.as_str()).collect();
                let help = match list.len() {
                    0 if unread => "The names can't be read.".to_string(),
                    0 => "No names yet.".to_string(),
                    1 => format!("1 name: {}", few[0]),
                    n => format!("{n} names: {}{}", few.join(", "), if n > few.len() { ", …" } else { "" }),
                };
                let (c, n) = self.card(r, y, &self.title(&g), &help, 110.0);
                let m = (c.y0 + c.y1) / 2.0;
                if self.ui.button(&format!("names {g}"), &Rect::new(c.x1 - 90.0, m - 16.0, c.x1, m + 16.0), "Open", false) {
                    (self.scope, self.at) = (Some(g), 0.0);
                }
                y = n;
            }
            return y;
        };
        for (i, (id, label)) in [("names in", "Import…"), ("names out", "Export…")].into_iter().enumerate() {
            let x = r.x1 - 104.0 * i as f32;
            if self.ui.button(id, &Rect::new(x - 94.0, top, x, top + 32.0), label, false) {
                self.acts.push(if i == 0 { Act::ShareIn(self.scope.clone(), true) } else { Act::ShareOut(self.scope.clone(), true) });
            }
        }
        let text = match saved::names_if_any(&file) {
            Ok(s) => s.unwrap_or_default(),
            Err(e) => {
                let (_, n) = self.card(r, y, "The names of this game can't be shown", &saved::trouble(&file, &e), 0.0);
                return n;
            }
        };
        let list = entries(&text);
        let half = r.x0 + r.w() * 0.42;
        let mut y = y;
        // A new one first, so it stays in reach under a long list.
        let b = Rect::new(r.x0, y, r.x1, y + 50.0);
        self.ui.fill(&b, 10.0, p.card, 1.0);
        let (jp, en) = (Rect::new(r.x0 + 10.0, y + 8.0, half - 8.0, y + 42.0), Rect::new(half, y + 8.0, r.x1 - 106.0, y + 42.0));
        for (at, f, text, empty) in [
            (jp, Field::NewJapanese, self.new_name.0.clone(), "New name in Japanese"),
            (en, Field::NewEnglish, self.new_name.1.clone(), "In English"),
        ] {
            if self.cell(&at, &f, &text, empty, false) {
                self.type_in(f, &inset(&at, 10.0, 8.0), &text);
            }
        }
        if self.ui.button("add name", &Rect::new(r.x1 - 96.0, y + 9.0, r.x1 - 10.0, y + 41.0), "Add", true) {
            self.finish(true);
            let (a, b) = self.new_name.clone();
            if !a.is_empty() && !b.is_empty() {
                self.write_name(&a, Some(&b));
                self.new_name = Default::default();
            }
        }
        y += 62.0;
        for (jp, en, guess) in list {
            let b = Rect::new(r.x0, y, r.x1, y + 42.0);
            self.ui.fill(&b, 8.0, p.card, 1.0);
            self.readable(&jp, &Rect::new(b.x0 + 16.0, b.y0, half - 12.0, b.y1), &jp, ink(14.5, p.text));
            let who = who_in(&text, &jp);
            let w = Rect::new(r.x1 - 160.0, y + 6.0, r.x1 - 102.0, y + 36.0);
            let clicked = self.ui.button(&format!("who {jp}"), &w, who.unwrap_or(""), false);
            if who.is_none() {
                self.ui.text(&w, "he/she", ink(12.0, p.dim).centre());
            }
            if clicked {
                let next = match who {
                    None => Some(WHO[0]),
                    Some(w) => WHO.iter().position(|x| *x == w).and_then(|i| WHO.get(i + 1)).copied(),
                };
                self.finish(true);
                self.change_names(&file, |now| Some(with_who(now, &jp, next)));
            }
            let at = Rect::new(half, y + 5.0, r.x1 - 170.0, y + 37.0);
            // Changed since YumeMiru wrote it down: its own word can come back.
            let first = guess_in(&text, &jp).filter(|g| *g != en);
            let mut at = at;
            if let Some(g) = first {
                at.x1 -= 58.0;
                if self.ui.link(&format!("first {jp}"), &Rect::new(at.x1 + 4.0, y + 7.0, at.x1 + 54.0, y + 35.0), "Undo") {
                    self.finish(false);
                    self.write_name(&jp, Some(&g));
                }
            }
            let f = Field::English(jp.clone());
            if self.cell(&at, &f, &en, "", guess) {
                self.type_in(f, &inset(&at, 10.0, 7.0), &en);
            }
            if self.ui.link(&format!("drop {jp}"), &Rect::new(r.x1 - 92.0, y + 7.0, r.x1 - 10.0, y + 35.0), "Remove") {
                self.write_name(&jp, None);
            }
            y += 48.0;
        }
        y
    }

    /// Text that can be selected with the mouse and copied.
    fn readable(&mut self, id: &str, r: &Rect, text: &str, i: crate::ui::Ink) {
        let f = Field::Read(id.into(), i.size);
        if self.field.as_ref().is_some_and(|x| x.0 == f) {
            return;
        }
        if self.ui.over(r) {
            self.ui.beam = true;
            if self.ui.input.pressed {
                // Windows breaks lines a little sooner than what's drawn here.
                let h = if i.wrap { r.h() + 6.0 } else { i.size * 1.5 };
                let y = if i.wrap { r.y0 } else { (r.y0 + r.y1 - h) / 2.0 };
                return self.type_in(f, &Rect::new(r.x0, y, r.x1 + 6.0, y + h), text);
            }
        }
        self.ui.text(r, text, i);
    }

    /// Text that turns into a text box when it's clicked.
    fn cell(&mut self, r: &Rect, f: &Field, text: &str, empty: &str, guess: bool) -> bool {
        let p = self.ui.pal;
        let on = self.field.as_ref().is_some_and(|x| x.0 == *f);
        let id = match f {
            Field::English(j) => j.clone(),
            Field::NewJapanese => "new jp".into(),
            Field::Find => "find".into(),
            Field::GameName => "game name".into(),
            _ => "new en".into(),
        };
        let (over, clicked) = self.ui.click(&id, r);
        self.ui.fill(r, 6.0, if on || !over { p.back } else { p.hover }, 1.0);
        self.ui.frame(r, 6.0, if on { p.accent } else { p.line });
        if on {
            return false;
        }
        let t = Rect::new(r.x0 + 11.0, r.y0, r.x1 - if guess { 62.0 } else { 8.0 }, r.y1);
        self.ui.text(&t, if text.is_empty() { empty } else { text }, ink(14.0, if text.is_empty() { p.dim } else { p.text }));
        if guess {
            self.ui.text(&Rect::new(r.x1 - 60.0, r.y0, r.x1 - 8.0, r.y1), "a guess", ink(11.5, p.dim).centre());
        }
        clicked
    }

    /// A list below a place, or above it when there's more space. Gives where its rows go.
    fn list(&mut self, all: &Rect, at: &Rect, w: f32, h: f32) -> Rect {
        let p = self.ui.pal;
        let h = h.min(all.h() - 24.0);
        let y = if at.y1 + 6.0 + h < all.y1 - 8.0 { at.y1 + 6.0 } else { (at.y0 - 6.0 - h).max(8.0) };
        let x = at.x0.min(all.x1 - w - 12.0);
        let b = Rect::new(x, y, x + w, y + h);
        self.ui.fill(&Rect::new(b.x0 - 3.0, b.y0 - 2.0, b.x1 + 3.0, b.y1 + 5.0), 12.0, 0, 0.22);
        self.ui.fill(&b, 10.0, p.card, 1.0);
        self.ui.frame(&b, 10.0, p.line);
        if self.ui.input.pressed && !inside(&b, self.ui.input.at) {
            self.uncover();
        }
        inset(&b, 6.0, 6.0)
    }

    fn row(&mut self, id: &str, r: &Rect, label: &str, font: &str, on: bool) -> (bool, bool) {
        let p = self.ui.pal;
        let (over, clicked) = self.ui.click(id, r);
        if on || over {
            self.ui.fill(r, 6.0, if on { p.accent } else { p.hover }, if on { 0.18 } else { 1.0 });
        }
        self.ui.text(
            &Rect::new(r.x0 + 12.0, r.y0, r.x1 - 10.0, r.y1),
            label,
            ink(if font == UI_FONT { 13.5 } else { 16.0 }, p.text).font(font),
        );
        (over, clicked)
    }

    fn over_page(&mut self, all: &Rect) {
        match self.over.clone() {
            Over::None => {}
            Over::Choice(d, at) => {
                let Kind::Choice(c) = &d.kind else { return };
                let now = self.view.book.value(d.key, self.scope.as_deref().filter(|_| d.per_game));
                let c: Vec<_> = c.iter().filter(|x| x.0 != crate::settings::AUTO_LIGHT.0).collect();
                let q = self.list(all, &at, at.w(), c.len() as f32 * 34.0 + 12.0);
                let mut under = None;
                for (i, (v, label)) in c.iter().enumerate() {
                    let y = q.y0 + i as f32 * 34.0;
                    let (over, clicked) = self.row(v, &Rect::new(q.x0, y, q.x1, y + 34.0), label, UI_FONT, now.as_str() == Some(*v));
                    if over {
                        under = Some((d.key, (*v).into()));
                    }
                    if clicked {
                        self.uncover();
                        self.change(d, (*v).into());
                        return;
                    }
                }
                if d.page == Page::Look && matches!(self.over, Over::Choice(..)) {
                    self.try_out(under);
                }
            }
            Over::Theme(d, at) => self.theme_list(all, d, &at),
            Over::Scope(at) => {
                let list: Vec<String> = self.shown_games().into_iter().map(|g| g.1).collect();
                let long = (list.len() + 1) as f32 * 34.0;
                let q = self.list(all, &at, 260.0, long.min(420.0) + 12.0);
                self.ui.push_clip(&q);
                let mut y = q.y0 - self.list_at;
                for g in std::iter::once(None).chain(list.into_iter().map(Some)) {
                    let label = g.as_ref().map_or("All games".into(), |g| self.title(g));
                    if self.row(&format!("scope {label}"), &Rect::new(q.x0, y, q.x1, y + 34.0), &label, UI_FONT, g == self.scope).1 {
                        self.uncover();
                        (self.scope, self.at) = (g, 0.0);
                    }
                    y += 34.0;
                }
                let mut at = self.list_at;
                self.ui.scroll("scopes", &q, long, &mut at);
                self.list_at = at;
                self.ui.pop_clip();
            }
            Over::Game(exe, at) => self.game_menu(all, &exe, &at),
            Over::Add(at) => self.add_menu(all, &at),
            Over::About => self.about_box(all),
            Over::Remove(exe, wipe) => self.remove_box(all, exe, wipe),
            Over::Font(at) => self.font_list(all, &at),
            Over::Pin(a) => self.pin_box(all, a),
            Over::Areas => self.areas_box(all),
            Over::Colour(d, at) => self.colour_list(all, d, &at),
            Over::Looks(at) => self.looks_list(all, &at),
            Over::Key(d) => {
                let b = self.dialog(all, 400.0, 196.0);
                let p = self.ui.pal;
                self.ui.text(
                    &Rect::new(b.x0, b.y0 + 4.0, b.x1, b.y0 + 30.0),
                    &format!("Press the keys for \"{}\"", d.title),
                    ink(16.0, p.text).bold().centre(),
                );
                let (note, c) = if self.key_note.is_empty() {
                    ("For example Alt + 6. Backspace for no key, Escape to go back.".to_string(), p.dim)
                } else {
                    (self.key_note.clone(), p.warn)
                };
                self.ui.text(&Rect::new(b.x0, b.y0 + 52.0, b.x1, b.y0 + 104.0), &note, ink(13.5, c).wrap().centre());
                if self.ui.button(
                    "key back",
                    &Rect::new((b.x0 + b.x1) / 2.0 - 60.0, b.y1 - 36.0, (b.x0 + b.x1) / 2.0 + 60.0, b.y1),
                    "Go back",
                    false,
                ) {
                    self.uncover();
                }
            }
            Over::Ask { title, text, yes, no, act } => {
                let p = self.ui.pal;
                let h = self.ui.measure(&text, ink(13.5, p.dim).wrap(), 392.0).1;
                let b = self.dialog(all, 440.0, 134.0 + h);
                self.ui.circle(b.x0 + 9.0, b.y0 + 15.0, 9.0, p.warn);
                self.ui.text(&Rect::new(b.x0, b.y0 + 5.0, b.x0 + 18.0, b.y0 + 25.0), "!", ink(13.0, 0x15120d).bold().centre());
                self.ui.text(&Rect::new(b.x0 + 28.0, b.y0, b.x1, b.y0 + 30.0), &title, ink(16.0, p.text).bold());
                self.ui.text(&Rect::new(b.x0, b.y0 + 42.0, b.x1, b.y0 + 46.0 + h), &text, ink(13.5, p.dim).wrap());
                let m = (b.x0 + b.x1) / 2.0;
                // The careful answer is the one that stands out.
                if self.ui.button("yes", &Rect::new(b.x0, b.y1 - 36.0, m - 5.0, b.y1), yes, false) {
                    self.uncover();
                    self.acts.push(act);
                } else if self.ui.button("no", &Rect::new(m + 5.0, b.y1 - 36.0, b.x1, b.y1), no, true) {
                    self.uncover();
                }
            }
        }
    }

    /// What a theme or an accent looks like, ending at this place.
    fn squares(&mut self, d: &Def, id: &str, x: f32, y: f32) {
        let s = self.view.book.settings(None);
        let c = if d.key == "theme" {
            let p = palette(id, "theme");
            vec![p.back, p.card, p.text, p.accent]
        } else {
            vec![palette(&s.theme, id).accent]
        };
        for (i, c) in c.iter().rev().enumerate() {
            let x = x - i as f32 * 19.0;
            let b = Rect::new(x - 16.0, y - 8.0, x, y + 8.0);
            self.ui.fill(&b, 4.0, *c, 1.0);
            self.ui.frame(&b, 4.0, self.ui.pal.dim);
        }
    }

    /// The themes, dark ones first. The window takes the colours of the one under the mouse.
    fn theme_list(&mut self, all: &Rect, d: &'static Def, at: &Rect) {
        const ROW: f32 = 32.0;
        let Kind::Theme(c) = &d.kind else { return };
        let themes = d.key == "theme";
        let now = self.view.book.value(d.key, None);
        let long = c.len() as f32 * ROW + if themes { 60.0 } else { 0.0 };
        let q = self.list(all, at, at.w() + 20.0, long + 12.0);
        if matches!(self.over, Over::None) {
            return;
        }
        self.ui.push_clip(&q);
        let (mut y, mut dark, mut under) = (q.y0 - self.list_at, None, None);
        for (id, label) in c.iter() {
            let is = crate::ui::THEMES.iter().find(|t| t.0 .0 == *id).map(|t| t.1);
            if is != dark {
                dark = is;
                self.ui.text(
                    &Rect::new(q.x0 + 12.0, y, q.x1, y + 30.0),
                    if is == Some(true) { "Dark" } else { "Light" },
                    ink(12.0, self.ui.pal.dim).bold(),
                );
                y += 30.0;
            }
            let (over, clicked) = self.row(id, &Rect::new(q.x0, y, q.x1 - 10.0, y + ROW), label, UI_FONT, now.as_str() == Some(*id));
            self.squares(d, id, q.x1 - 20.0, y + ROW / 2.0);
            if over {
                under = Some(*id);
            }
            if clicked {
                self.uncover();
                self.change(d, (*id).into());
                self.ui.pop_clip();
                return;
            }
            y += ROW;
        }
        let mut at = self.list_at;
        self.ui.scroll("themes", &q, long, &mut at);
        self.list_at = at;
        self.ui.pop_clip();
        // A look at it before choosing.
        let s = self.view.book.settings(None);
        let p = match under {
            Some(t) if themes => palette(t, &s.accent),
            Some(a) => palette(&s.theme, a),
            None => palette(&s.theme, &s.accent),
        };
        if p != self.ui.pal {
            self.ui.pal = p;
            let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
        }
    }

    fn dialog(&mut self, all: &Rect, w: f32, h: f32) -> Rect {
        let p = self.ui.pal;
        self.ui.fill(all, 0.0, 0, 0.5);
        let b = Rect::new((all.x1 - w) / 2.0, (all.y1 - h) / 2.0, (all.x1 + w) / 2.0, (all.y1 + h) / 2.0);
        self.ui.fill(&b, 12.0, p.card, 1.0);
        self.ui.frame(&b, 12.0, p.line);
        inset(&b, 24.0, 22.0)
    }

    fn font_list(&mut self, all: &Rect, at: &Rect) {
        let p = self.ui.pal;
        // Right below the preview, so the font under the mouse can be seen there.
        let y = (228.0 - self.at).max(if self.pinned(all.y1) { looks::PIN + 166.0 } else { 8.0 });
        let q = self.list(all, &Rect::new(at.x0, y - 30.0, at.x1, y), 330.0, (all.y1 - y - 20.0).clamp(250.0, 440.0));
        if matches!(self.over, Over::None) {
            return;
        }
        let search = Rect::new(q.x0, q.y0, q.x1, q.y0 + 36.0);
        self.ui.fill(&search, 6.0, p.back, 1.0);
        self.ui.frame(&search, 6.0, p.accent);
        if self.field.is_none() {
            self.type_in(Field::FontSearch, &inset(&search, 10.0, 8.0), "");
        }
        let find = self.typed().to_lowercase();
        let now = self.view.book.value("font", self.scope.as_deref());
        let fonts: Vec<(String, bool)> = self.fonts.iter().filter(|f| f.0.to_lowercase().contains(&find)).cloned().collect();
        let v = Rect::new(q.x0, q.y0 + 42.0, q.x1, q.y1);
        self.ui.push_clip(&v);
        let mut under = None;
        let first = (self.list_at / 36.0) as usize;
        for (i, (f, odd)) in fonts.iter().enumerate().skip(first).take((v.h() / 36.0) as usize + 2) {
            let y = v.y0 + i as f32 * 36.0 - self.list_at;
            // Fonts made of signs can't write their own name.
            let (over, clicked) =
                self.row(f, &Rect::new(v.x0, y, v.x1 - 12.0, y + 36.0), f, if *odd { UI_FONT } else { f }, now.as_str() == Some(f));
            if over {
                under = Some(f.clone());
            }
            if clicked {
                self.uncover();
                if let Some(d) = crate::settings::find("font") {
                    self.change(d, f.as_str().into());
                }
            }
        }
        if fonts.is_empty() {
            self.ui.text(&Rect::new(v.x0 + 12.0, v.y0, v.x1, v.y0 + 36.0), "No font with that name", ink(13.5, p.dim));
        }
        let mut at = self.list_at;
        self.ui.scroll("fonts", &v, fonts.len() as f32 * 36.0, &mut at);
        self.list_at = at;
        self.ui.pop_clip();
        if matches!(self.over, Over::Font(_)) {
            self.try_out(under.map(|f| ("font", f.into())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_in_several_files_begins_with_the_first() {
        assert_eq!(first_part(r"D:\a\big-00002-of-00003.gguf"), r"D:\a\big-00001-of-00003.gguf");
        for whole in [r"D:\a\big.gguf", r"D:\-of-\夢夢-of-a.gguf", "-of-", "x-12345-of"] {
            assert_eq!(first_part(whole), whole);
        }
    }

    #[test]
    fn a_file_with_what_is_saved_of_a_hidden_game_does_not_say_which_one() {
        assert_eq!(file_name("a", "Mina: Summer", "names"), "Mina  Summer names.txt");
        assert_eq!(file_name("a", "Mina", "history"), "Mina history.txt");
        assert_eq!(file_name("", "YumeMiru games", ""), "YumeMiru games.yumemiru");
        let hidden = |what| file_name("hidden-00000001", "Mina", what);
        assert_eq!([hidden("names"), hidden("history"), hidden("")], ["names.txt", "history.txt", "game.yumemiru"]);
    }
}
