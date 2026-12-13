use crate::draw::CompLayerDraw;
use lumit_core::expression::ExpressionContext;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::fx::{
    drivers::ResolvedDrivers, effects::transform::Transform, markers::MarkerContext,
};
use lumit_core::model::{Composition, Layer};
use lumit_core::sequence::effect_stack::is_intrinsic;
use lumit_gpu::composite::{concat_place, invert_place, place_matrix, MbSample};
use std::sync::Arc;
use uuid::Uuid;

type Matrix = [[f32; 4]; 4];

pub(crate) struct Placement {
    matrix: Matrix,
    opacity: f32,
}

pub(crate) fn take(
    layer: &mut Layer,
    comp: &Composition,
    (lt, frame_lt): (f64, f64),
    context: &Arc<ExpressionContext>,
    drivers: impl FnOnce(&Layer) -> ResolvedDrivers,
) -> Option<Placement> {
    if !layer.switches.fx || layer.is_adjustment() {
        return None;
    }
    let index = layer
        .effects
        .iter()
        .position(|e| e.enabled && is_intrinsic(e))?;
    let e = &layer.effects[index];
    if layer.graph.source_matte(e.id) || layer.graph.matte_from(e.id).is_some() {
        return None;
    }
    let resolved = lumit_core::fx::resolved::resolve_instance(
        e,
        &drivers(layer),
        if e.sample_temporally { lt } else { frame_lt },
        (comp.width as f32).hypot(comp.height as f32),
        1.0,
        &MarkerContext::for_layer(comp, layer),
        context.clone(),
    );
    let (anchor, position, scale, angle, skew, opacity, mix) =
        Transform::read(resolved.get(0)?.params).packed();
    if mix < 1.0 {
        return None;
    }
    let ([a, b, c, d], [x, y]) =
        lumit_core::fx::maths::transform_inverse(anchor, position, scale, angle, skew)?;
    let matrix = invert_place([
        [a, c, 0.0, 0.0],
        [b, d, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [x, y, 0.0, 1.0],
    ])?;
    layer.effects.remove(index);
    Some(Placement { matrix, opacity })
}

impl Placement {
    fn sample(&self, sample: &mut MbSample) {
        let own = place_matrix(
            sample.position,
            sample.anchor,
            sample.scale,
            sample.rotation_deg,
            sample.z,
            sample.rotation_x_deg,
            sample.rotation_y_deg,
        );
        let world = sample.pre.map_or(own, |p| concat_place(p, own));
        self.write(sample, world);
    }

    fn write(&self, sample: &mut MbSample, world: Matrix) {
        *sample = MbSample {
            position: (0.0, 0.0),
            anchor: (0.0, 0.0),
            scale: (100.0, 100.0),
            rotation_deg: 0.0,
            z: 0.0,
            rotation_x_deg: 0.0,
            rotation_y_deg: 0.0,
            pre: Some(concat_place(world, self.matrix)),
        };
    }

    pub(crate) fn apply(&self, draw: &mut CompLayerDraw) {
        let mut placed = MbSample {
            position: draw.position,
            anchor: draw.anchor,
            scale: draw.scale,
            rotation_deg: draw.rotation_deg,
            z: draw.z,
            rotation_x_deg: draw.rotation_x_deg,
            rotation_y_deg: draw.rotation_y_deg,
            pre: draw.pre,
        };
        self.sample(&mut placed);
        draw.pre = placed.pre;
        draw.position = placed.position;
        draw.anchor = placed.anchor;
        draw.scale = placed.scale;
        draw.rotation_deg = placed.rotation_deg;
        draw.z = placed.z;
        draw.rotation_x_deg = placed.rotation_x_deg;
        draw.rotation_y_deg = placed.rotation_y_deg;
        draw.opacity *= self.opacity;
        for sample in &mut draw.mb {
            self.sample(sample);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_layer_fx(
    layer: &lumit_core::model::Layer,
    drivers: &lumit_core::fx::drivers::ResolvedDrivers,
    effect_lt: f64,
    frame_lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &lumit_core::fx::markers::MarkerContext,
    context: Arc<ExpressionContext>,
) -> (Vec<Uuid>, lumit_core::fx::params::ResolvedStack) {
    let (mut ids, mut ops) = lumit_core::fx::resolved::resolve_stack_temporal_named(
        &layer.effects,
        drivers,
        effect_lt,
        frame_lt,
        diag_px,
        px_scale,
        markers,
        context.clone(),
    );
    if layer.styles.is_empty() {
        let still = ops.iter().all(|op| op.def.leaves_picture(op.params));
        return if still {
            Default::default()
        } else {
            (ids, ops)
        };
    }
    let outers = lumit_core::fx::styles::outer_prefix(&layer.styles);
    let (outer, interior) = layer.styles.split_at(outers);

    let walks = std::iter::once(interior).chain((0..outer.len()).rev().map(|i| &outer[i..=i]));
    for slice in walks {
        let (style_ids, style_ops) = lumit_core::fx::resolved::resolve_stack_temporal_named(
            slice,
            drivers,
            effect_lt,
            frame_lt,
            diag_px,
            px_scale,
            markers,
            context.clone(),
        );
        ids.extend(style_ids);
        ops.append(style_ops);
    }
    (ids, ops)
}
