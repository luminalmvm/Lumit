//! Where the Audio level driver's samples come from (docs/09 §2,
//! docs/impl/node-graph.md §1.3).
//!
//! # In plain terms
//!
//! The Audio level driver turns a moment of a track into a number, so a scale
//! or a glow can follow the music. It cannot decode anything itself — it lives
//! in `lumit-core`, which knows nothing of files or codecs — so it asks a
//! **tap** for "the sound of that layer between these two moments". This module
//! is the tap, and it answers from the layer's own footage file.
//!
//! **One reading, three filters.** "That layer's sound" is answered from the
//! layer's own footage file, raw. "This comp's sound" is answered from the
//! mixer's own job list, every audible layer at its own volume with precomps
//! and solo included, summed by the mixer's own arithmetic, so the number a
//! driver reads and the sound a listener hears cannot come apart. One row of
//! that mix, and one clip of that row, are the same sum over the jobs filed
//! under them (docs/impl/audio-nodes.md §2).
//!
//! **One tap, both renders.** The preview and the export build their draw lists
//! through the same [`crate::build::build_comp_draws_at`], which makes one of
//! these from the document it was handed. There is no second implementation to
//! disagree with, which is what makes the driven picture the same in the Viewer
//! and in the file.
//!
//! **Nothing here depends on the machine.** The sound is decoded at a fixed
//! [`TAP_RATE`] rather than at whatever the sound card asked for, so two
//! computers average the *same* samples over the same window and reach the same
//! number. The playback mixer's own rate — the device's — never reaches a
//! pixel.
//!
//! **Silence is the degrade** (never a fault): a layer that is not footage, a
//! footage item that has gone, a file that is not there or will not decode, and
//! a comp in which nothing sounds all read as no sound. That is the same
//! labelled no-op a dangling matte gives.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use lumit_audio::beat::BandAnalysis;
use lumit_core::model::{Composition, Document, LayerKind, ProjectItem};
use lumit_media::{audio::AudioBuffer, audio::SoundSource};
use uuid::Uuid;

mod held;
mod stretch;

/// The rate the tap decodes at, in hertz.
///
/// A **constant**, deliberately, and not the audio device's rate: the level a
/// driver reads must be a fact about the project, not about the sound card the
/// preview happens to be playing through. 48 kHz is the same rate the mixer
/// asks the decoder for on every machine that offers it.
pub const TAP_RATE: u32 = 48_000;

/// The least decoded sound the process keeps. Stereo f32 at 48 kHz is about
/// 23 MB a minute, so this is roughly ten minutes of track.
const LEAST_CACHE_BYTES: usize = 256 * 1024 * 1024;
const MOST_CACHE_BYTES: usize = 2 * 1024 * 1024 * 1024;

fn cache_budget() -> usize {
    let (_, memory) = lumit_budget::machine();
    usize::try_from(memory / 8)
        .unwrap_or(usize::MAX)
        .clamp(LEAST_CACHE_BYTES, MOST_CACHE_BYTES)
}

/// One cache entry: when it was last read, and what was decoded (`None` for a
/// file that would not decode).
type Entry = (u64, Option<Arc<AudioBuffer>>);

/// Decoded tracks by file and the streams of it read, shared across every
/// render in the process — the preview's, the export's and the thumbnailer's
/// alike, because what a file sounds like is a fact about the file.
///
/// A failed decode is remembered as `None`, so a missing file is not reopened
/// once per driver per frame.
static DECODED: LazyLock<Mutex<HashMap<SoundSource, Entry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Ticks once per read, so entries can be ordered by how recently they were
/// touched. A counter, not a clock: two reads in the same microsecond still
/// order, and nothing here depends on the machine's time.
static TOUCH: AtomicU64 = AtomicU64::new(0);

fn entry_bytes(buffer: &Option<Arc<AudioBuffer>>) -> usize {
    buffer
        .as_ref()
        .map_or(0, |b| b.samples.len() * std::mem::size_of::<f32>())
}

/// Drop the least recently read tracks until the cache fits `budget`.
///
/// Ordering is by last read, so a comp whose two long tracks drive two
/// parameters keeps whichever it is reading and evicts the one it left behind,
/// rather than clearing everything and re-decoding both every frame.
fn evict_to_budget(cache: &mut HashMap<SoundSource, Entry>, budget: usize) {
    let mut total: usize = cache.values().map(|(_, b)| entry_bytes(b)).sum();
    if total <= budget {
        return;
    }
    let mut oldest_first: Vec<(u64, SoundSource)> = cache
        .iter()
        .map(|(sound, (touched, _))| (*touched, sound.clone()))
        .collect();
    oldest_first.sort_unstable_by_key(|(touched, _)| *touched);
    oldest_first.pop();
    for (_, sound) in oldest_first {
        if total <= budget {
            return;
        }
        if let Some((_, buffer)) = cache.remove(&sound) {
            total -= entry_bytes(&buffer);
        }
    }
}

