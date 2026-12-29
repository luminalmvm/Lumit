use std::sync::Arc;

use flutter_rust_bridge::frb;
use lumit_core::anim::{Animation, Property};
use lumit_core::expression::{ExpressionContext, Row};
use lumit_core::model::{Document, EffectValue};
use lumit_core::oklab;
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::api::{
    effect::{
        document_for, sample_scalar_with_context, BridgeColour, BridgeRational, BridgeScalar,
    },
    layer::LayerReference,
    BridgeError,
};

fn mixing_of(doc: &Document, layer: &LayerReference, effect: Uuid, param: &str) -> Option<u32> {
    let comp = doc.comp(layer.comp_id)?;
    let owner = comp.layers.iter().find(|l| l.id == layer.layer_id)?;
    let instance = lumit_core::model_material::instance(owner, effect)?;
    match instance.param(param)? {
        EffectValue::Colour(c) => oklab::keyed_mixing(c),
        _ => None,
    }
}

#[frb(sync)]
pub fn sample_colour_with_context(
    colour: BridgeColour,
    time: BridgeRational,
    layer: LayerReference,
    effect: Uuid,
    param: String,
) -> Vec<f64> {
    let context = document_for(&layer).map(|document| {
        Arc::new(ExpressionContext {
            document,
            comp: Some(layer.comp_id),
            layer: Some(layer.layer_id),
            comp_time: Rational::new(time.num, time.den)
                .unwrap_or(Rational::ZERO)
                .to_f64(),
            current_depth: 0,
            inputs: None,
        })
    });
    let channels = [colour.r, colour.g, colour.b, colour.a];
    let keys = channels.each_ref().map(|scalar| {
        let mut p = Property::zero();
        p.animation = scalar
            .animation_at(Rational::ZERO)
            .unwrap_or(Animation::Static(0.0));
        p
    });
    let mut values: Vec<f64> = channels
        .into_iter()
        .enumerate()
        .map(|(channel, scalar)| match (scalar, &context) {
            (BridgeScalar::Expression(text, language, _), Some(context)) => {
                lumit_core::expression::within_steps(
                    lumit_core::expression::INTERFACE_STEPS,
                    || {
                        lumit_core::expression::channel::evaluate_row(
                            language.read(),
                            &text,
                            context.clone(),
                            Row::Channel {
                                effect,
                                param: &param,
                                channel,
                            },
                        )
                    },
                )
            }
            (scalar, _) => sample_scalar_with_context(scalar, time, layer.clone(), None, None),
        })
        .collect();
    if let Some(context) = &context {
        let mode = mixing_of(&context.document, &layer, effect, &param)
            .unwrap_or(context.document.colour_mixing);
        let read = |p: &Property| p.value_in(context.comp_time, context);
        oklab::mix_keys(&keys, &mut values, context.comp_time, mode, &read);
    }
    values
}

impl LayerReference {
    #[frb(sync)]
    pub fn colour_mixing_of(&self, effect: Uuid, param: String) -> u32 {
        document_for(self)
            .and_then(|doc| mixing_of(&doc, self, effect, &param))
            .map_or(0, |m| m + 1)
    }

    #[frb(sync)]
    pub fn set_colour_mixing(
        &self,
        effect: Uuid,
        param: String,
        mixing: u32,
    ) -> Result<(), BridgeError> {
        let name = mixing
            .checked_sub(1)
            .map(|i| {
                oklab::MIXING_NAMES
                    .get(i as usize)
                    .copied()
                    .ok_or(BridgeError::InvalidParam)
            })
            .transpose()?;
        self.with_stack_of(effect, |all| {
            let Some(EffectValue::Colour(channels)) = all
                .iter_mut()
                .find(|e| e.id == effect)
                .and_then(|e| e.params.iter_mut().find(|p| p.id == param))
                .map(|p| &mut p.value)
            else {
                return Err(BridgeError::InvalidParam);
            };
            oklab::set_keyed_mixing(channels, name);
            Ok(())
        })
    }
}
