use super::*;
use crate::api::cut::{attributes::*, BridgeCutResult};

pub(super) fn paste(
    comp: &CompositionReference,
    from: Uuid,
    clips: Vec<Uuid>,
    speed: bool,
) -> Result<BridgeCutResult, BridgeError> {
    let source = comp.copy_attributes(
        BridgeAttributeTargets {
            clips: vec![from],
            layers: vec![],
        },
        0,
    )?;
    let targets = || BridgeAttributeTargets {
        clips: clips.clone(),
        layers: vec![],
    };
    let sheet = comp.attribute_sheet(&source, targets())?;
    let keys: Vec<_> = sheet
        .rows
        .into_iter()
        .filter(|r| r.modified && (speed || r.label != "retime"))
        .map(|r| r.key)
        .collect();
    if keys.is_empty() {
        return Ok(BridgeCutResult::Nothing);
    }
    let changed = comp.paste_selected_attributes(
        &source,
        targets(),
        sheet.revision,
        BridgeAttributeOptions {
            keys,
            animation: true,
            timing: AttributeTiming::Preserve,
            mode: AttributeMode::Append,
            matches: Default::default(),
        },
    )?;
    Ok(if changed {
        BridgeCutResult::Done
    } else {
        BridgeCutResult::Nothing
    })
}
