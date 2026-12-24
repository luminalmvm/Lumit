//! An OpenVDB file on the card, for the smoke marcher: each frame read once, kept
//! in memory while there is room, and the last few on the card.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lumit_budget::{Reservation, Tier};
use lumit_core::model::{Document, Layer, LayerKind, ProjectItem};
use lumit_gpu::GpuContext;
use lumit_media::sequence::MediaSource;
use lumit_scene::vdb::DenseVolume;

use super::with_store;
use crate::model::Stamp;

const KEPT_BYTES: usize = 1 << 30;

const ON_CARD: usize = 4;

struct Frame(Arc<DenseVolume>);

impl lumit_cache::ByteSized for Frame {
    fn byte_size(&self) -> usize {
        self.0.byte_size()
    }
}

type Key = (PathBuf, Stamp, u32);

static KEPT: Mutex<Option<lumit_cache::ByteLru<Key, Frame>>> = Mutex::new(None);
/// A file's frames, and what its heat is multiplied by.
type FrameList = Arc<(Vec<PathBuf>, f32)>;

static LISTS: Mutex<Option<HashMap<PathBuf, (Stamp, FrameList)>>> = Mutex::new(None);

pub(super) struct OnCard {
    key: Key,
    field: wgpu::Texture,
    bounds: lumit_scene::Bounds,
    _held: Option<Reservation>,
}

pub(crate) fn path_of(doc: &Document, layer: &Layer) -> Option<PathBuf> {
    let LayerKind::Model { item, .. } = &layer.kind else {
        return None;
    };
    let Some(ProjectItem::Footage(f)) = doc.item(*item) else {
        return None;
    };
    lumit_scene::is_volume(f.media.on_disk()).then(|| PathBuf::from(f.media.on_disk()))
}

fn frame_file(path: &Path, frame: i64) -> Option<(PathBuf, f32)> {
    let mut lists = LISTS.lock().ok()?;
    let lists = lists.get_or_insert_with(HashMap::new);
    let now = crate::model::run_stamp(path);
    let held = match lists.get(path) {
        Some((at, list)) if *at == now || now.is_none() => Arc::clone(list),
        _ => {
            let files = lumit_scene::vdb::frames(path);
            let gain = lumit_scene::vdb::heat_gain(&files);
            let list = Arc::new((files, gain));
            lists.insert(path.to_path_buf(), (now, Arc::clone(&list)));
            list
        }
    };
    let last = held.0.len().checked_sub(1)?;
    let at = usize::try_from(frame.max(0)).unwrap_or(0).min(last);
    Some((held.0.get(at)?.clone(), held.1))
}

fn read(ctx: &GpuContext, key: &Key, gain: f32) -> Option<Arc<DenseVolume>> {
    if let Some(found) = KEPT
        .lock()
        .ok()?
        .as_mut()
        .and_then(|k| k.get(key).map(|f| Arc::clone(&f.0)))
    {
        return Some(found);
    }
    let read = Arc::new(lumit_scene::vdb::read_dense(&key.0, gain).ok()?);
    let mut kept = KEPT.lock().ok()?;
    kept.get_or_insert_with(|| {
        let mut kept = lumit_cache::ByteLru::new(KEPT_BYTES);
        kept.account_against(Arc::clone(ctx.ledger()), Tier::Ram);
        kept
    })
    .insert(key.clone(), Frame(Arc::clone(&read)));
    Some(read)
}

/// Frame `frame` of the volume at `path` on the card: its field and its box in
/// model space. `None` when it can't be read, is empty, or doesn't fit.
pub(super) fn field(
    ctx: &GpuContext,
    path: &Path,
    frame: i64,
) -> Option<Result<(wgpu::Texture, lumit_scene::Bounds), u64>> {
    let (file, gain) = frame_file(path, frame)?;
    let at = MediaSource::file(&file).stamp_now();
    let key = (file, at, gain.to_bits());
    let held = with_store(ctx, |s| {
        s.files
            .iter()
            .find(|c| c.key == key)
            .map(|c| (c.field.clone(), c.bounds))
    })?;
    if let Some(found) = held {
        return Some(Ok(found));
    }
    let dense = read(ctx, &key, gain)?;
    if dense.bounds.min == dense.bounds.max {
        return None;
    }
    let bytes = u64::from(dense.pitch) * 4 * u64::from(dense.cells[1]) * u64::from(dense.cells[2]);
    let reservation = ctx.ledger().reserve(Tier::Vram, bytes).or_else(|_| {
        let _ = with_store(ctx, |s| s.files.clear());
        ctx.ledger().reserve(Tier::Vram, bytes)
    });
    let Ok(reservation) = reservation else {
        return Some(Err(bytes));
    };
    let texture = lumit_gpu::fx::smoke::field_from(ctx, dense.cells, dense.pitch, &dense.values);
    let bounds = dense.bounds;
    with_store(ctx, |s| {
        s.files.insert(
            0,
            OnCard {
                key,
                field: texture.clone(),
                bounds,
                _held: Some(reservation),
            },
        );
        s.files.truncate(ON_CARD);
    })?;
    Some(Ok((texture, bounds)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_grew_shows_its_new_frame() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two] = ["fire_1.vdb", "fire_2.vdb"].map(|n| dir.path().join(n));
        std::fs::write(&one, b"").unwrap();
        assert_eq!(frame_file(&one, 1).unwrap().0, one);
        std::fs::write(&two, b"").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(600));
        assert_eq!(frame_file(&one, 1).unwrap().0, two);
    }
}
