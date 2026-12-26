use super::{Document, Op, OpError};
use crate::model::Switches;
use uuid::Uuid;

fn switches(doc: &mut Document, comp: Uuid, layer: Uuid) -> Result<&mut Switches, OpError> {
    let c = doc.comp_mut(comp).ok_or(OpError::UnknownComp)?;
    c.layers
        .iter_mut()
        .find(|l| l.id == layer)
        .map(|l| &mut l.switches)
        .ok_or(OpError::UnknownLayer)
}

pub(super) fn apply(doc: &mut Document, op: &Op) -> Result<Op, OpError> {
    use std::mem::replace;
    Ok(match *op {
        Op::SetLayerSolo { comp, layer, solo } => Op::SetLayerSolo {
            comp,
            layer,
            solo: replace(&mut switches(doc, comp, layer)?.solo, solo),
        },
        Op::SetLayerGuide { comp, layer, guide } => Op::SetLayerGuide {
            comp,
            layer,
            guide: replace(&mut switches(doc, comp, layer)?.guide, guide),
        },
        Op::SetLayerShy { comp, layer, shy } => Op::SetLayerShy {
            comp,
            layer,
            shy: replace(&mut switches(doc, comp, layer)?.shy, shy),
        },
        Op::SetLayerRipple {
            comp,
            layer,
            excluded,
        } => Op::SetLayerRipple {
            comp,
            layer,
            excluded: replace(
                &mut switches(doc, comp, layer)?.exclude_from_ripple,
                excluded,
            ),
        },
        _ => return Err(OpError::UnknownItem),
    })
}
