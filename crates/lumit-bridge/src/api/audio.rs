//! Hearing a composition.
//!
//! # In plain terms
//!
//! Playing a comp with sound is not one thing but two clocks that have to agree.
//! The picture is drawn frame by frame; the sound is handed to the operating
//! system in a continuous stream and plays on its own. Left alone they drift —
//! and drift between picture and sound is the one timing error everybody
//! notices.
//!
//! So the sound is the master. Once a mix is loaded, the frontend asks
//! [`audio_clock`] where playback actually *is* and draws that frame, rather
//! than counting frames and hoping. Until a mix is loaded — while it is still
//! being decoded, or on a machine with no sound device at all — `loaded` reads
//! false and the caller keeps its own wall clock, which is why silence never
//! stops the picture.
//!
//! **Preparing is asynchronous on purpose.** Building a mix means decoding every
//! contributing source, which is far too slow to block a play button. `prepare`
//! returns at once and the mix arrives when it arrives; an edit that does not
//! change what the comp sounds like is recognised and costs nothing.

use flutter_rust_bridge::frb;

use crate::api::layer::{BridgeAudioPeaks, LayerReference};
use crate::api::{composition::CompositionReference, BridgeError};

/// Where playback is, as the transport needs to know it.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeAudioClock {
    /// Seconds into the composition.
    pub seconds: f64,
    pub playing: bool,
    /// False while no mix is loaded — no device, nothing prepared yet, or a
    /// prepare still running. The caller should drive the picture from its own
    /// clock until this turns true, and follow `seconds` after that.
    pub loaded: bool,
    /// How many times the output had to be opened again because the one in
    /// use went away. Only grows.
    pub device_changes: u32,
    /// How much sound, in milliseconds, has been played as silence because
    /// it was not ready in time. Only grows.
    pub starved_ms: u32,
}

impl CompositionReference {
    #[frb(sync)]
    pub fn audio_preview_effect(&self, effect: uuid::Uuid, param: String, value: f64) -> bool {
        #[cfg(feature = "media")]
        return crate::audio::preview_effect(self.id, effect, &param, value);
        #[cfg(not(feature = "media"))]
        {
            let _ = (effect, param, value);
            false
        }
    }

    #[frb(sync)]
    pub fn audio_finish_effect_preview(&self, effect: uuid::Uuid, committed: bool) -> Result<(), BridgeError> {
        #[cfg(feature = "media")]
        {
            let doc = if committed { Some(self.document_snapshot()?) } else { None };
            crate::audio::finish_effect_preview(self.id, effect, doc);
        }
        #[cfg(not(feature = "media"))]
        let _ = (effect, committed);
        Ok(())
    }

    pub fn audio_mix_stamp(&self) -> Result<Option<String>, BridgeError> {
        let document = self.document_snapshot()?;
        #[cfg(feature = "media")]
        {
            let stamp = crate::audio::mix_peaks::mix_stamp(self.id, &document);
            if stamp.is_none() {
                crate::audio::prepare(self.id, document);
            }
            Ok(stamp)
        }
        #[cfg(not(feature = "media"))]
        {
            let _ = document;
            Ok(None)
        }
    }

    /// Build or refresh this comp's mix in the background.
    ///
    /// Call it after an edit while audio is loaded or playing. An edit that does
    /// not change what the comp sounds like — moving a silent layer, renaming
    /// something — is recognised by a signature and costs nothing.
    #[frb(sync)]
    pub fn audio_prepare(&self) -> Result<(), BridgeError> {
        let document = self.document_snapshot()?;
        #[cfg(feature = "media")]
        crate::audio::prepare(self.id, document);
        #[cfg(not(feature = "media"))]
        let _ = document;
        Ok(())
    }

    /// Open the output and pre-read audio at the restored playhead on a worker.
    #[frb(sync)]
    pub fn audio_prime(&self, seconds: f64) -> Result<(), BridgeError> {
        let doc = self.document_snapshot()?;
        #[cfg(feature = "media")]
        crate::audio::prime(self.id, doc, seconds);
        #[cfg(not(feature = "media"))]
        let _ = (doc, seconds);
        Ok(())
    }

