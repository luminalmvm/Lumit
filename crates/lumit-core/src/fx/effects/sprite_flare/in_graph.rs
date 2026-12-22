use std::sync::Arc;

use super::{SpriteFlare, SpriteFlareDef, MASK_POINTS, MAX_LIGHTS};
use crate::expression::ExpressionContext;
use crate::fx::markers::MarkerContext;
use crate::fx::params::{ParamId, Params, Value};
use crate::fx::registry::{EffectDef, ResolveCx};
use crate::model::{EffectInstance, EffectValue};

#[must_use]
pub fn lit_by_mask(e: &EffectInstance) -> bool {
    e.effect.match_name == "sprite_flare"
        && matches!(
            e.param("light_from"),
            Some(EffectValue::Choice(MASK_POINTS))
        )
}

#[must_use]
pub fn mask_lights(
    e: &EffectInstance,
    lt: f64,
    host: Arc<ExpressionContext>,
) -> Vec<(ParamId, Value)> {
    let mut found = Vec::new();
    SpriteFlareDef.resolve_derived(
        &ResolveCx {
            inst: e,
            lt,
            diag_px: 1.0,
            px_scale: 1.0,
            markers: &MarkerContext::NONE,
            context: host,
        },
        &mut |id, value| {
            if id != SpriteFlare::DERIVED_PX_SCALE && id != SpriteFlare::DERIVED_TIME {
                found.push((id, value));
            }
        },
    );
    found
}

#[must_use]
pub fn lights_moved(p: Params<'_>, by: [f32; 2]) -> Vec<(ParamId, Value)> {
    let px_scale = p.float(SpriteFlare::DERIVED_PX_SCALE, 1.0).max(1e-6);
    let count = p.int(SpriteFlare::DERIVED_LIGHT_COUNT, 0).max(0) as usize;
    SpriteFlare::DERIVED_LIGHTS
        .iter()
        .take(count.min(MAX_LIGHTS))
        .map(|&id| {
            let [x, y, gain, scale] = p.vec4(id, [0.0; 4]);
            let at = [x + by[0] / px_scale, y + by[1] / px_scale];
            (id, Value::Vec4([at[0], at[1], gain, scale]))
        })
        .collect()
}
