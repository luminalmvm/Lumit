use std::borrow::Cow;
use std::sync::Arc;

use crate::expression::ExpressionContext;
use crate::fx::drivers::ResolvedDrivers;
use crate::fx::markers::MarkerContext;
use crate::fx::phys::panel::PanelForce;
use crate::fx::schema::{EnabledCond, EnabledWhen};
use crate::fx::{registry::EffectDef, registry::EffectMetadata, schema::EffectSchema};
use crate::model::{Composition, Document, EffectInstance, Layer, LayerKind};
use lumit_fx_macros::Effect;

const VORTEX: u32 = 2;
const TURBULENCE: u32 = 3;
const WIND: u32 = 4;

const fn when(param: &'static str, kind: u32) -> EnabledWhen {
    EnabledWhen {
        param,
        on: "kind",
        cond: EnabledCond::ChoiceIs(kind),
    }
}

pub const FORCE_ENABLED_WHEN: &[EnabledWhen] = &[
    when("centre", VORTEX),
    when("draw_in", VORTEX),
    when("rise", VORTEX),
    when("swirl_size", TURBULENCE),
    when("fan", WIND),
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "force",
    label = "Force",
    version = 1,
    category = Generate,
    cost = Trivial,
    roi = Exact,
    matte = false,
    enabled_when = FORCE_ENABLED_WHEN,
)]
pub struct Force {
    #[choice(
        label = "Type",
        options = [
            "Pull",
            "Push",
            "Vortex",
            "Turbulence",
            "Wind",
            "Slow",
            "Kill",
            "Smoke ring",
            "Funnel"
        ],
        default = 0
    )]
    pub kind: u32,

    #[slider(
        label = "Strength",
        min = 0.0,
        max = 6000.0,
        default = 3000.0,
        hard_min = 0.0,
        hard_max = 10_000_000.0,
        unit = Px
    )]
    pub strength: f32,

    #[slider(
        label = "Radius",
        min = 1.0,
        max = 2000.0,
        default = 300.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub radius: f32,

    #[slider(
        label = "Length",
        min = 0.0,
        max = 3000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub length: f32,

    #[slider(
        label = "Softness",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub falloff: f32,

    #[slider(
        label = "Grip",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub hold: f32,

    #[slider(
        label = "Roughness",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub jitter: f32,

    #[slider(
        label = "Calm centre",
        min = 5.0,
        max = 100.0,
        default = 30.0,
        hard_min = 2.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub centre: f32,

    #[slider(
        label = "Draw in",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -300.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub draw_in: f32,

    #[slider(
        label = "Rise",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -300.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub rise: f32,

    #[slider(
        label = "Swirl size",
        min = 5.0,
        max = 100.0,
        default = 33.333_332,
        hard_min = 2.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub swirl_size: f32,

    #[slider(
        label = "Wind spread",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -300.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub fan: f32,
}

fn degrees(v: f64) -> f32 {
    v.to_degrees() as f32
}

impl Force {
    #[must_use]
    pub fn panel_force(&self, px_scale: f32, at: [f32; 3], up: [f32; 3]) -> PanelForce {
        let k = if px_scale > 0.0 { 1.0 / px_scale } else { 1.0 };
        let [x, y, z] = up.map(f64::from);
        let len = (x * x + y * y + z * z).sqrt();
        let (direction, tilt) = if len > 0.0 {
            (
                degrees(x.atan2(-y)),
                degrees((-z / len).clamp(-1.0, 1.0).asin()),
            )
        } else {
            (0.0, 0.0)
        };
        PanelForce {
            kind: self.kind.min(8) + 1,
            offset: at,
            direction,
            tilt,
            strength: self.strength * k,
            radius: self.radius * k,
            length: self.length * k,
            falloff: self.falloff,
            hold: self.hold,
            jitter: self.jitter,
            draw_in: self.draw_in,
            rise: self.rise,
            fan: self.fan,
            swirl_size: self.swirl_size,
            core: self.centre,
        }
    }
}

pub struct ForceDef;

impl EffectDef for ForceDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Force as EffectMetadata>::SCHEMA
    }

    fn is_image_op(&self) -> bool {
        false
    }

    fn hides_disabled_rows(&self, _inst: &EffectInstance) -> bool {
        true
    }
}

