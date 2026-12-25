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
mod reads;

use lumit_cache::disk::codec::{Miss, Pixels};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};

pub const DEFAULT_CAP_BYTES: u64 = 50 * 1024 * 1024 * 1024;

enum Cmd {
    /// Point the cache at a folder (None disables the tier — no folder, no
    /// parking). Any previously open cache is closed; the cap survives.
    SetRoot(Option<PathBuf>),
    Store {
        hash: u128,
        width: u32,
        height: u32,
        bgra: bool,
        bytes: Arc<Vec<u8>>,
        cost_ms: u32,
        scale_q: u16,
    },
    Read(u128, Option<Miss>),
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

pub const MAX_PENDING_READS: usize = 8;
pub const MAX_PENDING_PARKS: usize = 8;

pub struct DiskIo {
    tx: SyncSender<Cmd>,
    ledger: Arc<lumit_budget::Ledger>,
    readers: OnceLock<reads::Readers>,
    preview_buffer_limit: u64,
    root: Option<Arc<PathBuf>>,
    epoch: u64,
    active: Arc<AtomicU64>,
    /// Hashes present on disk, mirrored by the worker so the owner can ask
    /// "is this frame parked?" without touching the filesystem.
    known: Arc<Mutex<HashSet<u128>>>,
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
    fn active(&self) -> bool {
        self.active.load(Ordering::Acquire) == self.epoch
    }

    pub fn set_root(&mut self, root: Option<PathBuf>) -> bool {
        if self.tx.try_send(Cmd::SetRoot(root.clone())).is_err() {
            return false;
        }
        self.roots_sent += 1;
        self.root = root.map(Arc::new);
        self.epoch = self.epoch.wrapping_add(1);
        self.readers.take();
        true
    }

