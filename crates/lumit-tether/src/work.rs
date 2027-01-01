use std::time::Duration;

use super::Job;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub busy: Duration,
    pub bytes: u64,
    pub faults: u64,
}

impl Work {
    #[must_use]
    pub fn moved_on_from(&self, before: &Self) -> bool {
        const BUSY: Duration = Duration::from_millis(30);
        const BYTES: u64 = 256 * 1024;
        const FAULTS: u64 = 64;
        self.busy.saturating_sub(before.busy) >= BUSY
            || self.bytes.saturating_sub(before.bytes) >= BYTES
            || self.faults.saturating_sub(before.faults) >= FAULTS
    }
}

impl std::ops::AddAssign for Work {
    fn add_assign(&mut self, other: Self) {
        self.busy = self.busy.saturating_add(other.busy);
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.faults = self.faults.saturating_add(other.faults);
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn QueryInformationJobObject(
        job: *mut std::ffi::c_void,
        class: u32,
        information: *mut std::ffi::c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct Accounting {
    user_time: i64,
    kernel_time: i64,
    period_user_time: i64,
    period_kernel_time: i64,
    page_faults: u32,
    processes: u32,
    active_processes: u32,
    terminated_processes: u32,
    operations: [u64; 3],
    bytes: [u64; 3],
}

#[cfg(windows)]
const _: () = assert!(std::mem::size_of::<Accounting>() == 96);

impl Job {
    #[cfg(windows)]
    #[allow(unsafe_code)]
    #[must_use]
    pub fn work(&self) -> Option<Work> {
        use std::os::windows::io::AsRawHandle;
        const BASIC_AND_IO_ACCOUNTING: u32 = 8;
        let mut done = Accounting::default();
        // SAFETY: the handle is this job's own and open while `self` is. `done`
        // has the layout the call writes, and the length passed is its own.
        let read = unsafe {
            QueryInformationJobObject(
                self.handle.as_raw_handle(),
                BASIC_AND_IO_ACCOUNTING,
                std::ptr::from_mut(&mut done).cast(),
                u32::try_from(std::mem::size_of::<Accounting>()).ok()?,
                std::ptr::null_mut(),
            )
        };
        let ticks = u64::try_from(done.user_time.saturating_add(done.kernel_time)).ok()?;
        (read != 0).then(|| Work {
            busy: Duration::from_nanos(ticks.saturating_mul(100)),
            bytes: done.bytes[0].saturating_add(done.bytes[1]),
            faults: done.page_faults.into(),
        })
    }

    #[cfg(target_os = "linux")]
    #[must_use]
    pub fn work(&self) -> Option<Work> {
        const TICKS_A_SECOND: u64 = 100;
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.group)).ok()?;
        let (_, fields) = stat.rsplit_once(')')?;
        let fields: Vec<u64> = fields
            .split_whitespace()
            .map(|n| n.parse().unwrap_or(0))
            .collect();
        let field = |n: usize| fields.get(n).copied().unwrap_or(0);
        let io = std::fs::read_to_string(format!("/proc/{}/io", self.group)).unwrap_or_default();
        let bytes = io
            .lines()
            .filter_map(|line| {
                line.strip_prefix("rchar: ")
                    .or(line.strip_prefix("wchar: "))
            })
            .filter_map(|n| n.trim().parse::<u64>().ok())
            .sum();
        Some(Work {
            busy: Duration::from_millis((field(11) + field(12)) * (1000 / TICKS_A_SECOND)),
            bytes,
            faults: field(7) + field(9),
        })
    }

    #[cfg(target_os = "macos")]
    #[allow(unsafe_code)]
    #[must_use]
    pub fn work(&self) -> Option<Work> {
        const USAGE_V2: i32 = 2;
        let mut usage = Usage::default();
        let mut base = Timebase::default();
        // SAFETY: plain libc calls. `usage` has the layout this version of the
        // call writes and `base` the one `mach_timebase_info` does.
        let read = unsafe {
            mach_timebase_info(&mut base) == 0
                && proc_pid_rusage(self.group, USAGE_V2, std::ptr::from_mut(&mut usage).cast()) == 0
        };
        if !read || base.denominator == 0 {
            return None;
        }
        let ticks = u128::from(usage.user_time) + u128::from(usage.system_time);
        let nanos = ticks * u128::from(base.numerator) / u128::from(base.denominator);
        Some(Work {
            busy: Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX)),
            bytes: usage.bytes_read.saturating_add(usage.bytes_written),
            faults: usage.page_ins,
        })
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    #[must_use]
    pub fn work(&self) -> Option<Work> {
        None
    }
}

#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Default)]
struct Timebase {
    numerator: u32,
    denominator: u32,
}

#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Default)]
struct Usage {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    wakeups: [u64; 2],
    page_ins: u64,
    between: [u64; 11],
    bytes_read: u64,
    bytes_written: u64,
}

#[cfg(target_os = "macos")]
extern "C" {
    fn proc_pid_rusage(process: i32, flavour: i32, usage: *mut std::ffi::c_void) -> i32;
    fn mach_timebase_info(base: *mut Timebase) -> i32;
}

#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use super::{Job, Work};

    fn work_in(command: &mut Command) -> (Work, Work) {
        crate::prepare(command);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let job = Job::bind(&child, None).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let before = job.work().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let after = job.work().unwrap();
        drop(job);
        let _ = child.kill();
        let _ = child.wait();
        (before, after)
    }

    #[test]
    fn a_waiting_program_has_not_moved_on_and_a_busy_one_has() {
        let shell = if cfg!(windows) { "cmd" } else { "sh" };
        let (before, after) = work_in(&mut Command::new(shell));
        assert!(!after.moved_on_from(&before), "{before:?} {after:?}");
        let mut busy = Command::new(shell);
        if cfg!(windows) {
            busy.args(["/c", "for /L %i in (1,1,100000000) do @rem"]);
        } else {
            busy.args(["-c", "while :; do :; done"]);
        }
        let (before, after) = work_in(&mut busy);
        assert!(after.moved_on_from(&before), "{before:?} {after:?}");
    }
}
