use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::mask::MaskPolyline;
use lumit_core::model::{Composition, Document, EffectInstance, EffectNamespace, Layer};

use super::{audio_spectrum_levels, energy_line_path};
use crate::audio_tap::DocumentAudio;

#[derive(Clone, Copy)]
pub(super) struct Host<'a> {
    pub comp: &'a Composition,
    pub layer: &'a Layer,
    pub t_comp: f64,
}

impl Host<'_> {
    pub(super) fn context(&self, doc: &Arc<Document>) -> Arc<ExpressionContext> {
        Arc::new(ExpressionContext {
            document: doc.clone(),
            comp: Some(self.comp.id),
            layer: Some(self.layer.id),
            comp_time: self.t_comp,
            current_depth: 0,
            inputs: None,
        })
    }
}

pub(super) struct Reading<'a> {
    pub context: &'a Arc<ExpressionContext>,
    pub fps: f64,
    pub audio: &'a DocumentAudio<'a>,
}

fn rows(effects: &[EffectInstance]) -> impl Iterator<Item = (&EffectInstance, &str, bool)> {
    effects
        .iter()
        .filter(|e| e.enabled && e.effect.namespace == EffectNamespace::Builtin)
        .filter_map(|e| {
            let def = lumit_core::fx::catalogue::BUILTIN_DEFS.get(&e.effect.match_name)?;
            def.is_image_op().then_some((e, def))
        })
        .flat_map(|(e, def)| {
            def.schema()
                .mask_paths()
                .map(move |(param, self_default)| (e, param, self_default))
        })
}

pub(super) fn of_stack(
    doc: &Arc<Document>,
    comp: &Composition,
    effects: &[EffectInstance],
    layer: Option<&Layer>,
    lt: f64,
    t_comp: f64,
    audio: &DocumentAudio<'_>,
) -> Vec<MaskPolyline> {
    if rows(effects).next().is_none() {
        return Vec::new();
    }
    let host = layer.map(|layer| Host {
        comp,
        layer,
        t_comp,
    });
    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp.id),
        layer: layer.map(|l| l.id),
        comp_time: t_comp,
        current_depth: 0,
        inputs: None,
    });
    let reading = Reading {
        context: &context,
        fps: comp.frame_rate.fps(),
        audio,
    };
    paths(doc, effects, host, lt, &reading)
}

pub(super) fn paths(
    doc: &Arc<Document>,
    effects: &[EffectInstance],
    host: Option<Host<'_>>,
    lt: f64,
    reading: &Reading<'_>,
) -> Vec<MaskPolyline> {
    let layer = host.map(|h| h.layer);
    rows(effects)
        .map(
            |(e, param, self_default)| match e.effect.match_name.as_str() {
                "energy_line" => host.map_or_else(MaskPolyline::default, |host| {
                    energy_line_path::path(doc, e, param, self_default, host, lt)
                }),
                "audio_spectrum" => audio_spectrum_levels::at(e, param, layer, lt, reading),
                "turbiniu"
                    if param == "mask_2"
                        && lumit_core::mask::mask_index_for_path_param(
                            layer.map_or(&[][..], |l| &l.masks[..]),
                            e.mask_ref(param),
                            self_default,
                        )
                        .is_none() =>
                {
                    lumit_core::mask::effect_path_at(e, "mask_1", true, layer, lt)
                }
                _ => lumit_core::mask::effect_path_at(e, param, self_default, layer, lt),
            },
        )
        .collect()
}
