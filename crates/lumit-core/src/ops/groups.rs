use super::{Op, OpError};
use crate::group::{order::GroupOrder, GroupPosition, LayerGroup};
use crate::model::{Composition, Layer};
use uuid::Uuid;

pub(super) fn create(
    comp: &mut Composition,
    index: usize,
    group: &LayerGroup,
) -> Result<Op, OpError> {
    if index > comp.groups.len() {
        return Err(OpError::BadIndex);
    }
    if comp.groups.iter().any(|g| g.id == group.id)
        || comp.layers.iter().any(|layer| layer.id == group.id)
    {
        return Err(OpError::InvalidGroup);
    }
    let mut order = GroupOrder::read(comp)?;
    order.create(group)?;
    comp.groups.insert(index, group.clone());
    if let Err(error) = order.apply(comp) {
        comp.groups.remove(index);
        return Err(error);
    }
    Ok(Op::UngroupLayers {
        comp: comp.id,
        group: group.id,
    })
}

pub(super) fn dissolve(comp: &mut Composition, id: Uuid) -> Result<Op, OpError> {
    let index = comp
        .groups
        .iter()
        .position(|g| g.id == id)
        .ok_or(OpError::UnknownGroup)?;
    let before = GroupOrder::read(comp)?;
    let empty = before.siblings(Some(id)).is_some_and(<[_]>::is_empty);
    let mut after = before.clone();
    let position = after.dissolve(id)?;
    let mut group = comp.groups.remove(index);
    if let Err(error) = after.apply(comp) {
        comp.groups.insert(index, group);
        return Err(error);
    }
    group.members.clear();
    group.position = Some(position);
    let create = Op::GroupLayers {
        comp: comp.id,
        index,
        group: Box::new(group),
    };
    if empty {
        return Ok(create);
    }
    Ok(Op::Batch {
        ops: vec![create, restore(comp.id, before)],
    })
}

pub(super) fn move_entries(
    comp: &mut Composition,
    entries: &[Uuid],
    position: GroupPosition,
) -> Result<Op, OpError> {
    let before = GroupOrder::read(comp)?;
    let mut after = before.clone();
    after.move_entries(comp, entries, position)?;
    after.apply(comp)?;
    Ok(restore(comp.id, before))
}

pub(super) fn set_order(comp: &mut Composition, order: &GroupOrder) -> Result<Op, OpError> {
    let before = GroupOrder::read(comp)?;
    order.apply(comp)?;
    Ok(restore(comp.id, before))
}

fn restore(comp: Uuid, order: GroupOrder) -> Op {
    Op::SetGroupOrder {
        comp,
        order: Box::new(order),
    }
}

pub(super) fn tail_batch(doc: &mut crate::model::Document, ops: &[Op]) -> Option<Op> {
    let (id, adding) = match ops.first()? {
        Op::AddLayer { comp, .. } => (*comp, true),
        Op::RemoveLayer { comp, .. } => (*comp, false),
        _ => return None,
    };
    let comp = doc.comp_mut(id)?;
    if comp.graph.is_some()
        || comp.groups.is_empty()
        || comp.groups.iter().any(|g| g.position.is_none())
    {
        return None;
    }
    let order = GroupOrder::read(comp).ok()?;
    let mut inverse = Vec::with_capacity(ops.len());
    if adding {
        let mut known: std::collections::HashSet<_> = comp
            .layers
            .iter()
            .map(|l| l.id)
            .chain(comp.groups.iter().map(|g| g.id))
            .collect();
        for (i, op) in ops.iter().enumerate() {
            let Op::AddLayer {
                comp: owner,
                index,
                layer,
            } = op
            else {
                return None;
            };
            if *owner != id
                || *index != comp.layers.len() + i
                || layer.out_point <= layer.in_point
                || layer.switches.locked
                || !known.insert(layer.id)
            {
                return None;
            }
            inverse.push(Op::RemoveLayer {
                comp: id,
                layer: layer.id,
            });
        }
        let layers = ops.iter().filter_map(|op| match op {
            Op::AddLayer { layer, .. } => Some(layer.as_ref()),
            _ => None,
        });
        let edges = layers.clone().flat_map(crate::model::dependencies::layer);
        if doc.would_cycle(id, edges) {
            return None;
        }
        doc.comp_mut(id)?
            .layers
            .extend(layers.map(super::systems::settled));
        inverse.reverse();
    } else {
        let start = comp.layers.len().checked_sub(ops.len())?;
        let root = order.siblings(None)?;
        let tail = root.get(root.len().checked_sub(ops.len())?..)?;
        for ((entry, layer), op) in tail.iter().zip(&comp.layers[start..]).zip(ops.iter().rev()) {
            if layer.switches.locked
                || *entry != layer.id
                || !matches!(op, Op::RemoveLayer { comp: owner, layer: key } if *owner == id && *key == layer.id)
            {
                return None;
            }
        }
        for (i, layer) in comp.layers.drain(start..).enumerate() {
            inverse.push(Op::AddLayer {
                comp: id,
                index: start + i,
                layer: Box::new(layer),
            });
        }
    }
    Some(Op::Batch { ops: inverse })
}

