//! How much memory YumeMiru and its engines use right now, for the Advanced page. Only measured while that page is open.

use std::sync::Mutex;
use windows::core::HSTRING;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// An engine that's running: the translator or the careful reader.
#[derive(Clone)]
pub struct Running {
    pub pid: u32,
    pub translator: bool,
    /// The chip it's on.
    pub chip: String,
}

pub static ENGINES: Mutex<Vec<Running>> = Mutex::new(vec![]);

#[derive(Default, Clone, Debug)]
pub struct Use {
    /// Bytes of normal memory and of the graphics chip's memory.
    pub memory: u64,
    pub graphics: u64,
    pub chip: String,
}

#[derive(Default, Clone, Debug)]
pub struct All {
    pub app: Use,
    pub translator: Option<Use>,
    pub reader: Option<Use>,
}

fn memory(pid: u32) -> u64 {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        let _ = GetProcessMemoryInfo(h, &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
        let _ = CloseHandle(h);
        m.WorkingSetSize as u64
    }
}

/// Windows counts this for each process and each graphics chip.
fn graphics(pid: u32) -> u64 {
    unsafe {
        let mut q = PDH_HQUERY::default();
        if PdhOpenQueryW(None, 0, &mut q) != 0 {
            return 0;
        }
        let mut sum = 0;
        let mut c = PDH_HCOUNTER::default();
        let path = HSTRING::from(format!("\\GPU Process Memory(pid_{pid}_*)\\Local Usage"));
        if PdhAddEnglishCounterW(q, &path, 0, &mut c) == 0 && PdhCollectQueryData(q) == 0 {
            let (mut size, mut n) = (0, 0);
            PdhGetFormattedCounterArrayW(c, PDH_FMT_LARGE, &mut size, &mut n, None);
            // The names stand behind the list in the same block, so it's asked for in bytes, but kept in line for the list.
            let mut b = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); size as usize / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() + 1];
            if size > 0 && PdhGetFormattedCounterArrayW(c, PDH_FMT_LARGE, &mut size, &mut n, Some(b.as_mut_ptr())) == 0 {
                sum = b.iter().take(n as usize).map(|i| i.FmtValue.Anonymous.largeValue.max(0) as u64).sum();
            }
        }
        PdhCloseQuery(q);
        sum
    }
}

pub fn look() -> All {
    let one = |pid| Use { memory: memory(pid), graphics: graphics(pid), ..Default::default() };
    let e = ENGINES.lock().unwrap().clone();
    let find = |t: bool| e.iter().find(|x| x.translator == t).map(|x| Use { chip: x.chip.clone(), ..one(x.pid) });
    All { app: one(unsafe { GetCurrentProcessId() }), translator: find(true), reader: find(false) }
}
