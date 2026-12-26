//! The supervisor: spawning a broker, watching it, and outliving it.
//!
//! # In plain terms
//!
//! This is the half of out-of-process hosting that stays in Lumit. It starts a
//! second program, hands it a `.clap` file and a pipe, and from then on talks to
//! the plugin only through that pipe. It never calls the plugin. That is the
//! whole promise of docs/12 §1: a plugin cannot take Lumit down, because a
//! plugin is not in Lumit.
//!
//! Four things it does that are worth reading before changing anything here.
//!
//! **One broker per module.** A `.clap` file holding forty effects gets one
//! process, not forty. The cost of that is recorded and deliberate: the
//! three strikes below are struck against the *module*, so a plugin that dies
//! three times takes its file-mates with it. A vendor that ships one crashing
//! effect beside thirty good ones is a quirks-table entry away from its own
//! file, not a redesign.
//!
//! **A block's deadline is the caller's, not the table's.** The OFX host gives a
//! render ten seconds because a frame can honestly take ten seconds. A block of
//! sound cannot: it is eleven milliseconds long, and the only deadline that
//! means anything is *how much lookahead the chain worker has left*
//! (docs/impl/audio-plugins.md §3). The caller passes that margin in; the
//! quirks table only puts a floor under it. Control actions — describe, create,
//! save — keep the two seconds, because those happen when nothing is playing.
//!
//! A late block is sent dry while the broker finishes the in-flight request.
//! The next request drains that reply before reusing the shared slots. A crash
//! or a block still pending at the control deadline puts the broker through
//! the restart path. Three consecutive failures disable the module for the
//! session and subsequent blocks pass through dry. A successful response
//! clears the failure count.
//!
//! **A restart is a replay, not a recovery.** The broker keeps nothing worth
//! keeping: the host owns every parameter value and the last state blob, so a
//! new broker is told to describe the module again and to make each instance
//! again with what it should have. The block the old one died in the middle of
//! does not come back at all — it comes back *failed*, and the chain worker
//! ships that block dry with a ramp either side of the splice, which is the
//! whole of what a dying plugin costs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use interprocess::local_socket::traits::Stream as _;
use interprocess::local_socket::{Listener, SendHalf};
use thiserror::Error;

use crate::describe::{PluginDescriptor, Refusal, ScanReport};
use crate::ipc::handles::{Handle, KIND_INSTANCE};
use crate::ipc::pipe::{self, PipeError};
use crate::ipc::proto::{Bring, BrokerMessage, HostMessage, InstanceId, Slot, PROTOCOL_VERSION};
use crate::ipc::ring::{Ring, RingError};
use crate::process::ParamEvent;
use crate::quirks::Quirks;
use crate::transport::Transport;

pub const STRIKES_BEFORE_DISABLED: u32 = 3;

const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// How long the host waits for a freshly spawned broker to connect and say
/// hello. Separate from the action deadlines: this one is about a program
/// starting, not about a plugin thinking.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) const OPEN_PATIENCE: Duration = Duration::from_secs(30);

/// How long a describe may take: the scan's own patience, or a quirks-table
/// control deadline set longer than it.
///
/// Describe is filed with the control actions, but the first one is not a
/// plugin thinking — it is the broker **opening the module from disk** and
/// asking every plugin in it what it is, on a process that has only just said
/// hello. Under the two-second control deadline that is a cold cdylib load
/// plus a virus scan plus whatever else the machine is doing, and on the
/// Windows CI runner it was missed once in seven runs with the test module
/// alone. Nothing on the audio path waits on describe, and a plugin the scan
/// waited for has to be waited for again when it opens.
pub(crate) fn describe_deadline(quirks: &crate::quirks::Quirks) -> Duration {
    OPEN_PATIENCE.max(quirks.control_timeout)
}

pub const BROKER_EXE_ENV: &str = "LUMIT_APLUG_BROKER";