thread_local! {
    static CACHE_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn with_cached_audio<T>(read: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            CACHE_ONLY.set(self.0);
        }
    }
    let _restore = Restore(CACHE_ONLY.replace(true));
    read()
}

fn decoded(sound: &SoundSource) -> Option<Arc<AudioBuffer>> {
    // The lock is never held across the decode (14-ENGINEERING-RULES §5): FFmpeg
    // is FFI and takes as long as the file is long. Two threads racing the same
    // new file decode it twice and agree on the answer, which is cheaper than
    // holding a global lock for a second.
    if let Ok(mut cache) = DECODED.lock() {
        if let Some((touched, hit)) = cache.get_mut(sound) {
            *touched = TOUCH.fetch_add(1, Ordering::Relaxed);
            return hit.clone();
        }
    }
    if CACHE_ONLY.get() {
        return None;
    }
    let decoded = lumit_media::audio::decode_sound(sound, TAP_RATE)
        .ok()
        .map(Arc::new);
    if let Ok(mut cache) = DECODED.lock() {
        let touched = TOUCH.fetch_add(1, Ordering::Relaxed);
        cache.insert(sound.clone(), (touched, decoded.clone()));
        evict_to_budget(&mut cache, cache_budget());
    }
    decoded
}

/// One filtered mix, named by the mix's fingerprint, whether it is heard
/// before any duck, and the strip and clip it was filtered to.
type AnalysisKey = (u64, bool, Option<Uuid>, Option<Uuid>);

/// When an analysed mix was last read, and the analysis.
type Analysed = (u64, Option<Arc<BandAnalysis>>);

/// How many analysed mixes the process keeps. One is a few hundred kilobytes
/// for a long song, so this is a count rather than a budget, and the least
/// recently read goes first.
const ANALYSED_KEEP: usize = 16;

/// Whole mixes read once for the Beat trigger driver, shared across renders as
/// [`DECODED`] is. `None` is a mix with nothing in it.
static ANALYSED: LazyLock<Mutex<HashMap<AnalysisKey, Analysed>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The tap over one composition's layers.
///
/// Borrowed rather than owned: it is made where the draw list is built, from
/// the document that walk already holds, and lives exactly as long as the walk.
pub struct DocumentAudio<'a> {
    doc: &'a Arc<Document>,
    comp: &'a Composition,
    /// The comp time of the frame being built. The mix is read around *this*
    /// moment rather than around a driver's own layer time, because the mix is
    /// the composition's and the composition's clock is this one.
    t_comp: f64,
    /// Read the mix at everyone's **keyframed** Volume, ignoring any *Duck
    /// under* wires (the Out Volume socket). Only the driven-Volume
    /// evaluation itself sets this: a chain reading "this comp" would
    /// otherwise be baking the very envelope it is part of, forever.
    pre_duck: bool,
    /// The comp's audio jobs — what the mixer sums — built at most once per
    /// frame, and only when something actually asks for the mix.
    jobs: std::sync::OnceLock<Arc<Vec<crate::mix::jobs::AudioJob>>>,
}

impl<'a> DocumentAudio<'a> {
    /// The tap for `comp`'s layers within `doc`, for the frame at `t_comp`.
    ///
    /// A driver's Audio parameter names a layer of the composition its own
    /// layer sits in — wires never cross layers, and neither does this — or
    /// names nothing, which is the comp's own mix.
    #[must_use]
    pub fn new(doc: &'a Arc<Document>, comp: &'a Composition, t_comp: f64) -> Self {
        Self {
            doc,
            comp,
            t_comp,
            pre_duck: false,
            jobs: std::sync::OnceLock::new(),
        }
    }

    /// [`Self::new`], hearing the mix **before any duck**: what the
    /// driven-Volume evaluation reads, so one level of ducking is heard and a
    /// duck driven by a duck terminates rather than recursing.
    #[must_use]
    pub fn pre_duck(doc: &'a Arc<Document>, comp: &'a Composition, t_comp: f64) -> Self {
        Self {
            pre_duck: true,
            ..Self::new(doc, comp, t_comp)
        }
    }

    #[must_use]
    pub fn pre_duck_with(
        doc: &'a Arc<Document>,
        comp: &'a Composition,
        t_comp: f64,
        jobs: &Arc<Vec<crate::mix::jobs::AudioJob>>,
    ) -> Self {
        Self {
            jobs: std::sync::OnceLock::from(Arc::clone(jobs)),
            ..Self::pre_duck(doc, comp, t_comp)
        }
    }

