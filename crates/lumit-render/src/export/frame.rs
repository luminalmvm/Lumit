//! What every frame of one export shares, whoever writes the file: the
//! composition frames it covers, the comp's sound cut to them, and how a
//! finished picture becomes the bytes the file carries. The desktop's writer
//! (`run`) and the browser build's (`web`) both come through here, so the two
//! cannot make different files.

use lumit_audio::plan::MixPlan;
use lumit_core::model::{Composition, Document};
use lumit_core::pixels::{Channel, Resample};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::{
    frame_span, letterbox_resize_f32, pack_frame, pack_frame_f32, AlphaMode, AudioLayout, Channels,
    ColourTransform, Crop, ExportSpec,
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
        }
    }

    pub(super) fn leaves_alone(&self) -> bool {
        let straight = self.channels == Channels::RgbAlpha && self.alpha == AlphaMode::Straight;
        self.size == self.cropped && self.cropped == self.comp && self.colour.is_none() && !straight
    }

    pub(super) fn carries_alpha(&self) -> bool {
        self.channels == Channels::RgbAlpha
    }

    fn raster<C: Channel>(&self, px: Vec<C>) -> Vec<C> {
        let px = self.crop.apply(px, self.comp.0, self.comp.1, 4);
        if self.size == self.cropped {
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
        }
    }

    pub(super) fn frame<C: Channel>(&self, px: Vec<C>) -> Vec<u8> {
        pack_frame(
            &self.raster(px),
            self.channels,
            self.alpha,
            self.colour.as_ref(),
        )
    }

    /// The readback already owns packed eight-bit pixels. Opaque and
    /// premultiplied deliveries can hand that allocation straight to the writer.
    pub(super) fn frame8(&self, px: Vec<u8>) -> Vec<u8> {
        let mut px = self.raster(px);
        if self.colour.is_some()
            || (self.channels == Channels::RgbAlpha && self.alpha == AlphaMode::Straight)
        {
            return pack_frame(&px, self.channels, self.alpha, self.colour.as_ref());
        }
        if self.channels == Channels::Rgb {
            for pixel in px.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
        }
        px
    }

    /// The composite in floats, as the file's bytes. The resize runs on the
    /// floats, so a delivered EXR is filtered rather than point-sampled.
    pub(super) fn float(&self, px: Vec<f32>) -> Vec<u8> {
        let px = self.crop.apply(px, self.comp.0, self.comp.1, 4);
        let px = if self.size == self.cropped {
            px
        } else {
            letterbox_resize_f32(
                &px,
                self.cropped.0,
                self.cropped.1,
                self.size.0,
                self.size.1,
            )
        };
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
