use std::process::{Child, Command};

#[allow(clippy::disallowed_methods)]
pub mod start;
pub mod work;

pub fn prepare(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        let mut held = std::env::vars_os();
        if !held.any(|(name, _)| name.as_encoded_bytes().starts_with(b"=")) {
            if let Some((name, folder)) = drive_folder(&std::env::temp_dir()) {
                command.env(name, folder);
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(any(windows, unix)))]
    let _ = command;
}

#[cfg(windows)]
fn drive_folder(folder: &std::path::Path) -> Option<(String, &std::ffi::OsStr)> {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(prefix)) = folder.components().next() else {
        return None;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return None;
    };
    let letter = char::from(letter).to_ascii_uppercase();
    Some((format!("={letter}:"), folder.as_os_str()))
}

pub struct Job {
    #[cfg(windows)]
    handle: std::os::windows::io::OwnedHandle,
    #[cfg(unix)]
    group: i32,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(
        attributes: *const std::ffi::c_void,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn SetInformationJobObject(
        job: *mut std::ffi::c_void,
        class: u32,
        information: *const std::ffi::c_void,
        length: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: *mut std::ffi::c_void, process: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct JobLimits {
    per_process_user_time: i64,
    per_job_user_time: i64,
    flags: u32,
    minimum_working_set: usize,
    maximum_working_set: usize,
    active_processes: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
    io: [u64; 6],
    process_memory: usize,
    job_memory: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}

#[cfg(all(windows, target_pointer_width = "64"))]
const _: () = assert!(std::mem::size_of::<JobLimits>() == 144);

impl Job {
    #[cfg(windows)]
    #[allow(unsafe_code)]
    #[must_use]
    pub fn bind(child: &Child, memory_cap: Option<u64>) -> Option<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        const EXTENDED_LIMITS: u32 = 9;
        const KILL_ON_JOB_CLOSE: u32 = 0x2000;
        const PROCESS_MEMORY: u32 = 0x0100;

        let limits = JobLimits {
            flags: KILL_ON_JOB_CLOSE | memory_cap.map_or(0, |_| PROCESS_MEMORY),
            process_memory: memory_cap.map_or(0, |cap| usize::try_from(cap).unwrap_or(usize::MAX)),
            ..JobLimits::default()
        };
        // SAFETY: plain Win32 calls. The job handle is checked before it is used
        // and owned by `OwnedHandle` from then on, which closes it. `limits` has
        // the layout the call reads and outlives it, and the length passed is its
        // own. The process handle is `child`'s, open for as long as `child` is.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let handle = OwnedHandle::from_raw_handle(job);
            let set = SetInformationJobObject(
                job,
                EXTENDED_LIMITS,
                std::ptr::from_ref(&limits).cast(),
                u32::try_from(std::mem::size_of::<JobLimits>()).ok()?,
            );
            (set != 0 && AssignProcessToJobObject(job, child.as_raw_handle()) != 0)
                .then_some(Self { handle })
        }
    }

    #[cfg(unix)]
    #[must_use]
    pub fn bind(child: &Child, _memory_cap: Option<u64>) -> Option<Self> {
        i32::try_from(child.id()).ok().map(|group| Self { group })
    }

    #[cfg(not(any(windows, unix)))]
    #[must_use]
    pub fn bind(_child: &Child, _memory_cap: Option<u64>) -> Option<Self> {
        Some(Self {})
    }
}

#[cfg(unix)]
extern "C" {
    fn kill(process: i32, signal: i32) -> i32;
    fn getpgrp() -> i32;
}

#[cfg(unix)]
const SIGKILL: i32 = 9;

#[cfg(unix)]
impl Drop for Job {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: a plain libc call taking two integers. The group is the one the
        // child leads, and the child has not been waited for yet, so its id can
        // not have gone to another process.
        unsafe {
            kill(-self.group, SIGKILL);
        }
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
pub fn end_with_parent() {
    let parent = std::os::unix::process::parent_id();
    let _ = std::thread::Builder::new()
        .name("parent-watch".to_owned())
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if std::os::unix::process::parent_id() != parent {
                // SAFETY: plain libc calls taking and returning integers. The
                // group is signalled only when this process leads it, so nothing
                // outside the processes it started is reached.
                unsafe {
                    if u32::try_from(getpgrp()).ok() == Some(std::process::id()) {
                        kill(0, SIGKILL);
                    }
                }
                std::process::exit(1);
            }
        });
}

#[cfg(not(unix))]
pub fn end_with_parent() {}

#[cfg(all(test, windows))]
mod tests {
    use super::{drive_folder, prepare};
    use std::path::Path;
    use std::process::Command;

    #[test]
    fn a_child_is_always_given_a_folder_for_some_drive() {
        let (name, folder) = drive_folder(Path::new(r"d:\some\where")).unzip();
        assert_eq!(name.as_deref(), Some("=D:"));
        assert_eq!(folder, Some(std::ffi::OsStr::new(r"d:\some\where")));
        assert!(drive_folder(Path::new(r"\\server\share\where")).is_none());

        let mut command = Command::new("cmd");
        prepare(&mut command);
        let given = command
            .get_envs()
            .any(|(name, _)| name.to_string_lossy().starts_with('='));
        let held = std::env::vars_os().any(|(name, _)| name.to_string_lossy().starts_with('='));
        assert_ne!(given, held);
    }
}
