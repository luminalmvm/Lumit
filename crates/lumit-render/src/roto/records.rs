use super::*;

/// The size LZ4 says its payload will decompress to, without decompressing it.
///
/// `lz4_flex::decompress_size_prepended` reads this same four-byte little-endian
/// prefix and allocates it before it starts. The prefix is the file's number,
/// and the file is a stranger's — nothing stops a ten-byte payload announcing
/// four gigabytes. Since the caller already knows how many pixels the box holds,
/// the announcement can simply be checked against that first, and the
/// allocation never happens.
pub(super) fn lz4_advertised_size(lz4: &[u8]) -> Option<u32> {
    let head = lz4.get(..4)?;
    Some(u32::from_le_bytes([
        *head.first()?,
        *head.get(1)?,
        *head.get(2)?,
        *head.get(3)?,
    ]))
}

/// Blow one record's boxed, compressed matte back out to the full raster.
/// Anything that will not decompress reads as an empty matte rather than a
/// panic — a corrupt cache costs a re-propagation, never a frame.
///
/// Every number this touches came out of a file: the raster size, the box, and
/// the size LZ4 claims it will inflate to. [`validate`] has already refused a
/// record whose numbers do not hold together, so the arithmetic below is
/// checked as a second line rather than a first — but it is checked, because a
/// panic here is a frame lost and `expand` is reached from the render path.
pub(super) fn expand(record: &FrameRecord, width: u32, height: u32) -> Vec<u8> {
    // Checked multiplication is not on its own enough: `65535 x 65535` fits a
    // 64-bit `usize` perfectly well and `vec![0; that]` still aborts the
    // process on a capacity overflow. The ceiling has to be on the answer, not
    // only on the arithmetic that produced it.
    if !raster_is_sane(width, height) {
        return Vec::new();
    }
    let (w, h) = (width as usize, height as usize);
    let Some(n) = w.checked_mul(h) else {
        return Vec::new();
    };
    let mut plane = vec![0u8; n];
    let [bx, by, bw, bh] = record.bbox;
    if bw == 0 || bh == 0 {
        return plane;
    }
    let (bx, by, bw, bh) = (bx as usize, by as usize, bw as usize, bh as usize);
    // The box must sit inside the raster, or the row arithmetic below writes
    // where it should not and the copy is nonsense even when it fits.
    let (Some(right), Some(bottom)) = (bx.checked_add(bw), by.checked_add(bh)) else {
        return plane;
    };
    if right > w || bottom > h {
        return plane;
    }
    let Some(boxed_len) = bw.checked_mul(bh) else {
        return plane;
    };
    // Checked before the decompression, not after: afterwards is after the
    // allocation the number asked for.
    if lz4_advertised_size(&record.lz4).map(|n| n as usize) != Some(boxed_len) {
        return plane;
    }
    let Ok(boxed) = lz4_flex::decompress_size_prepended(&record.lz4) else {
        return plane;
    };
    if boxed.len() != boxed_len {
        return plane;
    }
    for row in 0..bh {
        let (Some(dst), Some(src)) = (
            by.checked_add(row)
                .and_then(|y| y.checked_mul(w))
                .and_then(|row_start| row_start.checked_add(bx)),
            row.checked_mul(bw),
        ) else {
            continue;
        };
        let (Some(d), Some(s)) = (
            dst.checked_add(bw).and_then(|end| plane.get_mut(dst..end)),
            src.checked_add(bw).and_then(|end| boxed.get(src..end)),
        ) else {
            continue;
        };
        d.copy_from_slice(s);
    }
    plane
}

pub(super) fn key_bytes(key: RotoKey) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[..16].copy_from_slice(&key.media);
    out[16..].copy_from_slice(&key.run);
    out
}

pub(super) fn encode(key: RotoKey, run: &RotoRun) -> Option<Vec<u8>> {
    let body = bincode::serialize(&Record {
        key: key_bytes(key),
        width: run.width,
        height: run.height,
        fps: run.fps,
        clip_frames: run.clip_frames as u64,
        made_with: run.made_with.clone(),
        frames: run.records.clone(),
    })
    .ok()?;
    Some(sidecar::frame(MAGIC, FORMAT_VERSION, &body))
}

