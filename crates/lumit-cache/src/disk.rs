//! The disk cache tier (docs/06-RENDER-PIPELINE.md §5.4): rendered frames in
//! the project's sidecar folder, deletable at any time with no correctness
//! effect.
//!
//! In plain terms: frames the RAM cache would forget are parked on disk in a
//! `<project>.lum-cache/` folder next to the project file. Each frame is one
//! small file named by its content hash, so looking one up is "does this file
//! exist" — no database needed (the spec's `index.db` is a later speed-up;
//! the layout here is exactly the one it would index). Anything unreadable —
//! corrupt, truncated, from a future version — is silently deleted and simply
//! re-rendered: the cache can never make a frame wrong, only faster.
//!
//! Layout per the spec: `frames/<first two hex chars>/<hash>.kfr`, each file
//! a small header (magic, version, dimensions, pixel format, colourspace)
//! followed by the frame, packed as [`crate::pack`] says. Format 1, from before
//! that, holds LZ4-compressed RGBA8 and is still read. The format field is there
//! so a new kind of frame can join.

use crate::pack;
use std::borrow::Cow;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use twox_hash::XxHash3_64;

const MAGIC: [u8; 4] = *b"KFR1";
/// Pixel format tag: 8-bit RGBA, display-referred sRGB.
const FORMAT_RGBA8: u32 = 1;
const FORMAT_PACKED_RGBA8: u32 = 4;
const FORMAT_PACKED_BGRA8: u32 = 5;
const COLOURSPACE_SRGB: u32 = 1;
/// Header: magic + format + colourspace + width + height (5 × 4 bytes).
const HEADER_LEN: usize = 20;
const SUM_LEN: usize = 8;

pub struct Parked<'a> {
    pub hash: u128,
    pub width: u32,
    pub height: u32,
    /// The frame, plain or packed ([`crate::pack`]).
    pub bytes: &'a [u8],
    pub bgra: bool,
    /// What the frame cost to render, in milliseconds. Feeds the
    /// cheap-to-remake half of the eviction score.
    pub cost_ms: u32,
    /// The preview scale it was made at, in thousandths.
    pub scale_q: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFrame {
    pub width: u32,
    pub height: u32,
    /// The frame, plain or packed ([`crate::pack`]).
    pub bytes: Vec<u8>,
    pub bgra: bool,
}

/// The sidecar cache folder for a project file: `<project>.lum-cache/`
/// beside it (docs/10-FILE-FORMAT.md). None when the path has no file name.
pub fn sidecar_root(project_path: &Path) -> Option<PathBuf> {
    let name = project_path.file_name()?.to_str()?;
    Some(project_path.with_file_name(format!("{name}-cache")))
}

/// Where a project's disk cache should live, honouring the user's Settings →
/// Performance → Cache "cache root folder" override (docs/07-UI-SPEC.md §15).
///
/// In plain terms: by default the cache sits next to the project file, same
/// as always (`override_root` is `None`, delegates straight to
/// [`sidecar_root`]). When the user picks a folder instead — to park the
/// cache on a faster drive — this returns a folder under *that* root, named
/// after the project's file stem plus a short hash of its full canonical
/// path, e.g. `<override_root>/comp1-9f3a21bc-cache`. The hash exists purely
/// to keep two different projects that happen to share a file name (e.g.
/// `comp1.lum` in two different folders) from colliding on one cache folder;
/// the stem stays in the name so the folder is still recognisable by eye.
pub fn cache_root_for(project_path: &Path, override_root: Option<&Path>) -> Option<PathBuf> {
    let Some(root) = override_root else {
        return sidecar_root(project_path);
    };
    let stem = project_path.file_stem()?.to_str()?;
    // Canonicalize so the hash is stable regardless of how the path was
    // spelled (relative vs absolute, `.`/`..` segments, case on Windows);
    // fall back to the given path unchanged if that fails (e.g. the file
    // doesn't exist yet) rather than panicking or losing the entry.
    let canonical = project_path
        .canonicalize()
        .unwrap_or_else(|_| project_path.to_path_buf());
    // A stable FNV-1a hash over the path bytes, NOT `DefaultHasher`: SipHash's
    // algorithm and seeding are not guaranteed stable across Rust releases, so a
    // toolchain bump would silently rename every override cache folder — cold
    // caches and orphaned `-cache` dirs. FNV is fixed for all time.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in canonical.to_string_lossy().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Some(root.join(format!("{stem}-{:08x}-cache", hash as u32)))
}

