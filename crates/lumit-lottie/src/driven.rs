use std::borrow::Cow;
use std::sync::Arc;

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::expression::{content, ExpressionContext};
use lumit_core::model::{Composition, Document, Layer};
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::check::Report;
use crate::fit::{self, tolerance};
use crate::walk::Out;

pub(crate) struct Driven<'a> {
    pub comp: Cow<'a, Composition>,
    layers: Vec<Uuid>,
}

impl<'a> Driven<'a> {
    pub fn keyed(doc: &Arc<Document>, comp: &'a Composition, mut times: Vec<f64>) -> Self {
        times.retain(|t| t.is_finite());
        times.sort_by(f64::total_cmp);
        times.dedup();
        let keyed: Vec<(usize, Layer)> = comp
            .layers
            .iter()
            .enumerate()
            .filter_map(|(i, layer)| {
                let read = |p: &Property| keys(doc, comp, layer, &times, p);
                Some((i, content::keyed(layer, &read)?))
            })
            .collect();
        let layers = keyed.iter().map(|(_, l)| l.id).collect();
        let mut comp = Cow::Borrowed(comp);
        for (i, layer) in keyed {
            if let Some(held) = comp.to_mut().layers.get_mut(i) {
                *held = layer;
            }
        }
        Self { comp, layers }
    }

    pub fn report(&self, plan: &[Out], report: &mut Report) {
        for out in plan.iter().filter(|o| self.layers.contains(&o.layer.id)) {
            report.changed(
                &out.place,
                "expression_baked",
                "Expressions are baked into keys".into(),
                Vec::new(),
            );
        }
    }
}

fn keys(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    times: &[f64],
    p: &Property,
) -> Property {
    let offset = layer.start_offset.0.to_f64();
    let samples: Vec<(f64, Vec<f64>)> = times
        .iter()
        .map(|t| {
            let context = ExpressionContext {
                document: Arc::clone(doc),
                comp: Some(comp.id),
                layer: Some(layer.id),
                comp_time: *t,
                current_depth: 0,
                inputs: None,
            };
            let lt = t - offset;
            (lt, vec![p.value_at_with_context(lt, Arc::new(context))])
        })
        .collect();
    let values = || samples.iter().filter_map(|(_, v)| v.first().copied());
    let span = values().fold(f64::MIN, f64::max) - values().fold(f64::MAX, f64::min);
    let tol = (span * 1e-3).clamp(1e-9, tolerance::PIXELS);
    let track = fit::linear(&samples, &[tol]);
    let mut keys: Vec<Keyframe> = Vec::with_capacity(track.keys.len());
    for k in &track.keys {
        let (Ok(time), Some(value)) = (
            Rational::from_f64_on_grid(k.seconds, Rational::FLICK_DEN),
            k.value.first().copied(),
        ) else {
            continue;
        };
        if keys.last().is_some_and(|last| last.time >= time) {
            continue;
        }
        keys.push(Keyframe {
            time,
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        });
    }
    let first = keys.first().map_or(0.0, |k| k.value);
    let mut out = Property::fixed(first);
    if keys.len() > 1 {
        out.animation = Animation::Keyframed(keys);
    }
    out
}
