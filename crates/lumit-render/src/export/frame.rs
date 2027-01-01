//! What every frame of one export shares, whoever writes the file: the
//! composition frames it covers, the comp's sound cut to them, and how a
//! finished picture becomes the bytes the file carries. The desktop's writer
//! (`run`) and the browser build's (`web`) both come through here, so the two
//! cannot make different files.

use lumit_audio::plan::MixPlan;
use lumit_core::model::{Composition, Document};
use lumit_core::pixels::{fit_contain, resize_into, Channel, Resample};
use lumit_media::encode::BitDepth;
use rayon::prelude::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::rate::Clock;
use super::{
    colour::{srgb_to_linear, Transfer},
    frame_span, pack_frame, pack_frame_f32, pack_whole, AlphaMode, AudioLayout, Channels,
    ColourTransform, Crop, ExportSpec, PACK_RUN,
};
use crate::mix::graph::{build_graph, GraphInfo};
use crate::mix::jobs::AudioJob;
use crate::mix::live::RackBakes;
use crate::mix::mixdown::audio_samples_through;
use crate::mix::render::{aim, MixRange};

pub(super) struct Span {
    pub fps: f64,
    pub out_fps: f64,
    pub first: usize,
    pub end: usize,
    pub total: usize,
    pub clock: Option<Clock>,
    pub picked: Vec<usize>,
}

impl Span {
    pub(super) fn of(comp: &Composition, spec: &ExportSpec) -> Self {
        let fps = comp.frame_rate.fps().max(1.0);
        let (first, end) = frame_span(comp, spec);
        // The output rate. At a rate other than the comp's every frame is drawn
        // at its own time, over the same wall-clock span.
        let out_fps = spec.fps.unwrap_or(fps).clamp(1.0, 1000.0);
        let out_fps = spec
            .format
            .caps()
            .max_fps
            .map_or(out_fps, |max| out_fps.min(f64::from(max)));
        let clock = Clock::of(comp, out_fps, first);
        let out_fps = clock.map_or(out_fps, |clock| clock.rate.fps());
        let span_seconds = (end - first) as f64 / fps;
        let total = ((span_seconds * out_fps).round() as usize).max(1);
        Self {
            fps,
            out_fps,
            first,
            end,
            total,
            clock,
            picked: Vec::new(),
        }
    }

    pub(super) fn only(mut self, picked: Vec<usize>) -> Self {
        self.total = picked.len();
        self.picked = picked;
        self
    }

    /// The comp frame under output frame `n`.
    pub(super) fn source(&self, n: usize) -> usize {
        self.shown(self.drawn(n))
    }

    fn under(&self, n: usize) -> usize {
        let src = match self.clock {
            Some(clock) => usize::try_from(clock.under(n as u64)).unwrap_or(self.first),
            None => self.first + n,
        };
        src.min(self.end.saturating_sub(1))
    }

    pub(super) fn drawn(&self, n: usize) -> usize {
        let n = self.picked.get(n).copied().unwrap_or(n);
        self.clock.map_or_else(|| self.under(n), |_| n)
    }

    pub(super) fn shown(&self, drawn: usize) -> usize {
        self.clock.map_or(drawn, |_| self.under(drawn))
    }

    pub(super) fn time(&self, n: usize, comp: &Composition) -> f64 {
        Clock::moment(self.clock, comp, self.drawn(n) as u64)
    }
}

pub(super) fn sound(
    spec: &ExportSpec,
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: &[AudioJob],
    span: &Span,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(f64),
) -> Result<Option<Sound>, String> {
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
        return Ok(None);
    }
    let rate = spec.audio_rate;
    let (mut plan, _) = desk(spec, doc, comp, jobs, cancel)?;
    if let Some(target) = spec.loudness {
        aim(
            &mut plan,
            rate,
            target.lufs,
            target.true_peak_db,
            cancel,
            on_progress,
        )
        .ok_or_else(|| crate::mix::graph::GraphError::Cancelled.to_string())?;
    }
    Ok(Some(range_sound(spec, span, plan, true)))
}

pub(super) fn carries_sound(spec: &ExportSpec) -> bool {
    let caps = spec.format.caps();
    caps.audio && (spec.include_audio || !caps.video)
}

