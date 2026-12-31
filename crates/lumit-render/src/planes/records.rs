use super::*;

const WARM_FRAMES: usize = 4;

impl PlaneRun {
    pub(super) fn index(&self, frame: i64) -> Option<usize> {
        self.records.binary_search_by_key(&frame, |r| r.frame).ok()
    }

    #[must_use]
    pub fn is_partial(&self) -> bool {
        let clip = i64::try_from(self.clip_frames).unwrap_or(i64::MAX);
        self.first_frame > 0 || self.last_frame + 1 < clip
    }

    pub(super) fn covers(&self, (first, last): (i64, i64)) -> bool {
        let clip = i64::try_from(self.clip_frames).unwrap_or(i64::MAX);
        (first.max(0)..=last.min(clip - 1)).all(|f| self.index(f).is_some())
    }

    #[must_use]
    pub fn provider(&self) -> &str {
        self.made_with
            .split(';')
            .next()
            .unwrap_or(&self.made_with)
            .trim()
    }

    #[must_use]
    pub fn plane(&self, frame: i64) -> Option<(u32, u32, PlaneKind, Arc<Vec<u8>>)> {
        let record = self.records.get(self.index(frame)?)?;
        if let Ok(warm) = self.warm.lock() {
            if let Some((_, plane)) = warm.iter().find(|(f, _)| *f == frame) {
                return Some((record.width, record.height, record.kind, Arc::clone(plane)));
            }
        }
        let plane = Arc::new(expand(record));
        if let Ok(mut warm) = self.warm.lock() {
            warm.insert(0, (frame, Arc::clone(&plane)));
            warm.truncate(WARM_FRAMES);
        }
        Some((record.width, record.height, record.kind, plane))
    }
}

pub(super) fn expand(record: &FrameRecord) -> Vec<u8> {
    let stride = record.kind.stride();
    let (width, height) = (record.width as usize, record.height as usize);
    let want = width * height * stride;
    let [bx, by, bw, bh] = record.bbox.map(|n| n as usize);
    if bw == 0 || bh == 0 {
        return vec![0u8; want];
    }
    let Ok(boxed) = lz4_flex::decompress_size_prepended(&record.lz4) else {
        return vec![0u8; want];
    };
    if boxed.len() != bw * bh * stride {
        return vec![0u8; want];
    }
    if (bx, by, bw, bh) == (0, 0, width, height) {
        return boxed;
    }
    let mut plane = vec![0u8; want];
    for row in 0..bh {
        let into = ((by + row) * width + bx) * stride;
        let from = row * bw * stride;
        let (Some(d), Some(s)) = (
            plane.get_mut(into..into + bw * stride),
            boxed.get(from..from + bw * stride),
        ) else {
            continue;
        };
        d.copy_from_slice(s);
    }
    plane
}

pub(super) fn record_of(frame: i64, out: &PlaneOut) -> FrameRecord {
    let (bbox, lz4) = match out.kind {
        PlaneKind::Matte => crate::roto::shrink(&out.data, out.width, out.height),
        PlaneKind::Depth => (
            [0, 0, out.width, out.height],
            lz4_flex::compress_prepend_size(&out.data),
        ),
    };
    FrameRecord {
        frame,
        kind: out.kind,
        width: out.width,
        height: out.height,
        bbox,
        lz4,
    }
}
fn key_bytes(key: PlaneKey) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[..16].copy_from_slice(&key.media);
    out[16..].copy_from_slice(&key.run);
    out
}

pub(super) fn encode(key: PlaneKey, run: &PlaneRun) -> Option<Vec<u8>> {
    let body = bincode::serialize(&Record {
        key: key_bytes(key),
        fps: run.fps,
        clip_frames: run.clip_frames as u64,
        made_with: run.made_with.clone(),
        frames: run.records.clone(),
    })
    .ok()?;
    Some(sidecar::frame(MAGIC, FORMAT_VERSION, &body))
}

pub(super) fn decode(bytes: &[u8], key: PlaneKey) -> Option<Record> {
    decode_any(bytes).filter(|record| record.key == key_bytes(key))
}

pub(crate) fn decode_any(bytes: &[u8]) -> Option<Record> {
    let body = sidecar::unframe(bytes, MAGIC, FORMAT_VERSION)?;
    let record: Record = bincode::deserialize(body).ok()?;
    validate(&record).then_some(record)
}

fn validate(record: &Record) -> bool {
    let frames = &record.frames;
    record.fps.is_finite()
        && record.fps >= 0.0
        && frames.len() <= crate::roto::MAX_FRAME_RECORDS
        && frames.windows(2).all(|pair| pair[0].frame < pair[1].frame)
        && frames.iter().all(holds_together)
}

fn holds_together(record: &FrameRecord) -> bool {
    let [x, y, w, h] = record.bbox;
    if !crate::roto::raster_is_sane(record.width, record.height) {
        return false;
    }
    if record.kind == PlaneKind::Depth && record.bbox != [0, 0, record.width, record.height] {
        return false;
    }
    if w == 0 || h == 0 {
        return record.lz4.is_empty();
    }
    let boxed = u64::from(w) * u64::from(h) * record.kind.stride() as u64;
    if boxed > 255 * record.lz4.len() as u64 {
        return false;
    }
    x.checked_add(w).is_some_and(|right| right <= record.width)
        && y.checked_add(h).is_some_and(|foot| foot <= record.height)
        && crate::roto::lz4_advertised_size(&record.lz4).map(u64::from) == Some(boxed)
}

pub(super) fn read_sidecar(dir: &Path, key: PlaneKey) -> Option<PlaneRun> {
    let bytes = std::fs::read(dir.join(key.file_name())).ok()?;
    record_to_run(decode(&bytes, key)?)
}

pub(super) fn plane_out(record: &FrameRecord) -> PlaneOut {
    PlaneOut {
        width: record.width,
        height: record.height,
        kind: record.kind,
        data: expand(record),
    }
}
pub(super) fn content_of(records: &[FrameRecord], made_with: &str) -> u64 {
    let mut h = blake3::Hasher::new();
    h.update(b"lumit-planes/content/");
    h.update(made_with.as_bytes());
    for record in records {
        h.update(&record.frame.to_le_bytes());
        h.update(&[record.kind.stride() as u8]);
        h.update(&record.width.to_le_bytes());
        h.update(&record.height.to_le_bytes());
        for side in record.bbox {
            h.update(&side.to_le_bytes());
        }
        h.update(&record.lz4);
    }
    let mut out = [0u8; 8];
    out.copy_from_slice(&h.finalize().as_bytes()[..8]);
    u64::from_le_bytes(out)
}
