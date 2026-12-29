//! Stabilise's rows, read the way the engine evaluates them, and the rows a
//! plan is made from.
//!
//! In plain terms: a row with keys is read at its time and a row with an
//! expression is run with the layer's own context, as every other effect's
//! rows are. The rows that shape the whole shot are read once per plan, never
//! once per analysed frame: Smoothness with keys hands its keys over, and an
//! expression on it is run once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use uuid::Uuid;

use super::analysis::{Analysis, Filed};
use super::frame::{Edges, Framing};
use super::motion::{mul, Mat3};
use super::path::{sigma_frames, Model};
use super::plan::{zoom, FrameMap, PlanRows, Smoothness};
use super::shown::shown;
use super::span::{held_on, in_pieces};
use crate::anim::{Animation, Property};
use crate::expression::ExpressionContext;
use crate::fx::effects::stabilise::{blend, dropped_in, EDGES_DEFAULT, EDGES_FILL, METHOD_DEFAULT};
use crate::model::{Composition, Document, EffectInstance, EffectValue, Layer};
use crate::retime::Interpolation;
use crate::time::CompTime;

#[must_use]
pub fn choice(inst: &EffectInstance, id: &str, fallback: u32) -> u32 {
    match inst.param(id) {
        Some(EffectValue::Choice(v)) => *v,
        _ => fallback,
    }
}

pub struct Reader<'a> {
    pub doc: &'a Arc<Document>,
    pub comp: &'a Composition,
    pub layer: &'a Layer,
    pub inst: &'a EffectInstance,
}

