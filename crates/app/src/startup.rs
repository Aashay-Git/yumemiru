//! "Start with Windows": one line in the list Windows keeps for each user.

use crate::shortcut::same;
use std::path::Path;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::*;

const LIST: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("YumeMiru");
/// Tells YumeMiru that Windows started it, so it stays by the clock.
pub const QUIET: &str = "--tray";

/// The line that's there now.
fn line() -> Option<String> {
    let mut b = [0u16; 2048];
    let mut n = size_of_val(&b) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, LIST, NAME, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()? };
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}

/// The program in such a line.
fn program(line: &str) -> &Path {
    Path::new(line.strip_prefix('"').and_then(|l| l.split_once('"')).map_or(line.trim_end_matches(QUIET).trim(), |l| l.0))
}

/// Whether Windows starts this YumeMiru, and not another copy.
pub fn is_on() -> bool {
    let exe = std::env::current_exe().unwrap_or_default();
    line().is_some_and(|l| same(program(&l), &exe))
}

/// Write the line again if it's there: YumeMiru may have been moved, or an older version wrote it. The line of another copy
/// that's still there is left alone.
pub fn renew() {
    if is_on() || line().is_some_and(|l| !program(&l).exists()) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_found_in_the_line() {
        for l in [r#""D:\My Files\YumeMiru.exe" --tray"#, r"D:\My Files\YumeMiru.exe --tray", r"D:\My Files\YumeMiru.exe"] {
            assert_eq!(program(l), Path::new(r"D:\My Files\YumeMiru.exe"));
        }
    }
}
