//! A member's end of a shared project that is kept online. Lumit's server
//! holds the project, sealed so that it cannot read it, and puts everyone's
//! edits in order where a host's own Lumit would.
//!
//! Every machine is a guest of that order, the host's included. It applies
//! the others' edits as they come and sends its own as they sit on the
//! document it has heard, naming the last edit it has. The server takes them
//! only if that is still the last, so exactly one machine lands each edit and
//! everyone else applies the result. When the server is lost a machine works
//! on, and merges on the way back as a guest does without its host.
//!
//! Each batch of edits says who made it and when, sealed with the edits, and
//! from those a machine keeps the list of who changed what ([`Sitting`]).
//! A batch can carry notes too ([`Note`]): words someone left, which take
//! their place in the order as edits do and are no part of the document.
//!
//! Edits are what is stored, so every machine in a project has to run the
//! Lumit that keeps it. A newer Lumit on the host's machine may move the
//! project forward to itself ([`forward`]), and everyone else follows.
//!
//! A second invite can only look ([`Member::look_invite`]). Its key is one
//! way from the secret of the link that edits, and opens everything that
//! reads the project. The server knows the two apart and takes no edit,
//! snapshot or footage from it, and the machine that holds it sends none.
//! It is off until the host turns it on ([`Member::look_body`]): until
//! then the server has nothing of it, and it opens nothing.
//!
//! Nothing here speaks to the server itself. The interface keeps a door on
//! this machine, as it does for Lumit's relay, and this dials the door.
//!
//! Threads: one reads and reconnects, each connection has a writer, and a
//! new snapshot is stored from a thread of its own.

mod looking;
mod patience;

use crate::activity::{self, Activity, By, Note, Sitting, NOTES_A_BATCH, NOTE_LENGTH};
use crate::guest::{keep, left, resolve, token, Left, LONGEST_WAIT};
use crate::host::VERSION;
use crate::invite::{locked_key, take, to_letters, Lock};
use crate::kept::{self, Finding, Kept};
use crate::local::{place, sane, sane_document, settle};
use crate::wire::{cleaned, scrubbed, Names, DOCUMENT_LIMIT, EDIT_LIMIT, GREETING};
use crate::{
    invite::Invite, weigh, Ending, Event, Events, Person, Presence, Refusal, ShareError, Versions,
    MAX_PEOPLE, ONLINE_DOOR,
};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use lumit_core::ops::apply;
use lumit_core::shared::Conflict;
use lumit_core::store::{Moved, RemoteTag, Tap};
use lumit_core::{model::Document, ops::Op, store::DocumentStore, time::CompTime};
use lumit_project::{semver_triple, SCHEMA_VERSION};
use parking_lot::Mutex;
use patience::patience;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread;
use uuid::Uuid;
use web_time::{Duration, Instant};

/// Raised whenever a frame, or what is sealed in one, changes shape.
const PROTOCOL: u32 = 1;

const CALL: &str = "LUMIT-ONLINE";

// What is asked of the door, and what it answers. Anything it says that is
// not one of these or of the server's own is taken for the line having gone,
// which is also what it says when it has.
const CREATE: u8 = 0x20;
const META: u8 = 0x21;
const GET_SNAPSHOT: u8 = 0x22;
const PUT_SNAPSHOT: u8 = 0x23;
const PART: u8 = 0x24;
const END: u8 = 0x25;
const LIVE: u8 = 0x26;
const OK: u8 = 0x30;
const META_IS: u8 = 0x31;
const PART_IS: u8 = 0x32;
const END_IS: u8 = 0x33;
const AGAIN_IS: u8 = 0x34;
const LOST: u8 = 0x3e;
const FAILED: u8 = 0x3f;

// What crosses the server's own socket once a connection is live. The door
// passes these on as they are.
const APPEND: u8 = 0x01;
const PRESENCE: u8 = 0x03;
const NOTE: u8 = 0x04;
const HELLO: u8 = 0x10;
const ENTRY: u8 = 0x11;
const ACK: u8 = 0x13;
const STALE: u8 = 0x14;
const PEOPLE: u8 = 0x15;
const PRESENT: u8 = 0x16;
const NOTED: u8 = 0x17;
const CLOSED: u8 = 0x18;
const REMOVED: u8 = 0x19;
const REFUSED: u8 = 0x1a;
const MOVED: u8 = 0x1b;
const LOOKS: u8 = 0x1c;

