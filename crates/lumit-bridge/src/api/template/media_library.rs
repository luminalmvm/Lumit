use super::library::{self, BridgeLibraryTemplate};
use crate::api::{
    composition::CompositionReference, footage::BridgeMediaInfo, state::BridgeRenderedFrame,
    BridgeError,
};
use crate::frb_generated::StreamSink;
use flutter_rust_bridge::frb;
use lumit_core::group::{order::GroupOrder, retime::active};
use lumit_core::model::{Composition, Document, LayerKind, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::sequence::{self, transfer::Clock};
use lumit_core::time::{CompTime, Duration, Rational};
use lumit_project::{template_file, ProjectError};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uuid::Uuid;

fn isolate(
    comp: &mut Composition,
    clips: &[Uuid],
    layers: &[Uuid],
    linked: bool,
) -> Result<(), BridgeError> {
    let bad = BridgeError::InvalidLayer;
    let full = comp.clone();
    if !clips.is_empty() {
        let rows = sequence::edit::project(comp).map_err(|_| BridgeError::InvalidTime)?;
        let ids: HashSet<_> =
            sequence::selection::resolve(rows.iter().flat_map(|r| &r.clips), clips, linked)
                .ok_or(BridgeError::StaleEdit)?
                .into_iter()
                .collect();
        comp.layers.retain_mut(|layer| {
            let LayerKind::Sequence { clips } = &mut layer.kind else {
                return false;
            };
            let kept: Vec<_> = clips
                .iter()
                .filter(|c| ids.contains(&c.id))
                .cloned()
                .collect();
            if kept.is_empty() {
                return false;
            }
            *clips = kept.into();
            true
        });
        for layer in &mut comp.layers {
            let LayerKind::Sequence { clips } = &layer.kind else {
                return Err(BridgeError::InvalidLayer);
            };
            let (start, end) = sequence::clips_span(clips).ok_or(BridgeError::InvalidTime)?;
            let absolute = |t| {
                layer
                    .start_offset
                    .0
                    .checked_add(t)
                    .map(CompTime)
                    .map_err(|_| BridgeError::InvalidTime)
            };
            layer.in_point = absolute(start)?;
            layer.out_point = absolute(end)?;
        }
    } else {
        comp.layers.retain(|l| layers.contains(&l.id));
        if comp.layers.len() != layers.len() {
            return Err(BridgeError::StaleEdit);
        }
    }
    let ids: HashSet<_> = comp.layers.iter().map(|l| l.id).collect();
    if comp.layers.iter().any(|l| {
        l.parent
            .into_iter()
            .chain(l.matte.iter().map(|m| m.layer))
            .any(|id| !ids.contains(&id))
    }) {
        return Err(bad);
    }
    GroupOrder::whole(&full, &ids)
        .and_then(|groups| GroupOrder::keep(&full, comp, &groups))
        .map_err(|_| BridgeError::InvalidLayer)?;
    let starts = comp.layers.iter().map(|l| l.in_point.0);
    let ends = comp.layers.iter().map(|l| l.out_point.0);
    let (Some(mut start), Some(mut end)) = (starts.min(), ends.max()) else {
        return Err(BridgeError::InvalidLayer);
    };
    if comp.groups.iter().any(active) {
        (start, end) = (Rational::ZERO, comp.duration.0);
    }
    let clock = Clock::translation(start, Rational::ZERO);
    comp.duration = Duration(
        clock
            .map(end)
            .filter(|v| *v > Rational::ZERO)
            .ok_or(BridgeError::InvalidTime)?,
    );
    clock.composition(comp).ok_or(BridgeError::InvalidTime)?;
    comp.markers.clear();
    comp.work_area = None;
    comp.set_template(None);
    Ok(())
}

#[frb(opaque)]
pub struct LibrarySave {
    cancelled: AtomicBool,
}

impl LibrarySave {
    #[frb(sync)]
    pub fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
        }
    }

    #[frb(sync)]
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &self,
        composition: &CompositionReference,
        path: String,
        name: String,
        clips: Vec<Uuid>,
        layers: Vec<Uuid>,
        linked: bool,
        copy_media: bool,
        on_progress: Option<StreamSink<f64>>,
    ) -> Result<Option<BridgeLibraryTemplate>, BridgeError> {
        let mut told = 0.0;
        composition.write_library_asset(
            path,
            name,
            clips,
            layers,
            linked,
            copy_media,
            &mut |done, total| {
                let fraction = if total == 0 {
                    0.0
                } else {
                    done as f64 / total as f64
                };
                if fraction - told >= 0.01 {
                    told = fraction;
                    if let Some(sink) = &on_progress {
                        let _ = sink.add(fraction);
                    }
                }
                !self.cancelled.load(Ordering::Acquire)
            },
        )
    }
}