    /// Start playing this comp's audio from `start` seconds.
    #[frb(sync)]
    pub fn audio_play(&self, start: f64) -> Result<(), BridgeError> {
        let document = self.document_snapshot()?;
        #[cfg(feature = "media")]
        crate::audio::play(self.id, start, document, 1);
        #[cfg(not(feature = "media"))]
        let _ = (start, document);
        Ok(())
    }

    /// Hear `frame` without playing: one short burst of this comp's mix from
    /// that frame on, which is what dragging the playhead with Ctrl held
    /// sounds like.
    ///
    /// Call it for each frame the playhead lands on. The transport stays
    /// stopped and the clock does not move. A burst asked for while another
    /// is sounding takes over from it, so a steady drag is heard as one run of
    /// sound. How long a burst lasts is the engine's to decide. During
    /// playback it does nothing, and before the mix is loaded it asks for the
    /// mix and is silent until that arrives.
    #[frb(sync)]
    pub fn audio_scrub(&self, frame: u64) -> Result<(), BridgeError> {
        let document = self.document_snapshot()?;
        #[cfg(feature = "media")]
        crate::audio::scrub::scrub(self.id, frame, document);
        #[cfg(not(feature = "media"))]
        let _ = (frame, document);
        Ok(())
    }

    /// Hear the mix toward `frame` (fractional) at the speed of the drag,
    /// the pitch following: call it on every move of a dragged playhead. The
    /// transport stays stopped and the clock does not move. Before the mix
    /// is loaded it asks for it and is silent until it lands.
    #[frb(sync)]
    pub fn audio_jog(&self, frame: f64) -> Result<(), BridgeError> {
        let document = self.document_snapshot()?;
        #[cfg(feature = "media")]
        crate::audio::scrub::jog(self.id, frame, document);
        #[cfg(not(feature = "media"))]
        let _ = (frame, document);
        Ok(())
    }

    /// The drag is over: the jog fades out.
    #[frb(sync)]
    pub fn audio_jog_end(&self) {
        #[cfg(feature = "media")]
        crate::audio::scrub::jog_end();
    }

    /// This comp's **mix** summarised over `[start_seconds, end_seconds)` of
    /// comp time, in `buckets` buckets - what the Timeline's Sound mix row
    /// draws: every layer through its fader, the master and the limiter, the
    /// sound that actually leaves the machine.
    ///
    /// Answered off the mix the engine is holding, so it is exact for the
    /// comp being played and costs no second mixer. Each ask reads what is
    /// loaded and then asks for a prepare, which the signature turns into
    /// nothing when the comp sounds as it did: reading first is the whole
    /// trick, because a prepare marks the worker busy before it has anything
    /// to show and the row would never see an answer otherwise. Where the mix
    /// is not loaded at all - nothing prepared yet, another comp in the
    /// engine, no device - the answer is **empty** and the row asks again
    /// shortly. One band, like a plain wave: the stack's filters want the
    /// samples, and a mix keeps none.
    ///
    /// With `bus`, a Bus layer's lane instead: what is routed to it through
    /// each source's fader and send level, before its own rack and fader.
    /// Empty when that bus is not in the mix.
    ///
    /// Not `#[frb(sync)]`: a wide window walks a fair stretch of the plan.
    pub fn audio_mix_peaks(
        &self,
        start_seconds: f64,
        end_seconds: f64,
        buckets: u32,
        bus: Option<uuid::Uuid>,
        expected_stamp: Option<String>,
    ) -> Result<BridgeAudioPeaks, BridgeError> {
        let document = self.document_snapshot()?;
        #[cfg(feature = "media")]
        {
            let buckets = buckets.min(crate::api::layer::MAX_PEAK_BUCKETS);
            let peaks = crate::audio::mix_peaks::mix_peaks(
                self.id,
                bus,
                start_seconds,
                end_seconds,
                buckets as usize,
                expected_stamp.as_deref(),
            ).map_err(|_| BridgeError::ReadFailed)?;
            if expected_stamp.is_none() {
                crate::audio::prepare(self.id, document);
            }
            if let Some((values, duration_seconds, end_seconds)) = peaks {
                let buckets = (values.len() / 3) as u32;
                return Ok(BridgeAudioPeaks {
                    duration_seconds,
                    start_seconds,
                    end_seconds,
                    bands: 1,
                    buckets,
                    values,
                    channels: 1,
                });
            }
        }
        #[cfg(not(feature = "media"))]
        let _ = (document, start_seconds, end_seconds, buckets, bus, expected_stamp);
        Ok(BridgeAudioPeaks::empty())
    }

