use super::{drawn_members, header_live, GroupPosition, LayerGroup};
use crate::model::{Composition, Layer};
use crate::ops::OpError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GroupOrder {
    root: Vec<Uuid>,
    children: BTreeMap<Uuid, Vec<Uuid>>,
}

#[derive(Debug, Clone, Copy)]
pub struct GroupSpan {
    pub id: Uuid,
    pub parent: Option<Uuid>,
    pub start: usize,
    pub end: usize,
    pub depth: usize,
}

impl GroupOrder {
    pub fn read(comp: &Composition) -> Result<Self, OpError> {
        let stack: Vec<_> = comp.layers.iter().map(|layer| layer.id).collect();
        if comp.groups.iter().all(|group| group.position.is_none()) {
            return Ok(Self::legacy(&stack, &comp.groups));
        }

        let mut order = Self {
            root: Vec::new(),
            children: comp
                .groups
                .iter()
                .map(|group| (group.id, Vec::new()))
                .collect(),
        };
        let mut positions = HashMap::<Option<Uuid>, Vec<(usize, Uuid)>>::new();
        let mut owners = HashMap::new();
        for group in &comp.groups {
            let position = group.position.ok_or(OpError::InvalidGroup)?;
            positions
                .entry(position.parent)
                .or_default()
                .push((position.index, group.id));
            for id in &group.members {
                if owners.insert(*id, group.id).is_some() {
                    return Err(OpError::InvalidGroup);
                }
            }
        }
        for id in &stack {
            order
                .siblings_mut(owners.remove(id))
                .ok_or(OpError::InvalidGroup)?
                .push(*id);
        }
        if !owners.is_empty() {
            return Err(OpError::InvalidGroup);
        }
        for (parent, mut placed) in positions {
            let siblings = order.siblings_mut(parent).ok_or(OpError::InvalidGroup)?;
            placed.sort_unstable_by_key(|&(index, _)| index);
            let mut placed = placed.into_iter().peekable();
            let mut layers = std::mem::take(siblings).into_iter();
            let len = layers.len() + placed.len();
            for index in 0..len {
                if placed.peek().is_some_and(|&(at, _)| at == index) {
                    siblings.extend(placed.next().map(|(_, id)| id));
                } else {
                    siblings.push(layers.next().ok_or(OpError::InvalidGroup)?);
                }
            }
        }
        if order.flatten(comp)?.0 != stack {
            return Err(OpError::InvalidGroup);
        }
        Ok(order)
    }

    fn legacy(stack: &[Uuid], groups: &[LayerGroup]) -> Self {
        let mut order = Self::default();
        let mut starts = HashMap::<Uuid, Vec<Uuid>>::new();
        let mut claimed = HashSet::new();
        for group in groups {
            let run = drawn_members(stack, group);
            let run: Vec<_> = run
                .into_iter()
                .skip_while(|id| claimed.contains(id))
                .take_while(|id| !claimed.contains(id))
                .collect();
            claimed.extend(run.iter().copied());
            if let Some(first) = run.first() {
                starts.entry(*first).or_default().push(group.id);
            }
            order.children.insert(group.id, run);
        }
        for id in stack {
            order.root.extend(starts.remove(id).into_iter().flatten());
            if !claimed.contains(id) {
                order.root.push(*id);
            }
        }
        order.root.extend(
            groups
                .iter()
                .filter(|g| order.children[&g.id].is_empty())
                .map(|g| g.id),
        );
        order
    }

    pub fn spans(comp: &Composition) -> Result<Vec<GroupSpan>, OpError> {
        if comp.groups.is_empty() {
            return Ok(Vec::new());
        }
        let order = Self::read(comp)?;
        Ok(order.flatten(comp)?.1)
    }

    pub fn live_spans(comp: &Composition) -> Vec<(GroupSpan, &LayerGroup)> {
        let live: HashMap<_, _> = comp
            .groups
            .iter()
            .filter(|group| header_live(group))
            .map(|group| (group.id, group))
            .collect();
        if live.is_empty() {
            return Vec::new();
        }
        Self::spans(comp)
            .unwrap_or_default()
            .into_iter()
            .filter(|span| span.start < span.end)
            .filter_map(|span| live.get(&span.id).map(|&group| (span, group)))
            .collect()
    }

