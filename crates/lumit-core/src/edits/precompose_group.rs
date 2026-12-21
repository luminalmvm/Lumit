use std::collections::HashSet;

use lumit_core::fx::styles::{normalise_styles, style_index};
use lumit_core::group::{
    header_live,
    order::GroupOrder,
    retime::{active, GroupClocks},
    GroupPosition, LayerGroup,
};
use lumit_core::model::{BlendMode, Composition, EffectInstance, EffectValue, Layer};
use lumit_core::ops::{Op, OpError};
use uuid::Uuid;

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
        for layer in &comp.layers {
            let moving = self.contains(&layer.id);
            if moving
                && (layer.is_3d()
                    || layer.is_adjustment()
                    || !isolated && layer.blend != BlendMode::Normal)
            {
                return Err(OpError::InvalidGroup);
            }
            if crosses(&layer.effects, |id| self.contains(&id) != moving) {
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
                id != group.id && self.contains(&id) != moving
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
        for copy in copies {
            let index = self
                .order
                .siblings(None)
                .ok_or(OpError::InvalidGroup)?
                .len();
            self.order.insert(
                GroupPosition {
                    parent: None,
                    index,
                },
                &[copy.id],
            )?;
        }
        Ok(Op::SetGroupOrder {
            comp,
            order: Box::new(self.order),
        })
    }
}

fn crosses(effects: &[EffectInstance], crosses_boundary: impl Fn(Uuid) -> bool) -> bool {
    effects
        .iter()
        .flat_map(|effect| &effect.params)
        .any(|param| matches!(param.value, EffectValue::Layer(Some(id)) if crosses_boundary(id)))
}

fn copy_is_local(layer: &Layer) -> bool {
    !layer.is_3d() && !layer.is_adjustment() && !crosses(&layer.effects, |_| true)
}
