use lumit_core::expression::ExpressionContext;
use lumit_core::fx::drivers::ResolvedDrivers;
use lumit_core::fx::markers::MarkerContext;
use lumit_core::fx::params::{ResolvedStack, Unit};
use lumit_core::fx::resolved::{resolve_effects_temporal_named, resolve_stack_temporal_named};
use lumit_core::fx::styles::{outer_prefix, style_index};
use lumit_core::group::LayerGroup;
use lumit_core::model::{Composition, EffectInstance, Layer};
use std::sync::Arc;
use uuid::Uuid;

type Stack = (Vec<Uuid>, ResolvedStack);

pub(super) struct GroupFx<'a> {
    pub group: &'a LayerGroup,
    effects: Stack,
    styles: Stack,
    native_raster: bool,
}

impl<'a> GroupFx<'a> {
    pub fn new(
        group: &'a LayerGroup,
        comp: &Composition,
        t: f64,
        frame_t: f64,
        context: Arc<ExpressionContext>,
    ) -> Self {
        let diag = ((comp.width as f32).powi(2) + (comp.height as f32).powi(2)).sqrt();
        let markers = MarkerContext::for_comp(comp);
        let resolve = |effects: &mut dyn Iterator<Item = &EffectInstance>| {
            resolve_effects_temporal_named(
                effects,
                ResolvedDrivers::NONE,
                t,
                frame_t,
                diag,
                1.0,
                &markers,
                context.clone(),
            )
        };
        let effects = resolve(
            &mut group
                .effects
                .iter()
                .filter(|effect| style_index(&effect.effect.match_name).is_none()),
        );
        let mut ordered: Vec<_> = group
            .effects
            .iter()
            .filter_map(|effect| {
                let index = style_index(&effect.effect.match_name)?;
                let order = match index {
                    0 => usize::MAX,
                    1 => usize::MAX - 1,
                    _ => index,
                };
                Some((order, effect))
            })
            .collect();
        ordered.sort_by_key(|&(order, _)| order);
        let styles = resolve(&mut ordered.into_iter().map(|(_, style)| style));
        let native_raster = !styles.1.is_empty()
            || effects.1.iter().any(|op| {
                op.def
                    .schema()
                    .params
                    .iter()
                    .any(|param| param.unit == Unit::Px)
            });
        Self {
            group,
            effects,
            styles,
            native_raster,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.effects.1.is_empty() && self.styles.1.is_empty()
    }

    pub fn needs_native_raster(&self) -> bool {
        self.native_raster
    }

    pub fn append_effects(&self, dst: &mut Stack, scale: f32) {
        append(dst, &self.effects, scale);
    }

    pub fn append_styles(&self, dst: &mut Stack, scale: f32) {
        append(dst, &self.styles, scale);
    }

    pub fn into_stack(self) -> Stack {
        let (mut ids, mut ops) = self.effects;
        ids.extend(self.styles.0);
        ops.append(self.styles.1);
        (ids, ops)
    }
}

fn append(dst: &mut Stack, src: &Stack, scale: f32) {
    if src.1.is_empty() {
        return;
    }
    let mut ops = src.1.clone();
    if scale != 1.0 {
        ops.rescale_spatial(scale);
    }
    dst.0.extend_from_slice(&src.0);
    dst.1.append(ops);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_layer_fx(
    layer: &Layer,
    drivers: &ResolvedDrivers,
    effect_lt: f64,
    frame_lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &MarkerContext,
    context: Arc<ExpressionContext>,
    shared: &[&GroupFx<'_>],
) -> Stack {
    let own = if layer.switches.fx {
        (&layer.effects[..], &layer.styles[..])
    } else {
        (&[][..], &[][..])
    };
    resolve_fx(
        own, drivers, effect_lt, frame_lt, diag_px, px_scale, markers, context, shared,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_fx(
    (effects, styles): (&[EffectInstance], &[EffectInstance]),
    drivers: &ResolvedDrivers,
    effect_lt: f64,
    frame_lt: f64,
    diag_px: f32,
    px_scale: f32,
    markers: &MarkerContext,
    context: Arc<ExpressionContext>,
    shared: &[&GroupFx<'_>],
) -> Stack {
    let mut out = if effects.is_empty() {
        Stack::default()
    } else {
        resolve_stack_temporal_named(
            effects,
            drivers,
            effect_lt,
            frame_lt,
            diag_px,
            px_scale,
            markers,
            context.clone(),
        )
    };
    for group in shared {
        group.append_effects(&mut out, px_scale);
    }
    if !styles.is_empty() {
        let (outer, interior) = styles.split_at(outer_prefix(styles));
        let styles = std::iter::once(interior).chain((0..outer.len()).rev().map(|i| &outer[i..=i]));
        for slice in styles {
            let (ids, ops) = resolve_stack_temporal_named(
                slice,
                drivers,
                effect_lt,
                frame_lt,
                diag_px,
                px_scale,
                markers,
                context.clone(),
            );
            out.0.extend(ids);
            out.1.append(ops);
        }
    }
    for group in shared {
        group.append_styles(&mut out, px_scale);
    }
    if out.1.iter().all(|op| op.def.leaves_picture(op.params)) {
        Stack::default()
    } else {
        out
    }
}
