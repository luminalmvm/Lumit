use super::*;
use lumit_core::model::Document;

type Steps = Result<Vec<Op>, BridgeFoldIssue>;

fn transparent_placement(wrapper: &Clip) -> bool {
    wrapper.retime.is_none()
        && wrapper.angle.is_none()
        && wrapper.takes.is_empty()
        && wrapper.inputs.is_none()
        && wrapper.effects.is_empty()
        && wrapper.transition.is_none()
        && wrapper.opacity == 1.0
        && wrapper.gain_db == 0.0
        && wrapper.blend.is_none()
        && wrapper.link.is_none()
        && wrapper.group.is_none()
}

fn silent_source(doc: &Document, clip: &Clip) -> bool {
    if !clip.effects.is_empty() || clip.transition.is_some() {
        return false;
    }
    match clip.source {
        ClipSource::Solid(_) => true,
        ClipSource::Adjustment => false,
        ClipSource::Footage(_) => !clip.audible,
        ClipSource::Comp(id) => doc.comp(id).is_some_and(|c| {
            c.graph.is_none()
                && c.groups.iter().all(|g| g.effects.is_empty())
                && c.layers.iter().all(|l| {
                    matches!(
                        l.kind,
                        LayerKind::Solid { .. } | LayerKind::Text { .. } | LayerKind::Shape { .. }
                    ) && l.effects.is_empty()
                        && l.graph.is_empty()
                })
        }),
    }
}

fn visible_during(
    edit: &Edit<'_>,
    layer: &Layer,
    from: Rational,
    to: Rational,
    clips: &HashSet<Uuid>,
) -> bool {
    if layer.audio_only
        || !layer.switches.visible
        || layer.in_point.0 >= to
        || layer.out_point.0 <= from
    {
        return false;
    }
    match edit.rows.iter().find(|r| r.id == layer.id) {
        Some(r) => r
            .clips
            .iter()
            .any(|c| !clips.contains(&c.id) && covers(c, from, to)),
        None => true,
    }
}