impl Reader<'_> {
    /// Row `id` at layer time `lt`: its keys read there, its expression run
    /// with the layer's context at that moment. `fallback` for a missing row.
    #[must_use]
    pub fn float(&self, id: &str, lt: f64, fallback: f64) -> f64 {
        let Some(EffectValue::Float(p)) = self.inst.param(id) else {
            return fallback;
        };
        match p.animation {
            Animation::Expression(_) => {
                let context = ExpressionContext {
                    document: Arc::clone(self.doc),
                    comp: Some(self.comp.id),
                    layer: Some(self.layer.id),
                    comp_time: lt + self.layer.start_offset.0.to_f64(),
                    current_depth: 0,
                    inputs: None,
                };
                p.value_at_with_context(lt, Arc::new(context))
            }
            _ => p.value_at(lt),
        }
    }

    #[must_use]
    pub fn comp_fps(&self) -> f64 {
        self.comp.drawn_rate().fps().max(1.0)
    }

    /// The Amount at layer time `lt`, as a share.
    #[must_use]
    pub fn amount(&self, lt: f64) -> f64 {
        (self.float("amount", lt, 100.0) / 100.0).clamp(0.0, 1.0)
    }

    /// The Extra scale at layer time `lt`, as a factor, held to the row's hard
    /// range: an imported project can carry more.
    #[must_use]
    pub fn extra_scale(&self, lt: f64) -> f64 {
        (self.float("extra_scale", lt, 100.0) / 100.0).clamp(0.01, 10.0)
    }

    /// The map a frame is drawn with at layer time `lt`, from the plan's
    /// `fm` in a `size` frame: the Extra scale on it, then the Amount. The one
    /// expression taking the shake out, putting it back, placing the points
    /// and baking keys all read.
    #[must_use]
    pub fn drawn(&self, lt: f64, fm: &FrameMap, size: [f64; 2]) -> Mat3 {
        let map = mul(&fm.map, &zoom(size, self.extra_scale(lt)));
        blend(&map, self.amount(lt))
    }

    /// The rows a plan is made from for the analysis `filed`, its source
    /// playing at `rate`. Each is held to its hard range.
    #[must_use]
    pub fn plan_rows(&self, filed: &Filed, rate: f64) -> PlanRows {
        let a = &filed.analysis;
        let inst = self.inst;
        let model = match choice(inst, "method", METHOD_DEFAULT) {
            0 => Model::Position,
            1 => Model::Similarity,
            _ => Model::Perspective,
        };
        let shown = shown_span(self.layer, self.comp_fps(), rate, a, inst.id);
        let lock = held_on(self).map(|(at, src)| {
            let frame = crate::pixels::nearest_frame(src, rate) as i64;
            if at == 0.0 && in_pieces(inst) {
                frame.clamp(a.first + shown.0 as i64, a.first + shown.1 as i64)
            } else {
                frame
            }
        });
        let edges = match choice(inst, "edges", EDGES_DEFAULT) {
            0 => Edges::Show,
            1 => Edges::Crop,
            EDGES_FILL => Edges::Fill,
            _ => Edges::CropAndScale,
        };
        let pct = |id: &str, fallback: f64| self.float(id, 0.0, fallback) / 100.0;
        PlanRows {
            model,
            lock,
            smoothing: self.smoothing(a, rate),
            keep_scale: inst.bool_of("keep_scale").unwrap_or(false),
            framing: Framing {
                edges,
                max_scale: pct("max_scale", 150.0).clamp(1.0, 10.0),
                margin: pct("margin", 0.0).clamp(0.0, 0.45),
                smooth_more: pct("steady_crop", 100.0).clamp(0.0, 1.0),
                fps: rate,
            },
            shown,
            dropped: dropped_in(inst, filed),
        }
    }

    /// Smoothness: its keys handed over whole, so a plan expands them once,
    /// and a still number or an expression read once.
    fn smoothing(&self, a: &Analysis, rate: f64) -> Smoothness {
        if let Some(EffectValue::Float(p)) = self.inst.param("smoothness") {
            if p.is_animated() {
                return Smoothness::Keyed {
                    curve: p.animation.clone(),
                    rate,
                    times: self.shown_times(a, rate),
                };
            }
        }
        let pct = self.float("smoothness", 0.0, 50.0).clamp(0.0, 300.0);
        Smoothness::Even(sigma_frames(pct, rate))
    }

    fn shown_times(&self, a: &Analysis, rate: f64) -> Vec<f64> {
        let layer = self.layer;
        let start = layer.source_time_at(0.0);
        let mut times: Vec<f64> = (0..i64::from(a.frames))
            .map(|i| (a.first + i) as f64 / rate - start)
            .collect();
        if layer.retime.is_none() {
            return times;
        }
        let fps = self.comp_fps();
        let first_frame = (layer.in_point.0.to_f64() * fps - 1e-9).ceil() as i64;
        let last_frame = (layer.out_point.0.to_f64() * fps - 1e-9).ceil() as i64;
        let under = [
            first_frame as u64,
            last_frame as u64,
            a.first as u64,
            u64::from(a.frames),
            fps.to_bits(),
            rate.to_bits(),
        ];
        let walked = TIMES.read(self.inst.id, layer, under, || {
            let mut seen = vec![false; times.len()];
            for n in first_frame..last_frame {
                let lt = crate::time::layer_time(n as f64 / fps, layer.start_offset.0);
                let shown = crate::pixels::nearest_frame(layer.source_time_at(lt), rate);
                let i = usize::try_from(shown as i64 - a.first).ok();
                if let Some(i) = i.filter(|&i| i < times.len() && !seen[i]) {
                    seen[i] = true;
                    times[i] = lt;
                }
            }
            Arc::new(std::mem::take(&mut times))
        });
        walked.to_vec()
    }
}