/// The disk tier. All operations are best-effort and silent about IO trouble
/// (a failed write just means the frame is re-rendered later); nothing here
/// panics. One instance is meant to be owned by a single IO thread.
pub struct DiskCache {
    root: PathBuf,
    cap_bytes: u64,
    /// What is here, how big, how dear, and when it was last wanted — so
    /// presence, the byte total and the eviction order are all answered without
    /// walking the folder (docs/06 §5.4).
    index: crate::index::FrameIndex,
}

impl DiskCache {
    /// Open (or prepare) the cache under `root`.
    ///
    /// The index is read if it is there; if it is missing or unreadable — a first
    /// run, a cache from a build that had none, a half-written file — the folder
    /// is walked once and the index rebuilt from it, which is the spec's
    /// "rebuilt by scan" (docs/06 §5.4). A folder with frames in it and an empty
    /// index counts as needing a rebuild, so an index that loses everything can
    /// never quietly orphan the files it forgot.
    pub fn open(root: PathBuf, cap_bytes: u64) -> Self {
        let mut index = crate::index::FrameIndex::open(root.clone());
        let frames = root.join("frames");
        if index.needs_scan() && frames.is_dir() {
            index.rebuild_from_scan(&frames);
        }
        Self {
            root,
            cap_bytes,
            index,
        }
    }

