use lumit_core::group::header_live;
use lumit_core::model::{Document, EffectInstance, EffectValue, Layer, LayerKind};
use lumit_core::sequence::{shown_at, transition, Shown};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Input<'a> {
    pub decode: bool,
    pub referenced: bool,
    pub picture: Option<Shown<'a>>,
    pub effective: Option<Box<Layer>>,
    inspect: bool,
}

fn layers_read(effect: &EffectInstance) -> impl Iterator<Item = (Uuid, bool)> + '_ {
    effect.params.iter().filter_map(|param| match param.value {
        EffectValue::Layer(Some(id)) => Some((id, effect.layer_source(&param.id).folds_effects())),
        _ => None,
    })
}

pub(super) fn collect<'a>(
    doc: &Document,
    hosts: &super::graph_time::Hosts<'a>,
    sampled: &[lumit_core::fx::temporal::Sampled],
    environment: [Option<Uuid>; 2],
    visible: impl Fn(usize, &Layer) -> bool,
    active: impl Fn(usize, &Layer) -> bool,
    mut graph: impl FnMut(usize, &Layer, &EffectInstance, f64),
) -> Vec<Input<'a>> {
    let (comp, clocks, times) = (hosts.comp, hosts.clocks, hosts.stepped);
    let mut inputs: Vec<Input<'a>> = comp.layers.iter().map(|_| Input::default()).collect();
    let mut pending = Vec::new();
    for (index, layer) in comp.layers.iter().enumerate() {
        if !layer.audio_only
            && active(index, layer)
            && (visible(index, layer) || environment.contains(&Some(layer.id)))
        {
            inputs[index].inspect = true;
            inputs[index].referenced = environment.contains(&Some(layer.id));
            pending.push(index);
        }
    }
    let mut paths = None;
    let mut read = |inputs: &mut Vec<Input<'a>>, pending: &mut Vec<usize>, id, with_effects| {
        let order = paths.get_or_insert_with(|| {
            comp.layers
                .iter()
                .enumerate()
                .map(|(i, l)| (l.id, i))
                .collect::<HashMap<_, _>>()
        });
        let Some(at) = order.get(&id).copied().or_else(|| {
            comp.layers.iter().enumerate().position(|(i, l)| {
                let at = clocks.comp_time(l.id, times[i]);
                lumit_core::sequence::list::picture_clip(l, id, at).is_some()
            })
        }) else {
            return;
        };
        let source = &comp.layers[at];
        if source.audio_only || !active(at, source) {
            return;
        }
        let input = &mut inputs[at];
        input.referenced = true;
        input.decode = true;
        if with_effects && !input.inspect {
            input.inspect = true;
            pending.push(at);
        }
    };
    let headers = comp.groups.iter().filter(|g| header_live(g));
    for effect in headers.flat_map(|g| &g.effects).filter(|e| e.enabled) {
        for (id, with_effects) in layers_read(effect) {
            read(&mut inputs, &mut pending, id, with_effects);
        }
    }
    let mut next = 0;
    while let Some(&index) = pending.get(next) {
        next += 1;
        let original = &comp.layers[index];
        let lt = sampled[index].local_near(clocks, original, times[index], 0.0);
        let picture = match &original.kind {
            LayerKind::Sequence { clips } => Some(shown_at(clips, lt)),
            _ => None,
        };
        let effective = match picture {
            Some(shown) => transition::read_for_picture(doc, original, shown, lt),
            None => lumit_core::grade::groups::worn_at(doc, original, lt),
        }
        .map(Box::new);
        let layer = effective.as_deref().unwrap_or(original);
        inputs[index].decode |= !layer.is_adjustment();
        for (matte, _) in lumit_eval::matte::sources(comp, layer) {
            let with_effects = matte.source.folds_effects();
            read(&mut inputs, &mut pending, matte.layer, with_effects);
        }
        if layer.switches.fx
            || matches!(layer.kind, LayerKind::Model { .. } | LayerKind::Mesh { .. })
        {
            for effect in lumit_core::model_material::and_effects(layer).filter(|e| e.enabled) {
                for (id, with_effects) in layers_read(effect) {
                    read(&mut inputs, &mut pending, id, with_effects);
                }
                if effect.effect.match_name == lumit_core::comp_graph::NODE_GRAPH {
                    let at = lumit_core::fx::temporal::effect_time_on(layer, lt);
                    graph(index, layer, effect, at);
                }
            }
        }
        inputs[index].picture = picture;
        inputs[index].effective = effective;
    }
    inputs
}
