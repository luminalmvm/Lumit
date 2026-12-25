//! Checkbox control (docs/08 §3.82): one switch, held for something else to
//! read.

use crate::fx::{registry::EffectDef, registry::EffectMetadata, schema::EffectSchema};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "checkbox_control",
    label = "Checkbox control",
    version = 1,
    category = Controls,
    cost = Trivial,
    roi = Exact,
    matte = false,
)]
pub struct CheckboxControl {
    #[toggle(default = false)]
    pub checkbox: bool,
}

pub struct CheckboxControlDef;

impl EffectDef for CheckboxControlDef {
    fn schema(&self) -> &'static EffectSchema {
        &<CheckboxControl as EffectMetadata>::SCHEMA
    }

    fn is_image_op(&self) -> bool {
        false
    }
}
