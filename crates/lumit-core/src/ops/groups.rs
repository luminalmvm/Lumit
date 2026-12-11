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
    let mut after = before.clone();
    let position = after.dissolve(id)?;
    let mut group = comp.groups.remove(index);
    if let Err(error) = after.apply(comp) {
        comp.groups.insert(index, group);
        return Err(error);
    }
    group.members.clear();
    group.position = Some(position);
    Ok(Op::Batch {
        ops: vec![
            Op::GroupLayers {
                comp: comp.id,
                index,
                group: Box::new(group),
            },
            restore(comp.id, before),
        ],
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