pub(super) fn raster_is_sane(width: u32, height: u32) -> bool {
    if width == 0 || height == 0 || width > MAX_RASTER_SIDE || height > MAX_RASTER_SIDE {
        return false;
    }
    u64::from(width)
        .checked_mul(u64::from(height))
        .is_some_and(|pixels| pixels <= MAX_RASTER_PIXELS)
}

/// Whether every number in a decoded record holds together.
///
/// Called before a `Record` becomes a [`RotoRun`], so that everything
/// downstream — [`expand`] most of all — is working from sizes that have been
/// checked rather than sizes that were read.
pub(super) fn validate(record: &Record) -> bool {
    if !raster_is_sane(record.width, record.height) {
        return false;
    }
    // A rate that is not a positive finite number is not a rate. It reaches the
    // retime maths, where an infinity or a NaN spreads silently.
    if !record.fps.is_finite() || record.fps <= 0.0 {
        return false;
    }
    if record.frames.len() > MAX_FRAME_RECORDS {
        return false;
    }
    let Some(raster) = u64::from(record.width).checked_mul(u64::from(record.height)) else {
        return false;
    };
    let mut previous: Option<i64> = None;
    for frame in &record.frames {
        // Ascending by frame is what makes a lookup a binary search. A file
        // that is not sorted would make the search silently miss, which is a
        // wrong matte rather than a slow one.
        if previous.is_some_and(|p| frame.frame <= p) {
            return false;
        }
        previous = Some(frame.frame);

        let [bx, by, bw, bh] = frame.bbox;
        if bw == 0 || bh == 0 {
            // An empty matte carries no payload; one that does is not the file
            // it says it is.
            if !frame.lz4.is_empty() {
                return false;
            }
            continue;
        }
        let (Some(right), Some(bottom)) = (bx.checked_add(bw), by.checked_add(bh)) else {
            return false;
        };
        if right > record.width || bottom > record.height {
            return false;
        }
        let boxed = u64::from(bw).saturating_mul(u64::from(bh));
        if boxed > raster {
            return false;
        }
        // The payload's own announcement, checked against the box it claims to
        // fill — before anything decompresses it.
        if lz4_advertised_size(&frame.lz4).map(u64::from) != Some(boxed) {
            return false;
        }
    }
    true
}

pub(super) fn read_sidecar(dir: &Path, key: RotoKey) -> Option<RotoRun> {
    let bytes = lumit_ingress::read_capped(&dir.join(key.file_name()), MAX_SIDECAR_BYTES).ok()?;
    record_to_run(decode(&bytes, Some(key))?)
}

/// Every frame any **other** run of the same media can lend this one, by chain
/// hash, each beside the provenance of the file it came out of. The whole of
/// prefix reuse: a frame whose contributing strokes did not change keeps its
/// chain hash, and a matte filed under that hash is that frame's answer
/// whichever run made it.
pub(super) fn lendable(
    dir: &Path,
    key: RotoKey,
    size: (u32, u32),
) -> HashMap<[u8; 32], (FrameRecord, Arc<str>)> {
    let mut out = HashMap::new();
    let prefix = key.prefix();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    // Each file is bounded on its own; the directory is not. A cache folder
    // holding thousands of runs for one media prefix would otherwise be read
    // whole, every time a propagation starts.
    let mut files = 0usize;
    let mut read_bytes = 0u64;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) || !name.ends_with(".lrot") {
            continue;
        }
        files = files.saturating_add(1);
        if files > MAX_LENDABLE_FILES || read_bytes > MAX_LENDABLE_BYTES {
            break;
        }
        let Ok(bytes) = lumit_ingress::read_capped(&entry.path(), MAX_SIDECAR_BYTES) else {
            continue;
        };
        read_bytes = read_bytes.saturating_add(bytes.len() as u64);
        // No key check, and the run's **own** file lends too: what makes a
        // frame safe to borrow is its chain hash, which already covers the
        // settings, the base and every stroke that decides it. Reading the
        // same key's earlier file back is exactly what resuming a partial run
        // is.
        let Some(record) = decode(&bytes, None) else {
            continue;
        };
        if (record.width, record.height) != size {
            continue;
        }
        // The file's provenance rides with every frame it lends, because a run
        // that lends its base frame never opens a model and so has nothing else
        // to say what seeded it (docs/impl/addons.md §7).
        let made: Arc<str> = Arc::from(record.made_with.as_str());
        for frame in record.frames {
            out.entry(frame.chain)
                .or_insert_with(|| (frame, Arc::clone(&made)));
        }
    }
    out
}