fn references(comp: &Composition, mut visit: impl FnMut(Uuid)) {
    use lumit_core::comp_graph::GraphNode;
    use lumit_core::fx::effects::node_graph::comp_of;
    for layer in &comp.layers {
        for effect in layer
            .effects
            .iter()
            .chain(&layer.styles)
            .chain(&layer.graph.nodes)
        {
            if let Some(id) = comp_of(effect) {
                visit(id);
            }
        }
        match &layer.kind {
            LayerKind::Precomp { comp } => visit(*comp),
            LayerKind::Sequence { clips } => {
                for c in clips {
                    for source in
                        std::iter::once(&c.source).chain(c.takes.iter().map(|t| &t.source))
                    {
                        if let ClipSource::Comp(id) = source {
                            visit(*id);
                        }
                    }
                    for effect in c.effects.iter().chain(&c.transition) {
                        if let Some(id) = comp_of(effect) {
                            visit(id);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for effect in comp.groups.iter().flat_map(|group| &group.effects) {
        if let Some(id) = comp_of(effect) {
            visit(id);
        }
    }
    if let Some(graph) = &comp.graph {
        for node in &graph.nodes {
            match node {
                GraphNode::Read { item, .. } => visit(*item),
                GraphNode::Input { input, .. } => {
                    if let Some(id) = input.preview {
                        visit(id);
                    }
                }
                GraphNode::Fx(effect) => {
                    if let Some(id) = comp_of(effect) {
                        visit(id);
                    }
                }
                GraphNode::Output { .. } => {}
            }
        }
    }
}

fn reused(doc: &Document, wanted: Uuid) -> bool {
    count_uses(doc, wanted, 2) >= 2
}

fn count_uses(doc: &Document, wanted: Uuid, limit: u32) -> u32 {
    let mut count = 0u32;
    for item in &doc.items {
        if let ProjectItem::Composition(comp) = item {
            references(comp, |id| {
                if id == wanted {
                    count = count.saturating_add(1);
                }
            });
            if count >= limit {
                break;
            }
        }
    }
    count
}

fn contains_source(doc: &Document, source: Uuid, destination: Uuid) -> bool {
    let mut seen = HashSet::new();
    let mut pending = vec![source];
    while let Some(id) = pending.pop() {
        if id == destination {
            return true;
        }
        if seen.insert(id) {
            if let Some(comp) = doc.comp(id) {
                references(comp, |nested| pending.push(nested));
            }
        }
    }
    false
}

struct Crossing<'a> {
    doc: &'a Document,
    source: &'a Edit<'a>,
    target: &'a Composition,
    selected: HashSet<Uuid>,
    into: bool,
    wrap_row: usize,
    wrapper: &'a Clip,
    muted: bool,
    delta: Rational,
    from: Rational,
    to: Rational,
}

impl Crossing<'_> {
    fn ops(&self) -> Steps {
        use BridgeFoldIssue::{LayerLink, LayerOrder, OccurrenceTiming, PlacementEffects};
        let edit = self.source;
        let comp = &edit.comp;
        let rows: HashSet<_> = edit
            .rows
            .iter()
            .filter(|r| r.clips.iter().any(|c| self.selected.contains(&c.id)))
            .map(|r| r.id)
            .collect();
        let mut selected = edit
            .rows
            .iter()
            .flat_map(|r| &r.clips)
            .filter(|c| self.selected.contains(&c.id));
        let first = selected.next().ok_or(OccurrenceTiming)?;
        let (mut from, mut to) = (first.place_start, first.place_end());
        for c in std::iter::once(first).chain(selected) {
            from = from.min(c.place_start);
            to = to.max(c.place_end());
            if self.muted && !silent_source(self.doc, c) {
                return Err(PlacementEffects);
            }
        }
        if from < self.from || to > self.to {
            return Err(OccurrenceTiming);
        }
        let fade_in_end = self.from.checked_add(self.wrapper.fade_in.seconds)
            .map_err(|_| OccurrenceTiming)?;
        let fade_out_start = self.to.checked_sub(self.wrapper.fade_out.seconds)
            .map_err(|_| OccurrenceTiming)?;
        if from < fade_in_end || to > fade_out_start {
            return Err(PlacementEffects);
        }
        if let Some(issue) =
            boundary::issue(edit, self.doc, &self.selected, &rows, from, to, false, None)
        {
            return Err(issue);
        }
        let bindings: HashSet<_> = edit
            .rows
            .iter()
            .flat_map(|r| &r.clips)
            .filter(|c| self.selected.contains(&c.id))
            .flat_map(|c| c.link.into_iter().chain(c.group))
            .collect();
        if edit
            .rows
            .iter()
            .flat_map(|r| &r.clips)
            .filter(|c| !self.selected.contains(&c.id))
            .any(|c| {
                c.link
                    .into_iter()
                    .chain(c.group)
                    .any(|id| bindings.contains(&id))
            })
        {
            return Err(LayerLink);
        }
        let mut ops = Vec::new();
        let mut moved = Vec::new();
        for (index, layer) in comp.layers.iter().enumerate() {
            if !rows.contains(&layer.id) {
                continue;
            }
            let LayerKind::Sequence { clips } = &layer.kind else {
                return Err(LayerLink);
            };
            if !layer.audio_only {
                let between = if self.into {
                    if index >= self.wrap_row {
                        return Err(LayerOrder);
                    }
                    &comp.layers[index + 1..self.wrap_row]
                } else {
                    &comp.layers[..index]
                };
                if between
                    .iter()
                    .any(|l| visible_during(edit, l, from, to, &self.selected))
                {
                    return Err(LayerOrder);
                }
            }
            let (take, stay): (Vec<_>, Vec<_>) = clips
                .iter()
                .cloned()
                .partition(|c| self.selected.contains(&c.id));
            if take.iter().any(|c| matches!(c.source, ClipSource::Comp(id) if contains_source(self.doc, id, self.target.id))) {return Err(LayerLink);}
            if take.iter().any(|c| {
                c.blend
                    .is_some_and(|b| b != lumit_core::model::BlendMode::Normal)
            }) {
                return Err(LayerOrder);
            }
            let mut out = layer.clone();
            if stay.is_empty() {
                ops.push(Op::RemoveLayer {
                    comp: comp.id,
                    layer: layer.id,
                });
            } else {
                if !plain_row(layer, comp)
                    || !layer.markers.is_empty()
                    || layer.grade_versions.is_some()
                    || !layer.extra.is_empty()
                {
                    return Err(PlacementEffects);
                }
                out.id = Uuid::now_v7();
                let layer_ref = LayerReference::new(edit.of.project_id(), comp.id, layer.id);
                ops.extend(
                    layer_ref
                        .clip_ops(stay, layer.start_offset)
                        .map_err(|_| OccurrenceTiming)?,
                );
            }
            let offset = layer
                .start_offset
                .0
                .checked_add(self.delta)
                .map_err(|_| OccurrenceTiming)?;
            let (lo, hi) = sequence::clips_span(&take).ok_or(OccurrenceTiming)?;
            out.in_point = CompTime(lo.checked_add(offset).map_err(|_| OccurrenceTiming)?);
            out.out_point = CompTime(hi.checked_add(offset).map_err(|_| OccurrenceTiming)?);
            out.start_offset = CompTime(offset);
            out.kind = LayerKind::Sequence { clips: take };
            moved.push(out);
        }
        let at = if self.into { 0 } else { self.wrap_row };
        for (i, layer) in moved.into_iter().enumerate() {
            ops.push(Op::AddLayer {
                comp: self.target.id,
                index: at + i,
                layer: Box::new(layer),
            });
        }
        Ok(ops)
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn composition_use_count(&self) -> Result<u32, BridgeError> {
        Ok(count_uses(self.document()?.as_ref(), self.id(), u32::MAX))
    }

    #[frb(sync)]
    pub fn cut_move_across_composition(
        &self,
        occurrence: Uuid,
        clips: Vec<Uuid>,
        into: bool,
        linked: bool,
        frame: i64,
    ) -> Result<BridgeCompositionEdit, BridgeError> {
        let mut outcome = BridgeCompositionEdit {
            composition: None,
            issue: None,
            frame: None,
            result: BridgeCutResult::Nothing,
        };
        let doc = self.document()?;
        let source = doc.comp(self.id()).ok_or(BridgeError::InvalidComp)?;
        let edit = Edit::from_comp(self, source.clone());
        let result = edit.and_then(|parent| {
            let (r, c) = parent.find(occurrence)?;
            let wrapper = &parent.rows[r].clips[c];
            let ClipSource::Comp(id) = wrapper.source else {
                return Err(BridgeCutResult::WrongLayer.into());
            };
            let inner = doc.comp(id).ok_or(BridgeError::InvalidComp)?;
            let rank = parent
                .comp
                .layers
                .iter()
                .position(|l| l.id == parent.rows[r].id)
                .ok_or(BridgeError::InvalidLayer)?;
            let layer = &parent.comp.layers[rank];
            if layer.switches.locked {
                return Err(BridgeCutResult::Locked.into());
            }
            let length = wrapper.source_out.checked_sub(wrapper.source_in)?;
            let issue = if !transparent_placement(wrapper)
                || !unprocessed_row(layer, &parent.comp)
                || inner.graph.is_some()
                || inner.is_multicam()
                || inner.is_template()
                || inner.width != parent.comp.width
                || inner.height != parent.comp.height
                || parent
                    .comp
                    .layers
                    .iter()
                    .chain(&inner.layers)
                    .any(|l| l.switches.solo)
                || parent
                    .comp
                    .groups
                    .iter()
                    .any(|g| g.members.contains(&layer.id) && !g.effects.is_empty())
                || parent.rows[r].clips.iter().any(|c| {
                    c.id != occurrence && covers(c, wrapper.place_start, wrapper.place_end())
                }) {
                Some(BridgeFoldIssue::PlacementEffects)
            } else if length != wrapper.place_duration || inner.frame_rate != parent.comp.frame_rate
            {
                Some(BridgeFoldIssue::OccurrenceTiming)
            } else if reused(&doc, id) {
                Some(BridgeFoldIssue::SharedSource)
            } else {
                None
            };
            if let Some(why) = issue {
                outcome.issue = Some(why);
                return Err(BridgeCutResult::Nothing.into());
            }
            let child_ref = CompositionReference::new(self.project_id(), id);
            let child = Edit::from_comp(&child_ref, inner.clone())?;
            let (source, target, from, to, delta) = if into {
                (
                    &parent,
                    &child,
                    wrapper.place_start,
                    wrapper.place_end(),
                    wrapper.source_in.checked_sub(wrapper.place_start)?,
                )
            } else {
                (
                    &child,
                    &parent,
                    wrapper.source_in,
                    wrapper.source_out,
                    wrapper.place_start.checked_sub(wrapper.source_in)?,
                )
            };
            let selected: HashSet<_> = source.chosen(&clips, linked)?.into_iter().collect();
            if selected.contains(&occurrence) {
                return Err(BridgeCutResult::WrongLayer.into());
            }
            let cross = Crossing {
                doc: &doc,
                source,
                target: &target.comp,
                selected,
                into,
                wrap_row: rank,
                wrapper,
                muted: !layer.switches.audible || !wrapper.audible,
                delta,
                from,
                to,
            };
            let ops = match cross.ops() {
                Ok(ops) => ops,
                Err(why) => {
                    outcome.issue = Some(why);
                    return Err(BridgeCutResult::Nothing.into());
                }
            };
            let current = source.comp.frame_rate.time_of_frame(frame)?.0;
            let at = current.max(from).min(to).checked_add(delta)?;
            let rate = target.comp.frame_rate;
            let last = rate
                .frame_at(CompTime(target.comp.duration.0))
                .saturating_sub(1)
                .max(0);
            let frame = rate.frame_at(CompTime(at)).clamp(0, last);
            let handle = self.project()?;
            let project = handle.write().map_err(|_| BridgeError::WriteFailed)?;
            if !std::sync::Arc::ptr_eq(&doc, &project.store.snapshot()) {
                return Err(BridgeError::WriteFailed.into());
            }
            project
                .store
                .commit(Op::Batch { ops })
                .map_err(BridgeError::OpError)?;
            drop(project);
            outcome.frame = Some(frame);
            outcome.composition =
                Some(CompositionReference::new(self.project_id(), target.comp.id));
            Ok(())
        });
        outcome.result = match result {
            Ok(()) => BridgeCutResult::Done,
            Err(Stop::Refused(result)) => result,
            Err(Stop::Failed(error)) => return Err(error),
        };
        Ok(outcome)
    }
}
