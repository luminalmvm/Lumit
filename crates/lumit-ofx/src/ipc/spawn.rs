//! The process side of the supervisor: naming a broker, starting it with no
//! console, and reading what it says.

use std::io::Write;
use std::path::PathBuf;
use std::process::Child;
use std::sync::mpsc::{self, Receiver};

use interprocess::local_socket::traits::Stream as _;
use interprocess::local_socket::{Listener, SendHalf};

use crate::ipc::broker::BrokerError;
use crate::ipc::pipe;
use crate::ipc::proto::BrokerMessage;

pub(crate) struct Link {
    pub(crate) child: Child,
    pub(crate) job: Option<lumit_tether::Job>,
    pub(crate) sender: Outgoing,
    pub(crate) incoming: Receiver<Incoming>,
}

pub(crate) enum Incoming {
    Connected(SendHalf),
    Message(Box<BrokerMessage>),
    /// The pipe closed — which, for a child process, means it died.
    Gone,
}

const MOST_UNSENT: usize = 16;

#[derive(Default)]
struct Packet {
    bytes: Vec<u8>,
    #[cfg(unix)]
    handle: Option<std::sync::Arc<std::os::fd::OwnedFd>>,
}

pub(crate) struct Outgoing {
    ready: Packet,
    unsent: mpsc::SyncSender<Packet>,
}

impl Outgoing {
    pub(super) fn send(
        &mut self,
        message: &super::proto::HostMessage,
    ) -> Result<(), pipe::PipeError> {
        #[cfg(unix)]
        {
            self.ready.handle = match message {
                super::proto::HostMessage::RenderShared { handle, .. } => handle.clone(),
                _ => None,
            };
        }
        pipe::send(self, message)
    }

    pub(crate) fn over(mut pipe: SendHalf) -> std::io::Result<Self> {
        let (unsent, waiting) = mpsc::sync_channel::<Packet>(MOST_UNSENT);
        std::thread::Builder::new()
            .name("ofx-send".to_owned())
            .spawn(move || {
                while let Ok(packet) = waiting.recv() {
                    if pipe.write_all(&packet.bytes).is_err() {
                        return;
                    }
                    #[cfg(unix)]
                    if let Some(fd) = packet.handle {
                        if pipe::send_handle(&pipe, &fd).is_err() {
                            return;
                        }
                    }
                }
            })?;
        Ok(Self {
            ready: Packet::default(),
            unsent,
        })
    }
}

impl Write for Outgoing {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.ready.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.unsent
            .try_send(std::mem::take(&mut self.ready))
            .map_err(|_| std::io::ErrorKind::BrokenPipe.into())
    }
}

/// A name no other pipe or ring on this machine will have, and none of them can
/// work out in advance.
///
/// A name another program can compute is one it could connect to instead of the
/// broker, and the *other* brokers each run a third party's compiled code.
///
/// A failure here is a broker that does not start, deliberately: there is no
/// fallback to a counter, because that name could be guessed.
pub(crate) fn fresh_identifier() -> Result<String, BrokerError> {
    Ok(lumit_peer::Token::generate()
        .map_err(BrokerError::Peer)?
        .as_name())
}

pub(crate) fn ring_path(identifier: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("lumit-ofx-{identifier}.ring"));
    path
}

/// Let the plugin's window come to the front. Windows only lets the process
/// that has the foreground pass that right on, and the plugin lives in the
/// broker, so without this its editor opens behind Lumit.
#[cfg(windows)]
pub(crate) fn allow_foreground(broker: Option<u32>) {
    #[link(name = "user32")]
    extern "system" {
        fn AllowSetForegroundWindow(process: u32) -> i32;
    }
    if let Some(process) = broker {
        // SAFETY: a plain Win32 call that takes a process id and nothing else.
        unsafe {
            AllowSetForegroundWindow(process);
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn allow_foreground(_broker: Option<u32>) {}

/// The reading thread: accept the one connection, hand the writing half back,
/// then read until the pipe closes.
///
/// It holds no lock and takes none, which is what lets the host wait on a
/// deadline rather than on the plugin (docs/14 §1).
pub(crate) fn read_loop(listener: Listener, tx: &mpsc::SyncSender<Incoming>) {
    let Ok(stream) = pipe::accept(&listener) else {
        let _ = tx.send(Incoming::Gone);
        return;
    };
    let (mut receiver, sender) = stream.split();
    if tx.send(Incoming::Connected(sender)).is_err() {
        return;
    }
    loop {
        match pipe::recv::<_, BrokerMessage>(&mut receiver) {
            Ok(message) => {
                if tx.send(Incoming::Message(Box::new(message))).is_err() {
                    return;
                }
            }
            Err(_) => {
                let _ = tx.send(Incoming::Gone);
                return;
            }
        }
    }
}

#[cfg(test)]
mod describe_deadline_tests {
    use crate::ipc::broker::{describe_deadline, DESCRIBE_TIMEOUT};
    use crate::quirks::Quirks;

    /// The shipped two-second control deadline is not what describe waits
    /// under: the first describe opens the module, which is a program starting.
    #[test]
    fn describe_takes_its_own_ceiling_by_default() {
        let quirks = Quirks::default();
        assert!(quirks.control_timeout < DESCRIBE_TIMEOUT);
        assert_eq!(describe_deadline(&quirks), DESCRIBE_TIMEOUT);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod outgoing_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_large_message_the_broker_is_not_reading_never_holds_the_host() {
        let name = pipe::pipe_name(&fresh_identifier().unwrap());
        let listener = pipe::listen(&name).unwrap();
        let far = std::thread::spawn(move || pipe::connect(&name).unwrap());
        let (_receiver, sender) = pipe::split(pipe::accept(&listener).unwrap());
        let far = far.join().unwrap();
        let mut outgoing = Outgoing::over(sender).unwrap();
        let began = Instant::now();
        pipe::send(&mut outgoing, &vec![7_u8; 1024 * 1024]).unwrap();
        assert!(began.elapsed() < Duration::from_secs(1));
        drop(far);
    }
}
