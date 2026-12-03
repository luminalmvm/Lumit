use std::{path::PathBuf, sync::Arc};

use lumit_core::model::FootageItem;
use uuid::Uuid;

use flutter_rust_bridge::frb;

use crate::api::{
    state::{LumitBridgeState, PROJECTS},
    BridgeError,
};

// Not feature-gated: `thumbnail` is declared whatever the build, so its return
// type has to exist whatever the build.
use crate::api::state::BridgeRenderedFrame;

#[derive(Debug, Clone, PartialEq, Eq)]
#[frb]
pub struct FootageReference {
    #[frb(name = "internalproject")]
    pub project: Uuid,
    #[frb(name = "internalid")]
    pub id: Uuid,
}

/// Source-clock peaks shared by all viewport scales. Opening reads the disk
/// index on a worker; subsequent column queries only touch resident memory.
#[frb(opaque)]
pub struct WaveformSource {
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    data: crate::wave_tiles::SourceRange,
}

impl WaveformSource {
    #[frb(sync)]
    pub fn columns(&self, samples: Vec<f64>) -> Vec<f32> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        return self.data.columns(&samples).unwrap_or_default();
        #[cfg(not(all(feature = "media", not(target_arch = "wasm32"))))]
        {
            let _ = samples;
            Vec::new()
        }
    }
}

pub enum LumitMediaStatus {
    Missing,
    Ready,
    /// On disk, but the decoder cannot read a picture or sound out of it.
    Undecodable,
}

/// A footage file's own vital statistics, as the container declares them.
///
/// What "a comp matching the footage" means when a clip is dragged onto the New
/// composition button (docs/07 §3.1): the size, the rate and the length come from
/// here. The rate is the exact pair the container carries and the duration is
/// rational seconds — both because a rate that went through a float would not come
/// back as 30000/1001 (docs/14 §2).
///
/// Audio-only media has no picture, so `width`/`height` are zero and the rate is
/// 0/1; the caller keeps its own size rather than making a comp no pixels wide.
#[frb(non_opaque)]
pub struct BridgeMediaInfo {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub duration: crate::api::effect::BridgeRational,
    /// The picture stream's codec as the container names it (`h264`, `png`),
    /// or `None` when there is no picture. The *user's* word for the file, not
    /// a display string of ours, so it crosses untranslated.
    pub video_codec: Option<String>,
    /// The sound stream's codec, or `None` when the file is silent.
    pub audio_codec: Option<String>,
    /// The sound's channel count and rate in hertz. Both zero when there is no
    /// sound — the panel says nothing rather than "0 channels".
    pub channels: u32,
    pub sample_rate: u32,
    /// How many audio streams the file carries. The codec, channels and rate
    /// above are the first one's, which is the one a layer sounds until it is
    /// told another ([`FootageReference::audio_streams`] lists them all).
    pub audio_streams: u32,
    /// Whether the picture is a **still** rather than something that runs.
    /// A still probes with a video stream too — one frame of it — so
    /// the question is whether the stream lasts, and the engine
    /// ([`lumit_media::probe::MediaProbe::runs_as_video`]) is the one place it is
    /// asked, so the panel cannot call a file a still while the Timeline cuts
    /// it as a clip.
    ///
    /// This is what replaced the panel's zero-picture-width inference: a file
    /// with no picture is `video_codec: None`, which is a different fact from
    /// a picture that does not move.
    pub is_still: bool,
    /// The timecode of the first frame, as a frame number at this rate: the
    /// one the item was given, else the file's own, else nought.
    pub start_frame: u64,
    /// Whether that timecode is written the drop-frame way.
    pub start_drop_frame: bool,
}

/// The rate a numbered run of stills plays at, as the exact pair the engine
/// stores (docs/14 §2: a rate that goes through a float does not come back).
///
/// Answered only for an item that **is** a run; one file is `None`, which is
/// what tells the Project panel's menu whether to offer the field at all.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeSequenceRate {
    pub fps_num: u32,
    pub fps_den: u32,
}

/// A footage item's In and Out marks, in seconds of its own time. An end left
/// unmarked is `None`, which reads as the item's own start or end.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeFootageTrim {
    pub trim_in: Option<crate::api::effect::BridgeRational>,
    pub trim_out: Option<crate::api::effect::BridgeRational>,
}

impl FootageReference {
    #[frb(ignore)]
    pub fn new(project: Uuid, id: Uuid) -> FootageReference {
        FootageReference { project, id }
    }

    #[frb(ignore)]
    pub fn project_id(&self) -> Uuid {
        self.project
    }

    #[frb(ignore)]
    pub fn id(&self) -> Uuid {
        self.id
    }

    #[frb(ignore)]
    pub(crate) fn project(&self) -> Result<Arc<std::sync::RwLock<LumitBridgeState>>, BridgeError> {
        let projects = PROJECTS.read().map_err(|_| BridgeError::ReadFailed)?;
        let project = projects.get(&self.project);

        let p = project.ok_or(BridgeError::InvalidProject)?;
        Ok(p.clone())
    }

    // copy pasted from lumit-ui/src/headless.rs
    // would be good if these could be shared
    //
    /// Where this footage's file actually is. `None` when the path cannot be
    /// resolved at all — a relative path in a project that has never been saved
    /// (so there is no directory to resolve against), or one that no longer
    /// exists on disk. The caller reports that as missing media, which is what
    /// it is; it is not an error worth surfacing separately.
    pub(crate) fn resolve_path(p: &LumitBridgeState, f: &FootageItem) -> Option<PathBuf> {
        if f.media.absolute_path.is_empty() {
            let path = p.path.clone()?;
            let path = path.parent()?;
            let path = path.join(PathBuf::from(&f.media.relative_path));
            path.canonicalize().ok()
        } else {
            Some(PathBuf::from(&f.media.absolute_path))
        }
    }

    #[cfg(feature = "media")]
    #[frb(ignore)]
    fn strip_source(&self) -> Result<Option<lumit_media::sequence::MediaSource>, BridgeError> {
        let project = self.project()?;
        let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        Ok(match doc.item(self.id) {
            Some(lumit_core::model::ProjectItem::Footage(item)) => {
                Self::resolve_source(&state, item)
            }
            _ => None,
        })
    }