/// What sealing puts round a piece: a nonce in front and a tag behind.
const NONCE: usize = 12;
const TAG: usize = 16;

/// The most a sealed batch comes to. The server takes no more.
const BATCH_LIMIT: usize = 64 << 20;

/// The most a batch is before it is sealed, deflated, and the most one
/// opens to. A batch that says it inflates to more is not opened.
const BATCH_PLAIN: usize = BATCH_LIMIT - NONCE - TAG;

/// The most a sealed snapshot comes to. Under the 100 MB that the platform
/// Lumit's server runs on lets one request carry, which is less than
/// 100 MiB.
const SNAPSHOT_LIMIT: usize = 95_000_000;

const PIECE: usize = 1 << 20;

const MESSAGE_LIMIT: usize = 512 << 10;

/// How long the door has to answer, and how long a write to it may hang.
/// Longer than the door gives Lumit's server, so that what the door says of
/// a server that never answered is heard.
const ANSWER: Duration = Duration::from_secs(45);

const BEAT: Duration = Duration::from_millis(50);

/// How long what someone is changing is held for them after they last said
/// so, and how often this end says so again while it is changing something.
/// A machine that vanishes holds nothing for longer than the first.
const HELD: Duration = Duration::from_secs(2);
const SAID_AGAIN: Duration = Duration::from_secs(1);

/// How many frames wait for one connection's writer. Nothing the document
/// depends on is queued: an edit waits in the store, not here.
const OUTBOX: usize = 64;

const COMPACT_EDITS: u64 = 2000;
const COMPACT_BYTES: u64 = 8 << 20;

/// The least a batch is cut down to for missing its place in the order:
/// what a slow line carries in under a second. No smaller, because a line
/// that is only far away gains nothing from sending less at a time.
const SMALL_BATCH: usize = 64 << 10;

/// How long a machine that has just fetched a whole snapshot goes on asking
/// to go live, with nothing more arriving, before it gives the fetch up. The
/// door goes on asking for the rest of a snapshot for twice as long.
const LINE_GONE: Duration = Duration::from_secs(60);

/// How long a machine told to wait its turn rests before it sends again.
/// Lumit's server gives whoever it told a batch was stale the next turn, and
/// tells anyone else who sends meanwhile that theirs is stale too, with the
/// head they already have.
const TURN_REST: Duration = Duration::from_millis(250);

const TRYING: Duration = Duration::from_secs(2);

const FORWARD_TRIES: usize = 4;

const SEALED: &[u8] = b"LUMIT-SEALED 1\n";

type Key = [u8; 32];

fn random<const N: usize>() -> Result<[u8; N], ShareError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| ShareError::NoRandomness(e.to_string()))?;
    Ok(bytes)
}

fn too_large(size: usize, limit: usize) -> ShareError {
    let (size, limit) = (size as u64, limit as u64);
    ShareError::TooLarge { size, limit }
}

fn spoiled() -> ShareError {
    std::io::Error::from(ErrorKind::InvalidData).into()
}

fn cipher(key: &Key) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(chacha20poly1305::Key::from_slice(key))
}

/// Seal `plain` with `key`: a random nonce, then the sealed bytes. `data` is
/// what it is and where it belongs, which is not stored with it and has to
/// be said the same to open it. That is what stops the server passing one
/// piece off as another.
fn seal(key: &Key, data: &[u8], plain: &[u8]) -> Result<Vec<u8>, ShareError> {
    let nonce: [u8; NONCE] = random()?;
    let piece = Payload {
        msg: plain,
        aad: data,
    };
    let sealed = cipher(key).encrypt(Nonce::from_slice(&nonce), piece);
    let sealed = sealed.map_err(|_| too_large(plain.len(), usize::MAX))?;
    Ok([&nonce[..], &sealed[..]].concat())
}

fn open(key: &Key, data: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = sealed.split_at_checked(NONCE)?;
    let piece = Payload {
        msg: sealed,
        aad: data,
    };
    cipher(key).decrypt(Nonce::from_slice(nonce), piece).ok()
}