pub(super) fn desk(
    spec: &ExportSpec,
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: &[AudioJob],
    cancel: &AtomicBool,
) -> Result<(MixPlan, GraphInfo), String> {
    let rate = spec.audio_rate;
    let pool = lumit_audio::stream::pool();
    build_graph(
        doc,
        comp,
        jobs.to_vec(),
        &|job| Some(pool.source(&job.sound, rate)),
        rate,
        comp.duration
            .0
            .to_f64()
            .max(frame_span(comp, spec).1 as f64 / comp.frame_rate.fps()),
        &mut RackBakes::default(),
        None,
        true,
        cancel,
        None,
    )
    .map_err(|error| error.to_string())
}

pub(super) struct Sound {
    mix: MixRange,
    layout: AudioLayout,
    mono: Vec<f32>,
}

impl Sound {
    pub(super) fn len(&self) -> usize {
        self.mix.len()
    }

    pub(super) fn through(
        &mut self,
        through: usize,
        cancel: &AtomicBool,
        mut put: impl FnMut(&[f32], usize) -> Result<(), String>,
    ) -> Result<(), String> {
        loop {
            let at = self.mix.sent();
            let Some(stereo) = self.mix.read(through, cancel).map_err(|e| e.to_string())? else {
                return Ok(());
            };
            let samples = match self.layout {
                AudioLayout::Stereo => stereo,
                AudioLayout::Mono => {
                    self.mono.clear();
                    self.mono.extend(lumit_audio::mix::mono_samples(stereo));
                    &self.mono
                }
            };
            put(samples, at)?;
        }
    }
}

pub(super) fn range_sound(spec: &ExportSpec, span: &Span, plan: MixPlan, limit: bool) -> Sound {
    let rate = spec.audio_rate;
    let first = audio_samples_through(span.first, span.fps, rate);
    let frames = audio_samples_through(span.total, span.out_fps, rate);
    Sound {
        mix: MixRange::new(Arc::new(plan), rate, limit, first, frames),
        layout: spec.audio_layout,
        mono: Vec::new(),
    }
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
    fill: bool,
    depth: BitDepth,
    resample: Resample,
    channels: Channels,
    alpha: AlphaMode,
    colour: Option<ColourTransform>,
    covered_in_light: bool,
}

impl Pack {
    pub(super) fn new(spec: &ExportSpec, comp: &Composition, size: (u32, u32)) -> Self {
        let crop = if spec.fill {
            spec.crop.filling((comp.width, comp.height), size)
        } else {
            spec.crop
        };
        Self {
            crop,
            comp: (comp.width, comp.height),
            cropped: crop.output_size(comp.width, comp.height),
            size,
            fill: spec.fill,
            depth: spec.depth,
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

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn leaves_alone(&self) -> bool {
        self.size == self.cropped
            && self.cropped == self.comp
            && self.colour.is_none()
            && !self.carries_alpha()
    }

    pub(super) fn carries_alpha(&self) -> bool {
        self.channels == Channels::RgbAlpha
    }

    pub(super) fn look(&self) -> (bool, BitDepth) {
        (self.carries_alpha(), self.depth)
    }

    fn sized<C: Channel>(&self, px: Vec<C>) -> Vec<C> {
        if self.size == self.cropped {
            return px;
        }
        let ((w, h), (to_w, to_h)) = (self.cropped, self.size);
        let at = if self.fill {
            (to_w, to_h, 0, 0)
        } else {
            fit_contain(w, h, to_w, to_h)
        };
        resize_into(&px, self.cropped, self.size, at, self.resample)
    }

    fn raster<C: Channel>(&self, px: Vec<C>) -> Vec<C> {
        let mut px = self.crop.apply(px, self.comp.0, self.comp.1, 4);
        if self.covered_in_light && self.carries_alpha() {
            cover_codes(&mut px);
        }
        self.sized(px)
    }

    pub(super) fn frame<C: Channel>(&self, px: Vec<C>) -> Vec<u8> {
        let px = self.raster(px);
        let straight = self.carries_alpha() && self.alpha == AlphaMode::Straight;
        if self.colour.is_none() && !straight {
            return pack_whole(px, !self.carries_alpha());
        }
        pack_frame(&px, self.channels, self.alpha, self.colour.as_ref())
    }

    /// The composite in floats, as the file's bytes. The resize runs on the
    /// floats, so a delivered EXR is filtered rather than point-sampled.
    pub(super) fn float(&self, px: Vec<f32>) -> Vec<u8> {
        let px = self.sized(self.crop.apply(px, self.comp.0, self.comp.1, 4));
        pack_frame_f32(&px, self.channels, self.alpha)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::tests::{solid_doc, spec};
    use super::super::{fps_rational, ExportFormat};
    use super::*;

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