    /// Identity, interpreted frame rate and frame count of the source color strip.
    pub fn color_strip_info(&self) -> Result<Option<(String, f64, u32)>, BridgeError> {
        #[cfg(feature = "media")]
        if let Some(src) = self.strip_source()? {
            return Ok(crate::color_index::info(&src.stamped()));
        }
        Ok(None)
    }

    /// Return consecutive frame colors from disk or the active source readers.
    /// A negative page count ends the run at the requested page. Colors are
    /// always chronological. Zero reads up to 256 cached pages without decoding.
    /// The flag identifies newly decoded pictures.
    pub fn color_strip_run(
        &self,
        key: String,
        page: u32,
        pages: i32,
    ) -> Result<(Vec<u32>, bool), BridgeError> {
        #[cfg(feature = "media")]
        if let Some(src) = self.strip_source()? {
            return Ok(
                crate::color_index::read(src.stamped(), key, page, pages).unwrap_or_default()
            );
        }
        let _ = (&key, page, pages);
        Ok((Vec::new(), false))
    }

    /// Open a contiguous indexed part of the source for arbitrary zoom and pan.
    pub fn open_waveform_source(
        &self,
        first: u32,
        last: u32,
        streams: Vec<u32>,
    ) -> Result<Option<WaveformSource>, BridgeError> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        if let Some(path) = self.strip_source()?.map(|src| src.path) {
            let sound = lumit_media::audio::SoundSource::streams_of(path, &streams);
            return Ok(crate::wave_tiles::SourceRange::open(&sound, first, last)
                .map(|data| WaveformSource { data }));
        }
        let _ = (first, last, streams);
        Ok(None)
    }

    /// Exact columns of a wide timeline window, when its source peaks are on disk.
    pub fn cached_waveform_view(
        &self,
        samples: Vec<f64>,
        streams: Vec<u32>,
    ) -> Result<Vec<f32>, BridgeError> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        if let Some(path) = self.strip_source()?.map(|src| src.path) {
            let sound = lumit_media::audio::SoundSource::streams_of(path, &streams);
            return Ok(
                crate::wave_tiles::SourceRange::for_samples(&sound, &samples)
                    .and_then(|source| source.columns(&samples))
                    .unwrap_or_default(),
            );
        }
        let _ = (samples, streams);
        Ok(Vec::new())
    }

    /// Restore consecutive existing waveform pages without opening an audio decoder.
    /// Background indexing can skip those pages without transferring their samples.
    pub fn cached_waveform_run(
        &self,
        page: u32,
        pages: u32,
        streams: Vec<u32>,
        background: bool,
    ) -> Result<(u32, Vec<u8>), BridgeError> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        if let Some(path) = self.strip_source()?.map(|src| src.path) {
            let sound = lumit_media::audio::SoundSource::streams_of(path, &streams);
            return Ok(crate::wave_tiles::cached_run(
                &sound, page, pages, background,
            ));
        }
        let _ = (page, pages, streams, background);
        Ok((0, Vec::new()))
    }

    /// A fixed source-clock waveform page. The disk index has one cell per
    /// 64 samples. Close inspection can address individual PCM samples.
    pub fn waveform_page(
        &self,
        page: u32,
        samples: bool,
        streams: Vec<u32>,
    ) -> Result<crate::api::layer::BridgeAudioPeaks, BridgeError> {
        use crate::api::layer::BridgeAudioPeaks;
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            let state = self.project()?;
            let path = {
                let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
                let doc = state.store.snapshot();
                let Some(lumit_core::model::ProjectItem::Footage(f)) = doc.item(self.id) else {
                    return Ok(BridgeAudioPeaks::empty());
                };
                Self::resolve_path(&state, f)
            };
            if let Some(path) = path {
                let sound = lumit_media::audio::SoundSource::streams_of(path, &streams);
                let width = if samples { 1 } else { 64 };
                let span = f64::from(width * 2048) / f64::from(crate::peaks::PEAK_RATE);
                let start = f64::from(page) * span;
                return Ok(crate::wave_tiles::read(
                    &sound,
                    start,
                    start + span,
                    2048,
                    true,
                    false,
                    |t| t,
                )
                .unwrap_or_else(BridgeAudioPeaks::empty));
            }
        }
        let _ = (page, samples, streams);
        Ok(BridgeAudioPeaks::empty())
    }

    /// Where this footage was **last known** to be, whether or not anything is
    /// there now — which is exactly what [`Self::resolve_path`] cannot say,
    /// because it answers `None` for a file that has moved and moved files are
    /// the whole subject of a relink. The relative path is resolved against the
    /// project's folder without touching the disk (a missing file cannot be
    /// canonicalised).
    fn stored_path(p: &LumitBridgeState, f: &FootageItem) -> Option<PathBuf> {
        if !f.media.absolute_path.is_empty() {
            return Some(PathBuf::from(&f.media.absolute_path));
        }
        if f.media.relative_path.is_empty() {
            return None;
        }
        let dir = p.path.as_deref()?.parent()?;
        Some(dir.join(&f.media.relative_path))
    }

    /// [`Self::resolve_path`] together with what kind of media the item says it
    /// is: one file, or the numbered run that file belongs to.
    ///
    /// Everything that probes, indexes or decodes footage asks for this rather
    /// than the bare path, because for an image sequence the two are different
    /// questions — the path is the file that gets stat-ed and relinked, the run
    /// is what actually plays.
    ///
    /// A build with no decoder has nothing that opens media and so no caller
    /// for this; the questions that survive there are about the *file*, and
    /// [`Self::resolve_path`] is the one that answers them.
    #[cfg(feature = "media")]
    pub(crate) fn resolve_source(
        p: &LumitBridgeState,
        f: &FootageItem,
    ) -> Option<lumit_media::sequence::MediaSource> {
        Some(lumit_media::sequence::MediaSource {
            path: Self::resolve_path(p, f)?,
            sequence_fps: f
                .sequence
                .as_ref()
                .map(|s| (s.frame_rate.num(), s.frame_rate.den())),
            source_layer: f.file_layer(),
            render_pass: f.interpretation.render_pass.clone(),
            interpret: lumit_render::source::interpretation(f),
            stamp: None,
        })
    }

    /// Point this footage item at `path`, and fix every *other* missing item
    /// that moved the same way — one undo step for the lot.
    ///
    /// The sibling sweep is the behaviour that makes relinking a moved project
    /// bearable: footage almost always moves as a folder, so relinking one clip
    /// by hand should not mean relinking forty. A sibling is only touched when it
    /// currently fails to resolve *and* a file of its name exists beside the
    /// picked one, so a healthy item is never repointed.
    ///
    /// It sweeps **two** ways, because footage is not usually one flat folder.
    /// A clip that moved from `old/a/b/clip.mov` to `new/a/b/clip.mov` says
    /// where the whole tree went — that is
    /// [`lumit_project::path_mapping`], docs/10 §2's "relinking one file
    /// automatically relinks siblings that resolve under the same path
    /// mapping" — so every sibling under the old root is looked for at the same
    /// place under the new one, subfolders and all. A sibling the mapping does
    /// not cover (or a rename, which cannot generalise) falls back to the flat
    /// look beside the picked file. Either way the file has to actually be
    /// there.
    #[frb(sync)]
    pub fn relink(&self, path: String) -> Result<(), BridgeError> {
        if path.trim().is_empty() {
            return Err(BridgeError::MediaPathUnresolved);
        }
        // Only the sequence rewrite below moves the pick, and that is the
        // decoder's to do.
        #[cfg_attr(not(feature = "media"), allow(unused_mut))]
        let mut picked = PathBuf::from(&path);
        let proj = self.project()?;

        // The media this relink points at, so the probe worker can be reading
        // it while the user is still looking at the picker's afterglow: the
        // panel asks every repointed item for its status the moment the change
        // lands.
        #[cfg(feature = "media")]
        let mut repointed: Vec<lumit_media::sequence::MediaSource> = Vec::new();

        let ops = {
            let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = p.store.snapshot();

            // Refuse early if this reference does not name footage at all.
            match doc.item(self.id).ok_or(BridgeError::InvalidItem)? {
                lumit_core::model::ProjectItem::Footage(_) => {}
                _ => return Err(BridgeError::InvalidItem),
            }

            // **Relinking an image sequence by any of its files relinks the
            // run**. A sequence item points at the run's *first* file,
            // so a user who picks frame 42 out of the picker is answered with
            // frame 1 of the run that frame 42 is in — before anything else
            // reads `picked`. Without this the path rewrite below would compare
            // `frame0001.png` against `frame0042.png`, find `.png` as all they
            // share, and sweep every sibling to a prefix built out of half a
            // frame number.
            //
            // Working out which run a file belongs to is the decoder crate's
            // job, so a build without it cannot do this: there the picked file
            // is taken at face value, which is the same thing that build does
            // with the sequence everywhere else — it reads as the one file it
            // can name.
            #[cfg(feature = "media")]
            let mut span_name = None;
            #[cfg(feature = "media")]
            if matches!(
                doc.item(self.id),
                Some(lumit_core::model::ProjectItem::Footage(f)) if f.sequence.is_some()
            ) {
                if let Some(run) = lumit_media::sequence::detect(&picked) {
                    span_name = Some(run.display_name());
                    picked = run.first;
                }
            }

            let folder = picked.parent().map(std::path::Path::to_path_buf);
            let project_dir = p.path.as_deref().and_then(|p| p.parent());

            // Where the picked file used to be, and so where everything else
            // moved to. Read before the sweep because it is a fact about the
            // *target*, and the sweep visits the items in project order.
            let mapping = match doc.item(self.id) {
                Some(lumit_core::model::ProjectItem::Footage(target)) => {
                    Self::stored_path(&p, target)
                        .and_then(|old| lumit_project::path_mapping(&old, &picked))
                }
                _ => None,
            };

            let mut ops = Vec::new();
            for item in &doc.items {
                let lumit_core::model::ProjectItem::Footage(other) = item else {
                    continue;
                };
                let is_target = other.id == self.id;

                let candidate = if is_target {
                    picked.clone()
                } else {
                    // Only sweep items that are actually broken, and only to a
                    // file that really exists beside the picked one.
                    if Self::resolve_path(&p, other).is_some_and(|p| p.is_file()) {
                        continue;
                    }
                    // Where the same move would have put this one, then simply
                    // beside the picked file.
                    let moved = mapping
                        .as_ref()
                        .zip(Self::stored_path(&p, other))
                        .and_then(|(mapping, old)| lumit_project::apply_mapping(mapping, &old));
                    let beside = folder.as_ref().map(|folder| {
                        // Split on both separators: a path written on the other
                        // sort of machine comes back whole from `file_name`.
                        let name = lumit_project::file_name_of(&other.media.relative_path)
                            .unwrap_or(other.name.as_str());
                        folder.join(name)
                    });
                    let Some(candidate) = moved
                        .into_iter()
                        .chain(beside)
                        .find(|candidate| candidate.is_file())
                    else {
                        continue;
                    };
                    candidate
                };

                let mut media = other.media.clone();
                media.absolute_path = candidate.to_string_lossy().into_owned();
                if let Some(dir) = project_dir {
                    if let Some(rel) = lumit_project::relative_between(dir, &candidate) {
                        media.relative_path = rel;
                    }
                }
                media.fingerprint = lumit_project::fingerprint_path(&candidate).ok();
                let same_file = Self::resolve_path(&p, other).as_ref() == Some(&candidate);
                // A run still wearing its import name is renamed for its new span.
                // The old name is matched with any digits, so a name the user chose is kept.
                #[cfg(feature = "media")]
                if let Some(name) = span_name.as_ref().filter(|_| is_target) {
                    let was = Self::stored_path(&p, other).map(|first| {
                        lumit_media::sequence::Run {
                            pattern: PathBuf::new(),
                            start: 0,
                            count: 1,
                            first,
                        }
                        .display_name()
                    });
                    let automatic = was.is_some_and(|was| {
                        was.len() == other.name.len()
                            && was.contains('[')
                            && was
                                .bytes()
                                .zip(other.name.bytes())
                                .all(|(a, b)| a == b || (a.is_ascii_digit() && b.is_ascii_digit()))
                    });
                    if automatic && *name != other.name {
                        ops.push(lumit_core::ops::Op::RenameItem {
                            id: other.id,
                            name: name.clone(),
                        });
                    }
                }
                #[cfg(feature = "media")]
                repointed.push(lumit_media::sequence::MediaSource {
                    path: candidate,
                    sequence_fps: other.sequence_fps(),
                    source_layer: other.file_layer(),
                    render_pass: other.interpretation.render_pass.clone(),
                    interpret: lumit_render::source::interpretation(other),
                    stamp: None,
                });
                // The file it already names, unchanged, is only read again.
                if !same_file || media.fingerprint != other.media.fingerprint {
                    // Another file's words are not this one's.
                    let (now, was) = (&media.fingerprint, &other.media.fingerprint);
                    let changed = now.as_ref().zip(was.as_ref());
                    let changed =
                        changed.is_some_and(|(a, b)| a.head_tail_hash != b.head_tail_hash);
                    ops.push(lumit_core::ops::Op::SetMediaRef {
                        id: other.id,
                        media: Box::new(media),
                    });
                    if changed && doc.transcripts.contains_key(&other.id) {
                        ops.push(lumit_core::ops::Op::EditTranscript {
                            item: other.id,
                            edit: Box::new(lumit_core::transcript::TranscriptEdit::Set(None)),
                        });
                    }
                }
            }
            ops
        };

        let op = match ops.len() {
            0 | 1 => ops.into_iter().next(),
            _ => Some(lumit_core::ops::Op::Batch { ops }),
        };
        if let Some(op) = op {
            let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
            proj.store.commit(op).map_err(BridgeError::OpError)?;
        }

        // After the commit and outside the lock: queueing is a channel send,
        // but the rule is the rule (docs/14 §3).
        #[cfg(feature = "media")]
        for src in &repointed {
            crate::probe::request(src);
        }
        Ok(())
    }

    /// The rate this item's numbered run of stills plays at, or `None` when it
    /// is one ordinary file.
    ///
    /// Stills carry no rate of their own, so this is the item's own statement
    /// and the only rate there is — the Project panel's menu reads it to fill
    /// its field, and gets `None` for everything that is not a run.
    #[frb(sync)]
    pub fn sequence_rate(&self) -> Result<Option<BridgeSequenceRate>, BridgeError> {
        let state = self.project()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        match state.store.snapshot().item(self.id) {
            Some(lumit_core::model::ProjectItem::Footage(f)) => Ok(f
                .sequence_fps()
                .map(|(fps_num, fps_den)| BridgeSequenceRate { fps_num, fps_den })),
            _ => Err(BridgeError::InvalidItem),
        }
    }

    /// Correct the speed of an imported run of stills (docs/07 §3.1). One
    /// gesture, one op, one undo step, exactly as a relink is.
    ///
    /// The rate crosses as the exact pair, so 23.976 arrives as 24000/1001 and
    /// stays it. A rate of nought, an item that is one file and an item that is
    /// not there are all refused rather than rounded into something legal.
    ///
    /// Everything that reads the run resolves its timing from the document, so
    /// the new rate reaches the decode plan and the name of every frame that
    /// reads this item on the next render; the panel hears about it through the
    /// op's item scope.
    #[frb(sync)]
    pub fn set_sequence_rate(&self, fps_num: u32, fps_den: u32) -> Result<(), BridgeError> {
        let frame_rate = lumit_core::time::FrameRate::new(fps_num, fps_den)
            .map_err(|_| BridgeError::InvalidFrameRate)?;
        let state = self.project()?;

        // The run at its new rate, so the probe worker can be re-reading it
        // while the menu is still closing: a rate change is a different piece
        // of footage as far as every probe, index and frame name is concerned.
        #[cfg(feature = "media")]
        let repointed = {
            let proj = state.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = proj.store.snapshot();
            match doc.item(self.id) {
                Some(lumit_core::model::ProjectItem::Footage(f)) => Self::resolve_path(&proj, f)
                    .map(|path| lumit_media::sequence::MediaSource {
                        path,
                        sequence_fps: Some((fps_num, fps_den)),
                        source_layer: None,
                        render_pass: f.interpretation.render_pass.clone(),
                        interpret: lumit_render::source::interpretation(f),
                        stamp: None,
                    }),
                _ => None,
            }
        };

        {
            let proj = state.write().map_err(|_| BridgeError::WriteFailed)?;
            proj.store
                .commit(lumit_core::ops::Op::SetSequenceRate {
                    id: self.id,
                    frame_rate,
                })
                .map_err(BridgeError::OpError)?;
        }

        // After the commit and outside the lock, as the relink's sweep does.
        #[cfg(feature = "media")]
        if let Some(src) = repointed {
            crate::probe::request(src);
        }
        Ok(())
    }

    /// The stretch marked with In and Out on the source side, which is what
    /// this item brings into a composition.
    #[frb(sync)]
    pub fn trim(&self) -> Result<BridgeFootageTrim, BridgeError> {
        let state = self.project()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        let trim = doc.footage_trims.get(&self.id);
        let crossing = |t: Option<lumit_core::time::Rational>| {
            t.map(|t| crate::api::effect::BridgeRational {
                num: t.num(),
                den: t.den(),
            })
        };
        Ok(BridgeFootageTrim {
            trim_in: crossing(trim.and_then(|t| t.in_point)),
            trim_out: crossing(trim.and_then(|t| t.out_point)),
        })
    }

    /// Mark the stretch this item brings into a composition, one undo step a
    /// press. Both ends `None` clears the marks, and marks the item already
    /// has are not written again.
    #[frb(sync)]
    pub fn set_trim(
        &self,
        trim_in: Option<crate::api::effect::BridgeRational>,
        trim_out: Option<crate::api::effect::BridgeRational>,
    ) -> Result<(), BridgeError> {
        let read = |t: Option<crate::api::effect::BridgeRational>| {
            t.map(|t| {
                lumit_core::time::Rational::new(t.num, t.den).map_err(|_| BridgeError::InvalidTime)
            })
            .transpose()
        };
        let trim = lumit_core::model::FootageTrim {
            in_point: read(trim_in)?,
            out_point: read(trim_out)?,
            extra: serde_json::Map::new(),
        };
        let state = self.project()?;
        let proj = state.write().map_err(|_| BridgeError::WriteFailed)?;
        let unmarked = trim.in_point.is_none() && trim.out_point.is_none();
        let now = proj.store.snapshot().footage_trims.get(&self.id).cloned();
        if now.as_ref() == Some(&trim) || (unmarked && now.is_none()) {
            return Ok(());
        }
        proj.store
            .commit(lumit_core::ops::Op::SetFootageTrim {
                id: self.id,
                trim: Some(Box::new(trim)),
            })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }

    /// A small decoded picture of one frame of this footage, for the Project
    /// panel row and the preview card's hover scrub. `frame` counts from the
    /// start of the file, so `0` is the poster frame every row asks for.
    /// `None` when the file cannot be resolved or decoded — a missing
    /// or unsupported item shows its type glyph instead.
    ///
    /// Deliberately **not** `#[frb(sync)]`: a cold video decode is FFmpeg work
    /// measured in tens of milliseconds, so it must not run on Dart's UI isolate.
    /// frb puts an async call on its own worker pool and Dart simply awaits it —
    /// which is the whole of what v0 needed a hand-rolled isolate, a wire
    /// protocol, a `TransferableTypedData` hand-off and a generation map to
    /// achieve. Memoised per (item, size, frame) in the project's media cache,
    /// so a rebuild costs nothing and a scrub back over ground already covered
    /// answers from RAM.
    ///
    /// The pixels are small enough that frb's per-byte `Vec<u8>` encoding does not
    /// matter here: at the panel's 56 px longer edge this is a few kilobytes, not
    /// the megabytes a Viewer frame carries.
    ///
    /// Declared whatever the features are, so the generated Dart is one shape:
    /// a build with no decoder answers `None` rather than the method being
    /// absent and the Dart side failing to compile against it.
    #[cfg(not(feature = "media"))]
    pub fn thumbnail(
        &self,
        max_edge: u32,
        frame: i64,
    ) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
        let _ = (max_edge, frame);
        Ok(None)
    }

    #[cfg(feature = "media")]
    pub fn thumbnail(
        &self,
        max_edge: u32,
        frame: i64,
    ) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
        let project = self.project()?;

        // **The path and any cached picture under the guard, then let it go.**
        // An FFmpeg decode is far too slow to hold a project across, and the
        // write half is worse than the read half — a Rust `RwLock` with a
        // writer waiting turns new readers away, so a decode under the write
        // guard is every `#[frb(sync)]` question queued behind a video file
        // opening (docs/14 §1, and the freeze of 9d96a24f). The lock comes back
        // only to store the result, which is what `clip_thumbnail` already
        // does for the Timeline's version of this picture.
        let (src, cached) = {
            let proj = project.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = proj.store.snapshot();
            let Some(lumit_core::model::ProjectItem::Footage(footage)) = doc.item(self.id) else {
                return Ok(None);
            };
            let Some(src) = Self::resolve_source(&proj, footage) else {
                return Ok(None);
            };
            let cached = crate::media::thumb_cached(&proj.media, self.id, &src, max_edge, frame);
            (src, cached)
        };

        let thumb = match cached {
            Some(hit) => hit,
            None => {
                let Some(decoded) = crate::media::thumb_decode(&src, max_edge, frame) else {
                    return Ok(None);
                };
                if let Ok(mut proj) = project.write() {
                    crate::media::thumb_store(
                        &mut proj.media,
                        self.id,
                        &src,
                        max_edge,
                        frame,
                        &decoded,
                    );
                }
                decoded
            }
        };

        let (width, height, rgba) = thumb;
        Ok(Some(BridgeRenderedFrame {
            // The moment this picture is of, in the file's own frames. Not a
            // composition's playhead: there is no comp behind a thumbnail.
            frame: frame.max(0).unsigned_abs(),
            width,
            height,
            rgba,
        }))
    }

    /// Play this file's own sound from the top — the Project panel's preview
    /// (docs/07 §3.1). `false` when the file cannot be found on this machine,
    /// so the panel can hush the button rather than offer a play that is silent.
    /// [`Self::preview_audio_from`] starts part way in.
    ///
    /// There is no composition behind it and no layer made: the file is decoded
    /// and heard as it is. Stopping is [`crate::api::audio::audio_stop`] and
    /// where it has got to is [`crate::api::audio::audio_clock`] — one pair of
    /// speakers, so one transport, and playing a comp silences a preview.
    ///
    /// Whether this file *has* any sound is [`Self::media_info`]'s
    /// `audio_codec`, which the panel already holds; asking again here would be
    /// a second probe for an answer that is on the screen.
    ///
    /// A build with no decoder can open nothing, so it says so and the button
    /// never appears.
    ///
    /// **A file with several audio streams is heard as it would be placed.**
    /// `arrival` is the setting *Several audio streams arrive as*: left out
    /// or the first stream, the preview is the first stream; mixed or a layer
    /// each, it is every stream together, which is what the layers it would
    /// become sound like.
    #[frb(sync)]
    pub fn preview_audio(
        &self,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<bool, BridgeError> {
        self.preview_audio_from(0.0, arrival)
    }

    /// [`Self::preview_audio`] from `start_seconds` into the file, which is
    /// what the Source viewer plays from its own playhead.
    ///
    /// `audio_clock` then reads **the file's own time**: seconds from the top
    /// of the file, so it starts at `start_seconds` and not at zero. A start
    /// past the end of the file is held to the end, and a negative one is
    /// the top.
    #[cfg(not(feature = "media"))]
    #[frb(sync)]
    pub fn preview_audio_from(
        &self,
        start_seconds: f64,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<bool, BridgeError> {
        let _ = (start_seconds, arrival);
        Ok(false)
    }

    #[cfg(feature = "media")]
    #[frb(sync)]
    pub fn preview_audio_from(
        &self,
        start_seconds: f64,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<bool, BridgeError> {
        let project = self.project()?;
        let proj = project.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = proj.store.snapshot();
        let Some(lumit_core::model::ProjectItem::Footage(footage)) = doc.item(self.id) else {
            return Err(BridgeError::InvalidItem);
        };
        let Some(src) = Self::resolve_source(&proj, footage) else {
            return Ok(false);
        };
        // Every stream the file would be placed with, heard together.
        let arrival = arrival.unwrap_or(crate::api::streams::BridgeStreamsArrival::First);
        let count = crate::streams::of_item(&proj, footage).len();
        let places: Vec<u32> = arrival
            .sounds(count)
            .iter()
            .flat_map(|plays| plays.places().to_vec())
            .collect();
        let sound = lumit_media::audio::SoundSource::streams_of(src.path, &places);
        // The lock goes before the decode does: `preview` spawns and returns,
        // so nothing slow happens under the project guard (docs/14 §1).
        drop(proj);
        crate::audio::preview::preview(self.id, sound, start_seconds);
        Ok(true)
    }

    /// This footage's declared size, rate and length, or `None` when the file
    /// cannot be resolved or does not probe.
    ///
    /// Async for the same reason `thumbnail` is: probing opens the container with
    /// FFmpeg, which is not work for Dart's UI isolate. Declared whatever the
    /// features are, so a build with no decoder answers `None` rather than the
    /// method being absent and the Dart side failing to compile against it.
    #[cfg(not(feature = "media"))]
    pub fn media_info(&self) -> Result<Option<BridgeMediaInfo>, BridgeError> {
        Ok(None)
    }

    /// Draw this footage item on its own, into Viewer view `view`
    /// (docs/impl/multi-viewer.md §3.6) — the footage view.
    ///
    /// **The picture is the item, not a composition of it.** A scratch
    /// composition sized to the item is built on a clone of the document and
    /// composited by the ordinary walk, so the frame arrives down the same
    /// zero-copy transport at the same quality. Nothing is committed: no op,
    /// no undo step, and nothing in the Project panel.
    ///
    /// Quiet where there is nothing to draw — an item that has gone, or media
    /// with no picture in it — because a view showing its empty state is the
    /// honest answer and not a fault.
    // The item's size, rate and length all cross, because a footage view is
    // sized to the item and the frontend is the side that has probed it.
    #[allow(clippy::too_many_arguments)]
    #[frb(sync)]
    pub fn render_view(
        &self,
        frame: u64,
        scale: f32,
        width: u32,
        height: u32,
        rate_num: u32,
        rate_den: u32,
        frames: u64,
        view: u32,
    ) -> Result<(), BridgeError> {
        let project = crate::api::project::ProjectReference::new(self.project);
        let state = project.state()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        let Some(sender) = &state.sender else {
            return Err(BridgeError::InvalidWorkerState);
        };
        sender
            .send(crate::api::worker_thread::WorkerRequest::RenderItem(
                crate::api::worker_thread::RenderItemRequest {
                    project: project.clone(),
                    of: crate::scratch::ScratchOf::Footage(self.id),
                    effects: false,
                    frame,
                    scale,
                    size: (width, height),
                    rate: (rate_num, rate_den),
                    frames,
                    view,
                },
            ))
            .map_err(|_| BridgeError::InvalidWorkerState)
    }

    #[cfg(feature = "media")]
    pub fn media_info(&self) -> Result<Option<BridgeMediaInfo>, BridgeError> {
        let proj = self.project()?;
        let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;

        let snapshot = proj.store.snapshot();
        let Some(lumit_core::model::ProjectItem::Footage(footage)) = snapshot.item(self.id) else {
            return Err(BridgeError::InvalidItem);
        };
        let Some(src) = Self::resolve_source(&proj, footage) else {
            return Ok(None);
        };
        let Some(info) = crate::probe::ensure_probed(&src) else {
            return Ok(None);
        };

        // The only sanctioned route back from the container's floating-point
        // duration is an explicit grid (docs/impl/rational-time.md §4); the
        // millisecond grid is the resolution the Duration field edits in anyway.
        let duration = lumit_core::time::Rational::from_f64_on_grid(info.duration_seconds, 1000)
            .unwrap_or(lumit_core::time::Rational::ZERO);
        let video = info.video.as_ref();
        let shown = video.and_then(|v| {
            let (num, den) = (
                u32::try_from(v.fps_num).ok()?,
                u32::try_from(v.fps_den).ok()?,
            );
            lumit_core::time::FrameRate::new(num, den).ok()
        });
        let (start_frame, start_drop_frame) =
            crate::api::interpret::start_timecode(footage, &src, shown).unwrap_or((0, false));
        Ok(Some(BridgeMediaInfo {
            width: video.map_or(0, |v| v.width),
            height: video.map_or(0, |v| v.height),
            fps_num: video
                .and_then(|v| u32::try_from(v.fps_num).ok())
                .unwrap_or(0),
            fps_den: video
                .and_then(|v| u32::try_from(v.fps_den).ok())
                .unwrap_or(1),
            duration: crate::api::effect::BridgeRational {
                num: duration.num(),
                den: duration.den(),
            },
            video_codec: video.map(|v| v.codec.clone()),
            audio_codec: info.audio.as_ref().map(|a| a.codec.clone()),
            channels: info
                .audio
                .as_ref()
                .and_then(|a| u32::try_from(a.channels).ok())
                .unwrap_or(0),
            sample_rate: info
                .audio
                .as_ref()
                .and_then(|a| u32::try_from(a.sample_rate).ok())
                .unwrap_or(0),
            audio_streams: info.audio_streams().count() as u32,
            // Has a picture, but it does not run.
            is_still: info.has_picture() && !info.runs_as_video(),
            start_frame,
            start_drop_frame,
        }))
    }

    /// Where this item's file is, as the *project* records it: the relative
    /// path a saved project actually carries, falling back to the
    /// absolute one only when the project has never been saved and there is
    /// nothing to be relative to.
    ///
    /// Display data — the Project panel's Path column. It says where the
    /// reference points, not whether anything is there; `get_status` is the
    /// question about the disk, and this deliberately touches none.
    /// Show this footage's file in the desktop's own file manager. False when
    /// the file can't be found, or no window could be opened.
    #[frb(sync)]
    #[must_use]
    pub fn reveal(&self) -> bool {
        let path = self.project().ok().and_then(|proj| {
            let proj = proj.read().ok()?;
            let snapshot = proj.store.snapshot();
            match snapshot.item(self.id) {
                Some(lumit_core::model::ProjectItem::Footage(footage)) => {
                    Self::resolve_path(&proj, footage)
                }
                _ => None,
            }
        });
        path.is_some_and(|path| crate::export::reveal_in_folder(&path.to_string_lossy()))
    }

    /// Where the file is on disk, a path kept relative to the project
    /// resolved against the project's folder. Whether anything is there is
    /// [`Self::get_status`]'s question.
    #[frb(sync)]
    pub fn file_path(&self) -> Result<String, BridgeError> {
        let proj = self.project()?;
        let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let snapshot = proj.store.snapshot();
        let Some(lumit_core::model::ProjectItem::Footage(footage)) = snapshot.item(self.id) else {
            return Err(BridgeError::InvalidItem);
        };
        // Collected back from its parts, so a stored `clips/a.mov` reads with
        // this system's separators.
        Ok(Self::stored_path(&proj, footage).map_or_else(
            || footage.media.display_path().to_owned(),
            |path| {
                path.components()
                    .collect::<PathBuf>()
                    .to_string_lossy()
                    .into_owned()
            },
        ))
    }

    pub fn get_status(&self) -> Result<LumitMediaStatus, BridgeError> {
        let proj = self.project()?;
        let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;

        let snapshot = proj.store.snapshot();
        let item = snapshot.item(self.id).ok_or(BridgeError::InvalidItem)?;

        match item {
            lumit_core::model::ProjectItem::Footage(footage_item) => {
                // An unresolvable path is missing media.
                let Some(path) = Self::resolve_path(&proj, footage_item) else {
                    return Ok(LumitMediaStatus::Missing);
                };
                // Whether a file is *there* is not a question for the decoder,
                // and a media-less build used to answer "ready" for a path that
                // plainly was not on disk. Asking the filesystem costs
                // one stat and gives both builds the same answer.
                if !lumit_media::is_file(&path) && !lumit_ingress::files::exists(&path) {
                    return Ok(LumitMediaStatus::Missing);
                }

                // It is there; whether it *decodes* takes a prober. A build
                // without one answers that it resolved, because reporting
                // "missing" for a file plainly on disk would send the user to
                // relink something that is not lost.
                //
                // Through the probe worker's cache, which is keyed by the
                // file's own size and modification time — so this still asks
                // *this* file, and a file that has been replaced or has gone
                // away since the last question is read again rather than
                // answered from memory.
                #[cfg(not(feature = "media"))]
                let probed = true;
                #[cfg(feature = "media")]
                let probed = lumit_scene::is_model(&path)
                    || Self::resolve_source(&proj, footage_item).is_some_and(crate::probe::reads);

                // A run with a file that would not read wears the badge too,
                // though a neighbour is drawn in that file's place.
                #[cfg(feature = "media")]
                let probed = probed
                    && !lumit_media::sequence::unreadable_frames()
                        .iter()
                        .any(|(source, _)| source.canonicalize().ok() == path.canonicalize().ok());
                if probed {
                    Ok(LumitMediaStatus::Ready)
                } else {
                    Ok(LumitMediaStatus::Undecodable)
                }
            }
            _ => Err(BridgeError::InvalidItem),
        }
    }
}

// ---------------------------------------------------------------------------
// Proxies: the second media reference, its two switches, and the
// MAKE-PROXY job that fills it in.
// ---------------------------------------------------------------------------

/// The stand-in file attached to one footage item, as the Project panel's row
/// reads it.
///
/// Three row states, all readable from here: no proxy at all (`None` from
/// [`FootageReference::get_proxy`]), one attached and being read (`in_use`), and
/// one attached but switched off — either by this item's own tick or by the
/// project's master switch.
///
/// Whether the file on the end of it is *usable* is a different question, about
/// media rather than about the document, and nothing here answers it: the
/// renderer falls back to the original on its own when a proxy is missing or
/// disagrees about the footage's length, deliberately without reporting it as
/// missing media.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeProxy {
    /// Where the stand-in is, in the same form the Path column shows for the
    /// original: the relative path a saved project carries, else the absolute
    /// one.
    pub path: String,
    /// This item's own *use proxy* tick.
    pub enabled: bool,
    /// Whether the document actually reads it — this item's tick and the
    /// project's master switch both on.
    pub in_use: bool,
}

/// How a MAKE-PROXY transcode is getting on. One runs at a time, so this is a
/// process-wide reading exactly as `export_poll` is.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeProxyState {
    /// Nothing has run since start-up.
    Idle,
    Running {
        frame: u64,
        /// Zero until the source's length has been read.
        total: u64,
    },
    /// The finished file — already attached to its item by the time this is
    /// read.
    Done {
        path: String,
    },
    Failed {
        error: String,
    },
}