    pub fn used_bytes(&self) -> u64 {
        self.index.used_bytes()
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn known_hashes(&self) -> Vec<u128> {
        self.index.hashes().collect()
    }

    /// Write the index's snapshot out — at a quiet moment, or before closing.
    /// Everything since the last one is already in its log, so this is a
    /// tidying-up rather than a durability requirement.
    pub fn flush_index(&mut self) {
        self.index.write_snapshot();
    }

    fn path_for(&self, hash: u128) -> PathBuf {
        let hex = format!("{hash:032x}");
        self.root
            .join("frames")
            .join(&hex[..2])
            .join(format!("{hex}.kfr"))
    }

    /// Whether a frame is parked, from the index rather than the filesystem.
    /// Contents unverified — corruption is discovered and discarded at load, and
    /// a file deleted behind the cache's back is dropped from the index then too.
    pub fn contains(&self, hash: u128) -> bool {
        self.index.contains(hash)
    }

    /// Park a frame on disk (write-behind). Errors are swallowed: a frame
    /// that fails to store is re-rendered next time. Answers which frames went.
    pub fn store(&mut self, frame: Parked<'_>) -> Vec<u128> {
        let Parked {
            hash,
            width,
            height,
            bytes,
            bgra,
            cost_ms,
            scale_q,
        } = frame;
        let packed = if pack::is_whole(bytes, width, height) {
            Cow::Borrowed(bytes)
        } else if let Some(packed) = pack::pack(bytes, width, height) {
            Cow::Owned(packed)
        } else {
            return Vec::new();
        };
        if self.index.contains(hash) {
            // Content-addressed: already present means identical. Count the ask
            // as use, so a frame kept alive by being wanted is not evicted as
            // though it were forgotten.
            self.index.touch(hash, crate::index::now_secs());
            return Vec::new();
        }
        let path = self.path_for(hash);
        let Some(dir) = path.parent() else {
            return Vec::new();
        };
        if fs::create_dir_all(dir).is_err() {
            return Vec::new();
        }
        let mut buf = Vec::with_capacity(HEADER_LEN + packed.len() + SUM_LEN);
        buf.extend_from_slice(&MAGIC);
        let format = if bgra {
            FORMAT_PACKED_BGRA8
        } else {
            FORMAT_PACKED_RGBA8
        };
        buf.extend_from_slice(&format.to_le_bytes());
        buf.extend_from_slice(&COLOURSPACE_SRGB.to_le_bytes());
        buf.extend_from_slice(&width.to_le_bytes());
        buf.extend_from_slice(&height.to_le_bytes());
        buf.extend_from_slice(&packed);
        buf.extend_from_slice(&XxHash3_64::oneshot(&buf).to_le_bytes());
        // Write to a sibling temp name then rename, so a torn write can never
        // look like a valid entry.
        let tmp = path.with_extension("kfr.tmp");
        let write = fs::File::create(&tmp)
            .and_then(|mut f| f.write_all(&buf))
            .and_then(|()| fs::rename(&tmp, &path));
        match write {
            Ok(()) => {
                self.index.put(
                    hash,
                    crate::index::IndexEntry {
                        bytes: buf.len() as u64,
                        cost_ms: cost_ms.max(1),
                        scale_q,
                        last_used: crate::index::now_secs(),
                    },
                );
                self.enforce_cap()
            }
            Err(_) => {
                let _ = fs::remove_file(&tmp);
                Vec::new()
            }
        }
    }

    /// Load a frame back, or None. Anything unreadable — bad magic, unknown
    /// format, truncation, failed decompression, wrong pixel count — deletes
    /// the entry and returns None (the spec's silent discard).
    pub fn load(&mut self, hash: u128) -> Option<DiskFrame> {
        let parsed = parse_kfr(&self.read(hash)?);
        if parsed.is_none() {
            self.remove(hash);
        }
        parsed
    }

    pub fn read(&mut self, hash: u128) -> Option<Vec<u8>> {
        let path = self.path_for(hash);
        let mut bytes = Vec::new();
        if fs::File::open(&path)
            .and_then(|mut f| f.read_to_end(&mut bytes))
            .is_err()
        {
            // Not there, or unreadable. Either way the index must stop claiming
            // it: a folder emptied by hand, or reclaimed by the operating
            // system, would otherwise leave every entry promising a frame that
            // cannot be served.
            self.remove(hash);
            return None;
        }
        // Wanted, so no longer stale: this is what keeps a frame the user
        // keeps returning to from being evicted ahead of one nobody asks for.
        self.index.touch(hash, crate::index::now_secs());
        Some(bytes)
    }

    /// Drop one entry (corruption discard, or external invalidation). The index
    /// forgets it whether or not the file was there to delete — a file removed
    /// behind the cache's back must not stay in the index promising a frame.
    pub fn remove(&mut self, hash: u128) {
        let _ = fs::remove_file(self.path_for(hash));
        self.index.remove(hash);
    }

    /// Delete every entry (Settings → Clear cache). The folder itself stays, so
    /// the tier keeps working; only the frames go. Best-effort like everything
    /// here: a file that will not delete is left, and the next scan counts it.
    pub fn clear(&mut self) {
        let frames = self.root.join("frames");
        remove_named(&frames, 1, &[".kfr", ".kfr.tmp"]);
        // Whatever survived deletion is what the index should now describe, so
        // the totals cannot drift from the folder on a partial clear.
        self.index.rebuild_from_scan(&frames);
    }

    pub fn set_cap(&mut self, cap_bytes: u64) {
        self.cap_bytes = cap_bytes;
        self.enforce_cap();
    }

    /// Evict until the total fits the cap, worst-scoring entry first — **stale ×
    /// large ÷ cheap-to-remake**, the same policy the tiers above use (docs/06
    /// §5.3), which is what the index exists to make possible. Before it, this
    /// walked the folder and could only sort by modification time.
    fn enforce_cap(&mut self) -> Vec<u128> {
        let now = crate::index::now_secs();
        let gone = self.index.victims(self.cap_bytes, now);
        for &hash in &gone {
            self.remove(hash);
        }
        gone
    }
}

fn remove_named(dir: &Path, deep: usize, ends: &[&str]) -> bool {
    let mut gone = true;
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        if kind.is_dir() && deep > 0 {
            gone &= remove_named(&entry.path(), deep - 1, ends);
        } else if kind.is_file() && ends.iter().any(|end| name.to_string_lossy().ends_with(end)) {
            gone &= fs::remove_file(entry.path()).is_ok();
        }
    }
    let _ = fs::remove_dir(dir);
    gone
}

fn empty_cache(root: &Path) -> bool {
    if !remove_named(&root.join("frames"), 1, &[".kfr", ".kfr.tmp"]) {
        return false;
    }
    remove_named(&root.join("sim"), 2, &[".sim", ".air", ".part"]);
    for file in ["index.bin", "index.bin.tmp", "index.log"] {
        let _ = fs::remove_file(root.join(file));
    }
    let _ = fs::remove_dir(root);
    true
}

