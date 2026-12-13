use super::{pipe, Handle, HostMessage, RecvHalf, Session};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;
use std::sync::{mpsc::sync_channel, Arc};
use windows_sys::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, INFINITE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MsgWaitForMultipleObjectsEx, MWMO_INPUTAVAILABLE, QS_ALLINPUT,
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
    lumit_aplug::win_editor::dispatch_messages();
    Ok(ready == WAIT_OBJECT_0)
}

impl Session {
    pub(super) fn serve(&mut self, mut receiver: RecvHalf) -> Result<(), String> {
        let commands = Arc::new(command_event().map_err(|why| why.to_string())?);
        let signal = Arc::clone(&commands);
        let (send, receive) = sync_channel::<HostMessage>(1);
        std::thread::Builder::new()
            .name("audio-plugin-control".into())
            .spawn(move || loop {
                let message = pipe::recv(&mut receiver).unwrap_or(HostMessage::Shutdown);
                let done = matches!(message, HostMessage::Shutdown);
                if send.send(message).is_err() {
                    break;
                }
                unsafe { SetEvent(signal.as_raw_handle()) };
                if done {
                    break;
                }
            })
            .map_err(|why| why.to_string())?;
        loop {
            let ready = wait_for_work(&commands, !self.editors.is_empty())
                .map_err(|why| why.to_string())?;
            for &editor in &self.editors {
                if let Some(plugin) = self.instances.get(Handle::from_bits(editor)) {
                    plugin.editor_tick();
                }
            }
            if ready {
                match receive.recv() {
                    Ok(HostMessage::Shutdown) | Err(_) => return Ok(()),
                    Ok(message) => self.handle(message)?,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::HWND;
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
        while !DELIVERED.load(Ordering::Acquire) && !wait_for_work(&commands, false)? {}
        unsafe { KillTimer(null_mut(), timer) };
        let _ = done.send(());
        assert!(watchdog.join().is_ok());
        assert!(DELIVERED.load(Ordering::Acquire));
        Ok(())
    }
}
