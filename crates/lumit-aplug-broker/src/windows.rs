use super::{pipe, Handle, HostMessage, RecvHalf, Session};
use lumit_aplug::exclusive::Exclusive;
use lumit_aplug::ipc::proto::{BrokerMessage, EditorCommand, EditorStatus, InstanceId};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;
use std::sync::{
    mpsc::{sync_channel, Receiver},
    Mutex, PoisonError,
};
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
    Ok(ready == WAIT_OBJECT_0)
}

enum BlockStep {
    Prepare(HostMessage),
    Processed(bool),
}

enum Work {
    Prepare(InstanceId),
    Control(HostMessage),
    Stop,
}

#[derive(Default)]
struct Inbox {
    work: Option<Work>,
    dispatching: bool,
}

struct Pump {
    event: OwnedHandle,
    inbox: Mutex<Inbox>,
}

impl Pump {
    fn signal(&self) -> Result<(), String> {
        if unsafe { SetEvent(self.event.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(())
    }

    fn post(&self, work: Work) -> Result<bool, String> {
        {
            let mut inbox = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
            if inbox.dispatching
                && matches!(
                    work,
                    Work::Control(HostMessage::Editor {
                        command: EditorCommand::Poll,
                        ..
                    })
                )
            {
                return Ok(false);
            }
            inbox.work = Some(work);
        }
        self.signal()?;
        Ok(true)
    }

    fn service(
        &self,
        session: &Exclusive<&mut Session>,
        done: std::sync::mpsc::SyncSender<Result<(), String>>,
    ) -> Result<(), String> {
        let mut open = false;
        let mut pending = Vec::new();
        let mut updates = lumit_aplug::vst3::ControllerUpdates::default();
        loop {
            wait_for_work(&self.event, open).map_err(|why| why.to_string())?;
            let work = {
                let mut inbox = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
                inbox.dispatching = true;
                inbox.work.take()
            };
            if matches!(work, Some(Work::Stop)) {
                return Ok(());
            }
            session.with(|session| std::mem::swap(&mut pending, &mut session.feedback));
            for instance in pending.drain(..) {
                session.with(|session| {
                    if let Some(plugin) = session.instances.get(Handle::from_bits(instance)) {
                        plugin.take_feedback(&mut updates);
                    }
                });
                updates.deliver();
            }
            if let Some(Work::Control(HostMessage::Editor {
                request,
                instance,
                command,
            })) = work
            {
                let task = session.with(|s| s.editor_task(instance, command));
                done.send(Ok(())).map_err(|why| why.to_string())?;
                let result = task();
                session.with(|s| s.editor_reply(request, instance, result))?;
            } else if let Some(work) = work {
                let result = session.with(|session| match work {
                    Work::Prepare(instance) => {
                        if let Some(plugin) = session.instances.get(Handle::from_bits(instance)) {
                            plugin.prepare_audio();
                        }
                        Ok(())
                    }
                    Work::Control(message) => session.handle(message),
                    Work::Stop => Ok(()),
                });
                done.send(result).map_err(|why| why.to_string())?;
            }
            lumit_aplug::win_editor::dispatch_until(|| {
                self.inbox
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .work
                    .is_some()
            });
            open = session.with(|session| {
                for &editor in &session.editors {
                    if let Some(plugin) = session.instances.get(Handle::from_bits(editor)) {
                        plugin.editor_tick();
                    }
                }
                !session.editors.is_empty()
            });
            self.inbox
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .dispatching = false;
        }
    }

    fn audio(
        &self,
        session: &Exclusive<&mut Session>,
        mut receiver: RecvHalf,
        done: Receiver<Result<(), String>>,
    ) -> Result<(), String> {
        let wait = || done.recv().map_err(|why| why.to_string())?;
        while let Ok(message) = pipe::recv(&mut receiver) {
            match message {
                HostMessage::Shutdown => break,
                HostMessage::AcceptEditor { .. } => session.with(|s| s.handle(message))?,
                HostMessage::Process { instance, .. } => {
                    let staged = session.with(|s| s.stage_block(message))?;
                    let wake = match staged {
                        BlockStep::Processed(wake) => wake,
                        BlockStep::Prepare(message) => {
                            self.post(Work::Prepare(instance))?;
                            wait()?;
                            session.with(|s| s.process_block(message))?
                        }
                    };
                    if wake {
                        self.signal()?;
                    }
                }
                HostMessage::Editor {
                    request,
                    instance,
                    command: EditorCommand::Poll,
                } => {
                    if self.post(Work::Control(message))? {
                        wait()?;
                    } else {
                        session.with(|s| s.poll_while_busy(request, instance))?;
                    }
                }
                other => {
                    self.post(Work::Control(other))?;
                    wait()?;
                }
            }
        }
        Ok(())
    }
}

impl Session {
    fn process_block(&mut self, message: HostMessage) -> Result<bool, String> {
        let idle = self.feedback.is_empty();
        self.handle(message)?;
        Ok(idle && !self.feedback.is_empty())
    }

    fn stage_block(&mut self, message: HostMessage) -> Result<BlockStep, String> {
        if let HostMessage::Process {
            instance, events, ..
        } = &message
        {
            if self
                .instances
                .get(Handle::from_bits(*instance))
                .is_some_and(|plugin| plugin.stage_audio(events))
            {
                return Ok(BlockStep::Prepare(message));
            }
        }
        self.process_block(message).map(BlockStep::Processed)
    }

    fn poll_while_busy(&mut self, request: u64, instance: InstanceId) -> Result<(), String> {
        let result = self
            .instances
            .get(Handle::from_bits(instance))
            .map(|_| EditorStatus {
                visible: self.editors.contains(&instance),
                ..Default::default()
            })
            .ok_or_else(|| "no such plugin instance".to_owned());
        super::say(&mut self.sender, &BrokerMessage::Editor { request, result })
    }

    pub(super) fn serve(&mut self, receiver: RecvHalf) -> Result<(), String> {
        let pump = Pump {
            event: command_event().map_err(|why| why.to_string())?,
            inbox: Mutex::default(),
        };
        let session = Exclusive::new(self);
        let (send, receive) = sync_channel(1);
        std::thread::scope(|scope| {
            let worker = std::thread::Builder::new()
                .name("audio-plugin-process".into())
                .spawn_scoped(scope, || {
                    let result = pump.audio(&session, receiver, receive);
                    pump.post(Work::Stop)?;
                    result
                })
                .map_err(|why| why.to_string())?;
            pump.service(&session, send)?;
            worker
                .join()
                .map_err(|_| "audio thread stopped".to_owned())?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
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
