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

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use crate::mix::jobs::AudioJob;
use lumit_audio::beat::BandAnalysis;
use lumit_core::model::{Composition, Document, LayerKind, ProjectItem};
use lumit_media::audio::SoundSource;
use uuid::Uuid;

mod held;
pub mod ranges;
mod stretch;

/// The rate the tap decodes at, in hertz.
///
/// A **constant**, deliberately, and not the audio device's rate: the level a
/// driver reads must be a fact about the project, not about the sound card the
/// preview happens to be playing through. 48 kHz is the same rate the mixer
/// asks the decoder for on every machine that offers it.
pub const TAP_RATE: u32 = crate::mix::waveform::RATE;

static TOUCH: AtomicU64 = AtomicU64::new(0);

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

type AnalysisKey = (u64, bool, Option<Uuid>, Option<Uuid>);

/// When an analysed mix was last read, and the analysis.
type Analysed = (u64, Option<Arc<BandAnalysis>>);

/// How many analysed mixes the process keeps. One is a few hundred kilobytes
/// for a long song, so this is a count rather than a budget, and the least
/// recently read goes first.
const ANALYSED_KEEP: usize = 16;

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
    strips: Mutex<Vec<ranges::Strip>>,
    named: Mutex<Vec<(Uuid, Arc<Vec<AudioJob>>)>>,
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
            strips: Mutex::default(),
            named: Mutex::default(),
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
            self.before_ducks(&mut jobs);
            Arc::new(jobs)
        })
    }

    fn analysed(&self, layer: Option<Uuid>, clip: Option<Uuid>) -> Option<Arc<BandAnalysis>> {
        let key = (
            fingerprint(self.doc, self.comp, self.jobs_of(layer).iter(), true),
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
        let held = self.jobs_of(layer);
        let jobs = filtered(&held, layer, clip);
        let analysed = self
            .analyse(&jobs, layer.is_none() && clip.is_none(), frames)
            .map(Arc::new);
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
    fn before_ducks(&self, jobs: &mut [AudioJob]) {
        if !self.pre_duck {
            return;
        }
        for job in jobs {
            job.driven = None;
            for c in &mut job.carriers {
                c.driven = None;
            }
        }
    }

    fn jobs_of(&self, layer: Option<Uuid>) -> Arc<Vec<AudioJob>> {
        let bused = self.comp.layers.iter().any(|l| l.is_bus());
        let Some(layer) = layer.filter(|_| bused) else {
            return Arc::clone(self.jobs());
        };
        let held = || self.named.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, jobs)) = held().iter().find(|(id, _)| *id == layer) {
            return Arc::clone(jobs);
        }
        let mut jobs = crate::headless::AudioJobsBuilder::heard_out_of(self.doc, self.comp, layer);
        self.before_ducks(&mut jobs);
        let jobs = Arc::new(jobs);
        held().push((layer, Arc::clone(&jobs)));
        jobs
    }

    fn analyse(&self, jobs: &[&AudioJob], master: bool, frames: i64) -> Option<BandAnalysis> {
        if jobs.is_empty() || frames <= 0 {
            return None;
        }
        let block = lumit_audio::stream::BLOCK_SECONDS * TAP_RATE as usize;
        let mut heard = false;
        let mono = (0..frames).step_by(block).flat_map(|first| {
            let last = first.saturating_add(block as i64).min(frames);
            match self.sum(jobs, master, first, last) {
                Some(samples) => {
                    heard = true;
                    lumit_audio::mix::downmix_to_mono(&samples)
                }
                None => vec![0.0; (last - first) as usize],
            }
        });
        let result = lumit_audio::beat::analyse_band_samples(mono, TAP_RATE);
        heard.then_some(result)
    }

    /// The comp's mix over output frames `[first, last)` at [`TAP_RATE`], or
    /// the part one strip, or one clip of one strip, adds: the jobs placed at
    /// their gains, summed through the master fader. `None` where nothing
    /// sounds.
    ///
    /// Each clip is clipped to the window **before** its Volume is baked, so a
    /// five-minute track costs a window's arithmetic per frame rather than a
    /// track's.
    fn sum(&self, jobs: &[&AudioJob], master: bool, first: i64, last: i64) -> Option<Vec<f32>> {
        let window = usize::try_from(last.checked_sub(first)?).ok()?;
        if window == 0 {
            return None;
        }
        let sound = |job: &AudioJob| crate::mix::waveform::source(&job.sound);
        let pieces = if CACHE_ONLY.get() {
            crate::mix::window::decoded_pieces(jobs, first, last, TAP_RATE, &sound)?
        } else {
            crate::mix::window::pieces(jobs, first, last, TAP_RATE, &sound)
        };
        let placed: Vec<_> = pieces.iter().map(|p| p.placed(first)).collect();
        if placed.is_empty() {
            return None;
        }
        // The whole mix goes through the comp's master fader, as a listener
        // hears it. One layer or one clip is heard as its own strip, ahead of
        // the master, so a trim on the sum never moves a driver told to hear it.
        if !master {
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
        if !from.is_finite() || !to.is_finite() {
            return None;
        }
        let source = crate::mix::waveform::source(&self.sound_of(layer)?);
        let rate = f64::from(TAP_RATE);
        let index = |t: f64| (t * rate).ceil().max(0.0) as usize;
        let (first, last) = (index(from), index(to));
        if CACHE_ONLY.get() && !source.ready(first, last.saturating_sub(first)) {
            return None;
        }
        let samples = source.read(first, last.saturating_sub(first), !CACHE_ONLY.get());
        if samples.is_empty() && first < last && source.frames().is_none() {
            return None;
        }
        out.extend(samples.chunks_exact(2).map(|p| (p[0] + p[1]) * 0.5));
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
        if half <= 0.0 || !half.is_finite() || !centre.is_finite() {
            return None;
        }
        let rate = f64::from(TAP_RATE);
        let (first, last) = (
            ((centre - half) * rate).ceil() as i64,
            ((centre + half) * rate).ceil() as i64,
        );
        let mixed = self.sum(
            &filtered(&self.jobs_of(layer), layer, clip),
            layer.is_none() && clip.is_none(),
            first,
            last,
        )?;
        out.extend(lumit_audio::mix::downmix_to_mono(&mixed));
        Some(rate)
    }

    fn band_track(
        &self,
        want: &lumit_core::fx::drivers::frequency_band::track::BandWant<'_>,
    ) -> Option<lumit_core::fx::drivers::frequency_band::track::BandTrack> {
        self.ranged(want)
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

fn filtered(jobs: &[AudioJob], layer: Option<Uuid>, clip: Option<Uuid>) -> Vec<&AudioJob> {
    jobs.iter()
        .filter(|job| {
            layer.is_none_or(|id| job.layer == id) && clip.is_none_or(|id| job.clip == Some(id))
        })
        .collect()
}

fn routed(comp: &Composition) -> Option<u64> {
    comp.layers.iter().any(|l| l.is_bus()).then(|| {
        let mut h = blake3::Hasher::new();
        for l in &comp.layers {
            let desk = (l.switches.audible, l.switches.solo, &l.audio_routes);
            let fader = (&l.volume_db, &l.pan, l.audio_gain_db, &l.start_offset);
            h.update(format!("{:?}", (l.id, desk, fader, &l.graph)).as_bytes());
        }
        let mut first = [0u8; 8];
        first.copy_from_slice(&h.finalize().as_bytes()[..8]);
        u64::from_le_bytes(first)
    })
}

#[must_use]
pub fn mix_fingerprint(doc: &Arc<Document>, comp: &Composition) -> u64 {
    held::fingerprint(doc, comp, || {
        let (jobs, files) = crate::headless::AudioJobsBuilder::folded_with_files(doc, comp);
        let mix = fingerprint(doc, comp, jobs.iter(), true);
        (routed(comp).map_or(mix, |routes| mix ^ routes), files)
    })
}

fn fingerprint<'j>(
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: impl Iterator<Item = &'j AudioJob> + Clone,
    master: bool,
) -> u64 {
    let mut h = blake3::Hasher::new();
    if master {
        h.update(&comp.master_volume_db.to_bits().to_le_bytes());
    }
    if let Some(keys) = comp.master_keys.as_ref().filter(|_| master) {
        h.update(format!("{keys:?}").as_bytes());
    }
    let mut sources = DefaultHasher::new();
    comp.duration.0.hash(&mut sources);
    for job in jobs.clone() {
        job.sound.hash(&mut sources);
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
        for bus in buses.clone() {
            for v in [bus.zero_s, bus.span.0, bus.span.1] {
                h.update(&v.to_bits().to_le_bytes());
            }
        }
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
    h.update(&sources.finish().to_le_bytes());
    if jobs.clone().any(AudioJob::expressed) {
        h.update(&project_digest(doc));
    }
    let mut first = [0u8; 8];
    first.copy_from_slice(&h.finalize().as_bytes()[..8]);
    u64::from_le_bytes(first)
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

    pub(super) fn doc_with_audio_layers(path: &Path, rows: usize) -> (Document, Uuid, Vec<Uuid>) {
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

    pub(super) fn tone(dir: &Path) -> Option<PathBuf> {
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
    fn the_same_window_reads_the_same_samples_twice() {
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(path) = tone(dir.path()) else {
            return;
        };
        let (doc, comp_id, layer) = doc_with_audio_layer(&path);
        let comp = doc.comp(comp_id).expect("comp");
        let tap = DocumentAudio::new(&doc, comp, 0.0);

        let (mut first, mut second) = (Vec::new(), Vec::new());
        let sound = lumit_audio::stream::pool().source(&tap.sound_of(layer).unwrap(), TAP_RATE);
        assert_eq!(
            with_cached_audio(|| tap.samples(layer, 0.4, 0.45, &mut first)),
            None
        );
        let rate = tap.samples(layer, 0.4, 0.45, &mut first).expect("a rate");
        assert!(sound.ready(19_200, 2_400));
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

        let cached = |tap: &DocumentAudio, layer| {
            let mut out = Vec::new();
            let rate = with_cached_audio(|| tap.strip(layer, None, 0.0, 0.05, &mut out));
            (rate, out)
        };
        assert_eq!(cached(&tap, None), (rate, whole), "the panels read it too");
        assert_eq!(cached(&tap, Some(rows[1])), (rate, quiet));

        let other = dir.path().join("other.wav");
        std::fs::copy(&path, &other).unwrap();
        let (unread, id, _) = doc_with_audio_layers(&other, 1);
        let unread = Arc::new(unread);
        let unread = DocumentAudio::new(&unread, unread.comp(id).expect("comp"), 0.5);
        assert_eq!(cached(&unread, None), (None, Vec::new()), "without waiting");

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

        let row = &mut layer.comp_mut(inner).expect("comp").layers[0];
        row.in_point = CompTime(Rational::new(327, i64::from(TAP_RATE)).unwrap());
        row.out_point = CompTime(Rational::new(3, 1).unwrap());
        row.retime = Some(line(0.0, 1.0, 3));
        row.volume_db = line(-32.0, 0.0, 3);
        row.pitch_follows_speed = true;
        let doc = Arc::new(layer);
        let comp = doc.comp(inner).expect("comp");
        let tap = DocumentAudio::new(&doc, comp, 2.0);
        let jobs = filtered(tap.jobs(), None, None);
        let full = tap.sum(&jobs, true, 0, i64::from(TAP_RATE) * 5).unwrap();
        let from = 2 * TAP_RATE as usize - 731;
        let to = from + 6000;
        let window = tap.sum(&jobs, true, from as i64, to as i64).unwrap();
        assert!(window == full[from * 2..to * 2]);
        let mono = lumit_audio::mix::downmix_to_mono(&full);
        let bands = lumit_audio::beat::analyse_bands(&mono, TAP_RATE);
        let streamed = tap.analysed(None, None).unwrap();
        assert!(streamed.level == bands.level);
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