/// The plugins the user has switched off, shared with whoever edits the list.
///
/// One list, read in two places for one reason each: **before describe**, so a
/// switched-off plugin is never created and its code never runs, and **at the
/// top of every block batch**, so a switch flicked mid-session is honoured on
/// the next batch rather than at the next restart. The owner of the
/// list is whoever reads `lumit_project::plugins::PluginPrefs`; this crate only reads
/// what it is handed, which is what keeps the plugin host free of a dependency
/// on the project format.
pub type DisableList = Arc<Mutex<BTreeSet<String>>>;

#[must_use]
pub fn nothing_disabled() -> DisableList {
    Arc::new(Mutex::new(BTreeSet::new()))
}

/// **This session's** switched-off list, which is the one a live instance
/// reads.
///
/// A scan is handed its list by the caller, because a scan is a thing somebody
/// asks for with options in hand. A *block* is not: the chain opens a plugin
/// deep inside a mix, with nobody around to pass preferences down, so the
/// process keeps one list and the composition root writes the user's answer
/// into it ([`set_disabled`]) as it does for the OFX host.
static SESSION_DISABLED: std::sync::OnceLock<DisableList> = std::sync::OnceLock::new();

#[must_use]
pub fn session_disabled() -> DisableList {
    Arc::clone(SESSION_DISABLED.get_or_init(nothing_disabled))
}

/// Replace the session's switched-off list with `identifiers` — what the
/// composition root calls once the preferences are read, and again whenever the
/// user flicks a switch. A plugin already open keeps playing until the next
/// batch, which is where the broker reads the list.
pub fn set_disabled(identifiers: &BTreeSet<String>) {
    if let Ok(mut list) = session_disabled().lock() {
        list.clone_from(identifiers);
    }
}

pub fn set_enabled(identifier: &str, enabled: bool) {
    if let Ok(mut list) = session_disabled().lock() {
        if enabled {
            list.remove(identifier);
        } else {
            list.insert(identifier.to_owned());
        }
    }
}

type BrokerKey = (PathBuf, Option<(u64, u64)>);
type ModuleBrokers = BTreeMap<BrokerKey, Arc<crate::exclusive::Exclusive<Broker>>>;
static LIVE: Mutex<ModuleBrokers> = Mutex::new(BTreeMap::new());
static RENDER: Mutex<ModuleBrokers> = Mutex::new(BTreeMap::new());

pub fn module_broker(
    module: &std::path::Path,
) -> Result<Arc<crate::exclusive::Exclusive<Broker>>, BrokerError> {
    cached_broker(module, &LIVE)
}

pub(crate) fn render_broker(
    module: &std::path::Path,
) -> Result<Arc<crate::exclusive::Exclusive<Broker>>, BrokerError> {
    cached_broker(module, &RENDER)
}

pub(crate) fn retain_modules(
    keep: &std::collections::BTreeSet<BrokerKey>,
) -> Vec<Arc<crate::exclusive::Exclusive<Broker>>> {
    let mut retire = Vec::new();
    for table in [&LIVE, &RENDER] {
        let mut table = table.lock().unwrap_or_else(PoisonError::into_inner);
        for (key, broker) in std::mem::take(&mut *table) {
            if keep.contains(&key) {
                table.insert(key, broker);
            } else {
                retire.push(broker);
            }
        }
    }
    retire
}

fn cached_broker(
    module: &std::path::Path,
    table: &Mutex<ModuleBrokers>,
) -> Result<Arc<crate::exclusive::Exclusive<Broker>>, BrokerError> {
    let key = (module.to_path_buf(), crate::discover::stamp_of(module));
    if let Some(existing) = table
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
        .cloned()
    {
        return Ok(existing);
    }
    let mut config = BrokerConfig::new(module);
    config.disabled = session_disabled();
    let broker = Arc::new(crate::exclusive::Exclusive::new(Broker::spawn(config)?));
    let active = table
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(key)
        .or_insert_with(|| Arc::clone(&broker))
        .clone();
    Ok(active)
}

#[must_use]
pub fn broker_exe_name() -> &'static str {
    if cfg!(windows) {
        "lumit-aplug-broker.exe"
    } else {
        "lumit-aplug-broker"
    }
}