    /// Add an empty Audio layer: a row for sound clips with nothing on it yet,
    /// so there is somewhere to put them. One undo step.
    #[frb(sync)]
    pub fn add_empty_audio_layer(&self, row: Option<u32>) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let mut layer = crate::edits::base_layer(
            super::cut::place::track_name(comp.layers.iter().map(|l| l.name.as_str()), true),
            lumit_core::model::LayerKind::Sequence { clips: Vec::new() },
            comp.duration.0,
            crate::edits::centred_transform(
                f64::from(comp.width),
                f64::from(comp.height),
                comp.width,
                comp.height,
            ),
        );
        layer.audio_only = true;
        crate::edits::solo_on_arrival(&mut layer, comp.layers.iter());
        let id = layer.id;
        let state = self.project()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        state
            .store
            .commit(lumit_core::ops::Op::AddLayer {
                comp: self.id,
                index: crate::api::composition::insert_row(row, comp.layers.len()),
                layer: Box::new(layer),
            })
            .map_err(BridgeError::OpError)?;
        Ok(LayerReference::new(self.project, self.id, id))
    }

    /// The document as it stands, for the mix to be built from.
    ///
    /// Captured here rather than read on the worker thread: the mix must be of
    /// the comp as it was when playback was asked for, and the worker may not
    /// start for some milliseconds.
    #[frb(ignore)]
    fn document_snapshot(
        &self,
    ) -> Result<std::sync::Arc<lumit_core::model::Document>, BridgeError> {
        let state = self.project()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        Ok(state.store.snapshot())
    }
}

/// What one clip's gain has to be for its peak to land where it was asked.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeClipLevel {
    pub clip: uuid::Uuid,
    pub db: f64,
}

impl LayerReference {
    /// The gain line each of `clips` needs for its loudest sample, over the
    /// stretch of the file it plays, to land at `target_db`. A clip that isn't
    /// on this layer, or has no sound or nothing but silence, isn't in the
    /// answer.
    ///
    /// Reads and writes nothing in the document: the caller writes the answers
    /// once they are all in, as one undo step. Not sync, because the first ask
    /// for a file decodes it.
    pub fn normalise_clips(
        &self,
        clips: Vec<uuid::Uuid>,
        target_db: f64,
    ) -> Result<Vec<BridgeClipLevel>, BridgeError> {
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Sequence { clips: held } = &layer.kind else {
            return Ok(Vec::new());
        };
        let mut levels = Vec::with_capacity(clips.len());
        for clip in held.iter().filter(|c| clips.contains(&c.id)) {
            let lumit_core::sequence::ClipSource::Footage(item) = clip.source else {
                continue;
            };
            let start = clip.place_start.to_f64();
            let step = clip.place_duration.to_f64() / PEAK_STEPS as f64;
            let edges = (0..=PEAK_STEPS).map(|i| clip.source_time(start + step * i as f64));
            let peak = self.source_peak(
                item,
                clip.audio_streams.places(),
                &edges.collect::<Vec<_>>(),
            )?;
            if let Some(db) = peak.and_then(|peak| level_for(peak, target_db)) {
                levels.push(BridgeClipLevel { clip: clip.id, db });
            }
        }
        Ok(levels)
    }

    /// The gain line each of `clips` needs for the integrated loudness of the
    /// stretch of the file it plays to land at `target_lufs`. A clip that isn't
    /// on this layer, has no sound, or is too short or too quiet to measure
    /// isn't in the answer.
    ///
    /// Reads and writes nothing in the document, as [`Self::normalise_clips`].
    /// Not sync, because it decodes the stretch.
    pub fn loudness_clips(
        &self,
        clips: Vec<uuid::Uuid>,
        target_lufs: f64,
    ) -> Result<Vec<BridgeClipLevel>, BridgeError> {
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Sequence { clips: held } = &layer.kind else {
            return Ok(Vec::new());
        };
        let mut levels = Vec::with_capacity(clips.len());
        for clip in held.iter().filter(|c| clips.contains(&c.id)) {
            let lumit_core::sequence::ClipSource::Footage(item) = clip.source else {
                continue;
            };
            let a = clip.source_time(clip.place_start.to_f64());
            let b = clip.source_time(clip.place_end().to_f64());
            let lufs =
                self.source_loudness(item, clip.audio_streams.places(), a.min(b), a.max(b))?;
            if let Some(lufs) = lufs {
                levels.push(BridgeClipLevel {
                    clip: clip.id,
                    db: crate::api::mixer::gain_in_range(target_lufs - lufs),
                });
            }
        }
        Ok(levels)
    }