    pub fn add_above(
        comp: &Composition,
        original: Uuid,
        layer: Layer,
    ) -> Result<crate::ops::Op, OpError> {
        Self::add_beside(comp, original, vec![layer], 0)
    }

    pub fn add_below(
        comp: &Composition,
        original: Uuid,
        layer: Layer,
    ) -> Result<crate::ops::Op, OpError> {
        Self::add_beside(comp, original, vec![layer], 1)
    }

    pub fn add_beside(
        comp: &Composition,
        original: Uuid,
        layers: Vec<Layer>,
        below: usize,
    ) -> Result<crate::ops::Op, OpError> {
        use crate::ops::Op;
        let index = comp
            .layers
            .iter()
            .position(|l| l.id == original)
            .ok_or(OpError::UnknownLayer)?;
        let ids: Vec<_> = layers.iter().map(|layer| layer.id).collect();
        let mut ops: Vec<_> = (index + below..)
            .zip(layers)
            .map(|(index, layer)| Op::AddLayer {
                comp: comp.id,
                index,
                layer: Box::new(layer),
            })
            .collect();
        let mut order = Self::read(comp)?;
        if let Some(at) = order.position(original).filter(|at| at.parent.is_some()) {
            let beside = GroupPosition {
                index: at.index + below,
                ..at
            };
            order.insert(beside, &ids)?;
            ops.push(Op::SetGroupOrder {
                comp: comp.id,
                order: Box::new(order),
            });
        }
        Ok(match ops.len() {
            1 => ops.remove(0),
            _ => Op::Batch { ops },
        })
    }

    pub fn copies_above(
        comp: &Composition,
        copies: &[(Uuid, Uuid)],
    ) -> Result<Option<crate::ops::Op>, OpError> {
        if comp.groups.is_empty() {
            return Ok(None);
        }
        let mut order = Self::read(comp)?;
        for &(original, id) in copies {
            let at = order.position(original).ok_or(OpError::UnknownLayer)?;
            order.insert(at, &[id])?;
        }
        Ok(Some(crate::ops::Op::SetGroupOrder {
            comp: comp.id,
            order: Box::new(order),
        }))
    }

    pub fn replace(
        comp: &Composition,
        original: Uuid,
        layer: Layer,
    ) -> Result<Vec<crate::ops::Op>, OpError> {
        use crate::ops::Op;
        let index = comp
            .layers
            .iter()
            .position(|l| l.id == original)
            .ok_or(OpError::UnknownLayer)?;
        let id = layer.id;
        let mut ops = vec![
            Op::RemoveLayer {
                comp: comp.id,
                layer: original,
            },
            Op::AddLayer {
                comp: comp.id,
                index,
                layer: Box::new(layer),
            },
        ];
        let mut order = Self::read(comp)?;
        if let Some(at) = order.position(original).filter(|at| at.parent.is_some()) {
            order.remove(original)?;
            order.insert(at, &[id])?;
            ops.push(Op::SetGroupOrder {
                comp: comp.id,
                order: Box::new(order),
            });
        }
        Ok(ops)
    }

