//! What every frame of one export shares, whoever writes the file: the
//! composition frames it covers, the comp's sound cut to them, and how a
//! finished picture becomes the bytes the file carries. The desktop's writer
//! (`run`) and the browser build's (`web`) both come through here, so the two
//! cannot make different files.

use lumit_audio::plan::MixPlan;
use lumit_core::model::{Composition, Document};
use lumit_core::pixels::{Channel, Resample};
use rayon::prelude::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::{
    frame_span, pack_frame, pack_frame_f32, pack_whole, srgb_to_linear, AlphaMode, AudioLayout,
    Channels, ColourTransform, Crop, ExportSpec, Transfer, PACK_RUN,
};
use crate::mix::graph::{build_graph, GraphInfo};
use crate::mix::jobs::AudioJob;
use crate::mix::live::RackBakes;
use crate::mix::mixdown::audio_samples_through;
use crate::mix::render::{aim, render_range};

pub(super) struct Span {
    pub fps: f64,
    pub out_fps: f64,
    pub first: usize,
    pub end: usize,
    pub total: usize,
}

impl Span {
    pub(super) fn of(comp: &Composition, spec: &ExportSpec) -> Self {
        let fps = comp.frame_rate.fps().max(1.0);
        let (first, end) = frame_span(comp, spec);
        // The output rate. A rate other than the comp's resamples by nearest comp
        // frame over the same wall-clock span, so a 60 fps comp exported at 30
        // shows every other frame and lasts exactly as long.
        let out_fps = spec.fps.unwrap_or(fps).clamp(1.0, 1000.0);
        let out_fps = spec
            .format
            .caps()
            .max_fps
            .map_or(out_fps, |max| out_fps.min(f64::from(max)));
        let span_seconds = (end - first) as f64 / fps;
        let total = ((span_seconds * out_fps).round() as usize).max(1);
        Self {
            fps,
            out_fps,
            first,
            end,
            total,
        }
    }

    /// The comp frame under output frame `n`: exact when the rates match
    /// (the rounding is then of an integer), nearest otherwise.
    pub(super) fn source(&self, n: usize) -> usize {
        let src = self.first
            + lumit_core::pixels::nearest_frame(n as f64 / self.out_fps, self.fps) as usize;
        src.min(self.end.saturating_sub(1))
    }
}

/// The comp's audio, mixed exactly as playback mixes it, then cut to the
/// export range and padded so sound and picture end together. `None` when the
/// file carries no sound, or the export was stopped. `on_progress` is handed
/// how far through the mixing runs it is, 0 to 1.
pub(super) fn sound(
    spec: &ExportSpec,
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: &[AudioJob],
    span: &Span,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(f64),
) -> Option<Vec<f32>> {
    // Sound only joins a container that can hold it: a folder of stills has
    // nowhere to put it, and the dialogue says so rather than silently
    // dropping it. An audio-only export is nothing *but* sound, so the
    // include-audio tick has no say there.
    //
    // A silent comp exported as sound still writes silence of the right
    // length — an empty .wav would look like a failure that wasn't one — but
    // a video export of a silent comp carries no audio stream at all rather
    // than a mute one.
    if !carries_sound(spec) || (jobs.is_empty() && spec.format.caps().video) {
        return None;
    }
    let rate = spec.audio_rate;
    let (mut plan, _) = desk(spec, doc, comp, jobs, cancel)?;
    let Some(target) = spec.loudness else {
        return cut(plan, spec, span, true, cancel, on_progress);
    };
    aim(
        &mut plan,
        rate,
        target.lufs,
        target.true_peak_db,
        cancel,
        &mut |f| on_progress(f * 0.5),
    )?;
    cut(plan, spec, span, true, cancel, &mut |f| {
        on_progress(0.5 + f * 0.5)
    })
}

pub(super) fn carries_sound(spec: &ExportSpec) -> bool {
    let caps = spec.format.caps();
    caps.audio && (spec.include_audio || !caps.video)
}

/// The comp's desk as an export plays it: built offline, files read through
/// the pool. `None` when the export was stopped.
pub(super) fn desk(
    spec: &ExportSpec,
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: &[AudioJob],
    cancel: &AtomicBool,
) -> Option<(MixPlan, GraphInfo)> {
    let rate = spec.audio_rate;
    let pool = lumit_audio::stream::pool();
    build_graph(
        doc,
        comp,
        jobs.to_vec(),
        &|job| Some(pool.source(&job.sound, rate)),
        rate,
        comp.duration.0.to_f64(),
        &mut RackBakes::default(),
        None,
        true,
        cancel,
        None,
    )
    .ok()
}

