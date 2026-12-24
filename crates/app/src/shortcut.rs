//! "In the Start menu": a shortcut among the programs of this user. Windows search finds programs by those.

use std::path::{Path, PathBuf};
use windows::core::{Interface, Result, HSTRING};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

fn place() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        Some(Path::new(&s?).join("YumeMiru.lnk"))
    }
}

/// The program a shortcut leads to, as it's written there. Nothing is searched for if it was moved.
fn target(link: &Path) -> Option<PathBuf> {
    if !link.is_file() {
        return None;
    }
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        let mut b = [0u16; 1024];
        l.GetPath(&mut b, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).ok()?;
        let n = b.iter().position(|c| *c == 0)?;
        Some(PathBuf::from(String::from_utf16_lossy(&b[..n])))
    }
}

fn write(link: &Path, exe: &Path) -> Result<()> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe))?;
        l.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe)))?;
        l.SetDescription(&HSTRING::from("Shows Japanese games in English"))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)
    }
}

/// Windows can write one folder in two ways, `PROGRA~1` and `Program Files`, so it's asked which file is meant.
pub fn same(a: &Path, b: &Path) -> bool {
    if let (Ok(a), Ok(b)) = (a.canonicalize(), b.canonicalize()) {
        return a == b;
    }
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Whether the shortcut there starts this YumeMiru, and not another copy.
pub fn is_on() -> bool {
    let (Some(link), Ok(exe)) = (place(), std::env::current_exe()) else { return false };
    target(&link).is_some_and(|t| same(&t, &exe))
}

pub fn set(on: bool) {
    let (Some(link), Ok(exe)) = (place(), std::env::current_exe()) else { return };
    let r = if on { write(&link, &exe).map_err(|e| e.to_string()) } else { std::fs::remove_file(&link).map_err(|e| e.to_string()) };
    if let Err(e) = r {
        crate::log!("couldn't change the shortcut in the Start menu: {e}");
    }
}

/// The folder may have been moved: a shortcut that leads nowhere now leads here.
pub fn renew() {
    std::thread::spawn(|| {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if place().and_then(|l| target(&l)).is_some_and(|t| !t.exists()) {
            set(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_leads_to_the_program_it_was_made_for() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let d = crate::files::Temp::new("shortcut");
        let (link, exe) = (d.join("YumeMiru.lnk"), d.join("夢 & more").join("YumeMiru.exe"));
        assert_eq!(target(&link), None);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        write(&link, &exe).unwrap();
        assert!(same(&target(&link).unwrap(), &exe));
        // Still known after the folder is gone.
        std::fs::remove_file(&exe).unwrap();
        assert!(target(&link).is_some_and(|t| t.ends_with(r"夢 & more\YumeMiru.exe") && !t.exists()));
        assert!(!same(&link, &exe));
        let short = Path::new(r"C:\PROGRA~1");
        assert!(!short.exists() || same(short, Path::new(r"C:\Program Files")));
        std::fs::write(&link, "no shortcut").unwrap();
        assert_eq!(target(&link), None);
    }
}