pub(super) fn add_layer(
    comp: &mut Composition,
    index: usize,
    layer: &Layer,
) -> Result<(), OpError> {
    if comp.groups.iter().all(|group| group.position.is_none()) {
        comp.layers.insert(index, layer.clone());
        return Ok(());
    }
    let mut order = GroupOrder::read(comp)?;
    order.insert_layer(
        comp.layers.get(index).map(|layer| layer.id),
        index.checked_sub(1).map(|index| comp.layers[index].id),
        layer.id,
    )?;
    comp.layers.insert(index, layer.clone());
    if let Err(error) = order.apply(comp) {
        comp.layers.remove(index);
        return Err(error);
    }
    Ok(())
}

pub(super) fn remove_layer(comp: &mut Composition, index: usize) -> Result<Op, OpError> {
    let before = if comp.groups.iter().any(|group| group.position.is_some()) {
        Some(GroupOrder::read(comp)?)
    } else {
        None
    };
    let removed = comp.layers.remove(index);
    if let Some(before) = before {
        let mut after = before.clone();
        if let Err(error) = after.remove(removed.id).and_then(|_| after.apply(comp)) {
            comp.layers.insert(index, removed);
            return Err(error);
        }
        return Ok(Op::Batch {
            ops: vec![
                Op::AddLayer {
                    comp: comp.id,
                    index,
                    layer: Box::new(removed),
                },
                restore(comp.id, before),
            ],
        });
    }
    Ok(Op::AddLayer {
        comp: comp.id,
        index,
        layer: Box::new(removed),
    })
}

pub(super) fn reorder_layer(
    comp: &mut Composition,
    old: usize,
    index: usize,
) -> Result<Op, OpError> {
    let id = comp.layers[old].id;
    if comp.groups.iter().all(|group| group.position.is_none()) {
        let layer = comp.layers.remove(old);
        comp.layers.insert(index, layer);
        return Ok(Op::ReorderLayer {
            comp: comp.id,
            layer: id,
            new_index: old,
        });
    }
    let before = GroupOrder::read(comp)?;
    if index != old {
        let mut after = before.clone();
        after.remove(id)?;
        let relative = |index: usize| {
            comp.layers
                .get(index + usize::from(index >= old))
                .map(|layer| layer.id)
        };
        after.insert_layer(relative(index), index.checked_sub(1).and_then(relative), id)?;
        after.apply(comp)?;
    }
    Ok(restore(comp.id, before))
}

pub(super) fn update(doc: &mut crate::model::Document, op: &Op) -> Result<Op, OpError> {
    match op {
        Op::SetGroupEffects {
            comp,
            group,
            effects,
        } => {
            let g = doc
                .comp_mut(*comp)
                .ok_or(OpError::UnknownComp)?
                .groups
                .iter_mut()
                .find(|g| g.id == *group)
                .ok_or(OpError::UnknownGroup)?;
            if g.pass_through
                && !effects
                    .iter()
                    .all(|effect| crate::group::supports_pass_through(&effect.effect.match_name))
            {
                return Err(OpError::InvalidGroup);
            }
            let previous = std::mem::replace(&mut g.effects, effects.clone());
            Ok(Op::SetGroupEffects {
                comp: *comp,
                group: *group,
                effects: previous,
            })
        }
        Op::SetGroupPassThrough {
            comp,
            group,
            enabled,
        } => {
            let g = doc
                .comp_mut(*comp)
                .ok_or(OpError::UnknownComp)?
                .groups
                .iter_mut()
                .find(|g| g.id == *group)
                .ok_or(OpError::UnknownGroup)?;
            if *enabled
                && !g
                    .effects
                    .iter()
                    .all(|effect| crate::group::supports_pass_through(&effect.effect.match_name))
            {
                return Err(OpError::InvalidGroup);
            }
            let previous = std::mem::replace(&mut g.pass_through, *enabled);
            Ok(Op::SetGroupPassThrough {
                comp: *comp,
                group: *group,
                enabled: previous,
            })
        }
        Op::SetGroupRetime {
            comp,
            group,
            retime,
        } => {
            if retime
                .as_ref()
                .is_some_and(|curve| !crate::group::retime::valid(curve))
            {
                return Err(OpError::InvalidGroup);
            }
            let g = doc
                .comp_mut(*comp)
                .ok_or(OpError::UnknownComp)?
                .groups
                .iter_mut()
                .find(|g| g.id == *group)
                .ok_or(OpError::UnknownGroup)?;
            let previous = std::mem::replace(&mut g.retime, retime.clone());
            Ok(Op::SetGroupRetime {
                comp: *comp,
                group: *group,
                retime: previous,
            })
        }
        _ => Err(OpError::InvalidGroup),
    }
}