/// A plan played from its first frame, cut to the export range, padded so
/// sound and picture end together, and folded to the spec's layout.
pub(super) fn cut(
    plan: MixPlan,
    spec: &ExportSpec,
    span: &Span,
    limit: bool,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(f64),
) -> Option<Vec<f32>> {
    let rate = spec.audio_rate;
    // The cut starts where the range starts on the comp's own clock, and
    // covers the output's duration — total frames at the *output* rate —
    // so sound and picture end together whatever rate was chosen.
    let start = audio_samples_through(span.first, span.fps, rate);
    let expect = audio_samples_through(span.total, span.out_fps, rate);
    let keep = start..start.checked_add(expect)?;
    let mut cut = render_range(Arc::new(plan), rate, limit, keep, cancel, on_progress)?;
    let samples = expect.checked_mul(2)?;
    cut.try_reserve_exact(samples - cut.len()).ok()?;
    cut.resize(samples, 0.0);
    // The mix is stereo throughout — playback's own mix, so preview and
    // export cannot disagree — and folds down once, at the very end,
    // where nothing else reads it.
    Some(match spec.audio_layout {
        AudioLayout::Stereo => cut,
        AudioLayout::Mono => lumit_audio::mix::downmix_to_mono(&cut),
    })
}

/// The frame the file is delivered at, before any rule of the codec's.
///
/// The crop happens in composition pixels, so the picture that leaves the
/// compositor is cropped first and sized afterwards. When the delivery size
/// *is* the comp's own — every Custom export — the cropped size becomes the
/// file's size, which is what cropping is for; a preset that asked for a
/// different frame letterboxes the cropped picture into it, exactly as an
/// uncropped one does.
pub(super) fn delivered(spec: &ExportSpec, comp: &Composition) -> (u32, u32) {
    match spec.target {
        Some(t) if t != (comp.width, comp.height) => t,
        _ => spec.crop.output_size(comp.width, comp.height),
    }
}

fn cover_codes<C: Channel>(px: &mut [C]) {
    px.par_chunks_mut(PACK_RUN).for_each(|run| {
        for pixel in run.chunks_exact_mut(4) {
            let [r, g, b, a] = pixel else { continue };
            let a = a.to_f64() / C::SCALE;
            if a <= 0.0 || a >= 1.0 {
                continue;
            }
            for c in [r, g, b] {
                let light = srgb_to_linear(c.to_f64() / C::SCALE) / a;
                let code = if light > 1.0 {
                    1.055 * light.powf(1.0 / 2.4) - 0.055
                } else {
                    Transfer::Srgb.encode(light)
                };
                *c = C::from_f64(code * a * C::SCALE);
            }
        }
    });
}

/// How a finished picture becomes what the file carries: cropped in
/// composition pixels, letterboxed into the delivery frame when the size was
/// changed, then packed.
pub(super) struct Pack {
    crop: Crop,
    comp: (u32, u32),
    cropped: (u32, u32),
    size: (u32, u32),
    resample: Resample,
    channels: Channels,
    alpha: AlphaMode,
    colour: Option<ColourTransform>,
    covered_in_light: bool,
}

impl Pack {
    pub(super) fn new(spec: &ExportSpec, comp: &Composition, size: (u32, u32)) -> Self {
        Self {
            crop: spec.crop,
            comp: (comp.width, comp.height),
            cropped: spec.crop.output_size(comp.width, comp.height),
            size,
            resample: spec.resample,
            channels: spec.channels,
            // A GIF pixel is either clear or solid, so the edge pixels it keeps
            // are written at their own colour, not darkened by their coverage.
            alpha: if spec.format.caps().alpha_mode {
                spec.alpha
            } else {
                AlphaMode::Straight
            },
            // Worked out once: the primaries matrix and the destination curve
            // are the same for every frame, and deriving them per pixel would
            // be the same answer two million times over.
            colour: spec.colour_space.transform(),
            covered_in_light: true,
        }
    }

    pub(super) fn drawn_by(&mut self, renderer: &crate::headless::HeadlessRenderer) {
        self.covered_in_light = !renderer.shows_through_a_config();
    }

    pub(super) fn leaves_alone(&self) -> bool {
        self.size == self.cropped
            && self.cropped == self.comp
            && self.colour.is_none()
            && !self.carries_alpha()
    }