    pub fn duplicate_group(
        comp: &Composition,
        id: Uuid,
        follow: impl FnOnce(&[Layer], &mut [Layer]),
    ) -> Result<(Uuid, crate::ops::Op), OpError> {
        use crate::ops::Op;
        let mut order = Self::read(comp)?;
        let at = order.position(id).ok_or(OpError::UnknownGroup)?;
        let (_, spans) = order.flatten(comp)?;
        let first = spans
            .iter()
            .position(|s| s.id == id)
            .ok_or(OpError::UnknownGroup)?;
        let root = spans[first];
        let originals = comp
            .layers
            .get(root.start..root.end)
            .ok_or(OpError::InvalidGroup)?;
        let by_id: HashMap<_, _> = comp.groups.iter().map(|g| (g.id, g)).collect();
        let groups: Vec<_> = std::iter::once(&root)
            .chain(
                spans[first + 1..]
                    .iter()
                    .take_while(|s| s.depth > root.depth),
            )
            .map(|s| by_id.get(&s.id).copied().ok_or(OpError::InvalidGroup))
            .collect::<Result<_, _>>()?;
        let mut layers = originals.to_vec();
        let mut copies: Vec<_> = groups.iter().copied().cloned().collect();
        crate::edits::identity::renew_group(&mut layers, &mut copies);
        follow(originals, &mut layers);
        let mut there = comp.layers.clone();
        for layer in &mut layers {
            crate::fx::names::name_layer_copy(&there, layer);
            there.push(layer.clone());
        }
        let ids: HashMap<_, _> = originals
            .iter()
            .map(|l| l.id)
            .zip(layers.iter().map(|l| l.id))
            .chain(groups.iter().map(|g| g.id).zip(copies.iter().map(|g| g.id)))
            .collect();
        let copy = copies.first_mut().ok_or(OpError::InvalidGroup)?;
        let new_id = copy.id;
        copy.name.push_str(" copy");
        order.insert(at, &[new_id])?;
        let mut ops = Vec::with_capacity(copies.len() + 2);
        let mut append = Vec::with_capacity(layers.len());
        let mut locks = Vec::new();
        for (i, mut layer) in layers.into_iter().enumerate() {
            if std::mem::take(&mut layer.switches.locked) {
                locks.push(Op::SetLayerLocked {
                    comp: comp.id,
                    layer: layer.id,
                    locked: true,
                });
            }
            append.push(Op::AddLayer {
                comp: comp.id,
                index: comp.layers.len() + i,
                layer: Box::new(layer),
            });
        }
        if !append.is_empty() {
            ops.push(Op::Batch { ops: append });
        }
        ops.extend(locks);
        for (i, (original, mut group)) in groups.iter().zip(copies).enumerate() {
            let children = order
                .siblings(Some(original.id))
                .ok_or(OpError::InvalidGroup)?
                .iter()
                .map(|child| ids.get(child).copied().ok_or(OpError::InvalidGroup))
                .collect::<Result<Vec<_>, _>>()?;
            order.children.insert(group.id, children);
            group.members.clear();
            group.position = Some(GroupPosition {
                parent: None,
                index: 0,
            });
            ops.push(Op::GroupLayers {
                comp: comp.id,
                index: comp.groups.len() + i,
                group: Box::new(group),
            });
        }
        ops.push(Op::SetGroupOrder {
            comp: comp.id,
            order: Box::new(order),
        });
        Ok((new_id, Op::Batch { ops }))
    }

    pub fn delete_group(comp: &Composition, id: Uuid) -> Result<crate::ops::Op, OpError> {
        use crate::ops::Op;
        let spans = Self::spans(comp)?;
        let first = spans
            .iter()
            .position(|s| s.id == id)
            .ok_or(OpError::UnknownGroup)?;
        let root = spans[first];
        let layers = comp
            .layers
            .get(root.start..root.end)
            .ok_or(OpError::InvalidGroup)?;
        let inside = spans[first + 1..]
            .iter()
            .take_while(|s| s.depth > root.depth)
            .count();
        let innermost_first = spans[first..=first + inside].iter().rev();
        let removed = layers.iter().map(|l| l.id).collect();
        let ops = crate::edits::layers::let_go(comp, &removed)
            .into_iter()
            .chain(layers.iter().map(|layer| Op::RemoveLayer {
                comp: comp.id,
                layer: layer.id,
            }))
            .chain(innermost_first.map(|s| Op::UngroupLayers {
                comp: comp.id,
                group: s.id,
            }))
            .collect();
        Ok(Op::Batch { ops })
    }

    pub fn layer_members(comp: &Composition, id: Uuid) -> Result<&[Layer], OpError> {
        let Some(span) = Self::spans(comp)?.into_iter().find(|span| span.id == id) else {
            return Err(OpError::UnknownGroup);
        };
        comp.layers
            .get(span.start..span.end)
            .ok_or(OpError::InvalidGroup)
    }

    pub fn restrict_to_layers(full: &Composition, subset: &mut Composition) -> Result<(), OpError> {
        if !full.groups.iter().any(|group| {
            group.position.is_some() && (header_live(group) || super::retime::active(group))
        }) {
            return Ok(());
        }
        let mut order = Self::read(full)?;
        let layers: HashSet<_> = subset.layers.iter().map(|layer| layer.id).collect();
        let groups: HashSet<_> = order.children.keys().copied().collect();
        let keep = |id: &Uuid| layers.contains(id) || groups.contains(id);
        order.root.retain(keep);
        for siblings in order.children.values_mut() {
            siblings.retain(keep);
        }
        order.apply(subset)
    }

