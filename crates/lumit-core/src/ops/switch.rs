use super::OpError;
use crate::model::{Document, Switches};
use uuid::Uuid;

pub(super) fn flip(
    doc: &mut Document,
    comp: Uuid,
    layer: Uuid,
    pick: impl FnOnce(&mut Switches) -> &mut bool,
    on: bool,
) -> Result<bool, OpError> {
    let c = doc.comp_mut(comp).ok_or(OpError::UnknownComp)?;
    let l = c
        .layers
        .iter_mut()
        .find(|l| l.id == layer)
        .ok_or(OpError::UnknownLayer)?;
    Ok(std::mem::replace(pick(&mut l.switches), on))
}
