#[cfg(not(windows))]
use super::desktop::Event;
#[cfg(windows)]
use super::windows::Event;
use super::{pipe, Handle, HostMessage, RecvHalf, Session};
use lumit_aplug::exclusive::Exclusive;
use lumit_aplug::ipc::broker::OPEN_PATIENCE;
use lumit_aplug::ipc::proto::{BrokerMessage, EditorCommand, EditorStatus, InstanceId};
use std::sync::{
    mpsc::{sync_channel, Receiver, RecvTimeoutError},
    Mutex, MutexGuard, PoisonError,
};
use std::time::Duration;

const TURN: Duration = Duration::from_millis(50);
const SPARE: Duration = Duration::from_secs(4);

enum BlockStep {
    Prepare(HostMessage),
    Processed(bool),
}

enum Work {
    Prepare(InstanceId),
    Control(HostMessage),
    Stop,
}

fn patience(message: &HostMessage) -> Duration {
    match message {
        HostMessage::Describe { .. } | HostMessage::CreateInstance { .. } => {
            OPEN_PATIENCE.saturating_sub(SPARE)
        }
        _ => TURN,
    }
}

#[derive(Default)]
struct Inbox {
    work: Option<Work>,
    dispatching: bool,
    held: bool,
}

struct Pump {
    event: Event,
    inbox: Mutex<Inbox>,
}

impl Pump {
    fn inbox(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn finished(
        &self,
        done: &Receiver<Result<(), String>>,
        mut patience: Duration,
    ) -> Result<Option<Work>, String> {
        let mut answered = false;
        loop {
            match done.recv_timeout(patience) {
                Ok(result) => return result.map(|()| None),
                Err(RecvTimeoutError::Timeout) => {}
                Err(why) => return Err(why.to_string()),
            }
            patience = TURN;
            let waiting = {
                let inbox = self.inbox();
                inbox.dispatching && inbox.work.is_some()
            };
            let answers = waiting && self.event.answers();
            if answers && answered {
                let mut inbox = self.inbox();
                if inbox.dispatching && inbox.work.is_some() {
                    inbox.held = true;
                    return Ok(inbox.work.take());
                }
            }
            answered = answers;
        }
    }

    fn post(&self, work: Work) -> Result<bool, String> {
        {
            let mut inbox = self.inbox();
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
        self.event.signal()?;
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
            self.event.wait(open)?;
            let work = {
                let mut inbox = self.inbox();
                inbox.dispatching = true;
                inbox.work.take()
            };
            if matches!(work, Some(Work::Stop)) {
                return Ok(());
            }
            for (instance, gone) in session.with(|session| std::mem::take(&mut session.leaving)) {
                let handle = Handle::from_bits(instance);
                if gone {
                    drop(session.with(|session| session.instances.remove(handle)));
                } else if let Some(plugin) =
                    session.with(|session| session.instances.get(handle).cloned())
                {
                    plugin.detach_editor(true);
                }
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
                self.inbox().held = false;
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
            self.event.dispatch(|| {
                let mut inbox = self.inbox();
                inbox.held = false;
                inbox.work.is_some()
            });
            open = session.with(|session| {
                for &instance in &session.editors {
                    if let Some(plugin) = session.instances.get(Handle::from_bits(instance)) {
                        if plugin.editor_tick() && session.notified.insert(instance) {
                            super::say(
                                &mut session.sender,
                                &BrokerMessage::EditorReady { instance },
                            )?;
                        }
                    }
                }
                Ok::<_, String>(!session.editors.is_empty())
            })?;
            let mut inbox = self.inbox();
            inbox.dispatching = false;
            inbox.held = false;
        }
    }

    fn audio(
        &self,
        session: &Exclusive<&mut Session>,
        mut receiver: RecvHalf,
        done: Receiver<Result<(), String>>,
    ) -> Result<(), String> {
        let settle = |patience| -> Result<bool, String> {
            let Some(work) = self.finished(&done, patience)? else {
                return Ok(true);
            };
            session.with(|s| s.turn_away(work))?;
            self.event.signal()?;
            Ok(false)
        };
        while let Ok(message) = pipe::recv(&mut receiver) {
            match message {
                HostMessage::Shutdown => break,
                HostMessage::AcceptEditor { .. } => session.with(|s| s.handle(message))?,
                HostMessage::Process { instance, .. } => {
                    let staged = session.with(|s| s.stage_block(message))?;
                    let wake = match staged {
                        BlockStep::Processed(wake) => wake,
                        BlockStep::Prepare(_) if self.inbox().held => {
                            session.with(|s| s.turn_away(Work::Prepare(instance)))?;
                            false
                        }
                        BlockStep::Prepare(message) => {
                            self.post(Work::Prepare(instance))?;
                            if settle(TURN)? {
                                session.with(|s| s.process_block(message))?
                            } else {
                                false
                            }
                        }
                    };
                    if wake {
                        self.event.signal()?;
                    }
                }
                HostMessage::Editor {
                    request,
                    instance,
                    command: EditorCommand::Opening,
                } => {
                    let visible = self.event.answers();
                    session.with(|s| s.answer_editor(request, instance, visible))?;
                }
                HostMessage::Editor {
                    request,
                    instance,
                    command: EditorCommand::Poll,
                } => {
                    if self.post(Work::Control(message))? {
                        settle(TURN)?;
                    } else {
                        session.with(|s| s.poll_while_busy(request, instance))?;
                    }
                }
                other => {
                    let patience = patience(&other);
                    self.post(Work::Control(other))?;
                    settle(patience)?;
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

    fn turn_away(&mut self, work: Work) -> Result<(), String> {
        match work {
            Work::Control(HostMessage::Editor {
                request,
                instance,
                command,
            }) => {
                if matches!(command, EditorCommand::Close) {
                    self.editors.remove(&instance);
                    self.leaving.push((instance, false));
                }
                self.poll_while_busy(request, instance)
            }
            Work::Control(HostMessage::Destroy { instance }) => {
                self.editors.remove(&instance);
                self.notified.remove(&instance);
                self.leaving.push((instance, true));
                super::say(&mut self.sender, &BrokerMessage::Done)
            }
            _ => super::say(&mut self.sender, &BrokerMessage::Busy),
        }
    }

    fn poll_while_busy(&mut self, request: u64, instance: InstanceId) -> Result<(), String> {
        let visible = self.editors.contains(&instance);
        self.answer_editor(request, instance, visible)
    }

    fn answer_editor(
        &mut self,
        request: u64,
        instance: InstanceId,
        visible: bool,
    ) -> Result<(), String> {
        self.notified.remove(&instance);
        let result = self
            .instances
            .get(Handle::from_bits(instance))
            .map(|_| EditorStatus {
                visible,
                ..Default::default()
            })
            .ok_or_else(|| "no such plugin instance".to_owned());
        super::say(&mut self.sender, &BrokerMessage::Editor { request, result })
    }

    pub(super) fn serve(&mut self, receiver: RecvHalf) -> Result<(), String> {
        let pump = Pump {
            event: Event::new()?,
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
