//! The write-behind disk cache tier for comp frames: one IO thread owning a
//! [`lumit_cache::disk::DiskCache`], so no render ever waits on a file.
//!
//! # In plain terms
//!
//! The disk tier is the bottom of the three-tier cache (docs/06 §5.1): frames
//! that no longer fit on the graphics card or in memory are parked in a folder
//! and read back later, so they survive a heavy edit, a comp switch and — unlike
//! the other two tiers — closing the application. All of that happens on this
//! thread. Nothing here can make a render slower: a store is posted and
//! forgotten, and a load arrives whenever it arrives (docs §5.1: "writes are
//! write-behind on background IO threads; a disk write never blocks a render").
//!
//! Two small pieces of bookkeeping cross back to the owner without a message:
//! [`DiskIo::known`], the set of hashes present (what the cache bar's blue tier
//! draws from, and what the fill checks before deciding to render), and
//! [`DiskIo::used_bytes`], for the meter.
//!
//! **Channel order.** Frames are composited in BGRA on the Windows and macOS
//! zero-copy paths and RGBA everywhere else. A `.kfr` file says which it holds,
//! so a frame goes down and comes back as it is on the machine that made it,
//! and a load on another platform converts it.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

pub const DEFAULT_CAP_BYTES: u64 = 50 * 1024 * 1024 * 1024;

pub enum Cmd {
    /// Point the cache at a folder (None disables the tier — no folder, no
    /// parking). Any previously open cache is closed; the cap survives.
    SetRoot(Option<PathBuf>),
    /// Park a rendered frame (write-behind). `bgra` describes the bytes given,
    /// which may be packed ([`lumit_cache::pack`]). `cost_ms` and `scale_q` are what
    /// the index ranks the frame by when the cap has to take something
    /// (docs/06 §5.3) — a frame that was dear to render is worth keeping over a
    /// cheap one of the same size.
    ///
    /// The bytes come in a shared handle, because the memory tier keeps the same
    /// frame. A frame is 8 MB at 1080p. Thus the two tiers point at one
    /// allocation, and the demotion does not copy it.
    Store {
        hash: u128,
        width: u32,
        height: u32,
        bgra: bool,
        bytes: Arc<Vec<u8>>,
        cost_ms: u32,
        scale_q: u16,
    },
    /// Bring a frame back for the tiers above, in the channel order the caller
    /// will upload it in.
    Load {
        hash: u128,
        bgra: bool,
    },
    /// Set the byte cap (Settings → Performance). Remembered so it also
    /// applies to the cache opened on the next `SetRoot`.
    SetCap(u64),
    /// The most this project may hold for the drive's sake, so parking never
    /// fills it. Worked out for the folder open now, so `SetRoot` forgets it.
    SetRoom(u64),
    Clear,
}

fn own_cap(cap: u64, others: u64, room: u64) -> u64 {
    cap.saturating_sub(others).max(cap / 4).min(room)
}

pub struct LoadedFrame {
    pub hash: u128,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    pub bgra: bool,
}

/// How many frames may be waiting to be written at once.
///
/// **A queue with a hard limit, because the alternative was measured in tens of
/// gigabytes.** Parking is write-behind: the frame's bytes are handed
/// over and forgotten, and the bytes sit in the channel until this thread has
/// swizzled, compressed and written them. Compressing is slower than reading a
/// frame back off the card, so a producer that never checks can hand over
/// frames faster than they leave — and every one of them is a full frame in
/// memory (8 MB at 1080p). Eight is a comfortable working depth and 64 MB of
/// ceiling; past it a park is *refused*, which costs a frame its place on disk
/// and nothing else (it is still on the card and in memory, and it will be
/// offered again).
pub const MAX_PENDING_PARKS: usize = 8;

pub struct DiskIo {
    pub tx: Sender<Cmd>,
    pub loaded: Receiver<LoadedFrame>,
    /// Hashes present on disk, mirrored by the worker so the owner can ask
    /// "is this frame parked?" without touching the filesystem.
    pub known: Arc<Mutex<HashSet<u128>>>,
    /// Bytes stored, as the IO thread last accounted them — the meter's number.
    pub used_bytes: Arc<AtomicU64>,
    /// Hashes handed over for parking and not yet dealt with — see
    /// [`Self::park`]. The IO thread removes each one when it has finished with
    /// it, written or dropped.
    pending: Arc<Mutex<ParkQueue>>,
    roots_sent: u64,
    roots_opened: Arc<AtomicU64>,
}