    pub(crate) fn jobs(&self) -> &Arc<Vec<crate::mix::jobs::AudioJob>> {
        self.jobs.get_or_init(|| {
            let mut jobs =
                crate::headless::AudioJobsBuilder::folded().audio_jobs(self.doc, self.comp);
            if self.pre_duck {
                for job in &mut jobs {
                    job.driven = None;
                    for c in &mut job.carriers {
                        c.driven = None;
                    }
                }
            }
            Arc::new(jobs)
        })
    }

    fn analysed(&self, layer: Option<Uuid>, clip: Option<Uuid>) -> Option<Arc<BandAnalysis>> {
        let key = (
            mix_fingerprint(self.doc, self.comp),
            self.pre_duck,
            layer,
            clip,
        );
        if let Ok(mut cache) = ANALYSED.lock() {
            if let Some((touched, hit)) = cache.get_mut(&key) {
                *touched = TOUCH.fetch_add(1, Ordering::Relaxed);
                return hit.clone();
            }
        }
        if CACHE_ONLY.get() {
            return None;
        }
        // The lock is let go for the mixdown, as it is for a decode.
        let frames = (self.comp.duration.0.to_f64() * f64::from(TAP_RATE)).round() as i64;
        let analysed = self.sum(layer, clip, 0, frames.max(0)).map(|stereo| {
            let mono = lumit_audio::beat::downmix_stereo(&stereo);
            Arc::new(lumit_audio::beat::analyse_bands(&mono, TAP_RATE))
        });
        if let Ok(mut cache) = ANALYSED.lock() {
            let touched = TOUCH.fetch_add(1, Ordering::Relaxed);
            cache.insert(key, (touched, analysed.clone()));
            while cache.len() > ANALYSED_KEEP {
                let Some(oldest) = cache.iter().min_by_key(|(_, (t, _))| *t).map(|(k, _)| *k)
                else {
                    break;
                };
                cache.remove(&oldest);
            }
        }
        analysed
    }

    fn sound_of(&self, layer: Uuid) -> Option<SoundSource> {
        let layer = self.comp.layers.iter().find(|l| l.id == layer)?;
        let LayerKind::Footage { item } = &layer.kind else {
            return None;
        };
        let ProjectItem::Footage(f) = self.doc.item(*item)? else {
            return None;
        };
        Some(SoundSource::streams_of(
            crate::headless::footage_path(f),
            layer.audio_streams.places(),
        ))
    }
}

impl DocumentAudio<'_> {
    /// The comp's mix over output frames `[first, last)` at [`TAP_RATE`], or
    /// the part one strip, or one clip of one strip, adds: the jobs placed at
    /// their gains, summed through the master fader. `None` where nothing
    /// sounds.
    ///
    /// Each clip is clipped to the window **before** its Volume is baked, so a
    /// five-minute track costs a window's arithmetic per frame rather than a
    /// track's.
    fn sum(
        &self,
        layer: Option<Uuid>,
        clip: Option<Uuid>,
        first: i64,
        last: i64,
    ) -> Option<Vec<f32>> {
        let window = (last - first).max(0) as usize;
        if window == 0 {
            return None;
        }
        let jobs: Vec<&crate::mix::jobs::AudioJob> = self
            .jobs()
            .iter()
            .filter(|job| {
                layer.is_none_or(|id| job.layer == id) && clip.is_none_or(|id| job.clip == Some(id))
            })
            .collect();
        let pieces =
            crate::mix::window::pieces(&jobs, first, last, TAP_RATE, &|job| decoded(&job.sound));
        let placed: Vec<_> = pieces.iter().map(|p| p.placed(first)).collect();
        if placed.is_empty() {
            return None;
        }
        // The whole mix goes through the comp's master fader, as a listener
        // hears it. One layer or one clip is heard as its own strip, ahead of
        // the master, so a trim on the sum never moves a driver told to hear it.
        if layer.is_some() || clip.is_some() {
            return Some(lumit_audio::mix::sum_stereo(&placed, window));
        }
        if self.comp.master_keys.is_none() {
            return Some(lumit_audio::mix::mix_stereo_at(
                &placed,
                window,
                lumit_audio::mix::db_to_gain(self.comp.master_volume_db),
            ));
        }
        const STRIDE: usize = TAP_RATE as usize / 100;
        let level = self.comp.master_level();
        let gain = |frame: usize| {
            let t = (first + frame as i64) as f64 / f64::from(TAP_RATE);
            lumit_audio::mix::db_to_gain(level.value_at(t))
        };
        let mut mixed = lumit_audio::mix::sum_stereo(&placed, window);
        for (step, run) in mixed.chunks_mut(STRIDE * 2).enumerate() {
            let (a, b) = (gain(step * STRIDE), gain((step + 1) * STRIDE));
            for (i, frame) in run.chunks_mut(2).enumerate() {
                let g = a + (b - a) * i as f32 / STRIDE as f32;
                for s in frame {
                    *s = (*s * g).clamp(
                        -lumit_audio::mix::MASTER_CEILING,
                        lumit_audio::mix::MASTER_CEILING,
                    );
                }
            }
        }
        Some(mixed)
    }
}

