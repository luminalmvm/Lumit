use crate::{bulk::Held, link::Look, weigh, Person, Presence, Refusal, ShareError};
use lumit_core::model::{Composition, Document, MediaRef};
use lumit_core::ops::Op;
use lumit_core::preset::{self, EffectPreset};
use parking_lot::Mutex;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use snow::StatelessTransportState;
use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread;
use web_time::{Duration, Instant};

/// Raised whenever a message changes shape.
pub(crate) const PROTOCOL: u32 = 6;

const PACK_FROM: usize = 4 << 10;

const PACKED: u8 = 0;

const TOO_LARGE_TO_SEND: [u8; 5] = [PACKED, 0xff, 0xff, 0xff, 0xff];

/// Noise with no long-term keys, both ends proving they hold the invite's
/// secret before anything else is said.
const PATTERN: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";

/// The most one Noise message carries once its tag is taken off.
const CHUNK: usize = 65535 - 16;

/// The longest message that can carry a document. What `lumit-project` reads
/// from a file.
pub(crate) const DOCUMENT_LIMIT: u32 = 512 << 20;

/// The longest message a host reads from a guest, which is one edit.
pub(crate) const EDIT_LIMIT: u32 = 64 << 20;

/// The longest thing a host takes from a guest that is not an edit. Those are
/// passed on to other people, and a queue of them is counted in messages, so
/// each has to be small.
pub(crate) const NOTE_LIMIT: usize = 4 << 20;

pub(crate) const GREETING: Duration = Duration::from_secs(10);

/// How long a quiet connection is believed. Three missed pings.
pub(crate) const QUIET: Duration = Duration::from_secs(20);

const PING: Duration = Duration::from_secs(5);

const TICK: Duration = Duration::from_millis(50);

/// How many messages wait for one connection. A host drops a guest that falls
/// this far behind, and a guest that cannot queue an edit reconnects.
pub(crate) const OUTBOX: usize = 1024;

pub(crate) const OUTBOX_BYTES: usize = 128 << 20;

const LONG: usize = 512 << 10;

const NOTE_MAY_TAKE: u64 = 64 << 20;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Message {
    Hello {
        protocol: u32,
        version: String,
        schema: String,
        name: String,
        /// A number this guest made up, the same each time it comes back,
        /// which is how the host knows its edits from before. 0 for none.
        #[serde(default)]
        token: u64,
    },
    /// A guest's first words on its second connection, the one footage
    /// crosses on. `token` is the one it said hello with, which is how the
    /// host knows whose it is.
    Bulk {
        protocol: u32,
        token: u64,
    },
    Refused(Refusal),
    /// The host's answer: who the guest is, the document, and who is here.
    /// `heard` is the last edit the host had from this guest before, or 0.
    /// The document holds every one up to it but those in `refused`.
    Welcome {
        you: u32,
        heard: u64,
        #[serde(default)]
        refused: Vec<u64>,
        document: Box<Document>,
        people: Vec<Person>,
    },
    /// An edit a guest made, and what it replaced there, which the host lands
    /// it with. The host answers with `Accepted`, `Applied` or `Rejected`
    /// quoting `id`.
    Submit {
        id: u64,
        op: Op,
        was: Box<Op>,
    },
    /// An edit the host applied, sent in the order it applied them. `peer`
    /// made it and `id` is that peer's own number for it. Its author is sent
    /// it only when it went in differently from how they sent it.
    Applied {
        peer: u32,
        id: u64,
        op: Op,
    },
    Accepted {
        id: u64,
    },
    Rejected {
        id: u64,
    },
    People(Vec<Person>),
    Presence {
        peer: u32,
        presence: Presence,
    },
    Ping,
    Closed,
    Removed,
    /// The host has replaced the invite, having taken someone out. A guest
    /// finds its host by these from now on: the key the channel opens with,
    /// and the link's own secret, which names the room at a relay.
    Invite {
        key: [u8; 32],
        link: [u8; 32],
    },
    /// Which footage `peer` has the original of. A guest says its own and
    /// the host tells everyone each person's.
    Holds {
        peer: u32,
        items: Vec<Held>,
    },
    /// Something one person's Lumit says to another's that is not an edit,
    /// such as asking it to export. A guest names who it is `to` and the
    /// host passes it on saying who it is `from`. Nothing here reads `body`.
    Note {
        to: u32,
        from: u32,
        body: Value,
    },
}

