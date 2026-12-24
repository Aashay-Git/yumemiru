//! "Start with Windows": one line in the list Windows keeps for each user.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::*;

const LIST: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("YumeMiru");
/// Tells YumeMiru that Windows started it, so it stays by the clock.
pub const QUIET: &str = "--tray";

pub fn is_on() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, LIST, NAME, RRF_RT_REG_SZ, None, None, None).is_ok() }
}

/// Write the line again if it's there: YumeMiru may have been moved, or an older version wrote it.
pub fn renew() {
    if is_on() {
        set(true);
    }
}

pub fn set(on: bool) {
    let r = unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let v: Vec<u16> = HSTRING::from(format!("\"{}\" {QUIET}", exe.display())).iter().copied().chain([0]).collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, LIST, NAME, REG_SZ.0, Some(v.as_ptr() as _), v.len() as u32 * 2)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, LIST, NAME)
        }
    };
    if r.is_err() {
        crate::log!("couldn't change what starts with Windows: {r:?}");
    }
}
