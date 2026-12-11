//! A comp's layer groups as the Timeline's read model holds them.

use uuid::Uuid;

use super::{BridgeGroupDrop, BridgeLayerGroup};
use lumit_core::group::{order::GroupOrder, GroupPosition, LayerGroup};
use lumit_core::model::Composition;
use lumit_core::ops::{Op, OpError};

/// The comp's groups as the Timeline draws them — resolved once per read
/// model, never per row.
pub(super) fn read_groups(comp: &Composition) -> Vec<BridgeLayerGroup> {
    let groups: std::collections::HashMap<_, _> = comp.groups.iter().map(|g| (g.id, g)).collect();
    GroupOrder::spans(comp)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|span| {
            let g = groups.get(&span.id)?;
            let held = comp.layers.get(span.start..span.end)?;
            let members: Vec<Uuid> = held.iter().map(|layer| layer.id).collect();
            // An empty group answers a zero span and switch faces that are all
            // on: it draws no row at all, so nothing reads either, and "all of
            // nothing is on" is the honest answer to an `all()` over none.
            Some(BridgeLayerGroup {
                id: g.id,
                name: g.name.clone(),
                parent: span.parent,
                stack_index: span.start as u32,
                depth: span.depth as u32,
                pass_through: g.pass_through,
                retime: g.retime.as_ref().map(|curve| crate::api::effect::BridgeScalar::read_at(
                    curve, lumit_core::time::Rational::ZERO)),
                can_pass_through: g.effects.iter().all(|effect| {
                    lumit_core::group::supports_pass_through(&effect.effect.match_name)
                }),
                label: g.label,
                in_frame: held
                    .iter()
                    .map(|l| comp.frame_rate.frame_at(l.in_point))
                    .min()
                    .unwrap_or(0),
                out_frame: held
                    .iter()
                    .map(|l| comp.frame_rate.frame_at(l.out_point))
                    .max()
                    .unwrap_or(0),
                visible: held.iter().all(|l| l.switches.visible),
                audible: held.iter().all(|l| l.switches.audible),
                solo: held.iter().all(|l| l.switches.solo),
                locked: held.iter().all(|l| l.switches.locked),
                members,
                // Resolve time is comp time: a group has no start
                // offset, so the listing's offset is zero.
                effects: g
                    .effects
                    .iter()
                    .map(|e| {
                        crate::api::effect::read_instance_info(
                            e,
                            lumit_core::time::Rational::ZERO,
                            false,
                        )
                    })
                    .collect(),
            })
        })
        .collect()
}

pub(super) fn create_group(
    comp: &Composition,
    before: Option<Uuid>,
    name: String,
) -> Result<(Uuid, Op), OpError> {
    let order = GroupOrder::read(comp)?;
    let position = match before {
        Some(id) => order.position(id).ok_or(OpError::InvalidGroup)?,
        None => GroupPosition {
            parent: None,
            index: 0,
        },
    };
    let id = Uuid::now_v7();
    Ok((
        id,
        Op::GroupLayers {
            comp: comp.id,
            index: comp.groups.len(),
            group: Box::new(LayerGroup {
                id,
                name,
                label: 0,
                position: Some(position),
                pass_through: true,
                retime: None,
                members: Vec::new(),
                effects: Vec::new(),
            }),
        },
    ))
}

pub(super) fn move_group_entries(
    comp: &Composition,
    entries: Vec<Uuid>,
    target: Uuid,
    drop: BridgeGroupDrop,
) -> Result<Option<Op>, OpError> {
    if entries.is_empty() || (drop != BridgeGroupDrop::Outside && entries.contains(&target)) {
        return Ok(None);
    }
    let order = GroupOrder::read(comp)?;
    let anchor = order.position(target).ok_or(OpError::InvalidGroup)?;
    let (parent, limit) = match drop {
        BridgeGroupDrop::Inside => (Some(target), usize::MAX),
        BridgeGroupDrop::Before => (anchor.parent, anchor.index),
        BridgeGroupDrop::After => (anchor.parent, anchor.index + 1),
        BridgeGroupDrop::Outside => {
            let Some(parent) = anchor.parent else {
                return Ok(None);
            };
            let outer = order.position(parent).ok_or(OpError::InvalidGroup)?;
            (outer.parent, outer.index + 1)
        }
    };
    let siblings = order.siblings(parent).ok_or(OpError::UnknownGroup)?;
    let selected: std::collections::HashSet<_> = entries.iter().copied().collect();
    let index = siblings
        .iter()
        .take(limit)
        .filter(|id| !selected.contains(id))
        .count();
    let current: Vec<_> = siblings
        .iter()
        .copied()
        .filter(|id| selected.contains(id))
        .collect();
    if current.len() == entries.len()
        && siblings.get(index..index + current.len()) == Some(current.as_slice())
    {
        return Ok(None);
    }
    Ok(Some(Op::MoveGroupEntries {
        comp: comp.id,
        entries,
        position: GroupPosition { parent, index },
    }))
}
