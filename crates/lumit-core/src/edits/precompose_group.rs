use std::collections::HashSet;

use lumit_core::fx::styles::{normalise_styles, style_index};
use lumit_core::group::{
    header_live,
    order::{GroupOrder, GroupSpan},
    retime::{active, GroupClocks},
    GroupPosition, LayerGroup,
};
use lumit_core::model::{BlendMode, Composition, EffectInstance, EffectValue, Layer};
use lumit_core::ops::{Op, OpError};
use uuid::Uuid;

use super::link_copies::clips;
use super::LinkCopies;

pub(super) struct GroupPack {
    position: GroupPosition,
    groups: Vec<LayerGroup>,
    members: HashSet<Uuid>,
    order: GroupOrder,
}

pub(super) struct RootHeader {
    pub(super) effects: Vec<EffectInstance>,
    pub(super) styles: Vec<EffectInstance>,
    pub(super) label: u8,
}

impl GroupPack {
    pub(super) fn new(comp: &Composition, group: Uuid) -> Result<Self, OpError> {
        let order = GroupOrder::read(comp)?;
        let position = order.position(group).ok_or(OpError::UnknownGroup)?;
        let spans = GroupOrder::spans(comp)?;
        let first = spans
            .iter()
            .position(|span| span.id == group)
            .ok_or(OpError::UnknownGroup)?;
        let span = spans[first];
        let layers = &comp.layers[span.start..span.end];
        if layers.is_empty() {
            return Err(OpError::UnknownLayer);
        }
        if layers.iter().any(|layer| layer.switches.locked) {
            return Err(OpError::LayerLocked);
        }
        let members: HashSet<_> = layers.iter().map(|layer| layer.id).collect();
        let groups = std::iter::once(&span)
            .chain(
                spans[first + 1..]
                    .iter()
                    .take_while(|child| child.depth > span.depth),
            )
            .map(|child| {
                let mut group = comp
                    .groups
                    .iter()
                    .find(|group| group.id == child.id)
                    .cloned()
                    .ok_or(OpError::InvalidGroup)?;
                group.position = if child.id == span.id {
                    Some(GroupPosition {
                        parent: None,
                        index: 0,
                    })
                } else {
                    order.position(child.id)
                };
                group.members = order
                    .siblings(Some(child.id))
                    .ok_or(OpError::InvalidGroup)?
                    .iter()
                    .filter(|id| members.contains(id))
                    .copied()
                    .collect();
                Ok(group)
            })
            .collect::<Result<Vec<_>, OpError>>()?;
        Ok(Self {
            position,
            groups,
            members,
            order,
        })
    }

    pub(super) fn contains(&self, id: &Uuid) -> bool {
        self.members.contains(id)
    }

    pub(super) fn validate(&self, comp: &Composition, copies: &LinkCopies) -> Result<(), OpError> {
        let mut ancestor = self.position.parent;
        let mut ancestors = HashSet::new();
        while let Some(id) = ancestor {
            let group = comp
                .groups
                .iter()
                .find(|group| group.id == id)
                .ok_or(OpError::InvalidGroup)?;
            if group.pass_through && header_live(group) {
                return Err(OpError::InvalidGroup);
            }
            if active(group) {
                ancestors.insert(id);
            }
            ancestor = self.order.position(id).and_then(|position| position.parent);
        }
        let isolated = self
            .groups
            .first()
            .is_some_and(|group| !group.pass_through && header_live(group));
        let clocks = GroupClocks::new(comp);
        let packed = comp.layers.iter().filter(|l| self.contains(&l.id));
        let within: HashSet<Uuid> = packed
            .flat_map(|l| clips(l).iter().map(|c| c.id).chain([l.id]))
            .collect();
        for layer in &comp.layers {
            let moving = self.contains(&layer.id);
            if moving
                && (layer.is_3d()
                    || layer.is_adjustment()
                    || !isolated && layer.blend != BlendMode::Normal)
            {
                return Err(OpError::InvalidGroup);
            }
            if crosses(worn(layer), |id| within.contains(&id) != moving) {
                return Err(OpError::InvalidGroup);
            }
            let inside = copies.inside_ids.contains_key(&layer.id);
            let outside = copies.outside_ids.contains_key(&layer.id);
            if inside || outside {
                let source_clocks = clocks.groups(layer.id);
                let clocks_match = if inside && !outside {
                    source_clocks.len() == ancestors.len()
                        && source_clocks
                            .iter()
                            .all(|group| ancestors.contains(&group.id))
                } else {
                    source_clocks.is_empty()
                };
                if !clocks_match || layer.matte.is_some() || !copy_is_local(layer) {
                    return Err(OpError::InvalidGroup);
                }
            }
        }
        for group in &comp.groups {
            let moving = self.groups.iter().any(|held| held.id == group.id);
            if crosses(&group.effects, |id| {
                id != group.id && within.contains(&id) != moving
            }) {
                return Err(OpError::InvalidGroup);
            }
        }
        Ok(())
    }

    pub(super) fn groups(&self) -> Vec<LayerGroup> {
        self.groups.clone()
    }

    pub(super) fn without_root(&self) -> Result<(Vec<LayerGroup>, RootHeader), OpError> {
        let (root, children) = self.groups.split_first().ok_or(OpError::InvalidGroup)?;
        if active(root)
            || root.pass_through && header_live(root)
            || crosses(&root.effects, |_| true)
        {
            return Err(OpError::InvalidGroup);
        }
        let groups = children
            .iter()
            .cloned()
            .map(|mut group| {
                if let Some(position) = &mut group.position {
                    if position.parent == Some(root.id) {
                        position.parent = None;
                    }
                }
                group
            })
            .collect();
        let (mut styles, effects): (Vec<_>, Vec<_>) = root
            .effects
            .iter()
            .cloned()
            .partition(|effect| style_index(&effect.effect.match_name).is_some());
        normalise_styles(&mut styles);
        Ok((
            groups,
            RootHeader {
                effects,
                styles,
                label: root.label,
            },
        ))
    }

