use super::{broker_exe, Broker, BrokerConfig, BrokerError, HANDSHAKE_TIMEOUT};
use crate::describe::PluginDescriptor;
use crate::gpu::GpuApi;
use crate::ipc::pipe;
use crate::ipc::proto::{BrokerMessage, HostMessage, PROTOCOL_VERSION};
use crate::ipc::shm::Ring;
use crate::ipc::spawn::{fresh_identifier, read_loop, ring_path, Incoming, Link, Outgoing};
use lumit_tether::{start, work::Work};
use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Weak};
use std::time::{Duration, Instant};

pub(super) const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const STARTING_AT_MOST: Duration = Duration::from_secs(15);

pub(super) struct Started {
    job: lumit_tether::Job,
    connected: bool,
}

#[derive(Default)]
pub(super) struct Programs {
    running: BTreeMap<u32, Started>,
    one_connected: bool,
}

pub(super) type ProbeJob = Weak<parking_lot::Mutex<Programs>>;

type Jobs = Arc<parking_lot::Mutex<Programs>>;

pub(crate) struct Probe {
    jobs: Jobs,
    answer: mpsc::Receiver<Result<Broker, BrokerError>>,
    began: Instant,
}

impl Probe {
    pub(crate) fn start(config: BrokerConfig) -> Result<Self, BrokerError> {
        let jobs = Jobs::default();
        let probe = Arc::downgrade(&jobs);
        let (tx, answer) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("ofx-describe".to_owned())
            .spawn(move || {
                let _ = tx.send(Broker::describe_for_scan(config, probe));
            })
            .map_err(BrokerError::Spawn)?;
        Ok(Self {
            jobs,
            answer,
            began: Instant::now(),
        })
    }

    pub(crate) fn wait(
        &self,
        deadline: Duration,
        idle: Option<Duration>,
    ) -> Option<Result<Broker, BrokerError>> {
        const LOOK: Duration = Duration::from_millis(250);
        let mut seen = Work::default();
        let mut running = false;
        let mut moved = Instant::now();
        loop {
            let left = deadline.saturating_sub(self.began.elapsed());
            match self.answer.recv_timeout(left.min(LOOK)) {
                Ok(result) => return Some(result),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Some(Err(BrokerError::NoHandshake));
                }
                Err(mpsc::RecvTimeoutError::Timeout) if left.is_zero() => return None,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let Some(idle) = idle else { continue };
            let (now, connected) = self.work();
            let idle = if connected {
                idle
            } else {
                idle.max(STARTING_AT_MOST)
            };
            let moved_on = now.moved_on_from(&seen) || seen.moved_on_from(&now);
            if moved_on || connected != running {
                seen = now;
                running = connected;
                moved = Instant::now();
            } else if moved.elapsed() >= idle {
                return None;
            }
        }
    }

    pub(crate) fn connected(&self) -> bool {
        self.jobs.lock().one_connected
    }

    fn work(&self) -> (Work, bool) {
        let jobs = self.jobs.lock();
        let running = &jobs.running;
        let mut whole = Work::default();
        for started in running.values() {
            whole += started.job.work().unwrap_or_default();
        }
        let connected = !running.is_empty() && running.values().all(|started| started.connected);
        (whole, connected)
    }
}

impl Broker {
    pub fn spawn(config: BrokerConfig) -> Result<Self, BrokerError> {
        let identifier = fresh_identifier()?;
        let mut broker = Self::idle(config, &identifier)?;
        broker.start(&identifier)?;
        Ok(broker)
    }

    fn describe_for_scan(config: BrokerConfig, probe: ProbeJob) -> Result<Self, BrokerError> {
        let identifier = fresh_identifier()?;
        let mut broker = Self::idle(config, &identifier)?;
        broker.probe_job = Some(probe);
        if !broker.start(&identifier)? {
            broker.restart_after_fault()?;
        } else if let Err(error) = broker.describe() {
            if broker.descriptors.is_empty() {
                return Err(error);
            }
        }
        broker.park();
        broker.probe_job = None;
        Ok(broker)
    }

    pub(crate) fn parked(
        config: BrokerConfig,
        descriptors: Arc<[PluginDescriptor]>,
        refused: Vec<String>,
        paths: Vec<Option<GpuApi>>,
    ) -> Result<Self, BrokerError> {
        let mut broker = Self::with_ring(config, Ring::parked()?);
        broker.descriptors = descriptors;
        broker.refused = refused;
        broker.described_with.clone_from(&broker.config.env);
        broker.described_paths.clone_from(&paths);
        broker.note_paths(paths);
        Ok(broker)
    }