fn batch_data(base: u64, count: u32) -> Vec<u8> {
    [&b"batch"[..], &base.to_le_bytes(), &count.to_le_bytes()].concat()
}

fn snapshot_data(seq: u64) -> Vec<u8> {
    [&b"snapshot"[..], &seq.to_le_bytes()].concat()
}

/// What an invite comes to at Lumit's server. Every step is one way, so the
/// server can work none of it back, and nor can anyone who holds less.
///
/// There are two roots. The invite's own secret, the link's, gives `read`,
/// which is the key of the invite that can only look. What finds the
/// project and reads it comes from `read`. What lets a machine store
/// anything comes from the channel key, which is that secret and the
/// password together when the host set one.
///
/// So a password guards storing and nothing else. Nothing of it is in
/// `read` or in anything worked out from `read`: the two invites held
/// together are no more than the link that edits, and give nothing to try
/// a password against. The price is that whoever holds that link can read
/// without the password, for as long as the host has the invite that can
/// only look turned on. While it is off the server keeps nothing `read`
/// opens.
struct Keys {
    read: Key,
    id: String,
    /// Shown to the server on every call, which is how it knows a member
    /// and whether that member may store anything.
    access: String,
    /// What the invite that can only look shows instead. The same as
    /// `access` on a machine that holds that invite.
    look: String,
    /// Opens the key everything stored is sealed with, as the server hands
    /// it to this machine, and seals nothing else. For a machine that can
    /// edit it comes from the channel key, so it needs the password.
    wrap: Key,
    /// Seals that key again for whoever can only look. The server has this
    /// second copy only while their invite is on.
    look_wrap: Key,
    /// Seals a person's name, which is said before the stored key is known.
    name: Key,
    /// Seals the new invite for those who can edit, when the host makes
    /// one. `None` on a machine that can only look, so the server sending
    /// it the wrong one of the two hands it nothing it can open.
    told: Option<Key>,
}

fn keys(channel: &Key, link: &Key, look: bool) -> Keys {
    let derive = |what: &str, from: &Key| {
        let context = format!("lumit-share 2026 online {what}");
        blake3::derive_key(&context, from)
    };
    let read = if look { *channel } else { derive("look", link) };
    let looks = hex::encode(derive("look access", &read));
    let look_wrap = derive("look wrap", &read);
    Keys {
        id: hex::encode(&derive("project", &read)[..16]),
        access: match look {
            true => looks.clone(),
            false => hex::encode(derive("access", channel)),
        },
        look: looks,
        wrap: match look {
            true => look_wrap,
            false => derive("wrap", channel),
        },
        look_wrap,
        name: derive("name", &read),
        told: (!look).then(|| derive("told", channel)),
        read,
    }
}

/// What this machine tells one project kept online from another by. The
/// document's own id will not do: each copy has one of its own.
fn project_of(seal: &Key) -> Uuid {
    let name = blake3::derive_key("lumit-share 2026 online copy", seal);
    Uuid::from_slice(&name[..16]).unwrap_or_default()
}

/// Write a file by way of one beside it, so that a file at `to` is always a
/// whole one.
fn beside(
    to: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), ShareError>,
) -> Result<(), ShareError> {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let making = to.with_file_name(format!("making-{name}"));
    let made = (|| {
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut file = BufWriter::new(File::create(&making)?);
        write(&mut file)?;
        file.flush()?;
        drop(file);
        Ok(lumit_ingress::files::rename(&making, to)?)
    })();
    if made.is_err() {
        let _ = fs::remove_file(&making);
    }
    made
}

