use super::super::BridgeCutResult;
use crate::api::layer::BridgeLayerSwitch;
use crate::api::tests::cut_row;

#[test]
fn ripple_preserves_excluded_cues_and_their_mix() -> Result<(), Box<dyn std::error::Error>> {
    let (project, comp, picture, length) = cut_row(3);
    let cues = picture.duplicate()?;
    cues.set_switch(BridgeLayerSwitch::ExcludeFromRipple, true)?;
    cues.set_audio_gain_db(-6.0)?;
    let before = cues.item()?;
    let from = length / 2;
    let to = length + from;
    assert_eq!(
        comp.cut_edit_region(from, to, false, true, true, true)?,
        BridgeCutResult::Done
    );
    assert_eq!(cues.item()?, before);
    assert_eq!(
        comp.cut_ripple_paste(from, Some(picture.clone()))?.result,
        BridgeCutResult::Done
    );
    assert_eq!(cues.item()?, before);
    assert_eq!(comp.get_layers()?.len(), 2);
    project.undo()?;
    project.undo()?;
    let original = picture.get_clips()?;
    assert_eq!(
        comp.cut_remove_span(from, to, vec![cues.clone()], true)?,
        BridgeCutResult::Overlap
    );
    picture.set_switch(BridgeLayerSwitch::ExcludeFromRipple, true)?;
    assert_eq!(
        comp.cut_remove_span(from, to, vec![cues.clone()], true)?,
        BridgeCutResult::Done
    );
    let clips = cues.get_clips()?;
    assert_eq!(clips.last().map(|c| c.end_frame), Some(2 * length));
    assert_eq!(original.last().map(|c| c.end_frame), Some(3 * length));
    project.undo()?;
    assert_eq!(cues.item()?, before);
    project.undo()?;
    project.undo()?;
    project.undo()?;
    assert!(!cues.get_switches()?.exclude_from_ripple);
    Ok(())
}
