use std::sync::Arc;

use super::{read_paths, CompGraph, GraphNode, Projection, Repeat};
use crate::expression::ExpressionContext;
use crate::fx::drivers::ResolvedDrivers;
use crate::fx::effects::repeat::{
    Element, FOR_PATHS, FOR_POINTS, MODE_COPIES, POINTS_PORT, SHAPES_PORT,
};
use crate::fx::params::ParamId;
use crate::fx::registry::AudioTap;
use crate::model::EffectInstance;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Passes {
    pub count: u32,
    pub copies: bool,
    pub blend: u32,
    pub seed: u32,
    elements: Option<Vec<Element>>,
}

impl Passes {
    #[must_use]
    pub fn element(&self, k: u32) -> Element {
        self.elements
            .as_ref()
            .and_then(|e| e.get(k as usize).copied())
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy)]
pub struct PassCx<'a> {
    pub drivers: &'a ResolvedDrivers,
    pub projection: &'a Projection,
    pub markers: &'a crate::fx::markers::MarkerContext,
    pub context: &'a Arc<ExpressionContext>,
    pub audio: Option<&'a dyn AudioTap>,
    pub clone: (u32, u32),
    pub size: [f32; 2],
    pub t: f64,
}

impl CompGraph {
    #[must_use]
    pub fn passes(&self, r: &Repeat, end: &EffectInstance, cx: PassCx<'_>) -> Passes {
        let diag = (cx.size[0].powi(2) + cx.size[1].powi(2)).sqrt();
        let resolved = |e: &EffectInstance| {
            crate::fx::resolved::resolve_instance(
                e,
                cx.drivers,
                cx.t,
                diag,
                1.0,
                cx.markers,
                cx.context.clone(),
            )
        };
        let start = cx.projection.effects.iter().find(|e| e.id == r.start);
        let seed = start.map_or(0, |start| {
            let rows = resolved(start);
            let row = rows.iter().next();
            row.map(|op| op.params.int(ParamId::new("seed"), 0) as u32)
                .or_else(|| start.seed_at("seed", cx.t))
                .unwrap_or(0)
        });
        let rows = resolved(end);
        let p = rows.iter().next().map(|op| op.params);
        let choice = |id| p.map_or(0, |p| p.choice(ParamId::new(id), 0));
        let source = |port: &str| self.wire_into(r.start, port);
        let elements: Option<Vec<Element>> = match choice("for_each") {
            FOR_POINTS => {
                let stream = source(POINTS_PORT).and_then(|(from, _)| {
                    crate::fx::drivers::effect_stream_in(
                        &cx.projection.drivers,
                        *from,
                        cx.t,
                        cx.context.clone(),
                        cx.audio,
                        crate::fx::points::Projection::FLAT,
                        Some(&cx.projection.effects),
                        cx.clone,
                    )
                });
                Some(stream.map_or_else(Vec::new, |s| {
                    (0..s.len())
                        .map(|i| {
                            let c = s.colour.get(i).copied().unwrap_or([1.0; 4]);
                            let a = if c[3] > 0.0 { c[3] } else { 1.0 };
                            Element {
                                at: s.projected(i),
                                size: s.size.get(i).copied().unwrap_or(0.0),
                                rotation: s.rotation.get(i).copied().unwrap_or(0.0).to_degrees(),
                                colour: [c[0] / a, c[1] / a, c[2] / a, c[3]],
                            }
                        })
                        .collect()
                }))
            }
            FOR_PATHS => {
                let item = source(SHAPES_PORT).and_then(|(from, _)| match self.node(*from) {
                    Some(GraphNode::Read { item, .. }) => Some(*item),
                    _ => None,
                });
                Some(item.map_or_else(Vec::new, |item| {
                    read_paths(cx.context, item, cx.size, cx.t)
                        .into_iter()
                        .map(|[l, t, r, b]| Element {
                            at: [(l + r) * 0.5, (t + b) * 0.5],
                            size: (r - l).max(b - t),
                            ..Element::default()
                        })
                        .collect()
                }))
            }
            _ => None,
        };
        let times = p.map_or(0, |p| p.int(ParamId::new("times"), 4)).max(0) as u32;
        Passes {
            count: elements
                .as_ref()
                .map_or(times, |e| u32::try_from(e.len()).unwrap_or(u32::MAX)),
            copies: choice("mode") == MODE_COPIES,
            blend: choice("copies_blend"),
            seed,
            elements,
        }
    }
}