/// Read `from` to its end in pieces of `size`, handing each on with its
/// number and whether it is the last. There is always a last one, which for
/// an empty file is empty. Gives up once `stop` is set.
fn pieces(
    from: &mut impl Read,
    size: usize,
    stop: &AtomicBool,
    mut each: impl FnMut(u32, &[u8], bool) -> Result<(), ShareError>,
) -> Result<(), ShareError> {
    let mut fill = |piece: &mut Vec<u8>| {
        piece.clear();
        from.by_ref().take(size as u64).read_to_end(piece).map(drop)
    };
    let (mut piece, mut next) = (Vec::new(), Vec::new());
    fill(&mut piece)?;
    for nth in 0..=u32::MAX {
        if stop.load(Ordering::Relaxed) {
            return Err(std::io::Error::from(ErrorKind::Interrupted).into());
        }
        // Read one ahead, which is the only way to know a piece is the last.
        fill(&mut next)?;
        each(nth, &piece, next.is_empty())?;
        if next.is_empty() {
            return Ok(());
        }
        std::mem::swap(&mut piece, &mut next);
    }
    Err(too_large(usize::MAX, size))
}

/// The nonce of piece `nth` of a sealed file: the file's own, then the
/// number. A piece moved to another place does not open there.
fn piece_nonce(file: &[u8; 8], nth: u32) -> Nonce {
    let mut nonce = [0u8; NONCE];
    nonce[..8].copy_from_slice(file);
    nonce[8..].copy_from_slice(&nth.to_le_bytes());
    nonce.into()
}

/// What seals a project's footage for Lumit's server, and opens what comes
/// back from it. Apart from the [`Member`] it was asked of, so that a long
/// file holds nothing else up.
///
/// A sealed file is a line saying what it is, a nonce of its own, and the
/// file in pieces of a megabyte, each sealed with its number and with
/// whether it is the last. So one that was cut short, or had its pieces put
/// in another order, does not open.
#[derive(Clone)]
pub struct Seal {
    key: Key,
}

impl Seal {
    /// Seal the file at `source` into a new file at `sealed`, a piece at a
    /// time. `told` hears how many bytes are done, of how many. Setting
    /// `stop` gives up, and then nothing is left at `sealed`.
    pub fn seal_file(
        &self,
        source: &Path,
        sealed: &Path,
        stop: &AtomicBool,
        told: &mut dyn FnMut(u64, u64),
    ) -> Result<(), ShareError> {
        let mut from = File::open(source)?;
        let total = from.metadata()?.len();
        let nonce: [u8; 8] = random()?;
        let cipher = cipher(&self.key);
        beside(sealed, |to| {
            to.write_all(SEALED)?;
            to.write_all(&nonce)?;
            let mut done = 0;
            pieces(&mut from, PIECE, stop, |nth, piece, last| {
                done += piece.len() as u64;
                let piece = Payload {
                    msg: piece,
                    aad: &[u8::from(last)],
                };
                let sealed = cipher.encrypt(&piece_nonce(&nonce, nth), piece);
                to.write_all(&sealed.map_err(|_| spoiled())?)?;
                told(done, total);
                Ok(())
            })
        })
    }

    /// Open the sealed file at `sealed` into a new file at `out`, a piece at
    /// a time, with `told` and `stop` as [`Self::seal_file`] has them. A file
    /// that is not whole, or not this project's, is refused, and then
    /// nothing is left at `out`.
    pub fn open_file(
        &self,
        sealed: &Path,
        out: &Path,
        stop: &AtomicBool,
        told: &mut dyn FnMut(u64, u64),
    ) -> Result<(), ShareError> {
        let from = File::open(sealed)?;
        let total = from.metadata()?.len();
        let mut from = BufReader::new(from);
        let (mut mark, mut nonce) = ([0u8; SEALED.len()], [0u8; 8]);
        from.read_exact(&mut mark)?;
        from.read_exact(&mut nonce)?;
        if mark != SEALED {
            return Err(spoiled());
        }
        let cipher = cipher(&self.key);
        beside(out, |to| {
            let mut done = (mark.len() + nonce.len()) as u64;
            pieces(&mut from, PIECE + TAG, stop, |nth, piece, last| {
                done += piece.len() as u64;
                let piece = Payload {
                    msg: piece,
                    aad: &[u8::from(last)],
                };
                let plain = cipher.decrypt(&piece_nonce(&nonce, nth), piece);
                to.write_all(&plain.map_err(|_| spoiled())?)?;
                told(done, total);
                Ok(())
            })
        })
    }
}

mod connection;
mod member;
mod messages;
mod session;
use connection::*;

