//! What Downspout itself takes from the computer. A download manager runs for hours, so everybody may see that.

use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

/// Shorter times say more about the moment of looking than about the work.
const SPAN: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// Of all that the processor can do with all its cores, as the task manager of Windows counts.
    pub processor_percent: f64,
    /// Only what this program has for itself.
    pub memory: u64,
}

/// When it last looked, the time that the processor had worked until then, and what that gave.
static LAST: Mutex<Option<(Instant, Duration, Usage)>> = Mutex::new(None);

/// Of the last second or a little more. None where the system does not say.
pub fn now() -> Option<Usage> {
    let mut last = LAST.lock().unwrap();
    if let Some((time, _, usage)) = *last
        && time.elapsed() < SPAN
    {
        return Some(usage);
    }
    let (worked, memory) = look()?;
    let processor_percent = last.map_or(0., |(time, before, _)| {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let part = worked.saturating_sub(before).as_secs_f64() / time.elapsed().as_secs_f64();
        (part / cores as f64 * 1000.).round().min(1000.) / 10.
    });
    let usage = Usage { processor_percent, memory };
    *last = Some((Instant::now(), worked, usage));
    Some(usage)
}

/// The time that the processor has worked for this program, and the memory that it has.
#[cfg(target_os = "linux")]
fn look() -> Option<(Duration, u64)> {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    let pages = std::fs::read_to_string("/proc/self/statm").ok()?;
    let mut pages = pages.split(' ').skip(1).map_while(|number| number.parse::<u64>().ok());
    // What it shares are mostly the libraries of the system.
    let own = pages.next()?.saturating_sub(pages.next()?);
    let worked = Duration::new(time.tv_sec.try_into().ok()?, time.tv_nsec.try_into().ok()?);
    Some((worked, own * rustix::param::page_size() as u64))
}

/// The same number for the memory as in the Activity Monitor.
#[cfg(target_os = "macos")]
fn look() -> Option<(Duration, u64)> {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    let worked = Duration::new(time.tv_sec.try_into().ok()?, time.tv_nsec.try_into().ok()?);
    let pid = i32::try_from(std::process::id()).ok()?;
    let mut about = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: the kind that is asked for is the one that there is room for, and all zeros are valid for it.
    let about = unsafe {
        if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, about.as_mut_ptr().cast()) != 0 {
            return None;
        }
        about.assume_init()
    };
    Some((worked, about.ri_phys_footprint))
}

#[cfg(windows)]
fn look() -> Option<(Duration, u64)> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };
    let none = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut begun, mut ended, mut system, mut own) = (none, none, none, none);
    // SAFETY: all zeros are valid for these numbers.
    let mut memory: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: everything lives until the calls return, and the size says which of the two kinds it is.
    let is_known = unsafe {
        let process = GetCurrentProcess();
        GetProcessTimes(process, &mut begun, &mut ended, &mut system, &mut own) != 0
            && K32GetProcessMemoryInfo(process, (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(), size)
                != 0
    };
    // Counted in steps of 100 nanoseconds.
    let steps = |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    let worked = Duration::from_micros((steps(system) + steps(own)) / 10);
    is_known.then_some((worked, memory.PrivateUsage as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_and_memory_are_seen() {
        let (before, memory) = look().unwrap();
        assert!(memory > 100_000 && memory < 4_000_000_000, "{memory}");
        let kept = vec![1_u8; 50_000_000];
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_millis(100) {
            std::hint::black_box(&kept);
        }
        let (after, more) = look().unwrap();
        assert!(more > memory + 30_000_000, "{memory} {more}");
        // Other tests may work beside it.
        assert!(after - before > Duration::from_millis(30), "{:?}", after - before);
        assert_eq!(now(), now());
    }
}