    /// The Gain this layer needs for its loudest sample, over the stretch of
    /// the file it plays, to land at `target_db`. None for a layer with no file
    /// of its own to read, or one with nothing but silence on it.
    ///
    /// Not sync, for the reason [`Self::normalise_clips`] isn't.
    pub fn normalise_layer(&self, target_db: f64) -> Result<Option<f64>, BridgeError> {
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Footage { item, .. } = layer.kind else {
            return Ok(None);
        };
        let offset = layer.start_offset.0.to_f64();
        let start = layer.in_point.0.to_f64() - offset;
        let step = (layer.out_point.0.to_f64() - offset - start) / PEAK_STEPS as f64;
        let edges = (0..=PEAK_STEPS).map(|i| layer.source_time_at(start + step * i as f64));
        let peak = self.source_peak(
            item,
            layer.audio_streams.places(),
            &edges.collect::<Vec<_>>(),
        )?;
        Ok(peak.and_then(|peak| level_for(peak, target_db)))
    }

    /// The loudest sample of `item`'s sound over the stretches between `edges`,
    /// on the louder channel where it has two, or None without a sound to read.
    #[frb(ignore)]
    fn source_peak(
        &self,
        item: uuid::Uuid,
        streams: &[u32],
        edges: &[f64],
    ) -> Result<Option<f32>, BridgeError> {
        #[cfg(feature = "media")]
        {
            use lumit_audio::peaks::Band;
            // As with the waveforms, the lock goes no further than the path.
            let path = {
                let project = self.project()?;
                let project = project.read().map_err(|_| BridgeError::ReadFailed)?;
                let snapshot = project.store.snapshot();
                let Some(lumit_core::model::ProjectItem::Footage(footage)) = snapshot.item(item)
                else {
                    return Ok(None);
                };
                crate::api::footage::FootageReference::resolve_path(&project, footage)
            };
            let Some(path) = path else {
                return Ok(None);
            };
            let sound = lumit_media::audio::SoundSource::streams_of(path, streams);
            let Some(pyramid) = crate::peaks::pyramid_for(&sound) else {
                return Ok(None);
            };
            let sides = crate::peaks::channel_pyramids_for(&sound);
            let summaries: Vec<&lumit_audio::peaks::PeakPyramid> = match &sides {
                Some(both) => both.iter().collect(),
                None => vec![&pyramid],
            };
            let mut peak = 0.0_f32;
            for summary in summaries {
                for pair in edges.windows(2) {
                    let (a, b) = (pair[0].min(pair[1]), pair[0].max(pair[1]));
                    let block = summary.window(Band::Full, a, b);
                    peak = peak.max(block.min.abs()).max(block.max.abs());
                }
            }
            Ok(Some(peak))
        }
        #[cfg(not(feature = "media"))]
        {
            let _ = (item, streams, edges);
            Ok(None)
        }
    }
}

impl LayerReference {
    /// The integrated loudness, in LUFS, of `item`'s sound from `from` to `to`
    /// seconds of the file, read a piece at a time. None without a sound to
    /// read, or for a stretch too short or too quiet to gate a block.
    #[frb(ignore)]
    fn source_loudness(
        &self,
        item: uuid::Uuid,
        streams: &[u32],
        from: f64,
        to: f64,
    ) -> Result<Option<f64>, BridgeError> {
        #[cfg(feature = "media")]
        {
            use lumit_media::audio::{SoundReader, SoundSource};
            const RATE: u32 = 48_000;
            const PIECE: u64 = 1 << 16;
            let path = {
                let project = self.project()?;
                let project = project.read().map_err(|_| BridgeError::ReadFailed)?;
                let snapshot = project.store.snapshot();
                let Some(lumit_core::model::ProjectItem::Footage(footage)) = snapshot.item(item)
                else {
                    return Ok(None);
                };
                crate::api::footage::FootageReference::resolve_path(&project, footage)
            };
            let Some(path) = path else {
                return Ok(None);
            };
            let Ok(mut reader) = SoundReader::open(&SoundSource::streams_of(path, streams), RATE)
            else {
                return Ok(None);
            };
            let mut meter = lumit_audio::loudness::Loudness::new(RATE);
            let frame = |t: f64| (t.max(0.0) * f64::from(RATE)) as u64;
            let (mut at, end) = (frame(from), frame(to));
            while at < end {
                let want = (end - at).min(PIECE) as usize;
                let Ok((piece, _)) = reader.read(at, want, false) else {
                    return Ok(None);
                };
                if piece.is_empty() {
                    break;
                }
                meter.add(&piece);
                at += (piece.len() / 2) as u64;
            }
            let lufs = f64::from(meter.reading().integrated);
            Ok(lufs.is_finite().then_some(lufs))
        }
        #[cfg(not(feature = "media"))]
        {
            let _ = (item, streams, from, to);
            Ok(None)
        }
    }
}

