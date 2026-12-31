use super::*;
use lumit_core::comp_graph::GraphNode;
use lumit_core::group::order::GroupOrder;
use lumit_core::model::{Document, EffectInstance, EffectValue};

pub(super) fn linked_carrier(
    edit: &Edit<'_>,
    chosen: &HashSet<Uuid>,
    layers: &HashSet<Uuid>,
) -> Option<Uuid> {
    let mut pictures = edit
        .comp
        .layers
        .iter()
        .filter(|l| !l.audio_only && layers.contains(&l.id));
    let layer = pictures.next()?;
    if pictures.next().is_some() {
        return None;
    }
    let links: Vec<_> = layer
        .parent
        .into_iter()
        .chain(layer.matte.iter().map(|m| m.layer))
        .collect();
    if links.is_empty() || links.iter().any(|id| layers.contains(id)) {
        return None;
    }
    let LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    if !clips.iter().all(|c| chosen.contains(&c.id)) {
        return None;
    }
    let mut neutral = layer.clone();
    neutral.parent = None;
    neutral.matte = None;
    plain_row(&neutral, &edit.comp).then_some(layer.id)
}

pub(super) fn issue(
    edit: &Edit<'_>,
    doc: &Document,
    clips: &HashSet<Uuid>,
    layers: &HashSet<Uuid>,
    time: std::ops::Range<Rational>,
    carry_routes: bool,
    carrier: Option<Uuid>,
) -> Option<BridgeFoldIssue> {
    let (from, to) = (time.start, time.end);
    let comp = &edit.comp;
    let partial: HashSet<_> = edit
        .rows
        .iter()
        .filter(|row| layers.contains(&row.id) && row.clips.iter().any(|c| !clips.contains(&c.id)))
        .map(|row| row.id)
        .collect();
    if GroupOrder::holding(comp, layers)
        .iter()
        .any(|g| !g.effects.is_empty())
    {
        return Some(BridgeFoldIssue::Group);
    }
    let picture: Vec<_> = comp
        .layers
        .iter()
        .enumerate()
        .filter(|(_, l)| layers.contains(&l.id) && !l.audio_only)
        .map(|(i, _)| i)
        .collect();
    if let (Some(first), Some(last)) = (picture.first(), picture.last()) {
        for layer in &comp.layers[*first..=*last] {
            if layer.audio_only || !layer.switches.visible {
                continue;
            }
            let overlaps = edit.rows.iter().find(|r| r.id == layer.id).map_or_else(
                || !layers.contains(&layer.id) && layer.in_point.0 < to && layer.out_point.0 > from,
                |r| {
                    let can_lift = carry_routes && first == last && plain_row(layer, comp);
                    r.clips.iter().any(|c| {
                        !clips.contains(&c.id)
                            && covers(c, from, to)
                            && (!can_lift
                                || r.clips.iter().any(|picked| {
                                    clips.contains(&picked.id)
                                        && covers(c, picked.place_start, picked.place_end())
                                }))
                    })
                },
            );
            if overlaps {
                return Some(BridgeFoldIssue::LayerOrder);
            }
        }
    }
    let boundary = Boundary {
        doc,
        layers,
        clips,
        partial: &partial,
    };
    let external =
        |effect: &EffectInstance, inside, shared| boundary.crosses(effect, inside, shared);
    if comp
        .groups
        .iter()
        .flat_map(|group| &group.effects)
        .any(|e| external(e, false, false))
    {
        return Some(BridgeFoldIssue::LayerLink);
    }
    let leaves = |id: &Uuid| layers.contains(id) && !partial.contains(id);
    if comp.template().is_some_and(|t| {
        t.controls.iter().any(|c| {
            leaves(&c.target.layer()) || c.looks.iter().flatten().any(|s| leaves(&s.target.layer()))
        })
    }) || comp
        .multicam()
        .is_some_and(|m| m.picture.iter().chain(&m.sound).any(leaves))
    {
        return Some(BridgeFoldIssue::LayerLink);
    }
    for layer in &comp.layers {
        let moving = layers.contains(&layer.id);
        let split = partial.contains(&layer.id);
        if layer
            .duck
            .as_ref()
            .is_some_and(|duck| moving || layers.contains(&duck.behind))
            || layer.audio_routes.sidechains.iter().any(|route| {
                moving != layers.contains(&route.source)
                    || moving && (split || partial.contains(&route.source))
            })
            || moving && !carry_routes && !layer.audio_routes.is_master()
        {
            return Some(BridgeFoldIssue::SoundRouting);
        }
        if moving
            && (layer.is_adjustment()
                || layer.blend != lumit_core::model::BlendMode::Normal
                || layer.switches.three_d)
        {
            return Some(BridgeFoldIssue::LayerOrder);
        }
        if layer
            .parent
            .into_iter()
            .chain(layer.matte.iter().map(|m| m.layer))
            .any(|id| {
                let carried = moving && carrier == Some(layer.id) && !layers.contains(&id)
                    || !moving && carrier == Some(id);
                !carried
                    && (moving != layers.contains(&id)
                        || moving && (split || partial.contains(&id)))
            })
        {
            return Some(BridgeFoldIssue::LayerLink);
        }
        if let LayerKind::Text { document } = &layer.kind {
            let selectors = document.animators.iter().flat_map(|a| {
                std::iter::once(&a.selector)
                    .chain(&a.selectors)
                    .filter_map(|s| s.target)
            });
            let caption = document.captions.as_ref().and_then(|c| c.source);
            if selectors
                .chain(caption)
                .any(|id| moving != layers.contains(&id) || moving && partial.contains(&id))
            {
                return Some(BridgeFoldIssue::LayerLink);
            }
        }
        if let LayerKind::Camera {
            solve_link: Some(target),
            ..
        } = &layer.kind
        {
            if moving != layers.contains(target) || moving && partial.contains(target) {
                return Some(BridgeFoldIssue::LayerLink);
            }
        }
        if layer.stored_effects().any(|e| external(e, moving, split)) {
            return Some(BridgeFoldIssue::LayerLink);
        }
        if let LayerKind::Sequence { clips: row } = &layer.kind {
            for c in row {
                if c.source == ClipSource::Adjustment && clips.contains(&c.id) {
                    return Some(BridgeFoldIssue::LayerOrder);
                }
                if c.stored_effects()
                    .any(|e| external(e, clips.contains(&c.id), false))
                {
                    return Some(BridgeFoldIssue::LayerLink);
                }
            }
        }
    }
    None
}

