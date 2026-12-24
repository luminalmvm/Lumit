//! An OpenVDB file on the card, for the smoke marcher: each frame read once, kept
//! in memory while there is room, and the last few on the card.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use lumit_budget::{Reservation, Tier};
use lumit_core::model::{Document, Layer, LayerKind, ProjectItem};
use lumit_gpu::GpuContext;
use lumit_scene::vdb::DenseVolume;

use super::with_store;

const KEPT_BYTES: usize = 1 << 30;

const ON_CARD: usize = 4;

struct Frame(Arc<DenseVolume>);

impl lumit_cache::ByteSized for Frame {
    fn byte_size(&self) -> usize {
        self.0.byte_size()
    }
}

type Stamp = Option<(u64, SystemTime)>;

/// A file as it was when read, so one written again is read again, and what
/// its heat was multiplied by.
type File = (PathBuf, Stamp, u32);

static KEPT: Mutex<Option<lumit_cache::ByteLru<File, Frame>>> = Mutex::new(None);

/// A file's frames, until its folder changes, and what their heat is multiplied
/// by, until one of the three it is read from does.
#[derive(Default)]
struct FrameList {
    folder: Stamp,
    files: Vec<PathBuf>,
    heat: [Stamp; 3],
    gain: f32,
}

static LISTS: Mutex<Option<HashMap<PathBuf, FrameList>>> = Mutex::new(None);

pub(super) struct OnCard {
    file: File,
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

fn stamp(path: &Path) -> Stamp {
    lumit_media::sequence::MediaSource::file(path).stamp_now()
}

fn frame_file(path: &Path, frame: i64) -> Option<File> {
    let mut lists = LISTS.lock().ok()?;
    let lists = lists.get_or_insert_with(HashMap::new);
    let held = lists.entry(path.to_path_buf()).or_default();
    let folder = path.parent().and_then(stamp);
    if held.files.is_empty() || held.folder != folder {
        held.files = lumit_scene::vdb::frames(path);
        held.folder = folder;
    }
    let last = held.files.len().checked_sub(1)?;
    let heat = [0, held.files.len() / 2, last].map(|i| held.files.get(i).and_then(|f| stamp(f)));
    if held.heat != heat {
        held.gain = lumit_scene::vdb::heat_gain(&held.files);
        held.heat = heat;
    }
    let at = usize::try_from(frame.max(0)).unwrap_or(0).min(last);
    let file = held.files.get(at)?.clone();
    let now = stamp(&file);
    Some((file, now, held.gain.to_bits()))
}

fn read(ctx: &GpuContext, file: &File) -> Option<Arc<DenseVolume>> {
    if let Some(found) = KEPT
        .lock()
        .ok()?
        .as_mut()
        .and_then(|k| k.get(file).map(|f| Arc::clone(&f.0)))
    {
        return Some(found);
    }
    let read = Arc::new(lumit_scene::vdb::read_dense(&file.0, f32::from_bits(file.2)).ok()?);
    let mut kept = KEPT.lock().ok()?;
    kept.get_or_insert_with(|| {
        let mut kept = lumit_cache::ByteLru::new(KEPT_BYTES);
        kept.account_against(Arc::clone(ctx.ledger()), Tier::Ram);
        kept
    })
    .insert(file.clone(), Frame(Arc::clone(&read)));
    Some(read)
}

/// Frame `frame` of the volume at `path` on the card: its field and its box in
/// model space. `None` when it can't be read, is empty, or doesn't fit.
pub(super) fn field(
    ctx: &GpuContext,
    path: &Path,
    frame: i64,
) -> Option<Result<(wgpu::Texture, lumit_scene::Bounds), u64>> {
    let file = frame_file(path, frame)?;
    let held = with_store(ctx, |s| {
        s.files
            .iter()
            .find(|c| c.file == file)
            .map(|c| (c.field.clone(), c.bounds))
    })?;
    if let Some(found) = held {
        return Some(Ok(found));
    }
    let dense = read(ctx, &file)?;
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
                file,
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
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::model::{Composition, FootageItem, LinearColour, MediaRef};
    use lumit_core::time::{Duration, FrameRate, Rational};
    use lumit_scene::fixtures::volume;
    use uuid::Uuid;

    fn puff(side: i32) -> Vec<u8> {
        let cells = [([0; 3], 0.5), ([side - 1; 3], 0.5)];
        volume(&[("density", 1.0, &cells)])
    }

    fn write(dir: &Path, sides: &[i32]) -> PathBuf {
        let name = |i: usize| dir.join(format!("puff_{i}.vdb"));
        for (i, side) in sides.iter().enumerate() {
            std::fs::write(name(i), puff(*side)).unwrap();
        }
        name(0)
    }

    fn project(path: &Path) -> (Arc<Document>, Composition) {
        let item = FootageItem {
            id: Uuid::now_v7(),
            name: "puff".into(),
            media: MediaRef {
                relative_path: String::new(),
                absolute_path: path.to_string_lossy().into_owned(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            colour_space: None,
            sequence: None,
            extra: serde_json::Map::new(),
            source_layer: None,
            interpretation: Default::default(),
        };
        let span = Rational::new(1, 1).unwrap();
        let kind = LayerKind::Model {
            item: item.id,
            settings: Default::default(),
        };
        let mut layer =
            lumit_core::edits::base_layer("Puff".into(), kind, span, Default::default());
        layer.switches.three_d = true;
        layer.effects = vec![lumit_core::fx::builtins::instantiate("smoke").unwrap()];
        let comp = Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: Uuid::now_v7(),
            name: "Puff".into(),
            width: 320,
            height: 180,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(span),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![layer],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Footage(item));
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        (Arc::new(doc), comp)
    }

    #[test]
    fn smoke_that_grows_stays_as_thick() {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            lumit_gpu::no_adapter();
            return;
        };
        let fx = lumit_gpu::fx::FxEngine::new(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let (doc, comp) = project(&write(dir.path(), &[10, 20, 40]));
        let looks: Vec<_> = (0..3)
            .map(|frame| {
                let draws = super::super::smoke::volumes(&doc, &comp, f64::from(frame) / 30.0);
                let drawn = super::super::smoke::walked_volumes(&fx, &ctx, &draws);
                let look = drawn.first().expect("the smoke is drawn").look;
                let across = glam::Vec3::from(look.from_box[0]).length();
                (across, look.thickness, look.fire_gain, look.fire_light)
            })
            .collect();
        assert!((looks[2].0 / looks[0].0 - 4.0).abs() < 1e-3, "it grows");
        for look in &looks {
            let same = |a: f32, b: f32| (a / b - 1.0).abs() < 1e-4;
            assert!(same(look.1, looks[2].1), "{looks:?}");
            assert!(same(look.2, looks[2].2), "{looks:?}");
            assert!(same(look.3, looks[2].3), "{looks:?}");
        }
    }

    #[test]
    fn a_volume_written_again_is_read_again() {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            lumit_gpu::no_adapter();
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), &[10, 20]);
        let side = |frame| {
            read(&ctx, &frame_file(&path, frame).unwrap())
                .unwrap()
                .cells[0]
        };
        assert_eq!((side(0), side(1), side(2)), (10, 20, 20));
        std::thread::sleep(std::time::Duration::from_millis(600));
        write(dir.path(), &[12, 24, 48]);
        assert_eq!((side(0), side(1), side(2)), (12, 24, 48));
    }
}