impl Default for LibrarySave {
    fn default() -> Self {
        Self::new()
    }
}

impl CompositionReference {
    pub fn save_library_asset(
        &self,
        path: String,
        name: String,
        clips: Vec<Uuid>,
        layers: Vec<Uuid>,
        linked: bool,
    ) -> Result<BridgeLibraryTemplate, BridgeError> {
        LibrarySave::new()
            .save(self, path, name, clips, layers, linked, false, None)?
            .ok_or(BridgeError::WriteFailed)
    }

    #[allow(clippy::too_many_arguments)]
    fn write_library_asset(
        &self,
        path: String,
        name: String,
        clips: Vec<Uuid>,
        layers: Vec<Uuid>,
        linked: bool,
        copy_media: bool,
        carry_on: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<Option<BridgeLibraryTemplate>, BridgeError> {
        let file = PathBuf::from(path);
        let root = file.parent().ok_or(BridgeError::NoProjectPath)?;
        if file.exists() || file.extension().is_none_or(|x| x != "lumt") {
            return Err(BridgeError::WriteFailed);
        }
        let (mut doc, beside) = {
            let project = self.project()?;
            let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
            (
                state.store.snapshot(),
                state
                    .path
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
                    .unwrap_or_default(),
            )
        };
        let id = self.id();
        let comp = Arc::make_mut(&mut doc)
            .comp_mut(id)
            .ok_or(BridgeError::InvalidComp)?;
        if !clips.is_empty() || !layers.is_empty() {
            isolate(comp, &clips, &layers, linked)?;
        }
        comp.name = name.clone();
        let mut held =
            template_file::document_of(&doc, id).map_err(|_| BridgeError::InvalidComp)?;
        if !copy_media {
            for item in &mut held.items {
                if let ProjectItem::Footage(f) = item {
                    let path = Path::new(f.media.on_disk());
                    if path.is_absolute() {
                        f.media.relative_path = path.to_string_lossy().into_owned();
                    } else if !f.media.by_name_only() && beside.is_absolute() {
                        f.media.relative_path = beside.join(path).to_string_lossy().into_owned();
                    }
                }
            }
        }
        let held = Arc::new(held);
        let mut info =
            template_file::info_of(&held, id, &name, Uuid::now_v7(), 1, &library::now_utc())
                .ok_or(BridgeError::InvalidComp)?;
        let sources = if copy_media {
            crate::packing::sources(&held, &beside, true)
        } else {
            held.effect_files()
                .filter_map(|(item, path)| {
                    let file = PathBuf::from(path);
                    file.is_file().then(|| lumit_project::pack::PackSource {
                        item,
                        files: vec![file],
                    })
                })
                .collect()
        };
        let pictures = library::pictures(&held, &mut info, false);
        std::fs::create_dir_all(root).map_err(|_| BridgeError::WriteFailed)?;
        match template_file::write_from(&file, &held, &info, &pictures, &[], &sources, carry_on) {
            Ok(()) => {}
            Err(ProjectError::Cancelled) => return Ok(None),
            Err(e) => return Err(BridgeError::ExportFailed(e.to_string())),
        }
        if !carry_on(1, 1) {
            std::fs::remove_file(&file).map_err(|_| BridgeError::WriteFailed)?;
            return Ok(None);
        }
        Ok(Some(library::listed(root, &file, info)))
    }
}

#[frb(ignore)]
pub(crate) struct Unpacked {
    pub(crate) body: Composition,
    pub(crate) ops: Vec<Op>,
    pub(crate) files: Vec<PathBuf>,
}

pub(crate) fn unpack(doc: &Document, path: &Path) -> Result<Unpacked, BridgeError> {
    let (from, info) = library::opened(path)?;
    let source = info.comp;
    let imported = lumit_project::bring::bring(doc, &from, &[source], "")
        .map_err(|_| BridgeError::InvalidPreset)?;
    let root = *imported.comps.first().ok_or(BridgeError::InvalidPreset)?;
    let mut ops = Vec::new();
    let mut files = Vec::new();
    let mut body = None;
    let mut index = doc.items.len();
    for mut op in imported.ops {
        match &mut op {
            Op::AddItem { item, index: slot } => {
                if let ProjectItem::Composition(c) = &**item {
                    if c.id == root {
                        body = Some(c.clone());
                        continue;
                    }
                }
                if let ProjectItem::Footage(f) = &**item {
                    files.push(PathBuf::from(&f.media.absolute_path));
                }
                *slot = index;
                index += 1;
            }
            Op::SetItemLabel { id, .. } if *id == root => continue,
            _ => {}
        }
        ops.push(op);
    }
    Ok(Unpacked {
        body: Arc::unwrap_or_clone(body.ok_or(BridgeError::InvalidPreset)?),
        ops,
        files,
    })
}

pub fn library_media_info(path: String) -> Option<BridgeMediaInfo> {
    #[cfg(feature = "media")]
    {
        let info = crate::probe::ensure_probed(lumit_media::sequence::MediaSource::file(path))?;
        Some(crate::api::footage::media_details(&info, 0, false))
    }
    #[cfg(not(feature = "media"))]
    {
        let _ = path;
        None
    }
}

pub fn library_thumbnail(path: String, max_edge: u32, frame: i64) -> Option<BridgeRenderedFrame> {
    #[cfg(feature = "media")]
    {
        let (width, height, rgba) = crate::media::thumb_decode(
            &lumit_media::sequence::MediaSource::file(path),
            max_edge.min(768),
            frame.max(0),
        )?;
        Some(BridgeRenderedFrame {
            frame: frame.max(0).unsigned_abs(),
            width,
            height,
            rgba,
        })
    }
    #[cfg(not(feature = "media"))]
    {
        let _ = (path, max_edge, frame);
        None
    }
}

pub fn source_waveform(
    path: String,
    start_seconds: f64,
    end_seconds: f64,
    buckets: u32,
    stereo: bool,
    multiwave: bool,
) -> crate::api::layer::BridgeAudioPeaks {
    use crate::api::layer::BridgeAudioPeaks;
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    {
        use crate::wave_tiles::{Query, Readers};
        static READERS: std::sync::OnceLock<Readers> = std::sync::OnceLock::new();
        if start_seconds.is_finite()
            && end_seconds.is_finite()
            && start_seconds >= 0.
            && end_seconds > start_seconds
            && end_seconds - start_seconds <= 120.01
            && buckets > 0
        {
            return READERS
                .get_or_init(Readers::default)
                .read(
                    &lumit_media::audio::SoundSource::file(path),
                    Query {
                        range: start_seconds..end_seconds,
                        buckets: buckets.min(4096) as usize,
                        stereo,
                        multiwave,
                    },
                    |time| time,
                )
                .unwrap_or_else(BridgeAudioPeaks::empty);
        }
    }
    #[cfg(any(not(feature = "media"), target_arch = "wasm32"))]
    let _ = (path, start_seconds, end_seconds, buckets, stereo, multiwave);
    BridgeAudioPeaks::empty()
}

#[flutter_rust_bridge::frb(sync)]
pub fn scrub_source(
    path: String,
    frame: Option<u64>,
    rate: Option<crate::api::footage::BridgeSequenceRate>,
) {
    #[cfg(feature = "media")]
    {
        let grain = frame.and_then(|frame| {
            let (n, d) = rate.map_or((30, 1), |r| (r.fps_num, r.fps_den));
            Some((frame, lumit_core::time::FrameRate::new(n, d).ok()?))
        });
        crate::audio::preview::skim(lumit_media::audio::SoundSource::file(path), grain);
    }
    #[cfg(not(feature = "media"))]
    let _ = (path, frame, rate);
}