/// [`Member::forward`], for a project this machine has not joined:
/// [`join`] said [`Versions::Movable`] of it, and the person has agreed.
/// `name` is what the others see this person called for the moment it
/// takes. [`join`] is asked again after.
///
/// Blocks while the project is fetched and stored, so not for the UI thread.
pub fn forward(invite: Invite, name: &str) -> Result<(), ShareError> {
    if invite.locked {
        return Err(ShareError::Locked);
    }
    let seat = Seat::new(invite, None, name, token(), None);
    carry_forward(&seat, &AtomicBool::new(false))
}

/// Join the project kept online that an invite names. Answers its document
/// as it stands, with its footage pointed at this machine's copies under
/// `root` where they were found, and the connection to start editing on.
///
/// [`ShareError::Versions`] when another version of Lumit keeps it, which
/// says what would let this machine in.
///
/// Blocks while the document arrives, so not for the UI thread.
pub fn join(
    invite: Invite,
    name: &str,
    root: Option<PathBuf>,
) -> Result<(Document, Joining), ShareError> {
    if invite.locked {
        return Err(ShareError::Locked);
    }
    join_as(Seat::new(invite, None, name, token(), root))
}

fn join_as(seat: Seat) -> Result<(Document, Joining), ShareError> {
    let met = meet(&seat)?;
    let project = project_of(&met.seal);
    let (connected, mut document) = fetch(met, &seat, &AtomicBool::new(false), None)?;
    settle(&mut document, None, seat.root.as_deref());
    let joining = Joining {
        connected,
        seat,
        project,
    };
    Ok((document, joining))
}

/// A member that has the project's document and has not started editing it.
pub struct Joining {
    connected: Connected,
    seat: Seat,
    project: Uuid,
}

impl Joining {
    /// Start editing. `store` holds exactly the document [`join`] answered.
    pub fn start(self, store: Arc<DocumentStore>, events: Events) -> Result<Member, ShareError> {
        let inner = Inner::new(store, events, self.seat, self.project);
        // The way out before the store is shared, as a guest's is.
        let live = inner.link_up(self.connected);
        inner.store.share(true, inner.tap());
        inner.begin(live)
    }
}

pub struct Resuming {
    seat: Seat,
    project: Uuid,
    /// The numbers of the first edits kept, which the server may have taken.
    sent: Vec<u64>,
    /// What was kept, for a copy that closed away from the server or with
    /// edits unanswered. `None` for one that closed in step.
    left: Option<Left>,
    /// How far along the order its person had seen who changed what.
    seen: u64,
    /// Notes its person wrote that had not been sent when it closed.
    notes: Vec<Note>,
}

/// Pick up a member's copy of a project kept online where it was left.
/// `file` is the copy as its file in `folder` holds it. `None` when it is
/// not one, or the person left the project.
///
/// A copy that closed in step with the server is answered as its file has
/// it, and is replaced by whatever the server has when that is found. One
/// that closed with edits the server had not answered, or away from it,
/// comes back with those edits on it, and they are merged as a guest's are.
#[must_use]
pub fn resume(file: &mut Document, folder: &Path) -> Option<(Document, Resuming)> {
    let found = Kept::found(file.id)?;
    let online = found.invite.parse::<Invite>().ok()?.is_online();
    let in_step = found
        .online
        .as_ref()
        .is_some_and(|kept| kept.step.is_some());
    let (document, finding, left) = if online && in_step {
        (file.clone(), found, None)
    } else {
        let (document, finding, left) = left(file, folder, true)?;
        (document, finding, Some(left))
    };
    let Finding {
        project,
        invite,
        name,
        root,
        online,
        ..
    } = finding;
    let kept = online.unwrap_or_default();
    let lock = kept.lock.as_deref().and_then(Lock::from_text);
    // The token goes with the edits in doubt, which are what the server is
    // asked after by it. With none it is a new one: this store numbers its
    // edits from the start again, and by the old token the server would take
    // them for ones it has had.
    let (token, was) = match kept.sent.is_empty() {
        true => (token(), Some(kept.token)),
        false => (kept.token, None),
    };
    let seat = Seat::new(invite.parse().ok()?, lock, &name, token, root);
    let resuming = Resuming {
        seat: Seat { was, ..seat },
        project,
        sent: kept.sent,
        left,
        seen: kept.seen,
        notes: kept.notes,
    };
    Some((document, resuming))
}

