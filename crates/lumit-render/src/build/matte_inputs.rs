use crate::draw::{DofInputDraw, LayerInputDraw, MapPlace};
use lumit_core::fx::builtins;
use lumit_core::fx::catalogue::BUILTIN_DEFS;
use lumit_core::fx::enabled;
use lumit_core::graph::LayerGraph;
use lumit_core::model::{EffectInstance, EffectNamespace};
use uuid::Uuid;

pub(super) fn build(
    owner: Uuid,
    effects: &[EffectInstance],
    graph: &LayerGraph,
    place: impl Fn(&EffectInstance, &str, [f32; 2]) -> Option<Box<MapPlace>>,
    picture: impl Fn(&EffectInstance, &str) -> Option<DofInputDraw>,
) -> Vec<LayerInputDraw> {
    let mut placed = Vec::new();
    effects
        .iter()
        .filter(|e| e.enabled && e.effect.namespace == EffectNamespace::Builtin)
        .filter_map(|e| {
            let def = BUILTIN_DEFS.get(&e.effect.match_name)?;
            let param = def.schema().matte.param()?;
            def.is_image_op().then_some((e, param))
        })
        .enumerate()
        .map(|(index, (e, param))| {
            if graph.source_matte(e.id) {
                return LayerInputDraw::ThisLayer;
            }
            if let Some(from) = graph.matte_from(e.id) {
                return LayerInputDraw::EffectOutput(from);
            }
            if let Some(from) = graph.key_from(e.id) {
                return LayerInputDraw::EffectKey(from);
            }
            if !builtins::param_visible(e, param) || !enabled::param_enabled(e, param) {
                return LayerInputDraw::Absent;
            }
            let Some(source) = e.layer_ref(param) else {
                return LayerInputDraw::Absent;
            };
            if source == owner {
                return LayerInputDraw::ThisLayer;
            }
            let Some(input) = picture(e, param) else {
                return LayerInputDraw::Absent;
            };
            let key = (
                source,
                e.layer_source(param),
                place(e, param, input.natural),
            );
            if let Some((_, first)) = placed.iter().find(|(other, _)| *other == key) {
                return LayerInputDraw::Reused(*first);
            }
            placed.push((key, index));
            LayerInputDraw::Layer(input)
        })
        .collect()
}