/// How many stretches a span is read in, so a Retime's ramp is followed along
/// the file rather than guessed from its two ends.
const PEAK_STEPS: usize = 256;

/// The level that takes `peak` to `target_db`, held to the range a Gain is
/// set in. Silence has no such level.
fn level_for(peak: f32, target_db: f64) -> Option<f64> {
    (peak > 1e-6)
        .then(|| crate::api::mixer::gain_in_range(target_db - 20.0 * f64::from(peak).log10()))
}

/// Pause. The clock holds its position, so play resumes from here.
#[frb(sync)]
pub fn audio_pause() {
    #[cfg(feature = "media")]
    crate::audio::pause();
}

/// The monitor mute: the device is handed silence while the mix, its clock
/// and the meters carry on. Not document data, so it neither saves into the
/// project nor silences an export, and it survives a change of output.
#[frb(sync)]
pub fn audio_set_muted(muted: bool) {
    #[cfg(feature = "media")]
    crate::audio::set_muted(muted);
    #[cfg(not(feature = "media"))]
    let _ = muted;
}

/// Whether the monitor is muted.
#[frb(sync)]
pub fn audio_muted() -> bool {
    #[cfg(feature = "media")]
    {
        crate::audio::muted()
    }
    #[cfg(not(feature = "media"))]
    false
}

/// How late the sound is heard on this machine, in milliseconds, so playback
/// can hold the picture back to meet it. Below zero holds the sound back
/// instead. A setting of the machine, kept in the settings file.
#[frb(sync)]
pub fn audio_set_offset_ms(ms: i32) {
    #[cfg(feature = "media")]
    crate::audio::set_offset_ms(ms);
    #[cfg(not(feature = "media"))]
    let _ = ms;
}

/// Stop the sound while the picture catches up, leaving the automation pass
/// being written alone.
pub(crate) fn audio_hold_for_picture() {
    #[cfg(feature = "media")]
    crate::audio::hold_for_picture();
}

/// Put the sound at `secs` under the picture, leaving the automation pass
/// being written alone.
pub(crate) fn audio_resync(secs: f64) {
    #[cfg(feature = "media")]
    crate::audio::seek_for_picture(secs);
    #[cfg(not(feature = "media"))]
    let _ = secs;
}

/// Move the clock to `secs` — a scrub. The play state is untouched, so
/// scrubbing while playing keeps playing.
#[frb(sync)]
pub fn audio_seek(secs: f64) {
    #[cfg(feature = "media")]
    crate::audio::seek(secs);
    #[cfg(not(feature = "media"))]
    let _ = secs;
}

/// Stop: pause and rewind to the start.
#[frb(sync)]
pub fn audio_stop() {
    #[cfg(feature = "media")]
    crate::audio::stop();
}

/// Where playback is. Polled every tick, so it allocates nothing and takes one
/// short lock.
#[frb(sync)]
pub fn audio_clock() -> BridgeAudioClock {
    #[cfg(feature = "media")]
    {
        let (seconds, playing, loaded) = crate::audio::clock();
        let (device_changes, starved_ms) = crate::audio::health();
        BridgeAudioClock {
            seconds,
            playing,
            loaded,
            device_changes,
            starved_ms,
        }
    }
    // No decoder, so no mix and no device: the caller keeps its own clock,
    // which is the same path a machine with no sound card takes.
    #[cfg(not(feature = "media"))]
    BridgeAudioClock {
        seconds: 0.0,
        playing: false,
        loaded: false,
        device_changes: 0,
        starved_ms: 0,
    }
}

