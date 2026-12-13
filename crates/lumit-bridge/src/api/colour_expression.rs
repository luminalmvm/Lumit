use std::sync::Arc;

use flutter_rust_bridge::frb;
use lumit_core::anim::{Animation, Property};
use lumit_core::expression::{ExpressionContext, Row};
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::api::{
    effect::{
        document_for, sample_scalar_with_context, BridgeColour, BridgeRational, BridgeScalar,
    },
    layer::LayerReference,
};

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
        lumit_core::oklab::mix_keys(
            &keys,
            &mut values,
            context.comp_time,
            context.document.colour_mixing,
        );
    }
    values
}