impl FootageReference {
    /// The proxy attached to this item, or `None` when there is none.
    #[frb(sync)]
    pub fn get_proxy(&self) -> Result<Option<BridgeProxy>, BridgeError> {
        let proj = self.project()?;
        let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = proj.store.snapshot();
        let Some(proxy) = doc.proxy(self.id) else {
            return Ok(None);
        };
        Ok(Some(BridgeProxy {
            path: proxy.media.display_path().to_owned(),
            enabled: proxy.enabled,
            in_use: doc.proxy_in_use(self.id).is_some(),
        }))
    }

    /// Attach `path` as this item's proxy, replacing any proxy already there,
    /// and switch it on.
    ///
    /// One undo step: the op carries the whole reference, so attaching and
    /// detaching invert each other exactly as a relink does.
    #[frb(sync)]
    pub fn set_proxy(&self, path: String) -> Result<(), BridgeError> {
        if path.trim().is_empty() {
            return Err(BridgeError::MediaPathUnresolved);
        }
        attach_proxy(self.project, self.id, std::path::Path::new(&path))
    }

    /// Detach this item's proxy. The file on disk is left alone — a proxy took
    /// minutes to make, and forgetting it in the project is not a reason to
    /// delete it.
    #[frb(sync)]
    pub fn clear_proxy(&self) -> Result<(), BridgeError> {
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::SetItemProxy {
                id: self.id,
                proxy: None,
            })
            .map(|_| ())
            .map_err(BridgeError::OpError)
    }

    /// This item's own *use proxy* tick, leaving the proxy attached — how one
    /// clip is checked at full quality without giving up the proxy.
    ///
    /// Refused on an item with no proxy: the panel does not draw the tick on a
    /// row that has nothing to tick.
    #[frb(sync)]
    pub fn set_use_proxy(&self, on: bool) -> Result<(), BridgeError> {
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::SetItemUseProxy {
                id: self.id,
                use_proxy: on,
            })
            .map(|_| ())
            .map_err(BridgeError::OpError)
    }

    /// Where MAKE-PROXY would write this item's proxy: beside the original,
    /// with `_proxy` before a `.mov` extension.
    ///
    /// Shown before the job starts, so a file already there can be pointed out
    /// rather than silently overwritten.
    #[frb(sync)]
    pub fn proxy_path(&self) -> Result<String, BridgeError> {
        let source = self.source_path()?;
        Ok(lumit_render::proxy::proxy_path_for(&source)
            .to_string_lossy()
            .into_owned())
    }

    /// Make this item's proxy: transcode the original half as wide, and attach
    /// the result when it lands.
    ///
    /// Returns as soon as the job is *running*; ask [`proxy_poll`] how it is
    /// getting on. One asked for while another runs waits its turn, since two
    /// transcodes share one disk, and starts when the one before it lands.
    #[frb(sync)]
    pub fn make_proxy(&self) -> Result<(), BridgeError> {
        let source = self.source_path()?;
        let dest = lumit_render::proxy::proxy_path_for(&source);
        crate::proxy::start(self.project, self.id, source, dest).map_err(BridgeError::ExportFailed)
    }

    /// The original's own file, which is what a proxy is made from and what the
    /// proxy's name is derived from.
    #[frb(ignore)]
    fn source_path(&self) -> Result<PathBuf, BridgeError> {
        let proj = self.project()?;
        let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = proj.store.snapshot();
        let Some(lumit_core::model::ProjectItem::Footage(footage)) = doc.item(self.id) else {
            return Err(BridgeError::InvalidItem);
        };
        Self::resolve_path(&proj, footage).ok_or(BridgeError::MediaPathUnresolved)
    }
}