impl lumit_core::fx::registry::AudioTap for DocumentAudio<'_> {
    fn fps(&self) -> Option<f64> {
        Some(self.comp.frame_rate.fps())
    }

    /// `from` and `to` are **layer time**, which for sound is source time: a
    /// layer's start offset is exactly what the mixer subtracts to find its
    /// place in the file (`lumit_audio::mix::place_on_timeline`), so the two
    /// cannot disagree about which moment of the track a frame sits on.
    ///
    /// The half-open range `[from, to)` is taken as whole samples, clamped to
    /// the track: a window reaching before the start or past the end returns
    /// the part that exists, which is what makes the first and last frames of a
    /// clip read a real level rather than nothing.
    fn samples(&self, layer: Uuid, from: f64, to: f64, out: &mut Vec<f32>) -> Option<f64> {
        let buffer = decoded(&self.sound_of(layer)?)?;
        let rate = f64::from(buffer.rate);
        if rate <= 0.0 || !from.is_finite() || !to.is_finite() {
            return None;
        }
        let frames = buffer.frames();
        let index = |t: f64| (t * rate).ceil().clamp(0.0, frames as f64) as usize;
        let (first, last) = (index(from), index(to));
        out.reserve(last.saturating_sub(first));
        for frame in first..last {
            // Mono, because a level is one number: the two channels averaged,
            // which is what the RMS of "the sound" means.
            out.push((buffer.samples[frame * 2] + buffer.samples[frame * 2 + 1]) * 0.5);
        }
        Some(rate)
    }

    fn strip(
        &self,
        layer: Option<Uuid>,
        clip: Option<Uuid>,
        by: f64,
        half: f64,
        out: &mut Vec<f32>,
    ) -> Option<f64> {
        let centre = self.t_comp + by;
        if half <= 0.0 || half.is_nan() || !centre.is_finite() {
            return None;
        }
        let rate = f64::from(TAP_RATE);
        let (first, last) = (
            ((centre - half) * rate).ceil() as i64,
            ((centre + half) * rate).ceil() as i64,
        );
        let mixed = self.sum(layer, clip, first, last)?;
        out.extend(lumit_audio::mix::downmix_to_mono(&mixed));
        Some(rate)
    }

    fn stretch(
        &self,
        want: lumit_core::fx::effects::audio_spectrum::sound::Stretch,
        out: &mut Vec<f32>,
    ) -> Option<f64> {
        if CACHE_ONLY.get() {
            return None;
        }
        self.stretched(want, out)
    }

    fn peaks(
        &self,
        want: lumit_core::fx::effects::audio_spectrum::sound::Stretch,
        count: usize,
        out: &mut Vec<f32>,
    ) -> bool {
        !CACHE_ONLY.get() && self.peaks_of(want, count, out)
    }

    fn onsets(
        &self,
        layer: Option<Uuid>,
        clip: Option<Uuid>,
        band: u32,
        until: f64,
        sensitivity: &dyn Fn(f64) -> f64,
        out: &mut Vec<(f64, f32)>,
    ) -> bool {
        let Some(analysed) = self.analysed(layer, clip) else {
            return false;
        };
        let delta = |t: f64| {
            let percent = sensitivity(t).clamp(0.0, 100.0).round() as u8;
            lumit_audio::beat::delta_from_sensitivity(percent)
        };
        let found = analysed.onsets(band as usize, until, &delta);
        out.extend(found.iter().map(|o| (o.time, o.confidence)));
        true
    }

    fn levels(
        &self,
        layer: Option<Uuid>,
        clip: Option<Uuid>,
        band: u32,
        until: f64,
        out: &mut Vec<(f64, f32)>,
    ) -> bool {
        let Some(analysed) = self.analysed(layer, clip) else {
            return false;
        };
        let Some(level) = analysed.level.get(band as usize) else {
            return false;
        };
        out.extend(
            level
                .iter()
                .enumerate()
                .map(|(i, v)| (analysed.step_time(i), *v))
                .take_while(|(t, _)| *t <= until),
        );
        true
    }
}

