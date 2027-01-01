use crate::model::{EffectInstance, EffectNamespace, EffectParam, EffectValue, Layer, LayerKind};

#[must_use]
pub fn wanted(layer: &Layer) -> bool {
    if layer.switches.fx
        && layer
            .effects
            .iter()
            .any(|e| e.enabled && crate::reactions::keeps_room(e))
    {
        return true;
    }
    layer.switches.effect_room
        && layer.switches.fx
        && matches!(layer.kind, LayerKind::Shape { .. } | LayerKind::Text { .. })
        && layer.effects.iter().any(|e| e.enabled && !stays_on_art(e))
}

fn stays_on_art(e: &EffectInstance) -> bool {
    let reads_a_layer = |p: &EffectParam| matches!(p.value, EffectValue::Layer(Some(_)));
    e.effect.namespace == EffectNamespace::Builtin
        && !e.params.iter().any(reads_a_layer)
        && super::builtins::def(&e.effect.match_name).is_some_and(|def| def.stays_on_art())
}

#[cfg(test)]
mod tests {
    use crate::fx::schema::Roi;

    #[test]
    fn an_effect_that_stays_on_its_art_reads_only_its_own_pixel() {
        for def in crate::fx::catalogue::BUILTIN_DEFS.iter() {
            let schema = def.schema();
            assert!(
                !def.stays_on_art() || schema.traits.roi == Roi::Exact,
                "{}",
                schema.match_name
            );
        }
    }
}