/// How long since its last write a project's cache has to have sat before it
/// may be emptied to make room for another, since one written more recently
/// may be open in another Lumit.
const IN_USE_SECS: u64 = 10 * 60;

/// Make room for the project cached in `root` among the other project caches
/// in the same folder, so the cap is one total for all of them rather than one
/// each. The least recently used are emptied first, whole, until the others
/// and `own_bytes` fit `cap_bytes`. Answers what the others still hold.
///
/// Only folders that hold frames and an index written here count, and only
/// what Lumit wrote in them goes. LaTeX writes an `index.log` too.
///
/// ponytail: the delete runs on the caller's thread, a few seconds for a big
/// folder. Move it to a thread of its own if opening a project feels it.
pub fn make_room_beside(root: &Path, own_bytes: u64, cap_bytes: u64) -> u64 {
    let Some(entries) = root.parent().and_then(|p| fs::read_dir(p).ok()) else {
        return 0;
    };
    let now = std::time::SystemTime::now();
    let mut others: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p != root && crate::index::is_ours(p))
        .filter_map(|p| {
            let written = ["index.bin", "index.log"]
                .iter()
                .filter_map(|f| fs::metadata(p.join(f)).and_then(|m| m.modified()).ok())
                .max()?;
            let bytes = crate::index::FrameIndex::open(p.clone()).used_bytes();
            Some((written, bytes, p))
        })
        .collect();
    others.sort_by_key(|(written, ..)| *written);
    let mut held: u64 = others.iter().map(|(_, bytes, _)| bytes).sum();
    for (written, bytes, path) in &others {
        if held.saturating_add(own_bytes) <= cap_bytes {
            break;
        }
        let idle = now.duration_since(*written).map_or(0, |d| d.as_secs());
        if idle < IN_USE_SECS {
            continue;
        }
        if empty_cache(path) {
            held = held.saturating_sub(*bytes);
        }
    }
    held
}