#[must_use]
pub fn mix_fingerprint(doc: &Arc<Document>, comp: &Composition) -> u64 {
    held::fingerprint(doc, comp, || hashed(doc, comp))
}

fn hashed(doc: &Arc<Document>, comp: &Composition) -> (u64, Option<HashSet<SoundSource>>) {
    let (jobs, files) = crate::headless::AudioJobsBuilder::folded_with_files(doc, comp);
    let mut h = blake3::Hasher::new();
    h.update(&comp.master_volume_db.to_bits().to_le_bytes());
    if let Some(keys) = &comp.master_keys {
        h.update(format!("{keys:?}").as_bytes());
    }
    h.update(&comp.duration.0.to_f64().to_bits().to_le_bytes());
    for job in &jobs {
        h.update(job.sound.path.to_string_lossy().as_bytes());
        h.update(format!("{:?}", job.sound.stamp()).as_bytes());
        // Only where a layer has chosen its streams, so every key made
        // before one could is the key it still makes.
        if !job.sound.is_first() {
            for stream in job.sound.streams() {
                h.update(&stream.to_le_bytes());
            }
        }
        h.update(job.layer.as_bytes());
        if let Some(clip) = job.clip {
            h.update(clip.as_bytes());
        }
        for v in [job.in_s, job.out_s, job.offset_s] {
            h.update(&v.to_bits().to_le_bytes());
        }
        // Debug text rather than a field-by-field walk, as the bridge's
        // `jobs_signature` folds a graph and a fade: a job carries a handful of
        // each, and this is a hash rather than a document.
        h.update(
            format!(
                "{:?}",
                (
                    &job.volume,
                    &job.pan,
                    &job.fade,
                    job.carriers
                        .iter()
                        .map(|c| (&c.volume, &c.pan, c.offset_s))
                        .collect::<Vec<_>>(),
                    job.driven.as_ref().map(|d| format!("{:?}", d.graph)),
                )
            )
            .as_bytes(),
        );
        // The fade of a clip a nested comp plays through. Fed only where
        // there is one, so every other mix keeps the fingerprint it had.
        for fade in job.carriers.iter().filter_map(|c| c.fade.as_ref()) {
            h.update(format!("{fade:?}").as_bytes());
        }
        for wired in job.carriers.iter().filter_map(|c| c.driven.as_ref()) {
            h.update(format!("{:?}", wired.graph).as_bytes());
        }
        let buses = job.carriers.iter().filter_map(|c| c.retime.as_ref());
        for r in job
            .retime
            .as_deref()
            .into_iter()
            .chain(buses.map(|b| &b.retime))
        {
            let clock = (r.origin_s, r.comp_start_s);
            let read = (&r.map, clock, r.held, r.pitch_follows_speed);
            h.update(format!("{read:?}").as_bytes());
        }
    }
    if jobs.iter().any(crate::mix::jobs::AudioJob::expressed) {
        h.update(&project_digest(doc));
    }
    let mut first = [0u8; 8];
    first.copy_from_slice(&h.finalize().as_bytes()[..8]);
    (u64::from_le_bytes(first), files)
}

