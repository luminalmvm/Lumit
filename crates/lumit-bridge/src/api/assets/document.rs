use flutter_rust_bridge::frb;

use super::{animators, linear_of, paragraph_of, style_of, BridgeTextDocument};
use crate::api::BridgeError;

#[frb(ignore)]
pub(crate) fn text_document_of(
    document: BridgeTextDocument,
    offset: lumit_core::time::Rational,
) -> Result<lumit_core::model::TextDocument, BridgeError> {
    Ok(lumit_core::model::TextDocument {
        text: document.text,
        expression: document.expression.filter(|e| !e.trim().is_empty()),
        keys: crate::api::text_keys::write(document.keys, offset)?,
        number: crate::api::text_keys::write_number(document.number, offset)?,
        size: document.size,
        fill: linear_of(document.fill),
        path: document.path,
        path_offset: lumit_core::anim::Property {
            animation: document.path_offset.animation_at(offset)?,
            extra: serde_json::Map::new(),
        },
        animators: document
            .animators
            .into_iter()
            .map(|a| animators::animator_from(a, offset))
            .collect::<Result<Vec<_>, _>>()?,
        style: Box::new(style_of(document.style)),
        paragraph: paragraph_of(document.paragraph),
        captions: None,
        extra: serde_json::Map::new(),
    })
}
