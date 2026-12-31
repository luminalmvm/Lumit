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

#[test]
fn a_track_that_starts_late_keeps_its_volume_when_time_closes(
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::api::effect::{BridgeKeyframe, BridgeScalar, BridgeSideInterp};
    use crate::api::layer::BridgeSpan;
    let (_project, comp, picture, length) = cut_row(2);
    let sound = picture.duplicate()?;
    let at = |frame: i64| comp.time_of_frame(frame);
    sound.set_span(BridgeSpan {
        in_point: at(2 * length)?,
        out_point: at(4 * length)?,
        start_offset: at(2 * length)?,
    })?;
    let keys = |from: i64| {
        let key = |frame: i64, value: f64| {
            Ok::<_, crate::api::BridgeError>(BridgeKeyframe {
                time: at(from + frame)?,
                value,
                interp_in: BridgeSideInterp::Linear,
                interp_out: BridgeSideInterp::Linear,
            })
        };
        Ok::<_, crate::api::BridgeError>(BridgeScalar::Keyframed(vec![key(2, -9.0)?, key(9, 0.0)?]))
    };
    sound.set_volume_db(keys(2 * length)?)?;
    assert_eq!(
        comp.cut_edit_region(0, length, false, false, true, true)?,
        BridgeCutResult::Done
    );
    assert_eq!(sound.get_clips()?[0].start_frame, length);
    assert_eq!(sound.get_volume_db()?, keys(length)?);
    Ok(())
}