/// Which row of the desk a meter is.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeMeterKind {
    Strip,
    Bus,
    Master,
}

/// One mixer strip's bars, a bus's, or the master's (docs/09 §3.1).
///
/// **Linear sample amplitudes, not decibels.** The mix works in amplitudes;
/// a bar that wants dB converts where it is drawn, once, rather than the
/// engine guessing which scale the drawing wanted. 1.0 is full scale.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeAudioMeter {
    /// The layer this row belongs to, or an empty string for the master. A
    /// Precomp layer's row covers everything inside it — the mixer draws the
    /// rows of the comp in front of you.
    pub layer: String,
    pub kind: BridgeMeterKind,
    /// Loudest sample of the last buffer (about ten milliseconds), left then
    /// right. The little line that rests above the bar for a few seconds is
    /// the panel's own hold, not this.
    pub peak_left: f64,
    pub peak_right: f64,
    /// Root-mean-square of the same buffer — the body of the bar.
    pub rms_left: f64,
    pub rms_right: f64,
    /// Something has reached full scale since the clip lights were last put
    /// out. Sticky until [`reset_audio_clip`], because a light that cleared
    /// itself would only report an overload to somebody who happened to be
    /// looking.
    pub clipped: bool,
    /// The most the last buffer was pulled down, in dB (positive): a
    /// strip's lower behind, the master's limiter.
    pub gain_reduction_db: f64,
}

/// What the mix is doing: one entry per strip and bus in the mix's order,
/// then the master last.
///
/// Meant to be polled while the mixer is on screen — it takes one short lock
/// and reads lock-free atomics the audio callback publishes once per buffer.
/// Empty when nothing is loaded or the machine has no output: a mixer with no
/// strips, not a fault. A paused transport reads silence rather than freezing
/// on whatever was playing.
#[frb(sync)]
pub fn audio_meters() -> Vec<BridgeAudioMeter> {
    #[cfg(feature = "media")]
    {
        crate::audio::meters()
            .into_iter()
            .map(|s| BridgeAudioMeter {
                layer: s.layer.map(|id| id.to_string()).unwrap_or_default(),
                kind: match (s.layer, s.bus) {
                    (None, _) => BridgeMeterKind::Master,
                    (Some(_), true) => BridgeMeterKind::Bus,
                    (Some(_), false) => BridgeMeterKind::Strip,
                },
                peak_left: f64::from(s.reading.peak[0]),
                peak_right: f64::from(s.reading.peak[1]),
                rms_left: f64::from(s.reading.rms[0]),
                rms_right: f64::from(s.reading.rms[1]),
                clipped: s.reading.clipped,
                gain_reduction_db: f64::from(s.reading.gr),
            })
            .collect()
    }
    // No decoder, so nothing ever plays and there is nothing to meter.
    #[cfg(not(feature = "media"))]
    Vec::new()
}

/// Put every clip light out. Nothing else about the mix changes — this is the
/// desk's "I have seen it", not a fix for what lit them.
#[frb(sync)]
pub fn reset_audio_clip() {
    #[cfg(feature = "media")]
    crate::audio::reset_clip();
}

/// The master's loudness (ITU-R BS.1770, EBU R128).
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeAudioLoudness {
    /// The last 400 milliseconds, in LUFS. Minus infinity while stopped or
    /// silent.
    pub momentary: f64,
    /// The last three seconds, in LUFS. Minus infinity while stopped or silent.
    pub short_term: f64,
    /// Everything played since the measure began, gated, in LUFS. Minus
    /// infinity until there is something to measure.
    pub integrated: f64,
    /// The loudest true peak since the measure began, as an amplitude, 1.0
    /// being full scale.
    pub true_peak: f64,
    /// How far the loudness ranges since the measure began, in LU.
    pub range: f64,
}

/// The master's loudness, polled with [`audio_meters`]. The measure begins
/// again when another composition's sound is loaded, and on
/// [`reset_audio_loudness`].
#[frb(sync)]
pub fn audio_loudness() -> BridgeAudioLoudness {
    #[cfg(feature = "media")]
    {
        let r = crate::audio::loudness::loudness();
        BridgeAudioLoudness {
            momentary: f64::from(r.momentary),
            short_term: f64::from(r.short_term),
            integrated: f64::from(r.integrated),
            true_peak: f64::from(r.true_peak),
            range: f64::from(r.range),
        }
    }
    #[cfg(not(feature = "media"))]
    BridgeAudioLoudness {
        momentary: f64::NEG_INFINITY,
        short_term: f64::NEG_INFINITY,
        integrated: f64::NEG_INFINITY,
        true_peak: 0.0,
        range: 0.0,
    }
}