    pub(super) fn carries_alpha(&self) -> bool {
        self.channels == Channels::RgbAlpha
    }

    pub(super) fn frame<C: Channel>(&self, px: Vec<C>) -> Vec<u8> {
        let mut px = self.crop.apply(px, self.comp.0, self.comp.1, 4);
        if self.covered_in_light && self.carries_alpha() {
            cover_codes(&mut px);
        }
        let px = if self.size == self.cropped {
            px
        } else {
            lumit_core::pixels::letterbox_resize(
                &px,
                self.cropped.0,
                self.cropped.1,
                self.size.0,
                self.size.1,
                self.resample,
            )
        };
        let straight = self.channels == Channels::RgbAlpha && self.alpha == AlphaMode::Straight;
        if self.colour.is_none() && !straight {
            return pack_whole(px, self.channels == Channels::Rgb);
        }
        pack_frame(&px, self.channels, self.alpha, self.colour.as_ref())
    }

    /// The composite in floats, as the file's bytes. The resize runs on the
    /// floats, so a delivered EXR is filtered rather than point-sampled.
    pub(super) fn float(&self, px: Vec<f32>) -> Vec<u8> {
        let px = self.crop.apply(px, self.comp.0, self.comp.1, 4);
        let px = if self.size == self.cropped {
            px
        } else {
            lumit_core::pixels::letterbox_resize(
                &px,
                self.cropped.0,
                self.cropped.1,
                self.size.0,
                self.size.1,
                self.resample,
            )
        };
        pack_frame_f32(&px, self.channels, self.alpha)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::format::ExportLoudness;
    use super::super::tests::{solid_doc, spec};
    use super::super::{fps_rational, AudioFormat, ExportFormat};
    use super::*;
    use crate::headless::tests::{push_comp, push_footage_item, push_layer};
    use lumit_media::encode::audio_codec::AudioCodec;
    use lumit_media::encode::{AudioSettings, Encoder, Metadata};
    use std::sync::atomic::Ordering;

    #[test]
    fn the_sound_of_a_range_ends_with_it_and_stops_with_the_export() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        let settings = AudioSettings {
            rate: 48_000,
            bit_rate: 0,
            codec: AudioCodec::PcmS16,
            channels: 2,
        };
        let tone: Vec<f32> = (0..5 * 48_000)
            .flat_map(|n| [(n as f32 / 48.0 * (1.0 + n as f32 / 48_000.0)).sin() * 0.3; 2])
            .collect();
        let mut file = Encoder::open(&path, None, Some(&settings), &Metadata::new()).unwrap();
        file.write_audio(&tone).unwrap();
        file.finish().unwrap();

        let mut doc = Document::new();
        let item = push_footage_item(&mut doc, path.to_str().unwrap());
        let id = push_comp(&mut doc, "mix", 32, 16);
        let kind = lumit_core::model::LayerKind::Footage { item };
        push_layer(&mut doc, id, kind);
        let doc = Arc::new(doc);
        let comp = doc.comp(id).unwrap();
        let jobs = crate::headless::AudioJobsBuilder::new().audio_jobs(&doc, comp);
        let heard = |range, loudness, stop_after: usize| {
            let spec = ExportSpec {
                range,
                loudness,
                ..spec(ExportFormat::Audio(AudioFormat::Wav), 32, 16)
            };
            let cancel = AtomicBool::new(false);
            let mut steps = 0;
            let span = Span::of(comp, &spec);
            let sound = sound(&spec, &doc, comp, &jobs, &span, &cancel, &mut |_| {
                steps += 1;
                cancel.fetch_or(steps == stop_after, Ordering::Relaxed);
            });
            (sound, steps)
        };

        let second = Some((30, 60));
        let target = ExportLoudness {
            lufs: -16.0,
            true_peak_db: -1.0,
        };
        for loudness in [None, Some(target)] {
            let whole = heard(None, loudness, 0).0.unwrap();
            let part = heard(second, loudness, 0).0.unwrap();
            assert!(part.iter().any(|s| s.abs() > 0.1));
            assert!(part == whole[96_000..192_000], "{loudness:?}");
        }
        let (all, some) = (heard(None, None, 0).1, heard(second, None, 0).1);
        assert!(some < all, "{some} steps of {all}");
        let (stopped, steps) = heard(None, None, 1);
        assert!(stopped.is_none() && steps == 1, "stopped after {steps}");
    }

