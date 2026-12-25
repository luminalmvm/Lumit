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
    clip: &lumit_core::sequence::Clip,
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
    let resolved_drivers = drivers(layer);
    let read = |e: &lumit_core::model::EffectInstance| -> Option<Placement> {
        if layer.graph.source_matte(e.id) || layer.graph.matte_from(e.id).is_some() {
            return None;
        }
        let resolved = lumit_core::fx::resolved::resolve_instance(
            e,
            &resolved_drivers,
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
        let (sx, sy) = if is_intrinsic(e) {
            clip.sizing_factors()
        } else {
            (1., 1.)
        };
        let scale = [scale[0] * sx as f32, scale[1] * sy as f32];
        if scale.contains(&0.) {
            return Some(Placement {
                matrix: place_matrix((0., 0.), (0., 0.), (100., 100.), 0., 0., 0., 0.),
                opacity: 0.,
            });
        }
        let ([a, b, c, d], [x, y]) =
            lumit_core::fx::maths::transform_inverse(anchor, position, scale, angle, skew)?;
        let matrix = invert_place([
            [a, c, 0.0, 0.0],
            [b, d, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [x, y, 0.0, 1.0],
        ])?;
        Some(Placement { matrix, opacity })
    };
    let mut placed = read(&layer.effects[index])?;
    let mut end = layer.effects.len();
    if layer.graph.edges.is_empty() && layer.styles.is_empty() {
        while end > index + 1 {
            let fx = &layer.effects[end - 1];
            if !fx.enabled || fx.effect.match_name != "transform" {
                break;
            }
            let Some(before) = read(fx) else { break };
            placed.matrix = concat_place(placed.matrix, before.matrix);
            placed.opacity *= before.opacity;
            end -= 1;
        }
    }
    layer.effects.truncate(end);
    layer.effects.remove(index);
    Some(placed)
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

pub(super) struct Picture {
    pub layer: Option<Layer>,
    pub inner: Option<Layer>,
    pub placement: Option<Placement>,
}

pub(super) fn prepare(
    doc: &lumit_core::model::Document,
    comp: &Composition,
    layer: &Layer,
    shown: Option<lumit_core::sequence::Shown<'_>>,
    (lt, frame_lt): (f64, f64),
    context: &Arc<ExpressionContext>,
    drivers: impl FnOnce(&Layer) -> ResolvedDrivers,
) -> Picture {
    use lumit_core::sequence::Shown;
    let mut worn = match shown {
        Some(view) => lumit_core::grade::groups::worn_for_picture(doc, layer, view, lt),
        None => lumit_core::grade::groups::worn_at(doc, layer, lt),
    };
    let mut placement = None;
    let mut inner = None;
    if let (Some(Shown::One { clip, .. }), Some(w)) = (shown, worn.as_mut()) {
        let canvas = !layer.masks.is_empty()
            || !layer.styles.is_empty()
            || layer.switches.fx && layer.effects.iter().any(|fx| fx.enabled);
        if canvas
            && !w.is_adjustment()
            && !super::backdrop_fx(w)
            && (clip.placement.is_some() || !clip.masks.is_empty() && !layer.masks.is_empty())
        {
            let mut source = w.clone();
            source.masks = source.masks.split_off(layer.masks.len());
            source.styles.clear();
            source.effects =
                lumit_core::sequence::transition::stack_of(doc, layer, clip).into_owned();
            lumit_core::sequence::transition::edge::append(&mut source.effects,clip,lt);
            placement = take(clip, &mut source, comp, (lt, frame_lt), context, drivers);
            let mut outer = layer.clone();
            outer.effects =
                lumit_core::grade::groups::expanded(doc, &layer.effects, layer.start_offset.0);
            outer.blend = w.blend;
            outer.paint.clone_from(&w.paint);
            outer.masks.clear();
            *w = outer;
            inner = Some(source);
        } else {
            placement = take(clip, w, comp, (lt, frame_lt), context, drivers);
        }
    }
    Picture {
        layer: worn,
        inner,
        placement,
    }
}

impl Picture {
    pub(super) fn compose(
        &self,
        source: crate::overlap::Picture,
        comp: &Composition,
        lt: f64,
        prepare: impl FnOnce(&Layer, &mut CompLayerDraw),
    ) -> crate::overlap::Picture {
        let Some(layer) = &self.inner else {
            return source;
        };
        let size = source.1;
        let mut draw = crate::overlap::part(layer, source, size);
        if !layer.masks.is_empty() {
            draw.mask_cov = Some(super::kept_raster::coverage(
                &layer.masks,
                size.0 as u32,
                size.1 as u32,
                lt,
            ));
        }
        if let Some(p) = &self.placement {
            p.apply(&mut draw);
        }
        prepare(layer, &mut draw);
        crate::overlap::mix(vec![draw], (comp.width as f32, comp.height as f32), lt)
    }
}