fn is_force(e: &EffectInstance) -> bool {
    e.enabled && e.effect.match_name == "force"
}

fn carriers(comp: &Composition) -> impl Iterator<Item = (Cow<'_, Layer>, Vec<EffectInstance>)> {
    comp.layers.iter().flat_map(|l| {
        let own = l.effects.iter().filter(|e| is_force(e)).cloned().collect();
        let clips = match &l.kind {
            LayerKind::Sequence { clips } => clips.as_slice(),
            _ => &[],
        };
        let pushing = clips.iter().filter(|c| c.effects.iter().any(is_force));
        let worn = pushing.filter_map(move |clip| {
            let mut layer = crate::planes::sources::on_own_clock(l, clip)?;
            layer.effects.truncate(clip.effects.len());
            let forces = std::mem::take(&mut layer.effects);
            Some((
                Cow::Owned(layer),
                forces.into_iter().filter(is_force).collect(),
            ))
        });
        std::iter::once((Cow::Borrowed(l), own))
            .chain(worn)
            .filter(|(_, forces): &(_, Vec<_>)| !forces.is_empty())
    })
}

#[must_use]
pub fn placed(doc: &Arc<Document>, comp: &Composition, owner: &Layer, t: f64) -> Vec<PanelForce> {
    let context = ExpressionContext {
        document: Arc::clone(doc),
        comp: Some(comp.id),
        layer: Some(owner.id),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    };
    let at = crate::expression::space::clock(comp, Some(owner.id), t);
    let read = crate::expression::space::reader(&context, comp.id, &at);
    let world = |l: &Layer| crate::expression::space::space(&context, comp, l, &at, &read).world;
    let Some(back) = world(owner).invert() else {
        return Vec::new();
    };
    let diag = f64::from(comp.width).hypot(f64::from(comp.height)) as f32;
    let mut out = Vec::new();
    for (layer, forces) in carriers(comp) {
        let layer = layer.as_ref();
        let shown = at(layer);
        let (from, to) = (layer.in_point.0.to_f64(), layer.out_point.0.to_f64());
        if !layer.switches.visible || !(from..to).contains(&shown) {
            continue;
        }
        let to_owner = world(layer).within(&back);
        let tr = &layer.transform;
        let anchor = (
            read(layer, &tr.anchor_x),
            read(layer, &tr.anchor_y),
            read(layer, &tr.anchor_z),
        );
        let (x, y, z) = to_owner.point(anchor);
        let (ux, uy, uz) = to_owner.vector((0.0, -1.0, 0.0));
        let lt = crate::time::layer_time(shown, layer.start_offset.0);
        let own = Arc::new(ExpressionContext {
            layer: Some(layer.id),
            comp_time: shown,
            ..context.clone()
        });
        for e in &forces {
            let stack = crate::fx::resolved::resolve_instance(
                e,
                ResolvedDrivers::NONE,
                lt,
                diag,
                1.0,
                &MarkerContext::NONE,
                Arc::clone(&own),
            );
            if let Some(op) = stack.get(0) {
                let at = [x as f32, y as f32, z as f32];
                let up = [ux as f32, uy as f32, uz as f32];
                out.push(Force::read(op.params).panel_force(1.0, at, up));
            }
        }
    }
    out
}

#[must_use]
pub fn feed(
    comp: &Composition,
    owner: &Layer,
    inst: &EffectInstance,
    h: &mut blake3::Hasher,
) -> bool {
    if inst.effect.match_name != "particulate" {
        return false;
    }
    let mut expressed = false;
    for (l, forces) in carriers(comp) {
        let l = l.as_ref();
        crate::feed_json::feed_json(h, &forces);
        crate::feed_json::feed_json(h, &(&l.in_point, &l.out_point));
        expressed |= crate::fx::points::stepped::sim::feed_place(comp, owner, l, h);
        expressed |= crate::expression::content::expressed(&forces);
        if matches!(l.kind, LayerKind::Shape { .. }) && crate::expression::content::moves(&l.kind) {
            crate::feed_json::feed_json(h, &l.kind);
            expressed |= crate::expression::content::expressed(&l.kind);
        }
    }
    expressed
}