#[must_use]
pub fn broker_exe() -> PathBuf {
    if let Some(override_path) = std::env::var_os(BROKER_EXE_ENV) {
        return PathBuf::from(override_path);
    }
    let name = broker_exe_name();
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

#[derive(Debug, Error)]
pub enum BrokerError {
    #[error("the plugin broker would not start: {0}")]
    Spawn(std::io::Error),
    #[error(transparent)]
    Pipe(#[from] PipeError),
    #[error(transparent)]
    Ring(#[from] RingError),
    #[error("the plugin broker did not answer when it started")]
    NoHandshake,
    #[error("the plugin broker speaks protocol {theirs}, this host speaks {ours}")]
    ProtocolMismatch { theirs: u32, ours: u32 },
    #[error("the plugin is disabled for this session")]
    Disabled,
    #[error("the plugin broker answered {0} out of turn")]
    Unexpected(&'static str),
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Peer(lumit_peer::PeerError),
    #[error("this session has made every instance a handle can name")]
    NoMoreHandles,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Fault {
    Timeout,
    Gone,
    Refused(String),
}

impl Fault {
    fn sentence(&self) -> String {
        match self {
            Self::Timeout => "the plugin missed its deadline".to_owned(),
            Self::Gone => "the plugin stopped".to_owned(),
            Self::Refused(why) => why.clone(),
        }
    }
}

pub struct BrokerConfig {
    pub module: PathBuf,
    pub quirks: Quirks,
    pub exe: Option<PathBuf>,
    /// Extra environment for the child. Lumit sets none of its own; the tests
    /// use it to tell a plugin to misbehave on purpose, which is the only way
    /// to reach a plugin that is not in the test's own process.
    pub env: Vec<(String, String)>,
    pub disabled: DisableList,
    pub patience: Duration,
}

impl BrokerConfig {
    #[must_use]
    pub fn new(module: impl Into<PathBuf>) -> Self {
        Self {
            module: module.into(),
            quirks: Quirks::default(),
            exe: None,
            env: Vec::new(),
            disabled: nothing_disabled(),
            patience: lumit_tether::start::PATIENCE,
        }
    }
}

pub struct Created {
    pub instance: InstanceId,
    pub latency: u32,
    pub warning: Option<String>,
}

mod editors;

struct Link {
    editors: editors::Replies,
    next_request: u64,
    child: Child,
    job: lumit_tether::Job,
    sender: SendHalf,
    incoming: Receiver<Incoming>,
}

enum Incoming {
    Connected(SendHalf),
    Message(Box<BrokerMessage>),
    Gone,
}

pub struct Broker {
    config: BrokerConfig,
    ring: Ring,
    link: Option<Link>,
    report: ScanReport,
    instances: BTreeMap<InstanceId, Bring>,
    restart_requested: std::collections::BTreeSet<InstanceId>,
    next_index: u32,
    next_slot: Slot,
    strikes: u32,
    disabled: bool,
    restarts: usize,
    late_audio: Option<Instant>,
}

impl Broker {
    pub fn spawn(config: BrokerConfig) -> Result<Self, BrokerError> {
        let identifier = next_identifier()?;
        let mut ring_path = std::env::temp_dir();
        ring_path.push(format!("lumit-aplug-{identifier}.ring"));
        let ring = Ring::create(&ring_path)?;

        let mut broker = Self {
            config,
            ring,
            link: None,
            report: ScanReport::default(),
            instances: BTreeMap::new(),
            restart_requested: Default::default(),
            next_index: 0,
            next_slot: 0,
            strikes: 0,
            disabled: false,
            restarts: 0,
            late_audio: None,
        };
        broker.start(&identifier)?;
        Ok(broker)
    }

    fn start(&mut self, identifier: &str) -> Result<(), BrokerError> {
        let name = pipe::pipe_name(identifier);
        let listener = pipe::listen(&name)?;

        // One secret per broker, per start. A restart after a crash mints a new
        // one, so nothing learned about a dead broker is worth anything against
        // its replacement.
        let secret = lumit_peer::Secret::generate().map_err(BrokerError::Peer)?;

        let exe = self.config.exe.clone().unwrap_or_else(broker_exe);
        let mut command = Command::new(exe);
        command
            .arg(&self.config.module)
            .arg(&name)
            // A plugin that writes a file without saying where writes it
            // here, not in Lumit's own install folder.
            .current_dir(std::env::temp_dir())
            // The secret goes down standard input, never on the command line
            // beside the pipe name: `/proc/<pid>/cmdline` is readable by every
            // process on the machine on Linux, and a command line is in every
            // `ps` listing on all of them.
            .stdin(Stdio::piped())
            // The child's own output is its own: a plugin that prints must not
            // be able to reach the protocol, which is why the protocol is not
            // on standard output in the first place (see `ipc::pipe`).
            .stdout(Stdio::null());
        lumit_tether::prepare(&mut command);
        for (key, value) in &self.config.env {
            command.env(key, value);
        }
        let mut child = command.spawn().map_err(BrokerError::Spawn)?;
        let Some(job) = lumit_tether::Job::bind(&child, None) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BrokerError::NoHandshake);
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

        let (tx, rx) = mpsc::sync_channel(1);
        let editors = editors::Replies::default();
        let replies = editors.clone();
        std::thread::spawn(move || {
            read_loop(listener, &tx, &replies);
            replies.disconnected();
        });

        let patience = self.config.patience;
        let sender = match lumit_tether::start::first_word(&mut child, &rx, patience) {
            Some(Incoming::Connected(sender)) => sender,
            _ => {
                drop(job);
                let _ = child.kill();
                let _ = child.wait();
                return Err(BrokerError::NoHandshake);
            }
        };
        self.link = Some(Link {
            child,
            job,
            sender,
            incoming: rx,
            editors,
            next_request: 0,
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
        // directory. Losing the acknowledgement costs the tidying, not the ring.
        if let Ok(BrokerMessage::RingOpened) = self.wait_for(HANDSHAKE_TIMEOUT) {
            self.ring.unlink_now_it_is_shared();
        }
        Ok(())
    }

    fn disabled_now(&self) -> BTreeSet<String> {
        self.config
            .disabled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether one plugin is switched off right now. Read at the top of a block
    /// batch, never per block.
    #[must_use]
    pub fn is_switched_off(&self, plugin_id: &str) -> bool {
        self.config
            .disabled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(plugin_id)
    }

    /// Ask the module what is in it, and remember the answer.
    ///
    /// The module is opened **inside the broker**: a `clap_entry.init` is
    /// already third-party code running, so it runs where a crash costs a
    /// process rather than a session (docs/impl/audio-plugins.md §5).
    ///
    /// # Errors
    ///
    /// [`BrokerError`].
    pub fn describe(&mut self) -> Result<&[PluginDescriptor], BrokerError> {
        let disabled = self.disabled_now().into_iter().collect();
        let deadline = describe_deadline(&self.config.quirks);
        match self.action(&HostMessage::Describe { disabled }, deadline) {
            Ok(BrokerMessage::Described(report)) => {
                self.report = report;
                Ok(&self.report.described)
            }
            Ok(_) => Err(BrokerError::Unexpected(
                "something other than a description",
            )),
            Err(fault) => Err(self.fault_error(&fault)),
        }
    }

    pub(crate) fn into_report(mut self) -> ScanReport {
        std::mem::take(&mut self.report)
    }

    pub(crate) fn describe_within(
        &mut self,
        patience: Duration,
    ) -> Option<Result<(), BrokerError>> {
        let disabled = self.disabled_now().into_iter().collect();
        Some(
            match self.exchange(&HostMessage::Describe { disabled }, patience) {
                Ok(BrokerMessage::Described(report)) => {
                    self.report = report;
                    Ok(())
                }
                Ok(BrokerMessage::Failed { action, message }) => {
                    Err(BrokerError::Refused(format!("{action}: {message}")))
                }
                Ok(_) => Err(BrokerError::Unexpected(
                    "something other than a description",
                )),
                Err(Fault::Timeout) => {
                    self.kill();
                    return None;
                }
                Err(fault) => Err(self.fault_error(&fault)),
            },
        )
    }

    #[must_use]
    pub fn descriptors(&self) -> &[PluginDescriptor] {
        &self.report.described
    }

    #[must_use]
    pub fn rejected(&self) -> &[Refusal] {
        &self.report.rejected
    }

    pub fn create_instance(&mut self, bring: Bring) -> Result<Created, BrokerError> {
        if self.is_switched_off(&bring.plugin_id) {
            return Err(BrokerError::Disabled);
        }
        let handle =
            Handle::encode(KIND_INSTANCE, self.next_index).ok_or(BrokerError::NoMoreHandles)?;
        self.next_index = self.next_index.saturating_add(1);
        let instance = handle.bits();
        let record = bring.clone();
        let message = HostMessage::CreateInstance { instance, bring };
        let load = describe_deadline(&self.config.quirks);
        match self.action(&message, load) {
            Ok(BrokerMessage::Created { latency, warning }) => {
                self.instances.insert(instance, record);
                Ok(Created {
                    instance,
                    latency,
                    warning,
                })
            }
            Ok(_) => Err(BrokerError::Unexpected("something other than an instance")),
            Err(fault) => Err(self.fault_error(&fault)),
        }
    }

    /// One block of sound, in and out.
    ///
    /// `margin` is how much lookahead the caller has left; the deadline is that,
    /// floored at one block period by the quirks table. A block that does not
    /// come back — the plugin crashed, hung, refused, or has been put away — is
    /// an `Err` carrying the sentence, and the caller ships the block **dry**.
    /// It is never a stopped mix.
    ///
    /// # Errors
    ///
    /// The sentence to badge the layer with.
    pub fn process(
        &mut self,
        instance: InstanceId,
        input: &[f32],
        output: &mut [f32],
        events: &[ParamEvent],
        at: Transport,
        margin: Duration,
    ) -> Result<(), String> {
        self.process_routed(instance, input, None, output, events, at, margin)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process_routed(
        &mut self,
        instance: InstanceId,
        input: &[f32],
        sidechain: Option<&[f32]>,
        output: &mut [f32],
        events: &[ParamEvent],
        at: Transport,
        margin: Duration,
    ) -> Result<(), String> {
        if self.disabled {
            return Err("the plugin is disabled for this session".to_owned());
        }
        if !self.instances.contains_key(&instance) {
            return Err("no such plugin instance".to_owned());
        }

        let deadline = self.config.quirks.block_deadline(margin);
        let started = Instant::now();
        self.finish_late_audio(deadline)
            .map_err(|fault| fault.sentence())?;
        let in_slot = self.take_slot();
        let out_slot = self.take_slot();
        if let Err(error) = self.ring.write_block(in_slot, input) {
            return Err(error.to_string());
        }
        let sidechain = if let Some(samples) = sidechain {
            let slot = self.take_slot();
            self.ring
                .write_block(slot, samples)
                .map_err(|error| error.to_string())?;
            Some(slot)
        } else {
            None
        };

        let message = HostMessage::Process {
            instance,
            input: in_slot,
            sidechain,
            output: out_slot,
            events: events.to_vec(),
            at,
        };
        let reply = self.exchange(&message, deadline.saturating_sub(started.elapsed()));
        if matches!(reply, Err(Fault::Timeout)) {
            self.late_audio = Some(started);
            return Err(Fault::Timeout.sentence());
        }
        match self.complete(reply) {
            Ok(BrokerMessage::Processed { slot, restart }) => {
                if restart {
                    self.restart_requested.insert(instance);
                } else {
                    self.restart_requested.remove(&instance);
                }
                self.ring
                    .read_block(slot, output)
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            }
            Ok(_) => Err("the broker answered out of turn".to_owned()),
            Err(fault) => Err(fault.sentence()),
        }
    }

    #[must_use]
    pub fn wants_restart(&self, instance: InstanceId) -> bool {
        self.restart_requested.contains(&instance)
    }

    pub fn save(&mut self, instance: InstanceId) -> Result<Vec<u8>, BrokerError> {
        let control = self.config.quirks.control_timeout;
        match self.action(&HostMessage::Save { instance }, control) {
            Ok(BrokerMessage::Saved { bytes }) => {
                // The record keeps the newest blob, so a restart replays the
                // plugin's memory of itself as of the last save rather than as
                // of the day the project was opened.
                if let Some(record) = self.instances.get_mut(&instance) {
                    record.state = Some(bytes.clone());
                }
                Ok(bytes)
            }
            Ok(_) => Err(BrokerError::Unexpected("something other than a state blob")),
            Err(fault) => Err(self.fault_error(&fault)),
        }
    }

    pub fn destroy(&mut self, instance: InstanceId) {
        self.restart_requested.remove(&instance);
        if self.instances.remove(&instance).is_none() {
            return;
        }
        let control = self.config.quirks.control_timeout;
        let _ = self.action(&HostMessage::Destroy { instance }, control);
    }

    #[must_use]
    pub const fn is_disabled(&self) -> bool {
        self.disabled
    }

    #[must_use]
    pub const fn strikes(&self) -> u32 {
        self.strikes
    }

    #[must_use]
    pub const fn restarts(&self) -> usize {
        self.restarts
    }

    /// A failure the caller of a control action sees: the plugin being put away
    /// outranks whatever the last fault was.
    fn fault_error(&self, fault: &Fault) -> BrokerError {
        if self.disabled {
            BrokerError::Disabled
        } else {
            match fault {
                Fault::Timeout => BrokerError::Unexpected("nothing, before the deadline"),
                Fault::Gone => BrokerError::NoHandshake,
                Fault::Refused(why) => BrokerError::Refused(why.clone()),
            }
        }
    }

    /// One action, with its deadline and its consequences: a failure is a
    /// strike, and a strike is either a restart or the end of the plugin.
    fn action(
        &mut self,
        message: &HostMessage,
        deadline: Duration,
    ) -> Result<BrokerMessage, Fault> {
        if self.disabled {
            return Err(Fault::Refused(
                "the plugin is disabled for this session".to_owned(),
            ));
        }
        let started = Instant::now();
        self.finish_late_audio(deadline)?;
        let reply = self.exchange(message, deadline.saturating_sub(started.elapsed()));
        self.complete(reply)
    }

    fn finish_late_audio(&mut self, wait: Duration) -> Result<(), Fault> {
        let Some(started) = self.late_audio else {
            return Ok(());
        };
        let watchdog = self.config.quirks.control_timeout;
        let result = self.wait_for(wait.min(watchdog.saturating_sub(started.elapsed())));
        if matches!(result, Err(Fault::Timeout)) && started.elapsed() < watchdog {
            return Err(Fault::Timeout);
        }
        self.late_audio = None;
        self.complete(result).map(|_| ())
    }

    fn complete(&mut self, result: Result<BrokerMessage, Fault>) -> Result<BrokerMessage, Fault> {
        match result {
            Ok(BrokerMessage::Failed { action, message }) => {
                // A plugin that answers "no" is not a plugin that has gone
                // wrong: the block is lost, the process is fine, and the next
                // one may well work. It still counts as a strike, because three
                // refusals in a row is a plugin that cannot do its job.
                self.strike(false);
                Err(Fault::Refused(format!("{action}: {message}")))
            }
            Ok(reply) => {
                self.strikes = 0;
                Ok(reply)
            }
            Err(fault) => {
                self.strike(true);
                Err(fault)
            }
        }
    }

    fn exchange(
        &mut self,
        message: &HostMessage,
        deadline: Duration,
    ) -> Result<BrokerMessage, Fault> {
        let expiry = Instant::now() + deadline;
        self.send(message).map_err(|_| Fault::Gone)?;
        let left = expiry.saturating_duration_since(Instant::now());
        self.wait_for(left)
    }

    fn send(&mut self, message: &HostMessage) -> Result<(), BrokerError> {
        let link = self.link.as_mut().ok_or(BrokerError::NoHandshake)?;
        pipe::send(&mut link.sender, message)?;
        Ok(())
    }

    fn wait_for(&mut self, left: Duration) -> Result<BrokerMessage, Fault> {
        let Some(link) = self.link.as_ref() else {
            return Err(Fault::Gone);
        };
        match link.incoming.recv_timeout(left) {
            Ok(Incoming::Message(message)) => Ok(*message),
            Ok(Incoming::Connected(_)) => Err(Fault::Gone),
            Ok(Incoming::Gone) | Err(RecvTimeoutError::Disconnected) => Err(Fault::Gone),
            Err(RecvTimeoutError::Timeout) => Err(Fault::Timeout),
        }
    }

    /// The next slot, round-robin. A slot is not reused until every other slot
    /// has been, which is what keeps the one being written away from the one
    /// being read.
    fn take_slot(&mut self) -> Slot {
        let slot = self.next_slot;
        self.next_slot = (self.next_slot + 1) % self.ring.slots().max(1);
        slot
    }

    fn strike(&mut self, process_is_suspect: bool) {
        self.strikes = self.strikes.saturating_add(1);
        if self.strikes >= STRIKES_BEFORE_DISABLED {
            self.disabled = true;
            self.kill();
            return;
        }
        if process_is_suspect {
            let _ = self.restart();
        }
    }

    fn restart(&mut self) -> Result<(), BrokerError> {
        self.kill();
        self.restarts = self.restarts.saturating_add(1);
        // A fresh ring, not the old one: the old ring's *name* is gone, because
        // it is unlinked as soon as the broker that died had it mapped, and a
        // replacement has no name to open. Which is the answer this function
        // gives to everything else too — a restart is a replay, and the broker
        // keeps nothing worth keeping.
        let identifier = next_identifier()?;
        let mut ring_path = std::env::temp_dir();
        ring_path.push(format!("lumit-aplug-{identifier}.ring"));
        self.ring = Ring::create(&ring_path)?;
        self.next_slot = 0;
        self.start(&identifier)?;

        let disabled = self.disabled_now();
        self.report
            .described
            .retain(|plugin| !disabled.contains(&plugin.id));
        let records: Vec<(InstanceId, Bring)> = self
            .instances
            .iter()
            .filter(|(_, record)| !disabled.contains(&record.plugin_id))
            .map(|(id, record)| (*id, record.clone()))
            .collect();
        let control = describe_deadline(&self.config.quirks);
        for (instance, record) in records {
            let made = self.exchange(
                &HostMessage::CreateInstance {
                    instance,
                    bring: record,
                },
                control,
            );
            if made.is_err() {
                self.kill();
                return Err(BrokerError::Unexpected("no instance on restart"));
            }
        }
        Ok(())
    }

    fn kill(&mut self) {
        self.end(Duration::ZERO);
    }

    fn end(&mut self, grace: Duration) {
        self.late_audio = None;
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
            drop(link.job);
            let _ = link.child.kill();
            let _ = link.child.wait();
        }
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.end(SHUTDOWN_GRACE);
    }
}

/// A name no other broker on this machine uses, and none of them can work out
/// in advance.
///
/// This used to be the host's process id and a counter. Unique is all a name
/// needs to be to keep two brokers apart; unguessable is what it also needs to
/// be when something else could connect to the endpoint instead of the broker,
/// and the programs best placed to guess are the other brokers, each running a
/// third party's compiled code. There is no fallback to a counter: a guessable
/// name is the thing being fixed.
fn next_identifier() -> Result<String, BrokerError> {
    Ok(lumit_peer::Token::generate()
        .map_err(BrokerError::Peer)?
        .as_name())
}

/// The reading thread: accept the one connection, hand the writing half back,
/// then read until the pipe closes.
///
fn read_loop(listener: Listener, tx: &mpsc::SyncSender<Incoming>, replies: &editors::Replies) {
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
            Ok(BrokerMessage::EditorReady { instance }) => replies.ready(instance),
            Ok(BrokerMessage::Editor { request, result }) => replies.complete(request, result),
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
    use super::{describe_deadline, OPEN_PATIENCE};
    use crate::quirks::Quirks;

    #[test]
    fn describe_takes_the_handshake_ceiling_by_default() {
        let quirks = Quirks::default();
        assert!(quirks.control_timeout < OPEN_PATIENCE);
        assert_eq!(describe_deadline(&quirks), OPEN_PATIENCE);
    }
}