    pub(super) fn dissolve(&mut self, comp: Uuid, ops: &mut Vec<Op>) -> Result<(), OpError> {
        for group in &self.groups {
            self.order.dissolve(group.id)?;
            ops.push(Op::UngroupLayers {
                comp,
                group: group.id,
            });
        }
        for id in &self.members {
            self.order.remove(*id)?;
        }
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        comp: Uuid,
        precomp: Uuid,
        copies: &[Layer],
    ) -> Result<Op, OpError> {
        self.order.insert(self.position, &[precomp])?;
        at_the_end(&mut self.order, copies)?;
        Ok(Op::SetGroupOrder {
            comp,
            order: Box::new(self.order),
        })
    }
}

pub(super) struct Nested {
    order: GroupOrder,
    at: GroupPosition,
    groups: Vec<LayerGroup>,
    layers: HashSet<Uuid>,
}

impl Nested {
    pub(super) fn new(comp: &Composition, packed: &[Layer]) -> Result<Self, OpError> {
        let layers: HashSet<_> = packed.iter().map(|layer| layer.id).collect();
        let stack = |id| comp.layers.iter().position(|layer| layer.id == id);
        let first = packed.first().and_then(|layer| stack(layer.id));
        let last = packed.last().and_then(|layer| stack(layer.id));
        let (Some(first), Some(last)) = (first, last) else {
            return Err(OpError::UnknownLayer);
        };
        let order = GroupOrder::read(comp)?;
        let spans = GroupOrder::spans(comp)?;
        let home = spans
            .iter()
            .filter(|span| span.start <= first && last < span.end)
            .max_by_key(|span| span.depth);
        let inside = home.map_or(0, |span| span.depth + 1);
        let filled = |span: &GroupSpan| {
            let held = comp.layers.get(span.start..span.end).unwrap_or_default();
            !held.is_empty() && held.iter().all(|layer| layers.contains(&layer.id))
        };
        let mut taken = HashSet::new();
        for span in spans.iter().filter(|span| span.depth >= inside) {
            if span.parent.is_some_and(|id| taken.contains(&id)) || filled(span) {
                taken.insert(span.id);
            }
        }
        let topmost = spans
            .iter()
            .find(|span| span.depth == inside && (span.start..span.end).contains(&first));
        let at = match topmost {
            Some(span) => order.position(span.id).map(|at| GroupPosition {
                index: at.index + usize::from(span.start < first),
                ..at
            }),
            None => order.position(comp.layers[first].id),
        };
        Ok(Self {
            at: at.ok_or(OpError::InvalidGroup)?,
            groups: spans
                .iter()
                .filter(|span| taken.contains(&span.id))
                .filter_map(|span| comp.groups.iter().find(|group| group.id == span.id))
                .cloned()
                .collect(),
            order,
            layers,
        })
    }

    pub(super) fn keyed(&self) -> bool {
        self.groups
            .iter()
            .any(|group| active(group) || !group.effects.is_empty())
    }

    pub(super) fn fill(&self, inner: &mut Composition, copies: &[Layer]) -> Result<(), OpError> {
        if self.groups.is_empty() {
            return Ok(());
        }
        inner.groups = self.groups.clone();
        let groups = self.groups.iter().map(|group| group.id).collect();
        let mut order = self.order.clone().keep_only(&groups, &self.layers)?;
        at_the_end(&mut order, copies)?;
        order.apply(inner)
    }

    pub(super) fn dissolve(&mut self, comp: Uuid, ops: &mut Vec<Op>) -> Result<(), OpError> {
        for group in &self.groups {
            self.order.dissolve(group.id)?;
            ops.push(Op::UngroupLayers {
                comp,
                group: group.id,
            });
        }
        for id in &self.layers {
            self.order.remove(*id)?;
        }
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        comp: Uuid,
        precomp: Uuid,
        copies: &[Layer],
    ) -> Result<Op, OpError> {
        self.order.insert(self.at, &[precomp])?;
        at_the_end(&mut self.order, copies)?;
        Ok(Op::SetGroupOrder {
            comp,
            order: Box::new(self.order),
        })
    }
}

fn at_the_end(order: &mut GroupOrder, copies: &[Layer]) -> Result<(), OpError> {
    let index = order.siblings(None).map_or(0, <[_]>::len);
    let ids: Vec<_> = copies.iter().map(|copy| copy.id).collect();
    order.insert(
        GroupPosition {
            parent: None,
            index,
        },
        &ids,
    )
}

fn worn(layer: &Layer) -> impl Iterator<Item = &EffectInstance> {
    let clips = clips(layer).iter().flat_map(|clip| clip.stored_effects());
    layer.effects.iter().chain(clips)
}

fn crosses<'a>(
    effects: impl IntoIterator<Item = &'a EffectInstance>,
    crosses_boundary: impl Fn(Uuid) -> bool,
) -> bool {
    effects
        .into_iter()
        .flat_map(|effect| &effect.params)
        .any(|param| matches!(param.value, EffectValue::Layer(Some(id)) if crosses_boundary(id)))
}

fn copy_is_local(layer: &Layer) -> bool {
    !layer.is_3d() && !layer.is_adjustment() && !crosses(worn(layer), |_| true)
}
