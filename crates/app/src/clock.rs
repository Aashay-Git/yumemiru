//! Dates the way people read them, in this PC's time zone.

use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime,
};

/// Windows counts tenths of microseconds since 1601.
const TO_1970: i64 = 11_644_473_600;

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn parts(at: i64) -> Option<SYSTEMTIME> {
    let n = u64::try_from(at.checked_add(TO_1970)?.checked_mul(10_000_000)?).ok()?;
    let f = FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&f, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).ok()?;
    }
    Some(here)
}

/// Seconds since 1970 as "2026-05-14 05:34".
pub fn written(at: i64) -> String {
    parts(at).map_or(String::new(), |t| format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute))
}

/// As a heading: "14 May 2026, 05:34".
pub fn day(at: i64) -> String {
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    parts(at).map_or(String::new(), |t| {
        format!("{} {} {}, {:02}:{:02}", t.wDay, MONTHS[(t.wMonth as usize).clamp(1, 12) - 1], t.wYear, t.wHour, t.wMinute)
    })
}

/// Back from "2026-05-14 05.34" or with a colon.
pub fn read(s: &str) -> Option<i64> {
    let n: Vec<u16> = s.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map_while(|p| p.parse().ok()).collect();
    let [y, m, d, h, min, ..] = n[..] else { return None };
    let here = SYSTEMTIME { wYear: y, wMonth: m, wDay: d, wHour: h, wMinute: min, ..Default::default() };
    let (mut utc, mut f) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        TzSpecificLocalTimeToSystemTime(None, &here, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut f).ok()?;
    }
    Some((((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000_000) as i64 - TO_1970)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_go_there_and_back() {
        for s in ["2026-05-14 05:34", "2024-02-29 23:59"] {
            assert_eq!(written(read(s).unwrap()), s);
        }
        assert_eq!(read("2026-05-14 05.34"), read("2026-05-14 05:34"));
        assert_eq!(read("soon"), None);
        assert_eq!(day(read("2026-05-03 05:34").unwrap()), "3 May 2026, 05:34");
        assert!((read(&written(now())).unwrap() - now()).abs() <= 60);
    }
}
