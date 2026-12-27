use super::*;
use crate::ipc::proto::EditorStatus;
use crate::ipc::proto::{EditorCommand, EditorPlacement};
use std::sync::mpsc::SyncSender;

type EditorResult = Result<EditorStatus, String>;

type Signal = dyn Fn(bool) + Send + Sync;

#[derive(Clone, Default)]
pub(super) struct Replies {
    waiting: Arc<Mutex<BTreeMap<u64, SyncSender<EditorResult>>>>,
    watching: Arc<Mutex<BTreeMap<InstanceId, std::sync::Weak<Signal>>>>,
}

impl Replies {
    pub(super) fn ready(&self, instance: InstanceId) {
        let signal = self
            .watching
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&instance)
            .and_then(std::sync::Weak::upgrade);
        if let Some(send) = signal {
            send(true);
        }
    }

    pub(super) fn complete(&self, request: u64, result: EditorResult) {
        let reply = self
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&request);
        if let Some(reply) = reply {
            let _ = reply.try_send(result);
        }
    }

    pub(super) fn disconnected(&self) {
        let watching =
            std::mem::take(&mut *self.watching.lock().unwrap_or_else(PoisonError::into_inner));
        for send in watching.into_values().filter_map(|s| s.upgrade()) {
            send(false);
        }
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

struct Pending {
    instance: InstanceId,
    replies: Replies,
    receive: Receiver<EditorResult>,
    timeout: Duration,
}

impl Pending {
    fn wait(&self) -> Result<EditorStatus, Fault> {
        match self.receive.recv_timeout(self.timeout) {
            Ok(Ok(status)) => Ok(status),
            Ok(Err(message)) => Err(Fault::Refused(message)),
            Err(RecvTimeoutError::Disconnected) => Err(Fault::Gone),
            Err(RecvTimeoutError::Timeout) => Err(Fault::Timeout),
        }
    }

    fn complete(
        self,
        broker: &mut Broker,
        result: Result<EditorStatus, Fault>,
    ) -> Result<EditorStatus, BrokerError> {
        if !broker
            .link
            .as_ref()
            .is_some_and(|link| Arc::ptr_eq(&self.replies.waiting, &link.editors.waiting))
        {
            return Err(BrokerError::NoHandshake);
        }
        let status = result.map_err(|fault| {
            broker.strike(!matches!(fault, Fault::Refused(_)));
            broker.fault_error(&fault)
        })?;
        if let (Some(record), Some(state)) =
            (broker.instances.get_mut(&self.instance), &status.state)
        {
            record.state = Some(state.clone());
        }
        Ok(status)
    }
}

impl Broker {
    pub fn watch_editor(
        &self,
        instance: InstanceId,
        signal: &Arc<Signal>,
    ) -> Result<(), BrokerError> {
        let link = self.link.as_ref().ok_or(BrokerError::NoHandshake)?;
        let mut watching = link
            .editors
            .watching
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        watching.retain(|_, entry| entry.strong_count() > 0);
        watching.insert(instance, Arc::downgrade(signal));
        Ok(())
    }

    fn begin_editor(
        &mut self,
        instance: InstanceId,
        command: EditorCommand,
    ) -> Result<Pending, BrokerError> {
        if self.disabled {
            return Err(BrokerError::Disabled);
        }
        let link = self.link.as_mut().ok_or(BrokerError::NoHandshake)?;
        let request = link.next_request;
        link.next_request = request.wrapping_add(1);
        let replies = link.editors.clone();
        let (send, receive) = mpsc::sync_channel(1);
        replies
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(request, send);
        let mut timeout = self.config.quirks.control_timeout;
        if matches!(command, EditorCommand::Show { .. }) {
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                    link.child.id(),
                );
            }
            timeout = HANDSHAKE_TIMEOUT.max(timeout);
        }
        if let Err(error) = self.send(&HostMessage::Editor {
            request,
            instance,
            command,
        }) {
            self.strike(true);
            return Err(error);
        }
        Ok(Pending {
            instance,
            replies,
            receive,
            timeout,
        })
    }

    fn editor(
        &mut self,
        instance: InstanceId,
        command: EditorCommand,
    ) -> Result<EditorStatus, BrokerError> {
        let pending = self.begin_editor(instance, command)?;
        let result = pending.wait();
        pending.complete(self, result)
    }

    pub fn show_editor(
        &mut self,
        instance: InstanceId,
        title: String,
        placement: EditorPlacement,
    ) -> Result<(), BrokerError> {
        self.editor(instance, EditorCommand::Show { title, placement })
            .map(|_| ())
    }

    pub fn read_editor(
        &mut self,
        instance: InstanceId,
        close: bool,
    ) -> Result<EditorStatus, BrokerError> {
        self.editor(
            instance,
            if close {
                EditorCommand::Close
            } else {
                EditorCommand::Poll
            },
        )
    }

    pub fn accept_editor(&mut self, instance: InstanceId, through: u64) -> Result<(), BrokerError> {
        self.send(&HostMessage::AcceptEditor { instance, through })
    }

    pub fn editor_shared(
        broker: &crate::exclusive::Exclusive<Broker>,
        instance: InstanceId,
        command: EditorCommand,
    ) -> Result<EditorStatus, BrokerError> {
        let pending = broker.with(|broker| broker.begin_editor(instance, command))?;
        let result = pending.wait();
        broker.with(|broker| pending.complete(broker, result))
    }
}