struct Boundary<'a> {
    doc: &'a Document,
    layers: &'a HashSet<Uuid>,
    clips: &'a HashSet<Uuid>,
    partial: &'a HashSet<Uuid>,
}
impl Boundary<'_> {
    fn crosses(&self, effect: &EffectInstance, inside: bool, shared: bool) -> bool {
        let mut seen = HashSet::new();
        let mut next = vec![(effect, false)];
        while let Some((effect, graph)) = next.pop() {
            if inside
                && effect.effect.match_name == "audio_level"
                && effect.effect.version >= 2
                && effect.param("source").is_none_or(|v| {
                    matches!(
                        v,
                        EffectValue::Choice(lumit_core::fx::drivers::audio_level::SOURCE_THIS_COMP)
                    )
                })
            {
                return true;
            }
            if effect.params.iter().any(|p| match &p.value {
                EffectValue::Layer(Some(id)) => {
                    inside != self.layers.contains(id)
                        || inside && (graph || shared || self.partial.contains(id))
                }
                EffectValue::Clip(Some(id)) => {
                    inside != self.clips.contains(id) || inside && (graph || shared)
                }
                _ => false,
            }) {
                return true;
            }
            let applied = lumit_core::fx::effects::node_graph::comp_of(effect);
            let Some(id) = applied.filter(|id| seen.insert(*id)) else {
                continue;
            };
            let graph = self.doc.comp(id).and_then(|c| c.graph.as_ref());
            for node in graph.into_iter().flat_map(|g| &g.nodes) {
                if let GraphNode::Fx(inner) = node {
                    next.push((inner, true));
                }
            }
        }
        false
    }
}