/// Where one strip's controls are now, or the master's.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeStripPosition {
    /// The layer, or an empty string for the master.
    pub layer: String,
    pub volume_db: f64,
    /// -100 full left to 100 full right. Nought for the master.
    pub pan: f64,
    /// Each send's level in dB, in the layer's send order.
    pub sends: Vec<f64>,
}

/// Where each fader of the mix playing is now: every strip and bus in the
/// mix's order, then the master. Read from the keys at the clock, or the
/// value heard while a control is held, so faders move with the automation.
/// Polled with [`audio_meters`]; empty when nothing is loaded.
#[frb(sync)]
pub fn audio_positions() -> Vec<BridgeStripPosition> {
    #[cfg(feature = "media")]
    {
        crate::audio::positions::positions()
            .into_iter()
            .map(|p| BridgeStripPosition {
                layer: p.layer.map(|id| id.to_string()).unwrap_or_default(),
                volume_db: p.volume_db,
                pan: p.pan,
                sends: p.sends,
            })
            .collect()
    }
    #[cfg(not(feature = "media"))]
    Vec::new()
}

/// Start the integrated loudness and the true peak afresh.
#[frb(sync)]
pub fn reset_audio_loudness() {
    #[cfg(feature = "media")]
    crate::audio::loudness::reset_loudness();
}

/// One output the machine can play through.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAudioDevice {
    /// What `set_audio_device` is called with. Stable across restarts, so the
    /// frontend can store it and hand it back; opaque otherwise.
    pub id: String,
    /// What the sound system calls it, for the list.
    pub name: String,
    /// Whether this is the one the system plays through when nothing is chosen.
    pub is_default: bool,
}

/// What the machine offers, and what Lumit is actually playing through.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAudioDevices {
    pub devices: Vec<BridgeAudioDevice>,
    /// The id sound comes out of, or empty when the machine has no output at
    /// all. Not necessarily the id that was chosen — see `fell_back`.
    pub active: String,
    /// True when a device was chosen and it is not there any more, so the
    /// system default is being played through instead. The choice is kept, not
    /// rewritten: plug the device back in and it is used again.
    pub fell_back: bool,
}

/// Every output the machine offers, and which one is in use.
///
/// Asking the sound system is slow, about a quarter of a second on Windows
/// with four outputs, so this is not a sync call: it runs off the interface
/// thread and the list is drawn when the answer comes.
pub fn list_audio_devices() -> BridgeAudioDevices {
    #[cfg(feature = "media")]
    let (list, active, fell_back) = crate::audio::devices();
    // Without a decoder nothing plays, but the machine's outputs are still
    // worth naming: the setting is stored either way, and a list that went
    // empty on a build with no FFmpeg would look like a broken sound card.
    #[cfg(not(feature = "media"))]
    let (list, active, fell_back) = {
        let list = lumit_audio::output_devices();
        let active = list.resolve(None);
        (list, active, false)
    };
    BridgeAudioDevices {
        devices: list
            .devices
            .iter()
            .map(|d| BridgeAudioDevice {
                id: d.id.clone(),
                name: d.name.clone(),
                is_default: list.default_id.as_deref() == Some(d.id.as_str()),
            })
            .collect(),
        active: active.unwrap_or_default(),
        fell_back,
    }
}

/// Play through the output with this id; an empty string means the system
/// default, which is what Lumit ships following.
///
/// Sound stops until the next play: a stream cannot be moved from one device to
/// another, so the open one is closed and the next mix opens the new one. The
/// choice is the machine's, not the project's — the frontend stores it in the
/// settings file and hands it over on every boot, which is a no-op when it has
/// not changed.
#[frb(sync)]
pub fn set_audio_device(id: String) {
    #[cfg(feature = "media")]
    crate::audio::set_device(Some(id).filter(|s| !s.is_empty()));
    #[cfg(not(feature = "media"))]
    let _ = id;
}