/// The bookkeeping behind [`DiskIo::park`]: which frames are on their way to
/// disk, and how many may be at once. Its own type so the two rules that keep
/// the write-behind queue bounded — **never the same frame twice**, **never
/// more than [`MAX_PENDING_PARKS`]** — can be read and tested in one place
/// rather than inferred from a lock and a length check.
#[derive(Default)]
pub(crate) struct ParkQueue {
    on_the_way: HashSet<u128>,
}

impl ParkQueue {
    /// Claim a place for `hash`. False when it already has one or the queue is
    /// full — in both cases the caller does not send.
    pub(crate) fn take(&mut self, hash: u128) -> bool {
        if self.on_the_way.len() >= MAX_PENDING_PARKS {
            return false;
        }
        self.on_the_way.insert(hash)
    }

    /// The IO thread has finished with `hash`, written or dropped: its place is
    /// free and it may be offered again.
    pub(crate) fn done(&mut self, hash: u128) {
        self.on_the_way.remove(&hash);
    }

    pub(crate) fn holds(&self, hash: u128) -> bool {
        self.on_the_way.contains(&hash)
    }

    pub(crate) fn len(&self) -> usize {
        self.on_the_way.len()
    }
}

impl DiskIo {
    /// Whether `hash` is parked on disk. Answers false rather than blocking if
    /// the mirror is momentarily contended: a missed disk hit costs a render,
    /// and the render path must never wait on the IO thread's bookkeeping.
    #[must_use]
    pub fn contains(&self, hash: u128) -> bool {
        self.known
            .try_lock()
            .map(|k| k.contains(&hash))
            .unwrap_or(false)
    }

    /// Whether `hash` has been handed over for parking and not yet written.
    ///
    /// **The question the runaway was missing.** A frame counts as parked only
    /// once the write has finished, so between handing it over and the write
    /// landing it looks to every caller exactly like a frame that has never
    /// been offered — and the idle backup, which asks that question every few
    /// milliseconds, read it off the card and handed it over again, and again,
    /// each copy another full frame queued behind a thread already behind. Ask
    /// this as well as [`Self::contains`] and a frame is offered once.
    #[must_use]
    pub fn is_pending(&self, hash: u128) -> bool {
        self.pending
            .try_lock()
            .map(|p| p.holds(hash))
            .unwrap_or(false)
    }

    /// Hand a frame over to be written, unless it is already on its way or the
    /// queue is full ([`MAX_PENDING_PARKS`]). Returns whether it was taken.
    ///
    /// This is the only way to send [`Cmd::Store`]: the bookkeeping that keeps
    /// the queue bounded lives here, so a caller cannot bypass it by accident.
    #[allow(clippy::too_many_arguments)]
    pub fn park(
        &self,
        hash: u128,
        width: u32,
        height: u32,
        bgra: bool,
        bytes: Arc<Vec<u8>>,
        cost_ms: u32,
        scale_q: u16,
    ) -> bool {
        {
            // A contended queue means "cannot tell", and the safe answer to
            // "cannot tell" is to not hand over another copy.
            let Ok(mut pending) = self.pending.try_lock() else {
                return false;
            };
            if !pending.take(hash) {
                return false;
            }
        }
        if self
            .tx
            .send(Cmd::Store {
                hash,
                width,
                height,
                bgra,
                bytes,
                cost_ms,
                scale_q,
            })
            .is_err()
        {
            // The thread is gone; nothing will ever clear this entry.
            if let Ok(mut pending) = self.pending.try_lock() {
                pending.done(hash);
            }
            return false;
        }
        true
    }

    #[must_use]
    pub fn pending_parks(&self) -> usize {
        self.pending.try_lock().map(|p| p.len()).unwrap_or(0)
    }

    #[must_use]
    pub fn stats(&self) -> (u64, u64) {
        let entries = self.known.try_lock().map(|k| k.len() as u64).unwrap_or(0);
        (self.used_bytes.load(Ordering::Relaxed), entries)
    }

    pub fn set_root(&mut self, root: Option<PathBuf>) {
        if self.tx.send(Cmd::SetRoot(root)).is_ok() {
            self.roots_sent += 1;
        }
    }