/// A reference to a file on disk, built the way a relink builds one: the
/// absolute path for this session, the project-relative path where there is a
/// project directory to be relative to (the only one a saved `.lum` carries),
/// and a content fingerprint so a moved file can be found again.
///
/// Every second file a project can name goes through here — a proxy, and the
/// colour config — so none of them can quietly disagree about what gets written
/// into the file.
#[frb(ignore)]
pub(crate) fn media_ref_at(
    project_dir: Option<&std::path::Path>,
    path: &std::path::Path,
) -> lumit_core::model::MediaRef {
    let mut media = lumit_core::model::MediaRef {
        relative_path: String::new(),
        absolute_path: path.to_string_lossy().into_owned(),
        fingerprint: None,
        extra: serde_json::Map::new(),
    };
    if let Some(dir) = project_dir {
        if let Some(rel) = lumit_project::relative_between(dir, path) {
            media.relative_path = rel;
        }
    }
    media.fingerprint = lumit_project::fingerprint_path(path).ok();
    media
}

/// Point `item`'s proxy at `path`, switched on — the one place a proxy is
/// attached, whether by the picker or by a transcode that has just landed.
#[frb(ignore)]
pub(crate) fn attach_proxy(
    project: Uuid,
    item: Uuid,
    path: &std::path::Path,
) -> Result<(), BridgeError> {
    let proj = {
        let projects = PROJECTS.read().map_err(|_| BridgeError::ReadFailed)?;
        projects
            .get(&project)
            .ok_or(BridgeError::InvalidProject)?
            .clone()
    };

    let media = {
        let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = p.store.snapshot();
        if !matches!(
            doc.item(item),
            Some(lumit_core::model::ProjectItem::Footage(_))
        ) {
            return Err(BridgeError::InvalidItem);
        }
        media_ref_at(p.path.as_deref().and_then(|p| p.parent()), path)
    };

    let p = proj.write().map_err(|_| BridgeError::WriteFailed)?;
    p.store
        .commit(lumit_core::ops::Op::SetItemProxy {
            id: item,
            proxy: Some(Box::new(lumit_core::model::ProxyRef {
                media,
                enabled: true,
                extra: serde_json::Map::new(),
            })),
        })
        .map(|_| ())
        .map_err(BridgeError::OpError)
}

/// How the running MAKE-PROXY job is getting on. Safe to call on the
/// interface's own cadence: it drains a channel and reads two numbers.
///
/// Reading is also what *finishes* the job: a transcode that has just landed is
/// attached to its item here, so an item gains its proxy whether or not the
/// panel that asked for it is still on screen.
#[frb(sync)]
pub fn proxy_poll() -> BridgeProxyState {
    match crate::proxy::poll() {
        crate::proxy::State::Idle => BridgeProxyState::Idle,
        crate::proxy::State::Running { frame, total } => BridgeProxyState::Running {
            frame: frame as u64,
            total: total as u64,
        },
        crate::proxy::State::Done { path } => BridgeProxyState::Done { path },
        crate::proxy::State::Failed { error } => BridgeProxyState::Failed { error },
    }
}

/// Ask the running MAKE-PROXY job to stop. The half-written file is removed — a
/// cancelled proxy leaves nothing pretending to be a finished one.
#[frb(sync)]
pub fn proxy_cancel() {
    crate::proxy::cancel();
}