/// File name to this machine's path for it, for every file an effect on this
/// machine names, by the effect's id too. An effect's file, such as a LUT,
/// crosses as its name only, and each machine puts its own path back.
///
/// Bounded by the files the project's effects name, and dropped when sharing
/// stops.
pub(crate) type Names = Mutex<Named>;

#[derive(Default)]
pub(crate) struct Named {
    here: HashMap<String, String>,
    missed: HashMap<String, Instant>,
}

const LOOK_AGAIN: Duration = Duration::from_secs(5);

const MOST_MISSED: usize = 1024;

const LONGEST_NAME: usize = 1024;

const LONGEST_PATH: usize = 32 << 10;

const PATHS_MAY_TAKE: usize = 64 << 20;

pub(crate) fn file_name(path: &str) -> &str {
    let name = path.rsplit(['/', '\\', ':']).next();
    name.filter(|name| !matches!(*name, "." | ".."))
        .unwrap_or_default()
}

fn name_only(path: Option<&mut Value>) {
    if let Some(Value::String(path)) = path {
        *path = file_name(path).to_owned();
    }
}

/// Take everything machine-specific out of a message on its way out, and
/// everything a peer has no business choosing out of one on its way in.
///
/// Done on the JSON, so it holds for every op and every part of the document
/// without a list of them:
/// - no path on the sender's disk crosses. A media reference keeps its file
///   name and fingerprint, which is what the other end finds its copy by.
/// - an effect's file or a template's data keeps its name. The receiver puts
///   back its own path for an effect's, or else the path of one of that name in
///   `root`, where it keeps the project's footage. `local::place` does a template's.
/// - the cache folder is each machine's own. An edit to it becomes an empty
///   batch, which keeps its place in the order and changes nothing.
fn scrub(value: &mut Value, names: &Names, looking: &mut Option<Looking>, effect: &str) {
    match value {
        Value::Object(map) => {
            let id = map.get("id").filter(|_| map.contains_key("params"));
            let id = id.and_then(Value::as_str).map(str::to_owned);
            let effect = id.as_deref().unwrap_or(effect);
            map.remove("absolute_path");
            map.remove("cache_location");
            map.remove("ui_state");
            if map.contains_key("entry") {
                map.remove("original");
            }
            if let Some(Value::String(path)) = map.get_mut("relative_path") {
                *path = file_name(path).to_owned();
                if map.contains_key("fingerprint") {
                    map.remove(MediaRef::SENT_BY_NAME);
                } else {
                    map.insert(MediaRef::SENT_BY_NAME.into(), true.into());
                }
            }
            if map.contains_key("slot") {
                if let Some(Value::String(grade)) = map.get_mut("grade") {
                    *grade = scrubbed_grade(grade, names, looking).unwrap_or_default();
                }
            }
            if map.contains_key("index") {
                if let Some(Value::Array(paths)) = map.get_mut("paths") {
                    for path in paths {
                        let Value::String(path) = path else { continue };
                        let name = file_name(path).to_owned();
                        if let Some(looking) = looking {
                            *path = looking.path_here(&name, names, effect).unwrap_or(name);
                        } else {
                            if name != *path && path.len() <= LONGEST_PATH {
                                let mut held = names.lock();
                                held.here.insert(name.clone(), path.clone());
                                held.here.insert(format!("{effect}/{name}"), path.clone());
                            }
                            *path = name;
                        }
                    }
                }
            }
            if map.contains_key("table") {
                name_only(map.get_mut("file"));
            }
            if let Some(data) = map.get_mut(Composition::TEMPLATE_DATA_KEY) {
                name_only(data.get_mut("file"));
            }
            if map.get("op_type").and_then(Value::as_str) == Some("SetCacheLocation") {
                map.clear();
                map.insert("op_type".into(), "Batch".into());
                map.insert("ops".into(), Value::Array(Vec::new()));
            }
            for inner in map.values_mut() {
                scrub(inner, names, looking, effect);
            }
        }
        Value::Array(items) => {
            for inner in items {
                scrub(inner, names, looking, effect);
            }
        }
        _ => {}
    }
}

