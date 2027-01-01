use super::{backfill_builtin_params, migrate_percent_to_px, picture_size, wired_in};
use crate::anim::Property;
use crate::fx::registry::installed::Definition;
use crate::fx::schema::ParamKind;
use crate::model::{EffectInstance, EffectNamespace, EffectValue};
use crate::time::FrameRate;

pub(super) fn switches_as_numbers(e: &mut EffectInstance) {
    if e.effect.namespace != EffectNamespace::Clap {
        return;
    }
    let Some(definition) = Definition::get(&e.effect.match_name) else {
        return;
    };
    let number = |id: &str| {
        let row = definition.params().find(|row| row.id == id);
        row.is_some_and(|row| matches!(row.kind, ParamKind::Slider { .. } | ParamKind::Int { .. }))
    };
    for p in &mut e.params {
        if let (EffectValue::Bool(on), true) = (&p.value, number(&p.id)) {
            p.value = EffectValue::Float(Property::fixed(f64::from(u8::from(*on))));
        }
    }
}

pub(super) fn effects_at(
    rate: Option<FrameRate>,
    effects: &mut [EffectInstance],
    comp: (f64, f64),
    own: (f64, f64),
    wired: &dyn Fn(uuid::Uuid, &str) -> bool,
) {
    backfill_builtin_params(effects);
    migrate_percent_to_px(effects, comp.0, comp.1);
    for e in effects.iter_mut() {
        if e.effect.namespace != EffectNamespace::Builtin {
            continue;
        }
        let id = e.id;
        match e.effect.match_name.as_str() {
            "sprite_flare" if e.effect.version < 2 => {
                crate::fx::effects::sprite_flare::migrate_v1(e, own.0, own.1, &|row| wired(id, row))
            }
            "shake" => crate::fx::effects::shake::migrate(e, &|row| wired(id, row)),
            "particulate" => {
                crate::fx::effects::particulate::convert::to_physical_at(e, comp.1, rate)
            }
            _ => {}
        }
    }
}

pub(super) fn document(doc: &mut crate::model::Document) {
    use crate::model::{LayerKind, ProjectItem};
    let empty_puppet = |p: &crate::puppet::PuppetBlock| p.pins.is_empty() && p.extra.is_empty();
    let fresh = crate::fx::effects::particulate::converted::pending(doc);
    let read = &*doc;
    let own: std::collections::HashMap<uuid::Uuid, (f64, f64)> = (read.items.iter())
        .filter_map(|item| match item {
            ProjectItem::Composition(c) => Some(c),
            _ => None,
        })
        .flat_map(|c| (c.layers.iter()).map(move |l| (l.id, picture_size(read, c, l))))
        .collect();
    let none = |_: uuid::Uuid, _: &str| false;
    for item in &mut doc.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        let comp = std::sync::Arc::make_mut(comp);
        let size = (f64::from(comp.width), f64::from(comp.height));
        let rate = Some(comp.frame_rate);
        for layer in &mut comp.layers {
            let at = own.get(&layer.id).copied().unwrap_or(size);
            {
                let wired = wired_in(&layer.graph);
                effects_at(rate, &mut layer.effects, size, at, &wired);
                effects_at(rate, &mut layer.styles, size, at, &wired);
            }
            crate::fx::styles::normalise_styles(&mut layer.styles);
            effects_at(rate, layer.graph_inputs.as_mut_slice(), size, size, &none);
            effects_at(rate, &mut layer.graph.nodes, size, size, &none);
            crate::fx::effects::particulate::converted::prune(&mut layer.graph, &mut layer.effects);
            layer.graph.prune_rows(&layer.effects);
            if layer.puppet.as_ref().is_some_and(empty_puppet) {
                layer.puppet = None;
            }
            if let LayerKind::Sequence { clips } = &mut layer.kind {
                for clip in clips {
                    if clip.puppet.as_deref().is_some_and(empty_puppet) {
                        clip.puppet = None;
                    }
                    effects_at(rate, &mut clip.effects, size, size, &none);
                }
            }
        }
        for group in &mut comp.groups {
            effects_at(rate, &mut group.effects, size, size, &none);
        }
        if let Some(graph) = &mut comp.graph {
            graph_at(rate, graph, size);
        }
    }
    crate::fx::effects::particulate::converted::note(doc, &fresh);
}

pub(super) fn graph_at(
    rate: Option<FrameRate>,
    graph: &mut crate::comp_graph::CompGraph,
    size: (f64, f64),
) {
    graph.migrate_dof_pro_depth();
    let edges = graph.edges.clone();
    let wired =
        |effect: uuid::Uuid, row: &str| edges.iter().any(|e| e.to == effect && e.to_port == row);
    for node in &mut graph.nodes {
        if let crate::comp_graph::GraphNode::Fx(inst) = node {
            effects_at(rate, std::slice::from_mut(inst), size, size, &wired);
        }
    }
    crate::fx::effects::particulate::converted::rewire_comp(graph);
}
