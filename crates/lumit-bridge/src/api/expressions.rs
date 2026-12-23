use std::sync::Arc;

use flutter_rust_bridge::frb;
use lumit_core::{expression::ExpressionContext, time::Rational};

use crate::api::{
    effect::{document_for, BridgeExpressionLanguage, BridgeRational},
    layer::LayerReference,
    BridgeError,
};

#[frb(opaque)]
pub struct Expressions {}

impl Expressions {
    pub fn get_expressions_metadata() -> String {
        lumit_core::expression::get_api_metadata()
    }
}

pub fn content_expression_fault(
    expression: String,
    language: Option<BridgeExpressionLanguage>,
    time: BridgeRational,
    layer: LayerReference,
) -> Option<String> {
    let context = Arc::new(ExpressionContext {
        document: document_for(&layer)?,
        comp: Some(layer.comp_id),
        layer: Some(layer.layer_id),
        comp_time: Rational::new(time.num, time.den)
            .unwrap_or(Rational::ZERO)
            .to_f64(),
        current_depth: 0,
        inputs: None,
    });
    lumit_core::expression::within_steps(lumit_core::expression::INTERFACE_STEPS, || match language
    {
        Some(language) => {
            lumit_core::expression::evaluate_text(language.read(), &expression, Some(context)).err()
        }
        None => lumit_core::expression::path::evaluate(&expression, &context).err(),
    })
}

#[frb(sync)]
pub fn text_expression_language(layer: LayerReference) -> BridgeExpressionLanguage {
    match layer.item().map(|l| l.kind) {
        Ok(lumit_core::model::LayerKind::Text { document }) => BridgeExpressionLanguage::of(
            lumit_core::expression::script::Language::of(&document.extra),
        ),
        _ => BridgeExpressionLanguage::Rhai,
    }
}

#[frb(sync)]
pub fn set_text_expression(
    layer: LayerReference,
    expression: String,
    language: BridgeExpressionLanguage,
) -> Result<(), BridgeError> {
    let lumit_core::model::LayerKind::Text { mut document } = layer.item()?.kind else {
        return Err(BridgeError::NotText);
    };
    let key = lumit_core::expression::script::SLOT_KEY;
    document.expression = (!expression.trim().is_empty()).then_some(expression);
    if document.expression.is_some() {
        let mut note = document
            .extra
            .remove(key)
            .filter(|v| v.is_object())
            .unwrap_or_else(|| serde_json::json!({}));
        note["language"] = language.read().id().into();
        document.extra.insert(key.into(), note);
    } else {
        document.extra.remove(key);
    }
    layer.commit(lumit_core::ops::Op::SetTextDocument {
        comp: layer.comp_id,
        layer: layer.layer_id,
        document,
        graph: None,
    })
}
