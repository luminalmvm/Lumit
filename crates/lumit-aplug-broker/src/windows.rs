use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, WAIT_FAILED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, INFINITE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, MsgWaitForMultipleObjectsEx, SendMessageTimeoutW, HWND_MESSAGE,
    MWMO_INPUTAVAILABLE, QS_ALLINPUT, SMTO_ABORTIFHUNG, WM_NULL,
};

fn command_event() -> io::Result<OwnedHandle> {
    let handle = unsafe { CreateEventW(null(), 0, 0, null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn wait_for_work(commands: &OwnedHandle, editor_open: bool) -> io::Result<bool> {
    let timeout = if editor_open { 12 } else { INFINITE };
    let ready = unsafe {
        MsgWaitForMultipleObjectsEx(
            1,
            &commands.as_raw_handle(),
            timeout,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        )
    };
    if ready == WAIT_FAILED {
        return Err(io::Error::last_os_error());
    }
    Ok(ready == WAIT_OBJECT_0)
}

fn own_window() -> HWND {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            null(),
        )
    }
}

pub(super) struct Event {
    commands: OwnedHandle,
    window: isize,
}

impl Event {
    pub(super) fn new() -> Result<Self, String> {
        Ok(Self {
            commands: command_event().map_err(|why| why.to_string())?,
            window: own_window() as isize,
        })
    }

    pub(super) fn answers(&self) -> bool {
        let mut result = 0;
        let answered = unsafe {
            SendMessageTimeoutW(
                self.window as HWND,
                WM_NULL,
                0,
                0,
                SMTO_ABORTIFHUNG,
                100,
                &mut result,
            )
        };
        answered != 0
    }

    pub(super) fn signal(&self) -> Result<(), String> {
        if unsafe { SetEvent(self.commands.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(())
    }

    pub(super) fn wait(&self, open: bool) -> Result<(), String> {
        wait_for_work(&self.commands, open)
            .map(|_| ())
            .map_err(|why| why.to_string())
    }

    pub(super) fn dispatch(&self, interrupt: impl Fn() -> bool) {
        lumit_aplug::win_editor::dispatch_until(interrupt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::sync_channel;
    use std::sync::Arc;
    use std::time::Duration;
    use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

    static DELIVERED: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn plugin_callback(_: HWND, _: u32, _: usize, _: u32) {
        DELIVERED.store(true, Ordering::Release);
    }

    #[test]
    fn a_plugin_callback_runs_when_no_editor_or_audio_request_is_pending() -> io::Result<()> {
        let commands = Arc::new(command_event()?);
        let timer = unsafe { SetTimer(null_mut(), 0, 10, Some(plugin_callback)) };
        assert_ne!(timer, 0);
        let deadline = Arc::clone(&commands);
        let (done, cancel) = sync_channel::<()>(1);
        let watchdog = std::thread::spawn(move || {
            if cancel.recv_timeout(Duration::from_secs(2)).is_err() {
                unsafe { SetEvent(deadline.as_raw_handle()) };
            }
        });
        while !DELIVERED.load(Ordering::Acquire) && !wait_for_work(&commands, false)? {
            lumit_aplug::win_editor::dispatch_messages();
        }
        unsafe { KillTimer(null_mut(), timer) };
        let _ = done.send(());
        assert!(watchdog.join().is_ok());
        assert!(DELIVERED.load(Ordering::Acquire));
        Ok(())
    }
}