pub fn parse_kfr(bytes: &[u8]) -> Option<DiskFrame> {
    if bytes.len() < HEADER_LEN || bytes[..4] != MAGIC {
        return None;
    }
    let word = |i: usize| -> u32 {
        let mut b = [0u8; 4];
        b.copy_from_slice(&bytes[i..i + 4]);
        u32::from_le_bytes(b)
    };
    if word(8) != COLOURSPACE_SRGB {
        return None; // a future format: not ours to read, silently ignore
    }
    let (width, height) = (word(12), word(16));
    let body = &bytes[HEADER_LEN..];
    let (bytes, bgra) = match word(4) {
        FORMAT_RGBA8 => {
            let plain = lz4_flex::decompress_size_prepended(body).ok()?;
            pack::is_plain(&plain, width, height).then_some((plain, false))?
        }
        format @ (FORMAT_PACKED_RGBA8 | FORMAT_PACKED_BGRA8) => {
            let (body, _) = body.split_last_chunk::<SUM_LEN>()?;
            let (held, sum) = bytes.split_last_chunk()?;
            let whole = XxHash3_64::oneshot(held) == u64::from_le_bytes(*sum)
                && pack::is_whole(body, width, height);
            whole.then(|| (body.to_vec(), format == FORMAT_PACKED_BGRA8))?
        }
        _ => return None,
    };
    Some(DiskFrame {
        width,
        height,
        bytes,
        bgra,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, seed: u8) -> Vec<u8> {
        (0..(w * h * 4))
            .map(|i| (i as u8).wrapping_add(seed))
            .collect()
    }

    fn parked(hash: u128, w: u32, h: u32, rgba: &[u8], cost_ms: u32) -> Parked<'_> {
        Parked {
            hash,
            width: w,
            height: h,
            bytes: rgba,
            bgra: false,
            cost_ms,
            scale_q: 1000,
        }
    }

    #[test]
    fn round_trips_a_frame_and_reports_presence() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = DiskCache::open(dir.path().to_path_buf(), u64::MAX);
        let rgba = frame(8, 4, 7);
        assert!(!c.contains(42));
        c.store(parked(42, 8, 4, &rgba, 8));
        assert!(c.contains(42));
        assert!(c.used_bytes() > 0);
        let f = c.load(42).unwrap();
        assert_eq!((f.width, f.height), (8, 4));
        assert_eq!(*pack::pixels(&f.bytes, 8, 4).unwrap(), *rgba);
        assert!(c.known_hashes().contains(&42));
    }

    #[test]
    fn a_frame_parked_before_packing_still_loads() {
        let rgba = frame(8, 4, 3);
        let mut file = MAGIC.to_vec();
        for word in [FORMAT_RGBA8, COLOURSPACE_SRGB, 8, 4] {
            file.extend_from_slice(&word.to_le_bytes());
        }
        file.extend_from_slice(&lz4_flex::compress_prepend_size(&rgba));
        let read = parse_kfr(&file).unwrap();
        assert_eq!((read.width, read.height, read.bgra), (8, 4, false));
        assert_eq!(read.bytes, rgba);
    }

    #[test]
    fn a_packed_frame_is_kept_as_it_is_with_its_channel_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = DiskCache::open(dir.path().to_path_buf(), u64::MAX);
        let packed = pack::pack(&frame(9, 5, 1), 9, 5).unwrap();
        c.store(Parked {
            bgra: true,
            ..parked(3, 9, 5, &packed, 8)
        });
        let read = c.load(3).unwrap();
        assert!(read.bgra);
        assert_eq!(read.bytes, packed);
    }

    #[test]
    fn corrupt_or_foreign_entries_are_silently_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = DiskCache::open(dir.path().to_path_buf(), u64::MAX);
        c.store(parked(7, 4, 4, &frame(4, 4, 1), 8));
        let hex = format!("{:032x}", 7u128);
        let path = dir
            .path()
            .join("frames")
            .join(&hex[..2])
            .join(format!("{hex}.kfr"));
        fs::write(&path, b"KFR1 garbage").unwrap();
        assert!(c.load(7).is_none());
        assert!(!path.exists(), "corrupt entry must be deleted");
        c.store(parked(7, 4, 4, &frame(4, 4, 1), 8));
        let mut torn = fs::read(&path).unwrap();
        let end = torn.len();
        torn[end - SUM_LEN - 6..].fill(0);
        fs::write(&path, &torn).unwrap();
        assert!(
            c.load(7).is_none(),
            "its last pixels never reached the disk"
        );
        c.store(parked(7, 4, 4, &frame(4, 4, 1), 8));
        torn[end - SUM_LEN - 6..].copy_from_slice(&fs::read(&path).unwrap()[end - SUM_LEN - 6..]);
        torn[HEADER_LEN + 40] ^= 1;
        fs::write(&path, &torn).unwrap();
        assert!(c.load(7).is_none(), "one wrong bit");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut future = Vec::new();
        future.extend_from_slice(b"KFR1");
        future.extend_from_slice(&99u32.to_le_bytes());
        future.extend_from_slice(&[0u8; 12]);
        fs::write(&path, &future).unwrap();
        assert!(c.load(7).is_none());
    }

    #[test]
    fn the_cap_evicts_the_cheap_frame_and_keeps_the_dear_one() {
        let dir = tempfile::tempdir().unwrap();
        let one_size = {
            let mut probe = DiskCache::open(dir.path().join("probe"), u64::MAX);
            probe.store(parked(1, 16, 16, &frame(16, 16, 3), 8));
            probe.used_bytes()
        };
        let cap = one_size * 2 + one_size / 2;
        let mut c = DiskCache::open(dir.path().join("real"), cap);
        // The dear one first, so being oldest is not what saves it.
        c.store(parked(1, 16, 16, &frame(16, 16, 1), 500));
        c.store(parked(2, 16, 16, &frame(16, 16, 2), 1));
        let gone = c.store(parked(3, 16, 16, &frame(16, 16, 3), 1));

        assert!(c.used_bytes() <= cap);
        assert_eq!(gone.len(), 1);
        assert!(!c.contains(gone[0]));
        assert!(
            c.contains(1),
            "the frame that cost 500 ms to make is the one worth keeping"
        );
        assert_eq!(c.len(), 2, "and the cap was actually enforced");
    }

    #[test]
    fn a_missing_index_is_rebuilt_from_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        {
            let mut c = DiskCache::open(dir.path().to_path_buf(), u64::MAX);
            c.store(parked(1, 8, 8, &frame(8, 8, 1), 20));
            c.flush_index();
        }
        fs::remove_file(dir.path().join("index.bin")).unwrap();
        let _ = fs::remove_file(dir.path().join("index.log"));

        let mut rebuilt = DiskCache::open(dir.path().to_path_buf(), u64::MAX);
        assert!(rebuilt.contains(1), "the frame on disk was found again");
        assert!(rebuilt.used_bytes() > 0);
        assert_eq!(rebuilt.load(1).map(|f| (f.width, f.height)), Some((8, 8)));
    }

    #[test]
    fn a_damaged_index_still_finds_every_frame() {
        let rgba = frame(8, 4, 7);
        type Damage = fn(&Path);
        let damage: [Damage; 3] = [
            |root| {
                let log = fs::OpenOptions::new()
                    .append(true)
                    .open(root.join("index.log"));
                log.unwrap().write_all(&[1, 2, 3, 4, 5]).unwrap();
            },
            |root| {
                let log = fs::OpenOptions::new()
                    .append(true)
                    .open(root.join("index.log"));
                log.unwrap().write_all(&[0; 41]).unwrap();
            },
            |root| fs::write(root.join("index.bin"), [0; 200]).unwrap(),
        ];
        for harm in damage {
            let dir = tempfile::tempdir().unwrap();
            let open = || DiskCache::open(dir.path().to_path_buf(), u64::MAX);
            let mut c = open();
            c.store(parked(1, 8, 4, &rgba, 8));
            c.flush_index();
            c.store(parked(2, 8, 4, &rgba, 8));
            fs::write(
                dir.path().join("frames/00").join(format!("{:032x}.kfr", 3)),
                "x",
            )
            .unwrap();
            harm(dir.path());
            open().store(parked(4, 8, 4, &rgba, 8));
            let mut held = open().known_hashes();
            held.sort_unstable();
            assert_eq!(held, [1, 2, 3, 4]);
        }
    }

    #[test]
    fn the_oldest_projects_make_room_and_nothing_else_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        let ago = |secs: u64| std::time::SystemTime::now() - std::time::Duration::from_secs(secs);
        let project = |name: &str, written: std::time::SystemTime| {
            let root = dir.path().join(name);
            let mut c = DiskCache::open(root.clone(), u64::MAX);
            c.store(parked(1, 16, 16, &frame(16, 16, 1), 8));
            c.flush_index();
            for f in ["index.bin", "index.log"] {
                if let Ok(file) = fs::File::options().write(true).open(root.join(f)) {
                    file.set_modified(written).unwrap();
                }
            }
            c.used_bytes()
        };
        let size = project("oldest", ago(3 * 3600));
        project("older", ago(2 * 3600));
        project("in-use", ago(60));
        fs::create_dir_all(dir.path().join("notes")).unwrap();
        fs::write(dir.path().join("notes").join("todo.txt"), b"keep").unwrap();

        let open = dir.path().join("open");
        let held = make_room_beside(&open, size, size * 3);

        assert_eq!(held, size * 2, "one project had to go to fit");
        assert!(!dir.path().join("oldest").exists(), "the oldest went first");
        assert!(dir.path().join("older").exists());
        assert!(dir.path().join("in-use").exists(), "a cache in use is kept");
        assert!(dir.path().join("notes").join("todo.txt").exists());
    }

    fn old_cache(dir: &Path, name: &str) -> (PathBuf, u64) {
        let root = dir.join(name);
        let mut c = DiskCache::open(root.clone(), u64::MAX);
        c.store(parked(1, 16, 16, &frame(16, 16, 1), 8));
        c.flush_index();
        age(&root.join("index.bin"));
        (root, c.used_bytes())
    }

    fn age(file: &Path) {
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(9 * 3600);
        let file = fs::File::options().write(true).open(file).unwrap();
        file.set_modified(then).unwrap();
    }

    #[test]
    fn a_folder_with_somebody_elses_index_is_not_a_cache() {
        let dir = tempfile::tempdir().unwrap();
        let text = b"This is pdfTeX, Version 3.141592653, and more than one record of it";
        for (name, files) in [
            ("paper", &["index.log", "index.tex"][..]),
            ("site", &["index.bin", "index.log", "home.html"][..]),
        ] {
            let folder = dir.path().join(name);
            fs::create_dir_all(folder.join("frames")).unwrap();
            for file in files {
                fs::write(folder.join(file), text).unwrap();
                age(&folder.join(file));
            }
        }
        let (cache, _) = old_cache(dir.path(), "old");

        assert_eq!(make_room_beside(&dir.path().join("open"), 100, 1), 0);

        assert!(
            !cache.exists(),
            "the one cache there made what room it could"
        );
        for file in [
            "paper/index.log",
            "paper/index.tex",
            "site/index.bin",
            "site/index.log",
            "site/home.html",
        ] {
            assert_eq!(fs::read(dir.path().join(file)).unwrap(), text, "{file}");
        }
        assert!(dir.path().join("paper/frames").is_dir());
    }

    #[test]
    fn a_file_somebody_kept_in_a_cache_outlives_it() {
        let dir = tempfile::tempdir().unwrap();
        let (root, _) = old_cache(dir.path(), "old");
        let walk = root.join("sim").join("effect").join("walk");
        fs::create_dir_all(&walk).unwrap();
        for file in ["16.sim", "16.air", "17.sim.part"] {
            fs::write(walk.join(file), b"baked").unwrap();
        }
        fs::write(root.join("notes.txt"), b"mine").unwrap();
        fs::write(root.join("frames").join("still.png"), b"mine too").unwrap();

        assert_eq!(make_room_beside(&dir.path().join("open"), 100, 1), 0);

        assert_eq!(fs::read(root.join("notes.txt")).unwrap(), b"mine");
        assert!(root.join("frames").join("still.png").exists());
        assert!(!root.join("index.bin").exists());
        assert!(!root.join("sim").exists());
        assert!(DiskCache::open(root, u64::MAX).is_empty(), "no frame left");
    }

    #[test]
    fn an_old_cache_is_emptied_folder_and_all() {
        let dir = tempfile::tempdir().unwrap();
        let (root, bytes) = old_cache(dir.path(), "old");
        let open = dir.path().join("open");
        assert_eq!(make_room_beside(&open, 1, bytes + 1), bytes, "it fits");
        assert!(root.join("index.bin").exists());
        assert_eq!(make_room_beside(&open, 1, bytes), 0);
        assert!(!root.exists());
    }

    #[test]
    fn a_cache_that_never_wrote_its_snapshot_still_counts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("crashed");
        let mut c = DiskCache::open(root.clone(), u64::MAX);
        c.store(parked(1, 16, 16, &frame(16, 16, 1), 8));
        let bytes = c.used_bytes();
        drop(c);
        assert!(!root.join("index.bin").exists());
        age(&root.join("index.log"));
        let open = dir.path().join("open");
        assert_eq!(make_room_beside(&open, 0, u64::MAX), bytes);
        assert_eq!(make_room_beside(&open, 0, 0), 0);
        assert!(!root.exists());
    }

    #[test]
    fn clearing_leaves_a_file_that_is_not_a_frame() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = DiskCache::open(dir.path().to_path_buf(), u64::MAX);
        for hash in [1, 2] {
            c.store(parked(hash, 8, 8, &frame(8, 8, 1), 20));
        }
        let shard = c.path_for(1).parent().unwrap().to_path_buf();
        fs::write(shard.join("mine.txt"), b"mine").unwrap();
        c.clear();
        assert!(c.is_empty() && c.used_bytes() == 0);
        assert!(!c.path_for(1).exists() && !c.path_for(2).exists());
        assert!(shard.join("mine.txt").exists());
        c.store(parked(1, 8, 8, &frame(8, 8, 1), 20));
        assert!(c.load(1).is_some(), "the cache still works");
    }

    #[test]
    fn cache_root_for_hash_is_stable_across_toolchains() {
        // FNV-1a is a fixed algorithm; this pins the exact folder name for a
        // known path so any change to the hashing (e.g. a slip back to
        // DefaultHasher) is caught here rather than silently orphaning every
        // user's override cache on a Rust toolchain bump.
        let over = Path::new("E:/lumit-cache");
        let root = cache_root_for(Path::new("D:/edits/montage.lum"), Some(over)).unwrap();
        assert_eq!(root, over.join("montage-6fe0182f-cache"));
    }
}