fn scrubbed_grade(text: &str, names: &Names, looking: &mut Option<Looking>) -> Option<String> {
    weigh::held_to(weigh::weight(text.as_bytes()), weigh::A_GRADE_MAY_TAKE).ok()?;
    let mut grade = serde_json::to_value(preset::from_json(text).ok()?).ok()?;
    scrub(&mut grade, names, looking, "");
    let grade: EffectPreset = serde_json::from_value(grade).ok()?;
    serde_json::to_string_pretty(&grade).ok()
}

struct Looking<'a> {
    root: Option<&'a Path>,
    under: Option<HashMap<String, PathBuf>>,
    room: usize,
}

impl Looking<'_> {
    fn path_here(&mut self, name: &str, names: &Names, effect: &str) -> Option<String> {
        let path = self.found(name, names, effect)?;
        self.room = self.room.checked_sub(path.len())?;
        Some(path)
    }

    fn found(&mut self, name: &str, names: &Names, effect: &str) -> Option<String> {
        if name.len() > LONGEST_NAME {
            return None;
        }
        let known = |held: &Named| {
            let missed = held.missed.get(name);
            let lately = missed.is_some_and(|at| at.elapsed() < LOOK_AGAIN);
            let own = held.here.get(&format!("{effect}/{name}"));
            (own.or_else(|| held.here.get(name)).cloned(), lately)
        };
        let (path, lately) = known(&names.lock());
        if path.is_some() || lately {
            return path;
        }
        let root = self.root?;
        let under = self.under.get_or_insert_with(|| files_under(root));
        let found = under.get(name);
        let mut held = names.lock();
        let Some(found) = found else {
            if held.missed.len() >= MOST_MISSED {
                held.missed.clear();
            }
            held.missed.insert(name.to_owned(), Instant::now());
            return None;
        };
        let found = found.to_string_lossy().into_owned();
        Some(held.here.entry(name.to_owned()).or_insert(found).clone())
    }
}

const MOST_ENTRIES_LOOKED_AT: usize = 20_000;

fn files_under(root: &Path) -> HashMap<String, PathBuf> {
    let mut found = HashMap::new();
    let mut folders = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut left = MOST_ENTRIES_LOOKED_AT;
    while let Some(folder) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if left == 0 {
                return found;
            }
            left -= 1;
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push_back(entry.path());
            } else if kind.is_file() {
                if let Ok(name) = entry.file_name().into_string() {
                    found.entry(name).or_insert_with(|| entry.path());
                }
            }
        }
    }
    found
}

pub(crate) struct Packet {
    plain: Vec<u8>,
    takes: u64,
    packed: OnceLock<Vec<u8>>,
}

impl Packet {
    pub(crate) fn fits(&self, limit: u32) -> bool {
        self.plain != TOO_LARGE_TO_SEND
            && self.plain.len() <= limit as usize
            && self.takes <= weigh::most(limit)
    }

    pub(crate) fn wire(&self) -> &[u8] {
        if self.plain.len() < PACK_FROM {
            return &self.plain;
        }
        self.packed.get_or_init(|| {
            let size = u32::try_from(self.plain.len()).unwrap_or(u32::MAX);
            let packed = miniz_oxide::deflate::compress_to_vec(&self.plain, 6);
            let mut packed = [&[PACKED][..], &size.to_le_bytes()[..], &packed[..]].concat();
            packed.resize(packed.len().max(weigh::sent_for(self.takes)), 0);
            packed
        })
    }
}

