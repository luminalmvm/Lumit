//! A wide window needs a few thousand columns even on a many-hour source.
//! Remember up to eight exact queries per sound. Editing, zooming and retiming
//! change the sample boundaries. A miss can always use the source peak files.
use super::{source_key, PackedPage, PeakFile, SoundSource, BLOCK, PAGE};
use std::io::{Read, Write};
use std::path::Path;

fn restore(path: &Path, key: &blake3::Hash, columns: usize) -> Option<Vec<f32>> {
    let file = std::fs::File::open(path).ok()?;
    let mut record = Vec::new();
    file.take((65 + columns * 24) as u64)
        .read_to_end(&mut record)
        .ok()?;
    let payload = record.get(64..)?;
    if record.get(..32)? != key.as_bytes()
        || record.get(32..64)? != blake3::hash(payload).as_bytes()
        || !(payload.len() == columns * 12 || payload.len() == columns * 24)
    {
        return None;
    }
    Some(
        payload
            .chunks_exact(4)
            .map(|p| f32::from_le_bytes([p[0], p[1], p[2], p[3]]))
            .collect(),
    )
}

fn save(path: &Path, key: &blake3::Hash, values: &[f32]) -> std::io::Result<()> {
    let payload: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let tmp = path.with_extension(uuid::Uuid::now_v7().to_string());
    let mut file = std::fs::File::create_new(&tmp)?;
    let result = (|| {
        file.write_all(key.as_bytes())?;
        file.write_all(blake3::hash(&payload).as_bytes())?;
        file.write_all(&payload)?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

pub(crate) fn cached_view(sound: &SoundSource, samples: &[f64]) -> Option<Vec<f32>> {
    if !(2..=32769).contains(&samples.len())
        || samples
            .iter()
            .any(|v| !v.is_finite() || !(0.0..1e16).contains(v))
    {
        return None;
    }
    let columns = samples.len() - 1;
    let mut hash = blake3::Hasher::new();
    for at in samples {
        hash.update(&at.to_le_bytes());
    }
    let key = hash.finalize();
    let dir = lumit_project::media_index_dir()?.join("wave-source-peaks-v1");
    let path = dir.join(format!(
        "{}.view1-{}",
        source_key(sound)?,
        key.as_bytes()[0] % 8
    ));
    if let Some(values) = restore(&path, &key, columns) {
        return Some(values);
    }
    let mut file = PeakFile::new(sound, 1);
    let mut current: Option<(u64, PackedPage)> = None;
    let mut values = Vec::with_capacity(columns * 6);
    let mut loaded = 0usize;
    for pair in samples.windows(2) {
        let mut at = pair[0].min(pair[1]).floor() as u64;
        let end = ((pair[0].max(pair[1]) - 1e-8).ceil() as u64).max(at + 1);
        let count = end - at;
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut energy = [0.0; 2];
        while at < end {
            let page = at / PAGE as u64;
            if current.as_ref().is_none_or(|(id, _)| *id != page) {
                // Very large or repeatedly reversing queries use the ordinary
                // interruptible page scheduler instead of monopolising a worker.
                loaded += 1;
                if loaded > 16384 {
                    return None;
                }
                current = Some((page, file.packed(page)?));
            }
            let packed = &current.as_ref()?.1;
            let scale = f64::from(packed.scale) / 32767.0;
            let page_end = end.min((page + 1) * PAGE as u64);
            while at < page_end {
                let cell = at as usize % PAGE / BLOCK;
                let next = page_end.min((at / BLOCK as u64 + 1) * BLOCK as u64);
                let samples = packed.cells.get(cell).copied().unwrap_or_default();
                for c in 0..usize::from(packed.channels) {
                    lo[c] = lo[c].min(f64::from(samples[c]) * scale);
                    hi[c] = hi[c].max(f64::from(samples[3 + c]) * scale);
                    let rms = f64::from(samples[6 + c]) * scale;
                    energy[c] += rms * rms * (next - at) as f64;
                }
                at = next;
            }
        }
        for c in 0..usize::from(current.as_ref()?.1.channels) {
            values.extend([
                lo[c] as f32,
                hi[c] as f32,
                (energy[c] / count as f64).sqrt() as f32,
            ]);
        }
    }
    let _ = save(&path, &key, &values);
    Some(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_complete_matching_window_can_restore() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("view");
        let key = blake3::hash(b"requested positions");
        let values = [-0.8, 0.6, 0.2];
        save(&path, &key, &values).unwrap();
        assert_eq!(restore(&path, &key, 1).as_deref(), Some(values.as_slice()));
        assert!(restore(&path, &blake3::hash(b"slipped positions"), 1).is_none());
        assert!(restore(&path, &key, 2).is_none());
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[64] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert!(restore(&path, &key, 1).is_none());
    }
}