    pub fn whole(comp: &Composition, layers: &HashSet<Uuid>) -> Result<HashSet<Uuid>, OpError> {
        let mut whole = HashSet::new();
        for span in Self::spans(comp)? {
            let held = comp.layers.get(span.start..span.end).unwrap_or_default();
            if !held.is_empty() && held.iter().all(|layer| layers.contains(&layer.id)) {
                whole.insert(span.id);
            }
        }
        Ok(whole)
    }

    pub fn holding<'c>(comp: &'c Composition, layers: &HashSet<Uuid>) -> Vec<&'c LayerGroup> {
        let spans = Self::spans(comp).unwrap_or_default();
        let holds = |span: &GroupSpan| {
            let held = comp.layers.get(span.start..span.end).unwrap_or_default();
            held.iter().any(|layer| layers.contains(&layer.id))
        };
        let held: HashSet<_> = spans.iter().filter(|s| holds(s)).map(|s| s.id).collect();
        let groups = comp.groups.iter();
        groups.filter(|group| held.contains(&group.id)).collect()
    }

    pub fn keep(
        full: &Composition,
        part: &mut Composition,
        groups: &HashSet<Uuid>,
    ) -> Result<(), OpError> {
        let layers = part.layers.iter().map(|layer| layer.id).collect();
        let order = Self::read(full)?.keep_only(groups, &layers)?;
        part.groups.retain(|group| groups.contains(&group.id));
        order.apply(part)
    }

    pub fn innermost_first(
        comp: &Composition,
        layers: &HashSet<Uuid>,
    ) -> Result<Vec<LayerGroup>, OpError> {
        let order = Self::read(comp)?;
        let (_, mut spans) = order.flatten(comp)?;
        spans.sort_by_key(|span| std::cmp::Reverse(span.depth));
        let mut kept = layers.clone();
        let mut out = Vec::new();
        for span in spans {
            let children = order.siblings(Some(span.id)).unwrap_or_default();
            let members: Vec<_> = children
                .iter()
                .copied()
                .filter(|id| kept.contains(id))
                .collect();
            let group = comp.groups.iter().find(|group| group.id == span.id);
            if let (false, Some(group)) = (members.is_empty(), group) {
                kept.insert(span.id);
                out.push(LayerGroup {
                    members,
                    position: None,
                    ..group.clone()
                });
            }
        }
        Ok(out)
    }

    fn flatten(&self, comp: &Composition) -> Result<(Vec<Uuid>, Vec<GroupSpan>), OpError> {
        let group_ids: HashSet<_> = comp.groups.iter().map(|group| group.id).collect();
        let layer_ids: HashSet<_> = comp.layers.iter().map(|layer| layer.id).collect();
        if group_ids.len() != comp.groups.len()
            || layer_ids.len() != comp.layers.len()
            || self.children.len() != group_ids.len()
            || self
                .children
                .keys()
                .any(|id| !group_ids.contains(id) || layer_ids.contains(id))
        {
            return Err(OpError::InvalidGroup);
        }

        let mut visited = HashSet::new();
        let mut stack = Vec::with_capacity(comp.layers.len());
        let mut spans = Vec::<GroupSpan>::with_capacity(comp.groups.len());
        let mut levels = vec![(self.root.iter(), None::<usize>)];
        while let Some((siblings, span)) = levels.last_mut() {
            if let Some(&id) = siblings.next() {
                if !visited.insert(id) {
                    return Err(OpError::InvalidGroup);
                }
                if let Some(children) = self.children.get(&id) {
                    let index = spans.len();
                    spans.push(GroupSpan {
                        id,
                        parent: span.map(|index| spans[index].id),
                        start: stack.len(),
                        end: stack.len(),
                        depth: levels.len() - 1,
                    });
                    levels.push((children.iter(), Some(index)));
                } else if layer_ids.contains(&id) {
                    stack.push(id);
                } else {
                    return Err(OpError::InvalidGroup);
                }
            } else {
                if let Some(index) = *span {
                    spans[index].end = stack.len();
                }
                levels.pop();
            }
        }
        if visited.len() != layer_ids.len() + group_ids.len() {
            return Err(OpError::InvalidGroup);
        }
        Ok((stack, spans))
    }

    pub(crate) fn apply(&self, comp: &mut Composition) -> Result<(), OpError> {
        let (stack, _) = self.flatten(comp)?;
        if !comp
            .layers
            .iter()
            .map(|layer| layer.id)
            .eq(stack.iter().copied())
        {
            let ranks: HashMap<_, _> = stack
                .into_iter()
                .enumerate()
                .map(|(index, id)| (id, index))
                .collect();
            comp.layers
                .sort_unstable_by_key(|layer| ranks.get(&layer.id).copied());
        }
        self.write_groups(&mut comp.groups);
        Ok(())
    }

    fn write_groups(&self, groups: &mut [LayerGroup]) {
        let positions: HashMap<_, _> = std::iter::once((None, &self.root))
            .chain(
                self.children
                    .iter()
                    .map(|(&parent, children)| (Some(parent), children)),
            )
            .flat_map(|(parent, children)| {
                children.iter().enumerate().filter_map(move |(index, &id)| {
                    self.children
                        .contains_key(&id)
                        .then_some((id, GroupPosition { parent, index }))
                })
            })
            .collect();
        for group in groups {
            group.position = positions.get(&group.id).copied();
            group.members.clear();
            if let Some(children) = self.children.get(&group.id) {
                group.members.extend(
                    children
                        .iter()
                        .copied()
                        .filter(|id| !self.children.contains_key(id)),
                );
            }
        }
    }

    pub fn migrate(comp: &mut Composition) {
        if comp.groups.is_empty()
            || comp.groups.iter().all(|g| g.position.is_some()) && Self::read(comp).is_ok()
        {
            return;
        }
        let stack: Vec<_> = comp.layers.iter().map(|layer| layer.id).collect();
        let mut used: HashSet<_> = stack.iter().copied().collect();
        for group in &mut comp.groups {
            while !used.insert(group.id) {
                group.id = Uuid::now_v7();
            }
        }
        Self::legacy(&stack, &comp.groups).write_groups(&mut comp.groups);
    }

    fn siblings_mut(&mut self, parent: Option<Uuid>) -> Option<&mut Vec<Uuid>> {
        match parent {
            Some(id) => self.children.get_mut(&id),
            None => Some(&mut self.root),
        }
    }

    pub fn position(&self, id: Uuid) -> Option<GroupPosition> {
        self.first_of(&[id])
    }

    fn first_of(&self, ids: &[Uuid]) -> Option<GroupPosition> {
        std::iter::once((None, &self.root))
            .chain(
                self.children
                    .iter()
                    .map(|(&parent, children)| (Some(parent), children)),
            )
            .find_map(|(parent, siblings)| {
                siblings
                    .iter()
                    .position(|entry| ids.contains(entry))
                    .map(|index| GroupPosition { parent, index })
            })
    }

    pub fn siblings(&self, parent: Option<Uuid>) -> Option<&[Uuid]> {
        match parent {
            Some(id) => self.children.get(&id).map(Vec::as_slice),
            None => Some(&self.root),
        }
    }

    pub(crate) fn insert(&mut self, at: GroupPosition, ids: &[Uuid]) -> Result<(), OpError> {
        let siblings = self.siblings_mut(at.parent).ok_or(OpError::UnknownGroup)?;
        if at.index > siblings.len() {
            return Err(OpError::BadIndex);
        }
        siblings.splice(at.index..at.index, ids.iter().copied());
        Ok(())
    }

    pub(crate) fn append(&mut self, layers: &[Layer]) {
        self.root.extend(layers.iter().map(|layer| layer.id));
    }

    pub(crate) fn insert_layer(
        &mut self,
        before: Option<Uuid>,
        previous: Option<Uuid>,
        layer: Uuid,
    ) -> Result<(), OpError> {
        let mut at = before
            .and_then(|id| self.position(id))
            .unwrap_or(GroupPosition {
                parent: None,
                index: self.root.len(),
            });
        let mut previous_parent = previous
            .and_then(|id| self.position(id))
            .and_then(|pos| pos.parent);
        let mut ancestors = HashSet::new();
        while let Some(id) = previous_parent {
            if !ancestors.insert(id) {
                return Err(OpError::InvalidGroup);
            }
            previous_parent = self.position(id).and_then(|pos| pos.parent);
        }
        while let Some(parent) = at.parent {
            if ancestors.contains(&parent) {
                break;
            }
            at = self.position(parent).ok_or(OpError::InvalidGroup)?;
        }
        self.insert(at, &[layer])
    }

    pub(crate) fn remove(&mut self, id: Uuid) -> Result<GroupPosition, OpError> {
        let position = self.position(id).ok_or(OpError::InvalidGroup)?;
        let siblings = self
            .siblings_mut(position.parent)
            .ok_or(OpError::InvalidGroup)?;
        siblings.remove(position.index);
        Ok(position)
    }

    pub(crate) fn create(&mut self, group: &LayerGroup) -> Result<(), OpError> {
        let position = match group.position {
            Some(position) => position,
            None => self.first_of(&group.members).ok_or(OpError::InvalidGroup)?,
        };
        let siblings = self
            .siblings_mut(position.parent)
            .ok_or(OpError::UnknownGroup)?;
        let end = position
            .index
            .checked_add(group.members.len())
            .ok_or(OpError::BadIndex)?;
        let run = siblings
            .get(position.index..end)
            .ok_or(OpError::InvalidGroup)?;
        let members: HashSet<_> = group.members.iter().copied().collect();
        if members.len() != run.len() || !run.iter().all(|id| members.contains(id)) {
            return Err(OpError::InvalidGroup);
        }
        let children = siblings.splice(position.index..end, [group.id]).collect();
        self.children.insert(group.id, children);
        Ok(())
    }

    pub(crate) fn dissolve(&mut self, id: Uuid) -> Result<GroupPosition, OpError> {
        let position = self.remove(id)?;
        let children = self.children.remove(&id).ok_or(OpError::UnknownGroup)?;
        self.insert(position, &children)?;
        Ok(position)
    }

    pub(crate) fn keep_only(
        mut self,
        groups: &HashSet<Uuid>,
        layers: &HashSet<Uuid>,
    ) -> Result<Self, OpError> {
        let others: Vec<_> = self.children.keys().copied().collect();
        for id in others.into_iter().filter(|id| !groups.contains(id)) {
            self.dissolve(id)?;
        }
        let kept = |id: &Uuid| groups.contains(id) || layers.contains(id);
        self.root.retain(kept);
        for siblings in self.children.values_mut() {
            siblings.retain(kept);
        }
        Ok(self)
    }

    pub(crate) fn move_entries(
        &mut self,
        comp: &Composition,
        ids: &[Uuid],
        at: GroupPosition,
    ) -> Result<(), OpError> {
        let selected: HashSet<_> = ids.iter().copied().collect();
        if selected.is_empty() || selected.len() != ids.len() {
            return Err(OpError::InvalidGroup);
        }
        let (stack, spans) = self.flatten(comp)?;
        let by_group: HashMap<_, _> = spans.into_iter().map(|span| (span.id, span)).collect();
        let parents: HashMap<_, _> = self
            .children
            .iter()
            .flat_map(|(&parent, children)| children.iter().map(move |&child| (child, parent)))
            .collect();
        let locked: HashSet<_> = comp
            .layers
            .iter()
            .filter(|layer| layer.switches.locked)
            .map(|layer| layer.id)
            .collect();
        for &id in ids {
            if locked.contains(&id)
                || by_group.get(&id).is_some_and(|span| {
                    stack[span.start..span.end]
                        .iter()
                        .any(|member| locked.contains(member))
                })
            {
                return Err(OpError::LayerLocked);
            }
            if !parents.contains_key(&id) && !self.root.contains(&id) {
                return Err(OpError::InvalidGroup);
            }
            let mut owner = parents.get(&id);
            while let Some(parent) = owner {
                if selected.contains(parent) {
                    return Err(OpError::InvalidGroup);
                }
                owner = parents.get(parent);
            }
        }
        let ordered: Vec<_> = {
            let mut pending: Vec<_> = self.root.iter().rev().copied().collect();
            let mut ordered = Vec::with_capacity(ids.len());
            while let Some(id) = pending.pop() {
                if selected.contains(&id) {
                    ordered.push(id);
                } else if let Some(children) = self.children.get(&id) {
                    pending.extend(children.iter().rev().copied());
                }
            }
            ordered
        };
        self.root.retain(|id| !selected.contains(id));
        for children in self.children.values_mut() {
            children.retain(|id| !selected.contains(id));
        }
        self.insert(at, &ordered)?;
        Ok(())
    }
}