    pub fn clear(&mut self) -> bool {
        if self.tx.try_send(Cmd::Clear).is_err() {
            return false;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.readers.take();
        true
    }

    pub fn set_cap(&self, bytes: u64) -> bool {
        self.tx.try_send(Cmd::SetCap(bytes)).is_ok()
    }

    pub fn set_room(&self, bytes: u64) -> bool {
        self.tx.try_send(Cmd::SetRoom(bytes)).is_ok()
    }

    pub fn cancel_reads(&self) {
        if let Some(readers) = self.readers.get() {
            readers.cancel();
        }
    }

    pub fn request(&self, hash: u128, bgra: bool) -> bool {
        let Some(root) = self.root.as_ref().filter(|_| self.contains(hash)) else {
            return false;
        };
        self.readers
            .get_or_init(|| reads::Readers::start(&self.ledger, self.preview_buffer_limit))
            .request(root, hash, bgra)
    }

    pub fn poll(&self) -> Option<(u128, Option<Pixels>)> {
        let (hash, result) = self.readers.get()?.poll()?;
        let _ = self
            .tx
            .try_send(Cmd::Read(hash, result.as_ref().err().copied()));
        Some((hash, result.ok()))
    }

    /// Whether `hash` is parked on disk. Answers false rather than blocking if
    /// the mirror is momentarily contended: a missed disk hit costs a render,
    /// and the render path must never wait on the IO thread's bookkeeping.
    #[must_use]
    pub fn contains(&self, hash: u128) -> bool {
        self.active()
            && self
                .known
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
        if self.root.is_none() || self.contains(hash) {
            return true;
        }
        let Ok(mut pending) = self.pending.try_lock() else {
            return false;
        };
        if !pending.take(hash) {
            return false;
        }
        if self
            .tx
            .try_send(Cmd::Store {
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
            pending.done(hash);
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
        if !self.active() {
            return (0, 0);
        }
        let entries = self.known.try_lock().map(|k| k.len() as u64).unwrap_or(0);
        (self.used_bytes.load(Ordering::Relaxed), entries)
    }

    #[must_use]
    pub fn used_once_open(&self) -> Option<u64> {
        (self.roots_opened.load(Ordering::Acquire) >= self.roots_sent)
            .then(|| self.used_bytes.load(Ordering::Relaxed))
    }
}

fn update_mirror(known: &Mutex<HashSet<u128>>, cache: Option<&lumit_cache::disk::DiskCache>) {
    let fresh = cache
        .map(|c| c.known_hashes().into_iter().collect())
        .unwrap_or_default();
    if let Ok(mut keys) = known.lock() {
        *keys = fresh;
    }
}

pub fn spawn(ledger: Arc<lumit_budget::Ledger>, preview_buffer_limit: u64) -> DiskIo {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Cmd>(MAX_PENDING_PARKS + 32);
    let active = Arc::new(AtomicU64::new(0));
    let published = Arc::clone(&active);
    let memory = Arc::clone(&ledger);
    let known: Arc<Mutex<HashSet<u128>>> = Arc::default();
    let used_bytes: Arc<AtomicU64> = Arc::default();
    let pending: Arc<Mutex<ParkQueue>> = Arc::default();
    let roots_opened: Arc<AtomicU64> = Arc::default();
    let known_worker = known.clone();
    let opened_worker = roots_opened.clone();
    let used_worker = used_bytes.clone();
    let pending_worker = pending.clone();
    std::thread::Builder::new()
        .name("lumit-cache-write".into())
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
            while let Ok(cmd) = rx.recv() {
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
                            let mut c = lumit_cache::disk::DiskCache::with_ledger(
                                r.clone(),
                                cap,
                                memory.clone(),
                            );
                            others = lumit_cache::disk::make_room_beside(&r, c.used_bytes(), cap);
                            c.set_cap(own_cap(cap, others, room));
                            c
                        });
                        update_mirror(&known_worker, cache.as_ref());
                        published.fetch_add(1, Ordering::Release);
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
                            update_mirror(&known_worker, Some(c));
                        }
                    }
                    Cmd::Clear => {
                        if let Some(c) = &mut cache {
                            c.clear();
                            c.flush_index();
                        }
                        update_mirror(&known_worker, None);
                        published.fetch_add(1, Ordering::Release);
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
                        if let Some(c) = &mut cache {
                            let write = crate::profile::viewer::Transfer::start();
                            let before = c.len();
                            let present = c.contains(hash);
                            c.store(lumit_cache::disk::Parked {
                                hash,
                                width,
                                height,
                                bgra,
                                bytes: &bytes,
                                cost_ms,
                                scale_q,
                            });
                            if c.len() > before {
                                if let Ok(mut mirror) = known_worker.lock() {
                                    mirror.insert(hash);
                                }
                            } else if c.len() < before || (!present && c.contains(hash)) {
                                update_mirror(&known_worker, Some(c));
                            }
                            write.record("disk_store", bytes.len() as u64, 0);
                        }
                        if let Ok(mut writes) = pending_worker.lock() {
                            writes.done(hash);
                        }
                    }
                    Cmd::Read(hash, miss) => {
                        if let Some(c) = &mut cache {
                            c.finish_read(hash, miss);
                            if miss == Some(Miss::Invalid) {
                                if let Ok(mut mirror) = known_worker.lock() {
                                    mirror.remove(&hash);
                                }
                            }
                        }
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
        ledger,
        readers: OnceLock::new(),
        preview_buffer_limit,
        root: None,
        epoch: 0,
        active,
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
        let mut io = spawn(lumit_budget::Ledger::new(), 0);
        assert!(io.set_root(Some(dir.path().to_path_buf())));
        let bytes = frame(8, 4);
        assert!(io.park(42, 8, 4, true, Arc::new(bytes.clone()), 8, 1000));
        let start = std::time::Instant::now();
        while !io.contains(42) {
            assert!(start.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(io.request(42, false));
        io.cancel_reads();
        assert!(io.request(42, true));
        let (hash, got) = loop {
            if let Some(frame) = io.poll() {
                break frame;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(15));
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(hash, 42);
        let got = got.unwrap();
        assert!(got.bgra);
        assert_eq!((got.width, got.height), (8, 4));
        assert_eq!(got.bytes, bytes);
        assert!(io.contains(42), "and the mirror knows it is parked");
        let (used, entries) = io.stats();
        assert!(used > 0 && entries == 1);

        assert!(!io.request(7, false));

        let wait = |done: &mut dyn FnMut() -> bool| {
            while !done() {
                assert!(start.elapsed() < std::time::Duration::from_secs(20));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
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
        assert!(io.request(42, false));
        let mut read = None;
        wait(&mut || {
            read = io.poll();
            read.is_some()
        });
        assert!(matches!(read, Some((42, None))));
        wait(&mut || !io.contains(42));
        wait(&mut || io.park(42, 8, 4, true, Arc::new(bytes.clone()), 8, 1000));
        wait(&mut || io.contains(42));
        assert!(io.request(42, true));
        wait(&mut || {
            read = io.poll();
            read.is_some()
        });
        let again = read.and_then(|(_, frame)| frame);
        let again = again.expect("a corrupt file is discarded and parked afresh");
        assert_eq!(again.bytes, bytes);

        assert!(io.request(42, false));
        assert!(io.clear());
        while !io.active() {
            assert!(start.elapsed() < std::time::Duration::from_secs(20));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!io.contains(42));
        assert!(io.poll().is_none());
    }
}
