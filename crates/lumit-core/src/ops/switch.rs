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
    let l = super::mixer::layer_mut(doc, comp, layer)?;
    Ok(std::mem::replace(pick(&mut l.switches), on))
}