    #[test]
    fn part_clear_pixels_leave_at_their_own_colour() {
        let (doc, id) = solid_doc(2, 1);
        let comp = doc.comp(id).unwrap();
        let png = ExportFormat::Images(lumit_media::encode::ImageFormat::Png);
        let mut sp = spec(png, 2, 1);
        sp.channels = Channels::RgbAlpha;
        let a = 64.0 / 255.0;
        let lit = |code: f64| Transfer::Srgb.encode(srgb_to_linear(code / 255.0) * a);
        let shown = [lit(218.0), lit(200.0), lit(17.0), a];
        let solid = [10.0 / 255.0, 200.0 / 255.0, 30.0 / 255.0, 1.0];
        let codes = [shown, solid].concat();
        let eight: Vec<u8> = codes.iter().map(|c| u8::from_f64(c * 255.0)).collect();
        let deep: Vec<u16> = codes.iter().map(|c| u16::from_f64(c * 65535.0)).collect();
        for (alpha, rgb) in [
            (AlphaMode::Straight, [218.0, 200.0, 17.0]),
            (AlphaMode::Premultiplied, [54.7, 50.2, 4.3]),
        ] {
            sp.alpha = alpha;
            let pack = Pack::new(&sp, comp, (2, 1));
            let share = if alpha == AlphaMode::Straight { a } else { 1.0 };
            let near = |got: f64, want: f64| {
                assert!((got - want).abs() * share <= 1.0, "{got} {want}");
            };
            let out = pack.frame(eight.clone());
            assert_eq!(out[3..], [64, 10, 200, 30, 255]);
            for (got, want) in out.iter().zip(rgb) {
                near(f64::from(*got), want);
            }
            let wide = pack.frame(deep.clone());
            for (got, want) in wide.chunks_exact(2).zip(rgb) {
                near(
                    f64::from(u16::from_le_bytes([got[0], got[1]])) / 257.0,
                    want,
                );
            }
            assert!(!pack.leaves_alone());
        }
    }

    #[test]
    fn a_fast_composition_loops_at_a_rate_browsers_play() {
        let (doc, id) = solid_doc(32, 16);
        let mut comp = doc.comp(id).unwrap().clone();
        let rate = |comp: &Composition, format| Span::of(comp, &spec(format, 32, 16)).out_fps;
        let webp = ExportFormat::Webp { lossless: false };
        for (fps, gif, web) in [(50, 50.0, 50.0), (60, 50.0, 60.0), (120, 50.0, 60.0)] {
            comp.frame_rate = lumit_core::time::FrameRate::new(fps, 1).unwrap();
            assert_eq!(rate(&comp, ExportFormat::Gif), gif);
            assert_eq!(rate(&comp, webp), web);
        }
    }

    #[test]
    fn a_float_picture_shrinks_with_the_filter_asked_for() {
        let (doc, id) = solid_doc(48, 16);
        let comp = doc.comp(id).unwrap();
        let exr = ExportFormat::Images(lumit_media::encode::ImageFormat::Exr);
        let stripes: Vec<f32> = (0..48 * 16)
            .flat_map(|i| {
                [f32::from(u8::from(i % 2 == 0)); 3]
                    .into_iter()
                    .chain([1.0])
            })
            .collect();
        let steps = |resample| {
            let mut spec = spec(exr, 16, 16);
            spec.resample = resample;
            let px = Pack::new(&spec, comp, (16, 16)).float(stripes.clone());
            let row = |i: usize| lumit_core::pixels::f32_px(&px, 16 * 7 + i)[0];
            (4..12)
                .map(|i| (row(i) - row(i + 1)).abs())
                .fold(0.0, f32::max)
        };
        assert!(steps(Resample::Fast) > 0.9);
        assert!(steps(Resample::High) < 0.4);
    }

    #[test]
    fn fps_rational_keeps_fractional_rates_exact() {
        assert_eq!(fps_rational(60.0), (60, 1));
        assert_eq!(fps_rational(29.97), (30_000, 1001));
        assert_eq!(fps_rational(24_000.0 / 1001.0), (24_000, 1001));
        assert_eq!(fps_rational(59.94), (60_000, 1001));
        assert_eq!(fps_rational(12.5), (25, 2));
        assert_eq!(fps_rational(1.0), (1, 1));
        assert_eq!(fps_rational(0.0), (1, 1), "clamped, never zero");
    }
}