fn project_digest(doc: &Arc<Document>) -> [u8; 32] {
    static LAST: Mutex<Option<(std::sync::Weak<Document>, [u8; 32])>> = Mutex::new(None);
    let this = Arc::downgrade(doc);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, digest)) = last.as_ref().filter(|(seen, _)| seen.ptr_eq(&this)) {
        return *digest;
    }
    let digest = blake3::hash(&serde_json::to_vec(&**doc).unwrap_or_default()).into();
    *last = Some((this, digest));
    digest
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::fx::registry::AudioTap;
    use std::path::{Path, PathBuf};

    fn doc_with_audio_layer(path: &Path) -> (Arc<Document>, Uuid, Uuid) {
        let (doc, comp, layers) = doc_with_audio_layers(path, 1);
        let layer = layers[0];
        (Arc::new(doc), comp, layer)
    }

    fn doc_with_audio_layers(path: &Path, rows: usize) -> (Document, Uuid, Vec<Uuid>) {
        use lumit_core::model::{FootageItem, Layer, LinearColour, MediaRef, Switches};
        use lumit_core::time::{CompTime, Duration, FrameRate, Rational};

        let mut doc = Document::new();
        let item = Uuid::now_v7();
        doc.items.push(ProjectItem::Footage(FootageItem {
            sequence: None,
            id: item,
            name: "tone.flac".into(),
            media: MediaRef {
                relative_path: "tone.flac".into(),
                absolute_path: path.to_string_lossy().into_owned(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
        let layer = |n: usize| Layer {
            id: Uuid::now_v7(),
            name: format!("Tone {n}"),
            kind: LayerKind::Footage { item },
            in_point: CompTime(Rational::new(0, 1).unwrap()),
            out_point: CompTime(Rational::new(1, 1).unwrap()),
            start_offset: CompTime(Rational::new(0, 1).unwrap()),
            transform: Default::default(),
            graph: Default::default(),
            markers: Vec::new(),
            matte: None,
            parent: None,
            label: 0,
            volume_db: lumit_core::anim::Property::zero(),
            pan: lumit_core::anim::Property::zero(),
            audio_only: true,
            audio_streams: Default::default(),
            adjustment: false,
            pitch_follows_speed: false,
            audio_routes: Default::default(),
            audio_gain_db: 0.0,
            automation: Default::default(),
            duck: None,
            retime: None,
            interpolation: Default::default(),
            parked_flow: None,
            grade_versions: None,
            graph_inputs: None,
            blend: Default::default(),
            masks: Vec::new(),
            paint: Vec::new(),
            puppet: None,
            effects: Vec::new(),
            styles: Vec::new(),
            switches: Switches::default(),
            extra: serde_json::Map::new(),
        };
        let layers: Vec<Layer> = (0..rows).map(layer).collect();
        let layer_ids = layers.iter().map(|l| l.id).collect();
        let comp_id = Uuid::now_v7();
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
            id: comp_id,
            name: "Scene".into(),
            width: 32,
            height: 16,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(5, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers,
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        doc.items.push(ProjectItem::Composition(comp.into()));
        (doc, comp_id, layer_ids)
    }

    fn tone(dir: &Path) -> Option<PathBuf> {
        let path = lumit_media::index::tests_support::tone(dir);
        if path.is_none() {
            eprintln!("no ffmpeg CLI: the tone row is skipped");
        }
        path
    }

    fn loudest(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |top, s| top.max(s.abs()))
    }

    #[test]
    fn the_least_recently_read_track_is_the_one_evicted() {
        let track = |seconds: usize| {
            Some(Arc::new(AudioBuffer {
                rate: TAP_RATE,
                samples: vec![0.0; seconds * TAP_RATE as usize * 2],
            }))
        };
        let one_track = entry_bytes(&track(1));
        let budget = one_track + one_track / 2;

        let file = |name: &str| SoundSource::file(name);
        let mut cache: HashMap<SoundSource, Entry> = HashMap::new();
        cache.insert(file("a.wav"), (0, track(1)));
        cache.insert(file("b.wav"), (1, track(1)));
        evict_to_budget(&mut cache, budget);
        assert_eq!(
            cache.keys().collect::<Vec<_>>(),
            vec![&file("b.wav")],
            "the track read last is the one kept"
        );

        cache.insert(file("a.wav"), (2, track(1)));
        evict_to_budget(&mut cache, budget);
        assert_eq!(
            cache.keys().collect::<Vec<_>>(),
            vec![&file("a.wav")],
            "and the one left behind is the one dropped"
        );

        evict_to_budget(&mut cache, budget);
        assert_eq!(cache.len(), 1, "a cache that fits is left alone");

        evict_to_budget(&mut cache, one_track / 2);
        assert_eq!(cache.len(), 1, "one long track is kept while it is read");
    }

    #[test]
    fn the_same_window_reads_the_same_samples_twice() {
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(path) = tone(dir.path()) else {
            return;
        };
        let (doc, comp_id, layer) = doc_with_audio_layer(&path);
        let comp = doc.comp(comp_id).expect("comp");
        let tap = DocumentAudio::new(&doc, comp, 0.0);

        let (mut first, mut second) = (Vec::new(), Vec::new());
        assert_eq!(
            with_cached_audio(|| tap.samples(layer, 0.4, 0.45, &mut first)),
            None
        );
        let rate = tap.samples(layer, 0.4, 0.45, &mut first).expect("a rate");
        assert_eq!(
            rate,
            f64::from(TAP_RATE),
            "the tap's own rate, not a device's"
        );
        assert_eq!(
            with_cached_audio(|| tap.samples(layer, 0.4, 0.45, &mut second)),
            Some(rate)
        );
        assert_eq!(first, second, "the same window reads the same samples");
        assert!(!first.is_empty(), "a tone is not silence");
        assert!(
            first.iter().any(|s| s.abs() > 0.01),
            "and the samples are the sound, not zeroes"
        );

        let mut early = Vec::new();
        assert!(tap.samples(layer, -0.1, 0.02, &mut early).is_some());
        assert_eq!(
            early.len(),
            (0.02 * f64::from(TAP_RATE)).ceil() as usize,
            "the window is clamped to the track, not refused"
        );
    }

    #[test]
    fn strip_reads_the_whole_mix_and_one_row_of_it_post_fader() {
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(path) = tone(dir.path()) else {
            return;
        };
        let (mut doc, comp_id, rows) = doc_with_audio_layers(&path, 2);
        let half = 20.0 * 0.5f64.log10();
        doc.comp_mut(comp_id).expect("comp").layers[1].volume_db =
            lumit_core::anim::Property::fixed(half);
        doc.comp_mut(comp_id).expect("comp").master_volume_db = half;
        let master = lumit_audio::mix::db_to_gain(half);
        let doc = Arc::new(doc);
        let comp = doc.comp(comp_id).expect("comp");
        let tap = DocumentAudio::new(&doc, comp, 0.5);

        let read = |layer, clip| {
            let mut out = Vec::new();
            let rate = tap.strip(layer, clip, 0.0, 0.05, &mut out);
            (rate, out)
        };
        let (rate, whole) = read(None, None);
        assert_eq!(rate, Some(f64::from(TAP_RATE)));
        assert!(loudest(&whole) > 0.01, "the two tones are heard");

        let mut mixed = Vec::new();
        assert_eq!(tap.mix(0.0, 0.05, &mut mixed), rate);
        assert_eq!(mixed, whole, "mix is strip with neither filter set");

        let (loud_rate, loud) = read(Some(rows[0]), None);
        let (_, quiet) = read(Some(rows[1]), None);
        assert_eq!(loud_rate, rate);
        assert_eq!(loud.len(), whole.len(), "one row, the same window");
        assert!(loudest(&loud) > 0.01, "a row on its own is not silence");
        assert!(
            (loudest(&quiet) - loudest(&loud) * 0.5).abs() < 0.01,
            "the fader is heard: {} against {}",
            loudest(&quiet),
            loudest(&loud)
        );
        for (n, ((a, b), m)) in loud.iter().zip(&quiet).zip(&whole).enumerate() {
            assert!(
                ((a + b) * master - m).abs() < 1e-5,
                "sample {n}: the rows are heard ahead of the master, {a} + {b} against {m}"
            );
        }

        let (missing, out) = read(Some(Uuid::now_v7()), None);
        assert_eq!(missing, None);
        assert!(out.is_empty());
    }

    fn line(from: f64, to: f64, seconds: i64) -> lumit_core::anim::Property {
        use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
        use lumit_core::time::Rational;
        let key = |time: i64, value: f64| Keyframe {
            time: Rational::new(time, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let mut line = Property::fixed(from);
        line.animation = Animation::Keyframed(vec![key(0, from), key(seconds, to)]);
        line
    }

    fn placing(doc: &mut Document, inner: Uuid) -> Uuid {
        use lumit_core::time::{CompTime, Rational};
        let mut outer = doc.comp(inner).expect("comp").clone();
        outer.id = Uuid::now_v7();
        outer.extra = Default::default();
        outer.layers[0].id = Uuid::now_v7();
        outer.layers[0].kind = LayerKind::Precomp { comp: inner };
        outer.layers[0].audio_only = false;
        outer.layers[0].out_point = CompTime(Rational::new(2, 1).unwrap());
        let id = outer.id;
        doc.items.push(ProjectItem::Composition(outer.into()));
        id
    }

    #[test]
    fn a_retimed_layer_and_a_retimed_comp_are_heard_through_their_maps() {
        use lumit_core::time::{CompTime, Rational};
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(path) = tone(dir.path()) else {
            return;
        };
        let (doc, inner, _) = doc_with_audio_layers(&path, 1);
        let heard = |doc: &Document, comp: Uuid| {
            let doc = Arc::new(doc.clone());
            let comp = doc.comp(comp).expect("comp");
            let mut out = Vec::new();
            DocumentAudio::new(&doc, comp, 1.5).strip(None, None, 0.0, 0.05, &mut out);
            (loudest(&out), mix_fingerprint(&doc, comp))
        };

        let mut layer = doc.clone();
        let row = &mut layer.comp_mut(inner).expect("comp").layers[0];
        row.out_point = CompTime(Rational::new(2, 1).unwrap());
        row.retime = Some(line(0.0, 1.0, 2));
        let (level, name) = heard(&layer, inner);
        assert!(level > 0.03, "a one second tone at half speed: {level}");
        layer.comp_mut(inner).expect("comp").layers[0].retime = Some(line(0.0, 0.5, 2));
        assert_ne!(heard(&layer, inner).1, name, "the map renames the mix");

        let mut nested = doc.clone();
        let outer = placing(&mut nested, inner);
        nested.comp_mut(outer).expect("comp").layers[0].retime = Some(line(0.0, 1.0, 2));
        let (level, _) = heard(&nested, outer);
        assert!(level > 0.03, "and through a retimed Precomp: {level}");
    }

    #[test]
    fn a_keyed_control_on_a_template_copy_is_heard_moving() {
        use lumit_core::fx::effects::template as values;
        use lumit_core::model::EffectValue;
        use lumit_core::template::{Control, ControlKind, Target, Template, Value};
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(path) = tone(dir.path()) else {
            return;
        };
        let (mut doc, inner, rows) = doc_with_audio_layers(&path, 1);
        let control = Control::new(
            "level".into(),
            "Level".into(),
            ControlKind::Number,
            Target::Volume { layer: rows[0] },
        );
        let template = Template {
            controls: vec![control.clone()],
            ..Template::default()
        };
        doc.comp_mut(inner)
            .expect("comp")
            .set_template(Some(&template));
        let mut inst = values::instance_for(inner, &template);
        assert!(values::set_value(&mut inst, &control, &Value::Number(0.0)));
        let row = inst.params.iter_mut().find(|p| p.id == "level");
        row.expect("row").value = EffectValue::Float(line(0.0, -60.0, 1));
        let outer = placing(&mut doc, inner);
        doc.comp_mut(outer).expect("comp").layers[0].graph_inputs = Some(inst);

        let doc = Arc::new(doc);
        let comp = doc.comp(outer).expect("comp");
        let jobs = crate::headless::AudioJobsBuilder::new().audio_jobs(&doc, comp);
        for (at, want) in [(0.0, 0.0), (0.5, -30.0), (1.0, -60.0)] {
            let got = jobs[0].volume.value_at(at);
            assert!((got - want).abs() < 0.01, "{got} dB at {at} s, not {want}");
        }
    }

    #[test]
    fn the_mix_fingerprint_moves_with_a_fader_and_not_with_a_name() {
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(path) = tone(dir.path()) else {
            return;
        };
        let (mut doc, comp_id, _) = doc_with_audio_layers(&path, 2);
        let sig = |doc: &Document| {
            let doc = Arc::new(doc.clone());
            let comp = doc.comp(comp_id).expect("comp").clone();
            mix_fingerprint(&doc, &comp)
        };

        let before = sig(&doc);
        doc.comp_mut(comp_id).expect("comp").layers[0].name = "Renamed".into();
        assert_eq!(sig(&doc), before, "a name is not a sound");

        doc.comp_mut(comp_id).expect("comp").layers[0].volume_db =
            lumit_core::anim::Property::fixed(-6.0);
        let pulled = sig(&doc);
        assert_ne!(
            pulled, before,
            "a fader moves the mix, so it must move the frame's name"
        );

        doc.comp_mut(comp_id).expect("comp").master_volume_db = -3.0;
        let mastered = sig(&doc);
        assert_ne!(mastered, pulled, "and so does the master");

        let mut song = std::fs::read(&path).expect("the tone");
        song.push(0);
        std::fs::write(&path, song).expect("saved over");
        std::thread::sleep(std::time::Duration::from_millis(600));
        assert_ne!(sig(&doc), mastered, "and so does another song in its file");

        let read = lumit_core::anim::Animation::Expression("thisComp.layer(2).volume".into());
        let layers = &mut doc.comp_mut(comp_id).expect("comp").layers;
        layers[0].volume_db.animation = read;
        let expressed = sig(&doc);
        doc.comp_mut(comp_id).expect("comp").layers[1]
            .transform
            .opacity = lumit_core::anim::Property::fixed(40.0);
        assert_ne!(sig(&doc), expressed, "and so does what an expression reads");
    }

    #[test]
    fn the_mix_fingerprint_of_a_document_moves_when_its_file_gains_a_sound() {
        let data = [0u8; 9600];
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend([48_000u32, 96_000].into_iter().flat_map(u32::to_le_bytes));
        wav.extend(b"\x02\0\x10\0data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        for there in [false, true] {
            let dir = tempfile::tempdir().expect("temp dir");
            let path = dir.path().join("late.wav");
            if there {
                std::fs::write(&path, b"a file still being written").expect("no sound yet");
            }
            let (doc, comp_id, _) = doc_with_audio_layer(&path);
            let comp = doc.comp(comp_id).expect("comp");
            let silent = mix_fingerprint(&doc, comp);
            assert_eq!(mix_fingerprint(&doc, comp), silent);

            std::fs::write(&path, &wav).expect("saved");
            if there {
                std::thread::sleep(std::time::Duration::from_millis(600));
            }
            assert_ne!(mix_fingerprint(&doc, comp), silent, "was there: {there}");
        }
    }
}