pub(crate) fn is_long(bytes: &[u8]) -> bool {
    let long = match bytes {
        [PACKED, a, b, c, d, ..] => u32::from_le_bytes([*a, *b, *c, *d]) as usize,
        _ => bytes.len(),
    };
    long > LONG
}

pub(crate) fn unpack(bytes: Vec<u8>, limit: u32) -> Result<Vec<u8>, ShareError> {
    let most = weigh::allowed(bytes.len(), limit);
    let text = match bytes[..] {
        [PACKED, a, b, c, d, ref packed @ ..] => {
            let size = u32::from_le_bytes([a, b, c, d]);
            let limit = most.min(u64::from(limit));
            if u64::from(size) > limit {
                let size = u64::from(size);
                return Err(ShareError::TooLarge { size, limit });
            }
            miniz_oxide::inflate::decompress_to_vec_with_limit(packed, size as usize)
                .map_err(|_| ShareError::OutOfTurn)?
        }
        _ => bytes,
    };
    weigh::within(&text, most)?;
    Ok(text)
}

pub(crate) fn encode(message: &Message, names: &Names) -> Result<Arc<Packet>, ShareError> {
    let (takes, plain) = match weighed(message, names) {
        Err(ShareError::TooLarge { .. }) => (0, TOO_LARGE_TO_SEND.to_vec()),
        read => read?,
    };
    Ok(Arc::new(Packet {
        plain,
        takes,
        packed: OnceLock::new(),
    }))
}

/// Read a message. `root` is the folder this machine keeps the project's
/// footage under, where a file an effect names is looked for.
pub(crate) fn decode(
    bytes: &[u8],
    names: &Names,
    root: Option<&Path>,
) -> Result<Message, ShareError> {
    unscrubbed(bytes, names, root)
}

pub(crate) fn fits(message: &Message, bytes: &[u8]) -> bool {
    match message {
        Message::Note { .. } => {
            bytes.len() <= NOTE_LIMIT && weigh::within(bytes, NOTE_MAY_TAKE).is_ok()
        }
        Message::Holds { .. } | Message::Presence { .. } => bytes.len() <= NOTE_LIMIT,
        _ => true,
    }
}

/// Anything that leaves this machine, as JSON with [`scrub`] run over it: a
/// message, or what a project kept online stores.
pub(crate) fn scrubbed(value: &impl Serialize, names: &Names) -> Result<Vec<u8>, ShareError> {
    Ok(weighed(value, names)?.1)
}

fn weighed(value: &impl Serialize, names: &Names) -> Result<(u64, Vec<u8>), ShareError> {
    let takes = weigh::written(value)?;
    let mut value = serde_json::to_value(value)?;
    scrub(&mut value, names, &mut None, "");
    Ok((takes, serde_json::to_vec(&value)?))
}

fn unscrubbed<T: Serialize + DeserializeOwned>(
    bytes: &[u8],
    names: &Names,
    root: Option<&Path>,
) -> Result<T, ShareError> {
    let said: T = serde_json::from_slice(bytes)?;
    cleaned(said, weigh::written_again(bytes), names, root)
}

pub(crate) fn cleaned<T: Serialize + DeserializeOwned>(
    said: T,
    most: u64,
    names: &Names,
    root: Option<&Path>,
) -> Result<T, ShareError> {
    weigh::held_to(weigh::written(&said)?, most)?;
    let mut value = serde_json::to_value(&said)?;
    drop(said);
    let looking = Looking {
        root,
        under: None,
        room: PATHS_MAY_TAKE,
    };
    scrub(&mut value, names, &mut Some(looking), "");
    Ok(serde_json::from_value(value)?)
}

pub(crate) struct Sender {
    socket: BufWriter<TcpStream>,
    noise: Arc<StatelessTransportState>,
    nonce: u64,
    sealed: Vec<u8>,
}