    #[must_use]
    pub fn used_once_open(&self) -> Option<u64> {
        (self.roots_opened.load(Ordering::Acquire) >= self.roots_sent)
            .then(|| self.used_bytes.load(Ordering::Relaxed))
    }
}

fn in_order(
    mut frame: lumit_cache::disk::DiskFrame,
    bgra: bool,
) -> Option<lumit_cache::disk::DiskFrame> {
    if frame.bgra != bgra {
        let plain = lumit_cache::pack::pixels(&frame.bytes, frame.width, frame.height)?;
        frame.bytes = plain.into_owned();
        swizzle_rb(&mut frame.bytes);
        frame.bgra = bgra;
    }
    Some(frame)
}

fn swizzle_rb(bytes: &mut [u8]) {
    for px in bytes.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
}

/// Spawn the worker. It exits when the sender side drops.
pub fn spawn() -> DiskIo {
    let (tx, rx) = std::sync::mpsc::channel::<Cmd>();
    let (loaded_tx, loaded) = std::sync::mpsc::channel();
    let known: Arc<Mutex<HashSet<u128>>> = Arc::default();
    let used_bytes: Arc<AtomicU64> = Arc::default();
    let pending: Arc<Mutex<ParkQueue>> = Arc::default();
    let roots_opened: Arc<AtomicU64> = Arc::default();
    let known_worker = known.clone();
    let used_worker = used_bytes.clone();
    let pending_worker = pending.clone();
    let opened_worker = roots_opened.clone();
    let (discard_tx, discard) = std::sync::mpsc::sync_channel::<u128>(64);
    std::thread::Builder::new()
        .name("nebula-disk".into())
        .spawn(move || {
            let mut cache: Option<lumit_cache::disk::DiskCache> = None;
            // The desired cap, so it survives project switches (a fresh
            // cache is opened per `SetRoot`) rather than resetting.
            let mut cap = DEFAULT_CAP_BYTES;
            let mut room = u64::MAX;
            // What the other projects beside the open one still hold, which
            // the cap is shared with, and the folder they are measured from.
            let mut others = 0u64;
            let mut open_root: Option<PathBuf> = None;
            let mut waiting: std::collections::VecDeque<Cmd> = Default::default();
            loop {
                if waiting.is_empty() {
                    match rx.recv() {
                        Ok(cmd) => waiting.push_back(cmd),
                        Err(_) => break,
                    }
                }
                waiting.extend(rx.try_iter());
                // A read is a picture somebody is about to be shown and a
                // write is nobody waiting, so a read goes ahead of the writes
                // queued before it. Taken in turn, a run of writes held the
                // reads of a playing span up until their frames had been
                // composited again. Never ahead of anything else, as a read
                // asked for after a change of folder is of the new folder,
                // and never ahead of the write of the frame it asks for.
                let first_other = waiting
                    .iter()
                    .position(|cmd| !matches!(cmd, Cmd::Store { .. }));
                let next = first_other
                    .filter(|&at| match &waiting[at] {
                        Cmd::Load { hash, .. } => !waiting.iter().take(at).any(
                            |cmd| matches!(cmd, Cmd::Store { hash: stored, .. } if stored == hash),
                        ),
                        _ => false,
                    })
                    .unwrap_or(0);
                let Some(cmd) = waiting.remove(next) else {
                    continue;
                };
                for hash in discard.try_iter() {
                    if let Some(c) = &mut cache {
                        c.remove(hash);
                    }
                }
                let opens = matches!(cmd, Cmd::SetRoot(_));
                match cmd {
                    Cmd::SetRoot(root) => {
                        // Snapshot the index of the cache being closed: its log
                        // already carries everything, but folding it in now keeps
                        // the next open cheap.
                        if let Some(c) = &mut cache {
                            c.flush_index();
                        }
                        open_root.clone_from(&root);
                        room = u64::MAX;
                        cache = root.map(|r| {
                            let mut c = lumit_cache::disk::DiskCache::open(r.clone(), cap);
                            others = lumit_cache::disk::make_room_beside(&r, c.used_bytes(), cap);
                            c.set_cap(own_cap(cap, others, room));
                            c
                        });
                        let hashes = cache.as_ref().map(|c| c.known_hashes()).unwrap_or_default();
                        if let Ok(mut k) = known_worker.lock() {
                            k.clear();
                            k.extend(hashes);
                        }
                    }
                    Cmd::SetCap(_) | Cmd::SetRoom(_) => {
                        let new_cap = matches!(cmd, Cmd::SetCap(_));
                        match cmd {
                            Cmd::SetCap(bytes) => cap = bytes,
                            Cmd::SetRoom(bytes) => room = bytes,
                            _ => {}
                        }
                        if let Some(c) = &mut cache {
                            // A new cap can mean another project has to go.
                            if let (true, Some(r)) = (new_cap, &open_root) {
                                others =
                                    lumit_cache::disk::make_room_beside(r, c.used_bytes(), cap);
                            }
                            c.set_cap(own_cap(cap, others, room));
                            // Lowering the cap evicts, so the mirror has to
                            // follow or the bar promises what was just deleted.
                            if let Ok(mut k) = known_worker.lock() {
                                k.clear();
                                k.extend(c.known_hashes());
                            }
                        }
                    }
                    Cmd::Clear => {
                        if let Some(c) = &mut cache {
                            c.clear();
                            c.flush_index();
                        }
                        if let Ok(mut k) = known_worker.lock() {
                            k.clear();
                        }
                    }
                    Cmd::Store {
                        hash,
                        width,
                        height,
                        bgra,
                        bytes,
                        cost_ms,
                        scale_q,
                    } => {
                        // Whatever happens below — written, dropped for want of
                        // a folder, or the cap taking it straight back out —
                        // this frame is no longer on its way, and the producer
                        // is free to offer it again. Cleared before the work so
                        // an early return cannot leak the entry (a leaked one
                        // would stop that frame ever being parked again).
                        let done = |hash: u128| {
                            if let Ok(mut p) = pending_worker.lock() {
                                p.done(hash);
                            }
                        };
                        let Some(c) = &mut cache else {
                            done(hash);
                            continue;
                        };
                        let gone = c.store(lumit_cache::disk::Parked {
                            hash,
                            width,
                            height,
                            bytes: &bytes,
                            bgra,
                            cost_ms,
                            scale_q,
                        });
                        // The store may have evicted to stay under the cap, this
                        // frame included, and the cache bar must not go on
                        // promising those.
                        if let Ok(mut k) = known_worker.lock() {
                            if c.contains(hash) {
                                k.insert(hash);
                            }
                            for hash in &gone {
                                k.remove(hash);
                            }
                        }
                        // After the mirror, so a producer that sees the frame
                        // leave the queue also sees it on disk — never a moment
                        // where it is in neither and gets offered again.
                        done(hash);
                    }
                    Cmd::Load { hash, bgra } => {
                        let read = cache.as_mut().and_then(|c| c.read(hash));
                        let (sent, known) = (loaded_tx.clone(), known_worker.clone());
                        let corrupt = read.is_some().then(|| discard_tx.clone());
                        rayon::spawn(move || {
                            let parse = |bytes: Vec<u8>| {
                                std::panic::catch_unwind(|| lumit_cache::disk::parse_kfr(&bytes))
                                    .ok()
                                    .flatten()
                                    .and_then(|f| in_order(f, bgra))
                            };
                            match read.and_then(parse) {
                                Some(f) => {
                                    let bytes = f.bytes;
                                    let _ = sent.send(LoadedFrame {
                                        hash,
                                        width: f.width,
                                        height: f.height,
                                        bytes,
                                        bgra,
                                    });
                                }
                                None => {
                                    // Missing or corrupt-discarded: unmirror it
                                    // so the fill falls back to rendering.
                                    if let Ok(mut k) = known.lock() {
                                        k.remove(&hash);
                                    }
                                    if let Some(corrupt) = corrupt {
                                        let _ = corrupt.try_send(hash);
                                    }
                                }
                            }
                        });
                    }
                }
                used_worker.store(
                    cache.as_ref().map(|c| c.used_bytes()).unwrap_or(0),
                    Ordering::Relaxed,
                );
                if opens {
                    opened_worker.fetch_add(1, Ordering::Release);
                }
            }
        })
        .ok();
    DiskIo {
        tx,
        loaded,
        known,
        used_bytes,
        pending,
        roots_sent: 0,
        roots_opened,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32) -> Vec<u8> {
        (0..(w * h * 4)).map(|i| (i % 251) as u8).collect()
    }

    /// **The runaway.** Parking is write-behind, so a frame is not on
    /// disk — and so does not answer `contains` — until the write lands. The
    /// idle backup asks that question every couple of milliseconds, so without
    /// a second question every frame in the queue looked like one that had
    /// never been offered: it was read off the card and handed over again, and
    /// again, each copy a whole frame of memory queued behind a thread already
    /// behind. The application reached 81 GB sitting idle on a Mac.
    ///
    /// The two rules that stop it, tested where they live rather than through
    /// a thread whose timing no test may depend on.
    #[test]
    fn a_frame_is_only_ever_on_its_way_down_once() {
        let mut queue = ParkQueue::default();
        assert!(queue.take(1), "the first offer is taken");
        assert!(!queue.take(1), "the same frame is not queued twice");
        assert!(queue.holds(1));
        assert_eq!(queue.len(), 1);

        queue.done(1);
        assert!(!queue.holds(1));
        assert!(queue.take(1), "and once written it may be offered again");
    }

    #[test]
    fn the_write_queue_has_a_hard_ceiling() {
        let mut queue = ParkQueue::default();
        for hash in 0..MAX_PENDING_PARKS as u128 {
            assert!(queue.take(hash), "room for {hash}");
        }
        assert_eq!(queue.len(), MAX_PENDING_PARKS);
        assert!(
            !queue.take(999),
            "past the ceiling a park is refused — the frame keeps its place on \
             the card and in memory, and is offered again later"
        );
        queue.done(0);
        assert!(queue.take(999));
        assert_eq!(queue.len(), MAX_PENDING_PARKS);
    }

    #[test]
    fn a_parked_frame_comes_back_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        let io = spawn();
        io.tx
            .send(Cmd::SetRoot(Some(dir.path().to_path_buf())))
            .unwrap();
        let bytes = frame(8, 4);
        io.tx
            .send(Cmd::Store {
                hash: 42,
                width: 8,
                height: 4,
                bgra: false,
                bytes: Arc::new(bytes.clone()),
                cost_ms: 8,
                scale_q: 1000,
            })
            .unwrap();
        io.tx
            .send(Cmd::Load {
                hash: 42,
                bgra: false,
            })
            .unwrap();

        let got = io
            .loaded
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the parked frame comes back");
        assert_eq!(got.hash, 42);
        assert_eq!((got.width, got.height), (8, 4));
        assert_eq!(lumit_cache::pack::pixels(&got.bytes, 8, 4).unwrap(), bytes);
        assert!(io.contains(42), "and the mirror knows it is parked");
        let (used, entries) = io.stats();
        assert!(used > 0 && entries == 1);

        io.tx
            .send(Cmd::Load {
                hash: 7,
                bgra: false,
            })
            .unwrap();
        assert!(io
            .loaded
            .recv_timeout(std::time::Duration::from_millis(300))
            .is_err());

        let mut dirs = vec![dir.path().to_path_buf()];
        let mut kfr = None;
        while let Some(d) = dirs.pop() {
            for p in std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()) {
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "kfr") {
                    kfr = Some(p);
                }
            }
        }
        std::fs::write(kfr.expect("the parked file"), b"not a frame").unwrap();
        io.tx
            .send(Cmd::Load {
                hash: 42,
                bgra: false,
            })
            .unwrap();
        assert!(io
            .loaded
            .recv_timeout(std::time::Duration::from_millis(300))
            .is_err());
        io.tx
            .send(Cmd::Store {
                hash: 42,
                width: 8,
                height: 4,
                bgra: false,
                bytes: Arc::new(bytes.clone()),
                cost_ms: 8,
                scale_q: 1000,
            })
            .unwrap();
        io.tx
            .send(Cmd::Load {
                hash: 42,
                bgra: false,
            })
            .unwrap();
        let again = io
            .loaded
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("a corrupt file is discarded and parked afresh");
        let back = lumit_cache::pack::pixels(&again.bytes, 8, 4).unwrap();
        assert_eq!(&back[..], &bytes[..]);

        // A missing frame sends nothing back, so nothing says the clear is done.
        // Its own time on a busy machine, then, which is what the wait is for.
        io.tx.send(Cmd::Clear).unwrap();
        let began = std::time::Instant::now();
        while io.contains(42) {
            assert!(
                began.elapsed() < std::time::Duration::from_secs(30),
                "Clear cache empties the tier"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}