    pub(super) fn idle(config: BrokerConfig, identifier: &str) -> Result<Self, BrokerError> {
        let ring = Ring::create(&ring_path(identifier), config.frame.0, config.frame.1)?;

        Ok(Self::with_ring(config, ring))
    }

    fn with_ring(config: BrokerConfig, ring: Ring) -> Self {
        let ring_frame = config.frame;
        Self {
            config,
            ring,
            ring_frame,
            link: None,
            probe_job: None,
            descriptors: Arc::default(),
            paths: Vec::new(),
            described_with: Vec::new(),
            described_paths: Vec::new(),
            asked: false,
            refused: Vec::new(),
            instances: BTreeMap::new(),
            warm: BTreeSet::new(),
            next_instance: 1,
            next_slot: 0,
            strikes: 0,
            lost: false,
            disabled: false,
            shipments: 0,
            restarts: 0,
            notes: Vec::new(),
        }
    }

    pub(super) fn start(&mut self, identifier: &str) -> Result<bool, BrokerError> {
        let name = pipe::pipe_name(identifier);
        let listener = pipe::listen(&name)?;

        // One secret per broker, per start. A restart after a crash mints a
        // new one, so nothing learned about a dead broker is worth anything
        // against its replacement.
        let secret = lumit_peer::Secret::generate().map_err(BrokerError::Peer)?;

        let exe = self.config.exe.clone().unwrap_or_else(broker_exe);
        let mut command = Command::new(exe);
        command
            .arg(&self.config.bundle)
            .arg(&name)
            // A plugin that writes a file without saying where writes it
            // here. The OFX support library logs to `ofxTestLog.txt` that
            // way, and it used to land in Lumit's own install folder.
            .current_dir(std::env::temp_dir())
            // The secret goes down standard input, never on the command line
            // beside the pipe name: `/proc/<pid>/cmdline` is readable by every
            // process on the machine on Linux, and a command line is in every
            // `ps` listing on all of them. Standard input is the child's own.
            .stdin(Stdio::piped())
            // The child's own output is its own: a plugin that prints must not
            // be able to reach the protocol, which is why the protocol is not
            // on standard output in the first place (see `ipc::pipe`).
            .stdout(Stdio::null());
        lumit_tether::prepare(&mut command);
        for (key, value) in &self.config.env {
            command.env(key, value);
        }
        if self
            .probe_job
            .as_ref()
            .is_some_and(|probe| probe.strong_count() == 0)
        {
            return Err(BrokerError::NoHandshake);
        }
        let mut child = command.spawn().map_err(BrokerError::Spawn)?;
        let Some(bound) = lumit_tether::Job::bind(&child, None) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BrokerError::NoHandshake);
        };
        let job = if let Some(probe) = &self.probe_job {
            let Some(slot) = probe.upgrade() else {
                drop(bound);
                let _ = child.kill();
                let _ = child.wait();
                return Err(BrokerError::NoHandshake);
            };
            let started = Started {
                job: bound,
                connected: false,
            };
            slot.lock().running.insert(child.id(), started);
            None
        } else {
            Some(bound)
        };

        // Hand the credential over and close the pipe. Closing matters: the
        // child reads exactly one line and would otherwise wait for an end that
        // never comes if this process died between the two.
        match child.stdin.take() {
            Some(stdin) => secret.hand_over(stdin).map_err(BrokerError::Peer)?,
            None => {
                let _ = child.kill();
                return Err(BrokerError::Peer(lumit_peer::PeerError::Handover(
                    "the broker was spawned without a standard input".into(),
                )));
            }
        }

        let (tx, rx) = mpsc::sync_channel(super::MAX_NOTES);
        std::thread::spawn(move || read_loop(listener, &tx));

        let connected = match start::first_word(&mut child, &rx, start::PATIENCE) {
            Some(Incoming::Connected(sender)) => Outgoing::over(sender).ok(),
            _ => None,
        };
        let Some(sender) = connected else {
            self.end_probe_job(child.id());
            drop(job);
            let _ = child.kill();
            let _ = child.wait();
            return Err(BrokerError::NoHandshake);
        };
        if let Some(slot) = self.probe_job.as_ref().and_then(Weak::upgrade) {
            let mut programs = slot.lock();
            programs.one_connected = true;
            if let Some(started) = programs.running.get_mut(&child.id()) {
                started.connected = true;
            }
        }
        self.link = Some(Link {
            child,
            job,
            sender,
            incoming: rx,
        });

        // Whoever connected says a nonce first. That much anybody can do; it
        // proves nothing and reveals nothing.
        let theirs = match self.wait_for(HANDSHAKE_TIMEOUT) {
            Ok(BrokerMessage::Ready { nonce }) => nonce,
            Ok(_) => {
                self.kill();
                return Err(BrokerError::Unexpected("something other than a nonce"));
            }
            Err(_) => {
                self.kill();
                return Err(BrokerError::NoHandshake);
            }
        };

        // The host answers it — which is how a genuine broker knows it is
        // talking to Lumit — and sets its own for the broker to answer.
        let ours = lumit_peer::Nonce::generate().map_err(BrokerError::Peer)?;
        self.send(&HostMessage::Challenge {
            nonce: ours,
            proof: lumit_peer::Proof::host(&secret, theirs),
        })?;

        match self.wait_for(HANDSHAKE_TIMEOUT) {
            Ok(BrokerMessage::Hello { version, proof }) => {
                // Who, before what: a peer that cannot prove who it is has no
                // version worth hearing, and answering a mismatch first would
                // tell an impostor which build it is up against.
                if !proof.matches(&lumit_peer::Proof::broker(&secret, ours)) {
                    self.kill();
                    return Err(BrokerError::Peer(lumit_peer::PeerError::NotAuthenticated));
                }
                if version != PROTOCOL_VERSION {
                    self.kill();
                    return Err(BrokerError::ProtocolMismatch {
                        theirs: version,
                        ours: PROTOCOL_VERSION,
                    });
                }
            }
            Ok(_) => {
                self.kill();
                return Err(BrokerError::Unexpected("something other than hello"));
            }
            Err(_) => {
                self.kill();
                return Err(BrokerError::NoHandshake);
            }
        }

        let spec = self.ring.spec().clone();
        self.send(&HostMessage::Open { ring: spec })?;
        // And once the broker has it mapped, the ring's name comes out of the
        // directory: on Unix a mapping outlives the name, so from here the file
        // is reachable only by the two processes holding it and the kernel
        // reclaims it when the last of them goes — a crash included.
        Ok(self.ring_is_shared())
    }

    fn end_probe_job(&self, process: u32) {
        if let Some(slot) = self.probe_job.as_ref().and_then(Weak::upgrade) {
            let job = slot.lock().running.remove(&process);
            drop(job);
        }
    }

    pub(super) fn end(&mut self, grace: Duration) {
        if let Some(mut link) = self.link.take() {
            if !grace.is_zero() {
                let _ = pipe::send(&mut link.sender, &HostMessage::Shutdown);
            }
            let deadline = Instant::now() + grace;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero()
                    || matches!(
                        link.incoming.recv_timeout(left),
                        Ok(Incoming::Gone) | Err(_)
                    )
                {
                    break;
                }
            }
            self.end_probe_job(link.child.id());
            drop(link.job);
            let _ = link.child.kill();
            let _ = link.child.wait();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn answers_late(connected: bool) -> bool {
        let mut command = Command::new(if cfg!(windows) { "findstr" } else { "cat" });
        if cfg!(windows) {
            command.arg("x");
        }
        lumit_tether::prepare(&mut command);
        command.stdin(Stdio::piped()).stdout(Stdio::null());
        let mut child = command.spawn().unwrap();
        let job = lumit_tether::Job::bind(&child, None).unwrap();
        let (tx, answer) = mpsc::sync_channel(1);
        let probe = Probe {
            jobs: Jobs::default(),
            answer,
            began: Instant::now(),
        };
        let started = Started { job, connected };
        probe.jobs.lock().running.insert(child.id(), started);
        let late = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(3000));
            let _ = tx.send(Err(BrokerError::NoHandshake));
        });
        let idle = Some(Duration::from_millis(200));
        let answered = probe.wait(Duration::from_secs(60), idle).is_some();
        drop(probe);
        let _ = child.kill();
        child.wait().unwrap();
        late.join().unwrap();
        answered
    }

    #[test]
    fn a_program_still_starting_is_waited_for_longer_than_a_silent_plugin() {
        assert!(answers_late(false));
        assert!(!answers_late(true));
    }
}