pub(crate) struct Receiver {
    socket: BufReader<TcpStream>,
    noise: Arc<StatelessTransportState>,
    nonce: u64,
    sealed: Vec<u8>,
    plain: Vec<u8>,
}

/// Run the handshake on a fresh connection and split it in two. Both ends
/// have to hold `key`, or it fails here.
pub(crate) fn open(
    mut socket: TcpStream,
    key: &[u8; 32],
    guest: bool,
) -> Result<(Sender, Receiver), ShareError> {
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(GREETING))?;
    socket.set_write_timeout(Some(QUIET))?;
    let builder = snow::Builder::new(PATTERN.parse()?).psk(0, key)?;
    let mut state = if guest {
        builder.build_initiator()?
    } else {
        builder.build_responder()?
    };
    let mut message = [0u8; 256];
    let mut payload = [0u8; 256];
    for turn in [true, false] {
        if turn == guest {
            let n = state.write_message(&[], &mut message)?;
            let len = u16::try_from(n).map_err(|_| ShareError::OutOfTurn)?;
            socket.write_all(&len.to_le_bytes())?;
            socket.write_all(&message[..n])?;
        } else {
            let mut len = [0u8; 2];
            socket.read_exact(&mut len)?;
            let n = usize::from(u16::from_le_bytes(len));
            let theirs = message.get_mut(..n).ok_or(ShareError::OutOfTurn)?;
            socket.read_exact(theirs)?;
            state.read_message(theirs, &mut payload)?;
        }
    }
    let noise = Arc::new(state.into_stateless_transport_mode()?);
    let sender = Sender {
        socket: BufWriter::new(socket.try_clone()?),
        noise: noise.clone(),
        nonce: 0,
        sealed: vec![0; 65535],
    };
    let receiver = Receiver {
        socket: BufReader::new(socket),
        noise,
        nonce: 0,
        sealed: vec![0; 65535],
        plain: vec![0; 65535],
    };
    Ok((sender, receiver))
}

impl Sender {
    /// Send one message: its length, then its bytes in as many Noise messages
    /// as they need.
    pub(crate) fn send(&mut self, bytes: &[u8]) -> Result<(), ShareError> {
        let len = u32::try_from(bytes.len()).map_err(|_| ShareError::TooLarge {
            size: bytes.len() as u64,
            limit: u64::from(u32::MAX),
        })?;
        self.chunk(&len.to_le_bytes())?;
        for chunk in bytes.chunks(CHUNK) {
            self.chunk(chunk)?;
        }
        self.socket.flush()?;
        Ok(())
    }

    fn chunk(&mut self, plain: &[u8]) -> Result<(), ShareError> {
        let n = self
            .noise
            .write_message(self.nonce, plain, &mut self.sealed)?;
        self.nonce += 1;
        let len = u16::try_from(n).map_err(|_| ShareError::OutOfTurn)?;
        self.socket.write_all(&len.to_le_bytes())?;
        self.socket.write_all(&self.sealed[..n])?;
        Ok(())
    }

    pub(crate) fn close(&mut self) {
        let _ = self.socket.flush();
        let _ = self.socket.get_ref().shutdown(Shutdown::Both);
    }
}

impl Receiver {
    pub(crate) fn patience(&self, wait: Duration) {
        let _ = self.socket.get_ref().set_read_timeout(Some(wait));
    }

    pub(crate) fn read(&mut self, limit: u32) -> Result<Vec<u8>, ShareError> {
        unpack(self.recv(limit)?, limit)
    }

    /// Receive one message of at most `limit` bytes. The buffer grows as the
    /// bytes arrive, so a length that lies reserves nothing.
    pub(crate) fn recv(&mut self, limit: u32) -> Result<Vec<u8>, ShareError> {
        let head = self.chunk()?;
        let len = match self.plain.get(..head) {
            Some(&[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]),
            _ => return Err(ShareError::OutOfTurn),
        };
        if len > limit {
            return Err(ShareError::TooLarge {
                size: u64::from(len),
                limit: u64::from(limit),
            });
        }
        let len = len as usize;
        let mut bytes = Vec::new();
        while bytes.len() < len {
            let n = self.chunk()?;
            if n == 0 || bytes.len() + n > len {
                return Err(ShareError::OutOfTurn);
            }
            bytes.extend_from_slice(&self.plain[..n]);
        }
        Ok(bytes)
    }