/// The first and last analysed frames `layer` shows between its In and Out
/// points in a comp at `comp_fps`, its source playing at `rate`. Without a
/// Retime the source runs one way, so the two ends settle it; with one, every
/// comp frame is read, since a Retime can run out and back. That walk is kept
/// per instance until the layer's timing changes.
fn shown_span(
    layer: &Layer,
    comp_fps: f64,
    rate: f64,
    a: &Analysis,
    effect: Uuid,
) -> (usize, usize) {
    let last = (a.frames as usize).saturating_sub(1);
    let first_frame = (layer.in_point.0.to_f64() * comp_fps - 1e-9).ceil() as i64;
    let last_frame =
        ((layer.out_point.0.to_f64() * comp_fps - 1e-9).ceil() as i64 - 1).max(first_frame);
    let at = |n: i64| {
        let lt = crate::time::layer_time(n as f64 / comp_fps, layer.start_offset.0);
        shown(layer, comp_fps, lt, rate, a).map(|s| {
            let b = s.blend.map_or(s.at, |(b, _)| b);
            (s.at.min(b), s.at.max(b))
        })
    };
    let join = |acc: Option<(usize, usize)>, s: Option<(usize, usize)>| match (acc, s) {
        (Some(x), Some(y)) => Some((x.0.min(y.0), x.1.max(y.1))),
        (x, y) => x.or(y),
    };
    let span = if layer.retime.is_none() {
        join(at(first_frame), at(last_frame))
    } else {
        let under = [
            first_frame as u64,
            last_frame as u64,
            a.first as u64,
            u64::from(a.frames),
            comp_fps.to_bits(),
            rate.to_bits(),
        ];
        Some(SPANS.read(effect, layer, under, || {
            let walked = (first_frame..=last_frame).fold(None, |acc, n| join(acc, at(n)));
            walked.unwrap_or((0, last))
        }))
    };
    span.map_or((0, last), |(x, y)| (x.min(last), y.min(last)))
}

/// Answers read off every frame a layer shows, by instance, each kept until
/// the timing it was read under changes. Dropped with the project.
pub(crate) struct Walks<T>(OnceLock<Mutex<HashMap<Uuid, (Under, T)>>>);

struct Under {
    retime: Option<Property>,
    interpolation: Interpolation,
    start: CompTime,
    numbers: [u64; 6],
}

static SPANS: Walks<(usize, usize)> = Walks::new();
static TIMES: Walks<Arc<Vec<f64>>> = Walks::new();
pub(crate) static SHOWN: Walks<(f64, f64)> = Walks::new();

impl<T: Clone> Walks<T> {
    pub(crate) const fn new() -> Self {
        Self(OnceLock::new())
    }

    pub(crate) fn read(
        &self,
        effect: Uuid,
        layer: &Layer,
        numbers: [u64; 6],
        walk: impl FnOnce() -> T,
    ) -> T {
        let kept = self.0.get_or_init(Default::default);
        let found = kept.lock().ok().and_then(|m| {
            let (under, found) = m.get(&effect)?;
            let same = under.numbers == numbers
                && under.start == layer.start_offset
                && under.interpolation == layer.interpolation
                && under.retime == layer.retime;
            same.then(|| found.clone())
        });
        found.unwrap_or_else(|| {
            let found = walk();
            let under = Under {
                retime: layer.retime.clone(),
                interpolation: layer.interpolation.clone(),
                start: layer.start_offset,
                numbers,
            };
            if let Ok(mut m) = kept.lock() {
                m.insert(effect, (under, found.clone()));
            }
            found
        })
    }

    fn retain(&self, keep: &impl Fn(&Uuid) -> bool) {
        if let Some(Ok(mut m)) = self.0.get().map(Mutex::lock) {
            m.retain(|id, _| keep(id));
        }
    }
}

pub fn retain(keep: impl Fn(&Uuid) -> bool) {
    SPANS.retain(&keep);
    TIMES.retain(&keep);
    SHOWN.retain(&keep);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::model::{LayerKind, TransformGroup};
    use crate::stabilise::analysis::Step;
    use crate::time::Rational;

    #[test]
    fn the_span_is_read_again_when_only_the_frames_between_change() {
        let mut layer = crate::edits::base_layer(
            "clip".into(),
            LayerKind::Footage { item: Uuid::nil() },
            Rational::new(1, 1).unwrap(),
            TransformGroup::default(),
        );
        layer.retime = Some(Property::fixed(2.5 / 30.0));
        let a = Analysis {
            fps: 30.0,
            rate_scale: 1.0,
            width: 64,
            height: 36,
            scale: 1.0,
            first: 0,
            frames: 6,
            asked: 6,
            steps: vec![Step::STILL; 5],
            runs: Vec::new(),
            readout: [0.0; 2],
        };
        let effect = Uuid::now_v7();
        assert_eq!(shown_span(&layer, 24.0, 30.0, &a, effect), (3, 3));
        layer.interpolation = Interpolation::Blend;
        assert_eq!(shown_span(&layer, 24.0, 30.0, &a, effect), (2, 3));
        retain(|id| *id != effect);
    }
}