impl Resuming {
    /// Carry on editing, and looking for the server. `store` holds the
    /// document [`resume`] answered.
    pub fn start(self, store: Arc<DocumentStore>, events: Events) -> Result<Member, ShareError> {
        let inner = Inner::new(store, events, self.seat, self.project);
        {
            let mut activity = inner.activity.lock();
            (activity.seen, activity.waiting) = (self.seen, self.notes);
        }
        let tap = inner.tap();
        match self.left {
            Some(left) => {
                *inner.kept.lock() = Some(left.kept);
                *inner.conflicts.lock() = left.held;
                inner.doubt.lock().clone_from(&self.sent);
                let (base, since) = (left.base, left.since);
                inner.store.share_apart_sent(tap, base, since, self.sent);
            }
            // In step when it closed, so there is nothing of its own to
            // bring: the server's document replaces it.
            None => {
                let base = inner.store.snapshot();
                inner.store.share_apart(tap, base, Vec::new());
            }
        }
        inner.begin(None)
    }
}

/// Put `store`'s project online, with this machine's person as its host.
/// Others join with [`Member::invite`]. `lock` is what [`Lock::new`] made
/// of a password everyone then has to give, or `None` for none.
///
/// The store becomes a guest of the order the server keeps, as every
/// member's is. Blocks while the document is stored, so not for the UI
/// thread. If it fails the store is left as it was.
pub fn share(
    store: Arc<DocumentStore>,
    name: &str,
    lock: Option<Lock>,
    root: Option<PathBuf>,
    events: Events,
) -> Result<Member, ShareError> {
    let invite = Invite::online(random()?, lock.as_ref());
    share_as(store, Seat::new(invite, lock, name, token(), root), events)
}

fn share_as(store: Arc<DocumentStore>, seat: Seat, events: Events) -> Result<Member, ShareError> {
    let seal_key: Key = random()?;
    let inner = Inner::new(store, events, seat, project_of(&seal_key));
    let document = inner.share_now().ok_or(ShareError::OutOfTurn)?;
    let put = (|| {
        let mut door = dial(&inner.seat)?;
        let keys = inner.seat.keys();
        let made = serde_json::json!({
            "protocol": PROTOCOL,
            "version": inner.seat.version,
            "schema": SCHEMA_VERSION,
            "wrap": hex::encode(seal(&keys.wrap, b"wrap", &seal_key)?),
        });
        door.ask(CREATE, &[&serde_json::to_vec(&made)?], OK)?;
        let sealed = sealed_snapshot(&seal_key, &inner.seat, &document, (&[], &[]), 0)?;
        put_snapshot(&mut door, 0, &sealed, None, &inner.stop)?;
        let hello = live(&mut door, 0)?;
        Ok::<_, ShareError>(Connected {
            door,
            seal: seal_key,
            host: true,
            looks: false,
            hello,
            snapshot: 0,
            bytes: 0,
            people: None,
            activity: Vec::new(),
            notes: Vec::new(),
        })
    })();
    match put {
        Ok(connected) => {
            let live = inner.link_up(connected);
            inner.begin(live)
        }
        Err(e) => {
            inner.store.unshare();
            Err(e)
        }
    }
}

struct Flight {
    /// The head it was made on.
    base: u64,
    /// The edits in it, by number, each as it was sent.
    edits: Vec<(u64, Op)>,
    /// How long it is, deflated, before sealing.
    bytes: usize,
    since: Instant,
    /// When it said it was made, and the compositions its edits name, for
    /// this machine's own list once it is answered.
    at: u64,
    comps: Vec<Uuid>,
    /// How many places in the order it takes: one for each edit, and one
    /// for a batch that is notes and no edit.
    count: u32,
    /// How many of the notes waiting here are in it, from the first.
    notes: usize,
}

impl Flight {
    /// Too big for one message of the server's socket, so the door stores
    /// it first and reads nothing else until it has.
    fn slow(&self) -> bool {
        self.bytes + NONCE + TAG + 21 > MESSAGE_LIMIT
    }