    fn chunk(&mut self) -> Result<usize, ShareError> {
        let mut len = [0u8; 2];
        self.socket.read_exact(&mut len)?;
        let sealed = &mut self.sealed[..usize::from(u16::from_le_bytes(len))];
        self.socket.read_exact(sealed)?;
        let n = self
            .noise
            .read_message(self.nonce, sealed, &mut self.plain)?;
        self.nonce += 1;
        Ok(n)
    }
}

pub(crate) enum Out {
    Bytes(Arc<Packet>),
    Look(Look),
    Close,
}

#[derive(Clone)]
pub(crate) struct Queue {
    out: SyncSender<Out>,
    held: Arc<AtomicUsize>,
    most: usize,
}

pub(crate) struct Outbox {
    queued: mpsc::Receiver<Out>,
    held: Arc<AtomicUsize>,
}

pub(crate) fn queue(messages: usize, bytes: usize) -> (Queue, Outbox) {
    let (out, queued) = sync_channel(messages);
    let held = Arc::new(AtomicUsize::new(0));
    let queue = Queue {
        out,
        held: held.clone(),
        most: bytes,
    };
    (queue, Outbox { queued, held })
}

impl Out {
    fn holds(&self) -> usize {
        match self {
            Out::Bytes(packet) if packet.plain.len() >= PACK_FROM => packet.plain.len(),
            Out::Bytes(_) | Out::Look(_) | Out::Close => 0,
        }
    }
}

impl Queue {
    pub(crate) fn try_send(&self, out: Out) -> Result<(), Full> {
        let size = out.holds();
        let before = self.held.fetch_add(size, Ordering::Relaxed);
        let room = size == 0 || before == 0 || before.saturating_add(size) <= self.most;
        if room && self.out.try_send(out).is_ok() {
            return Ok(());
        }
        self.held.fetch_sub(size, Ordering::Relaxed);
        Err(Full)
    }
}

#[derive(Debug)]
pub(crate) struct Full;

impl Outbox {
    pub(crate) fn next(&self, wait: Duration) -> Result<Out, RecvTimeoutError> {
        let out = self.queued.recv_timeout(wait)?;
        self.held.fetch_sub(out.holds(), Ordering::Relaxed);
        Ok(out)
    }
}

pub(crate) struct Waiting {
    stop: SyncSender<()>,
    sender: thread::JoinHandle<Sender>,
}

impl Waiting {
    pub(crate) fn new(mut sender: Sender, names: &Names) -> Result<Self, ShareError> {
        let ping = encode(&Message::Ping, names)?;
        let (stop, stopped) = sync_channel(0);
        let sender = thread::Builder::new()
            .name("lumit-share-wait".into())
            .spawn(move || {
                while stopped.recv_timeout(PING) == Err(RecvTimeoutError::Timeout) {
                    if sender.send(ping.wire()).is_err() {
                        break;
                    }
                }
                sender
            })?;
        Ok(Self { stop, sender })
    }

    pub(crate) fn sender(self) -> Option<Sender> {
        drop(self.stop);
        self.sender.join().ok()
    }
}

