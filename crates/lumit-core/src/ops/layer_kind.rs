use super::{Op, OpError};
use crate::model::{Document, LayerKind};
use uuid::Uuid;

pub(super) fn set(
    doc: &mut Document,
    comp: Uuid,
    layer: Uuid,
    kind: &LayerKind,
) -> Result<Op, OpError> {
    let convertible = |k: &LayerKind| matches!(k, LayerKind::Solid { .. } | LayerKind::Adjustment);
    let c = doc.comp_mut(comp).ok_or(OpError::UnknownComp)?;
    let l = c
        .layers
        .iter_mut()
        .find(|l| l.id == layer)
        .ok_or(OpError::UnknownLayer)?;
    let same_model = matches!(
        (kind, &l.kind),
        (LayerKind::Model { item: a, .. }, LayerKind::Model { item: b, .. }) if a == b
    );
    let placed_source = (l.kind.has_source() && matches!(kind, LayerKind::Sequence { .. }))
        || (kind.has_source() && matches!(l.kind, LayerKind::Sequence { .. }));
    if !same_model
        && !placed_source
        && !(convertible(kind) && convertible(&l.kind))
        && !(kind.has_source() && l.kind.has_source())
    {
        return Err(OpError::KindNotConvertible);
    }
    let previous = std::mem::replace(&mut l.kind, kind.clone());
    Ok(Op::SetLayerKind {
        comp,
        layer,
        kind: Box::new(previous),
    })
}