    fn lost(&self) -> bool {
        let patience = self.slow().then(|| patience(self.bytes));
        self.since.elapsed() > patience.unwrap_or(ANSWER)
    }
}

/// Where this machine and the server stand with each other. One lock for
/// all of it, taken for a moment at a time, so the reader and the writer
/// each see the other's last step whole.
struct Line {
    /// Which connection this is about, to tell its writer from the last
    /// one's.
    link: u64,
    head: u64,
    /// The last sequence the server is known to have. Nothing is sent until
    /// `head` is there: an append made on less would be stale.
    behind: u64,
    /// The number of the last edit the server has had from this machine.
    heard: u64,
    /// The batch waiting on its answer. One at a time.
    flight: Option<Flight>,
    /// Nothing is sent before this.
    rest: Instant,
    writable: bool,
    /// The most a batch may come to, halved when the server found one too
    /// large.
    limit: usize,
    /// The most the next batch is made of. Halved when one missed its place
    /// in the order, or was too big for the socket and was lost with the
    /// line, down to [`SMALL_BATCH`], and doubled when one went in. Kept
    /// from one connection to the next.
    piece: usize,
    /// The sequence of the snapshot the server has, as far as this machine
    /// knows, and how many sealed bytes of entries have gone in since.
    snapshot: u64,
    bytes: u64,
    /// The server takes nothing more until a newer snapshot is stored, and
    /// this machine has gone to store one. Nothing is sent meanwhile.
    full: bool,
}

enum Out {
    Frame(Vec<u8>),
    Wake,
}

struct Inner {
    store: Arc<DocumentStore>,
    events: Events,
    seat: Seat,
    /// Which project this is, worked out from the key it is sealed with.
    /// One found again has to be the same, or there is nothing to merge
    /// with.
    project: Uuid,
    /// The key everything stored is sealed with, once the server has given
    /// it or this machine has made it.
    seal: OnceLock<Key>,
    stop: AtomicBool,
    /// A new invite has come, so the wait before the next try is cut short.
    hurry: AtomicBool,
    me: AtomicU32,
    host: AtomicBool,
    link: Mutex<Option<(SyncSender<Out>, TcpStream)>>,
    line: Mutex<Line>,
    /// The numbers of the edits that were on their way when the server was
    /// last lost. It may have taken them all the same, and a copy that
    /// closes before finding out has to be able to ask.
    doubt: Mutex<Vec<u64>>,
    presence: looking::Looking,
    /// What this end last said, while it is changing something, and when.
    /// It is said again every [`SAID_AGAIN`], or the others let go.
    said: Mutex<Option<(Presence, Instant)>>,
    /// When each of the others last said they are changing something.
    changing: Mutex<Vec<(u32, Instant)>>,
    people: Mutex<Vec<Person>>,
    conflicts: Mutex<Vec<Conflict>>,
    /// The edits made since the server was lost, on disk. Taken before the
    /// store's lock, never under it.
    kept: Mutex<Option<Kept>>,
    /// The person has left, or it is over, so nothing more is kept.
    left: AtomicBool,
    discard: AtomicBool,
    packing: AtomicBool,
    /// The server turned an append away, and has not gone. There is no hurry
    /// back to it.
    barred: AtomicBool,
    /// Who changed what. Nothing else is taken while it is held.
    activity: Mutex<Activity>,
    /// How this Lumit stands to the one that keeps the project, while it is
    /// another and this machine is kept out by it.
    apart: Mutex<Option<Versions>>,
    /// When an edit made on a machine that can only look was last taken
    /// back.
    tried: Mutex<Option<Instant>>,
    looks: AtomicBool,
    /// A snapshot of the project was too large for this machine to store,
    /// and none has fitted since.
    too_large: AtomicBool,
    /// The head at which the server turned this machine away for room while
    /// that was so. Nothing goes in there until someone stores a snapshot.
    walled: Mutex<Option<u64>>,
    /// The next return fetches everything: carrying on from what this
    /// machine had did not work.
    whole: AtomicBool,
}

/// A project kept online, as one of the machines in it. Leaving is
/// [`Self::leave`]. A drop is the project closing, which keeps the copy a
/// member for when it is opened again.
pub struct Member {
    inner: Arc<Inner>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