/// A connection's writer: send what is queued until the queue is dropped or
/// says to close, with a ping when there has been nothing to say. `extra` is
/// asked every tick for something to send that is not worth queueing, which
/// is how a guest's presence goes out latest-wins.
pub(crate) fn write_loop(
    mut sender: Sender,
    outbox: &Outbox,
    names: &Names,
    mut extra: impl FnMut() -> Option<Message>,
) {
    let mut said = Instant::now();
    loop {
        let bytes = match outbox.next(TICK) {
            Ok(Out::Bytes(bytes)) => bytes,
            Ok(Out::Look(look)) => match look.take() {
                Some(bytes) => bytes,
                None => continue,
            },
            Ok(Out::Close) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let message = match extra() {
                    Some(message) => message,
                    None if said.elapsed() >= PING => Message::Ping,
                    None => continue,
                };
                let Ok(bytes) = encode(&message, names) else {
                    continue;
                };
                bytes
            }
        };
        if sender.send(bytes.wire()).is_err() {
            break;
        }
        said = Instant::now();
    }
    sender.close();
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod paths;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_cannot_name_a_path_on_this_machine() {
        let nothing = serde_json::json!({ "op_type": "Batch", "ops": [] });
        let hostile = serde_json::json!({ "Submit": { "id": 1, "was": nothing, "op": {
            "op_type": "Batch",
            "ops": [
                {
                    "op_type": "SetMediaRef",
                    "id": "00000000-0000-0000-0000-000000000001",
                    "media": {
                        "relative_path": r"..\..\somewhere\else/clip.mp4",
                        "absolute_path": r"\\elsewhere\share\clip.mp4",
                    },
                },
                {
                    "op_type": "SetCacheLocation",
                    "location": { "kind": "custom", "folder": r"\\elsewhere\share" },
                },
            ],
        }}});
        let bytes = serde_json::to_vec(&hostile).unwrap();
        let message = decode(&bytes, &Names::default(), None).unwrap();
        let Message::Submit {
            op: Op::Batch { ops },
            ..
        } = message
        else {
            panic!("a submitted batch");
        };
        let Op::SetMediaRef { media, .. } = &ops[0] else {
            panic!("the relink");
        };
        assert_eq!(media.relative_path, "clip.mp4");
        assert_eq!(media.absolute_path, "");
        assert_eq!(ops[1], Op::Batch { ops: Vec::new() });
    }

    #[test]
    fn a_message_that_inflates_past_its_limit_is_refused() {
        let body = Value::String("a".repeat(1 << 20));
        let (to, from) = (1, 2);
        let packet = encode(&Message::Note { to, from, body }, &Names::default()).unwrap();
        let mut sent = packet.wire().to_vec();
        assert!(sent.len() < 1 << 14);
        assert!(matches!(
            unpack(sent.clone(), 1 << 20),
            Err(ShareError::TooLarge { .. })
        ));
        assert_eq!(unpack(sent.clone(), 1 << 21).unwrap(), packet.plain);
        sent[1..5].copy_from_slice(&(1u32 << 20).to_le_bytes());
        assert!(unpack(sent, 1 << 20).is_err());
    }

    fn packed(plain: Vec<u8>) -> Vec<u8> {
        let size = u32::try_from(plain.len()).unwrap();
        let packed = miniz_oxide::deflate::compress_to_vec(&plain, 6);
        [&[PACKED][..], &size.to_le_bytes()[..], &packed[..]].concat()
    }

    fn many(item: &str, bytes: usize) -> Vec<u8> {
        let mut text = Vec::with_capacity(bytes);
        text.push(b'[');
        while text.len() + item.len() + 2 < bytes {
            text.extend_from_slice(item.as_bytes());
            text.push(b',');
        }
        text.extend_from_slice(b"0]");
        text
    }

    #[test]
    fn a_message_is_refused_by_what_it_would_take_to_read() {
        let refused = |got| matches!(got, Err(ShareError::TooLarge { .. }));
        for item in [r#"{"":0}"#, "[]", "{}", "null", "0"] {
            let sent = packed(many(item, 24 << 20));
            for limit in [EDIT_LIMIT, DOCUMENT_LIMIT] {
                let got = unpack(sent.clone(), limit);
                assert!(refused(got), "{item} where {limit} is read");
            }
        }
        let plain = many(r#"{"":0}"#, 48 << 20);
        assert!(refused(unpack(plain.clone(), DOCUMENT_LIMIT)));
        assert!(refused(unpack(plain, EDIT_LIMIT)));
    }

    #[test]
    fn a_message_no_one_could_read_is_sent_as_a_refusal() {
        let body = Value::Array(vec![serde_json::json!({}); 1 << 21]);
        let (to, from) = (0, 0);
        let packet = encode(&Message::Note { to, from, body }, &Names::default()).unwrap();
        assert!(packet.wire().len() < 8);
        let got = unpack(packet.wire().to_vec(), DOCUMENT_LIMIT);
        assert!(matches!(got, Err(ShareError::TooLarge { .. })));
    }

    #[test]
    fn a_message_that_packs_very_well_is_still_read() {
        let item = r#"{"time":[1234,60],"value":960.5,"interp_in":"Linear"}"#;
        for bytes in [1 << 20, 24 << 20] {
            let plain = many(item, bytes);
            let packet = Packet {
                takes: weigh::weight(&plain),
                plain: plain.clone(),
                packed: OnceLock::new(),
            };
            assert!(packet.wire().len() < plain.len() / 32);
            assert_eq!(unpack(packet.wire().to_vec(), EDIT_LIMIT).unwrap(), plain);
        }
    }

    #[test]
    fn a_queue_holds_so_many_bytes_and_one_message_of_any_length() {
        let bytes = |len: usize| {
            Out::Bytes(Arc::new(Packet {
                plain: vec![0; len],
                takes: 0,
                packed: OnceLock::new(),
            }))
        };
        let (queue, outbox) = queue(8, 10 * PACK_FROM);
        queue.try_send(bytes(50 * PACK_FROM)).unwrap();
        assert!(queue.try_send(bytes(PACK_FROM)).is_err());
        queue.try_send(bytes(PACK_FROM - 1)).unwrap();
        queue.try_send(Out::Close).unwrap();
        for _ in 0..3 {
            outbox.next(TICK).unwrap();
        }
        queue.try_send(bytes(6 * PACK_FROM)).unwrap();
        queue.try_send(bytes(4 * PACK_FROM)).unwrap();
        assert!(queue.try_send(bytes(PACK_FROM)).is_err());
        outbox.next(TICK).unwrap();
        queue.try_send(bytes(6 * PACK_FROM)).unwrap();
    }

    #[test]
    fn a_name_too_long_for_a_file_is_not_looked_for_or_kept() {
        let folder = std::env::temp_dir().join(format!("lumit-names-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let names = Names::default();
        let asked = |len: usize| {
            let name = "a".repeat(len);
            let sent = serde_json::json!({ "index": 0, "paths": [name] });
            let bytes = serde_json::to_vec(&sent).unwrap();
            let read: Value = unscrubbed(&bytes, &names, Some(&folder)).unwrap();
            assert_eq!(read, sent);
            names.lock().missed.len()
        };
        assert_eq!(asked(LONGEST_NAME + 1), 0);
        assert_eq!(asked(200), 1);
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn a_templates_data_crosses_as_its_name_only() {
        let link = |file: &str| {
            let table = serde_json::json!({ "columns": ["Name"], "rows": [["Ada"]] });
            serde_json::json!({ "file": file, "table": table })
        };
        let own = link(r"D:\clients\names.csv");
        let names = Names::default();
        let sent: Value = serde_json::from_slice(&scrubbed(&own, &names).unwrap()).unwrap();
        assert_eq!(sent, link("names.csv"));

        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        for theirs in ["Cargo.toml", r"D:\theirs\names.csv"] {
            let bytes = serde_json::to_vec(&link(theirs)).unwrap();
            let got: Value = unscrubbed(&bytes, &names, Some(root)).unwrap();
            assert_eq!(got, link(file_name(theirs)));
            let kept = |file: &str| serde_json::json!({ "template_data": { "file": file } });
            let bytes = serde_json::to_vec(&kept(theirs)).unwrap();
            let got: Value = unscrubbed(&bytes, &names, Some(root)).unwrap();
            assert_eq!(got, kept(file_name(theirs)));
        }
    }
}
