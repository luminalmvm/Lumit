use super::super::BridgeCutResult;
use crate::api::layer::BridgeLayerSwitch;
use crate::api::tests::cut_row;

#[test]
fn ripple_preserves_excluded_cues_and_their_mix() {
    let (project, comp, picture, length) = cut_row(3);
    let cues = picture.duplicate().expect("duplicate layer");
    cues.set_switch(BridgeLayerSwitch::ExcludeFromRipple, true)
        .expect("hold cues");
    cues.set_audio_gain_db(-6.0).expect("mix held cues");
    let before = cues.item().expect("cues");
    let from = length / 2;
    let to = length + from;
    assert_eq!(
        comp.cut_ripple_region(from, to).expect("cut region"),
        BridgeCutResult::Done
    );
    assert_eq!(cues.item().expect("after cut"), before);
    assert_eq!(
        comp.cut_ripple_paste(from, Some(picture))
            .expect("insert region")
            .result,
        BridgeCutResult::Done
    );
    assert_eq!(cues.item().expect("after paste"), before);
    assert_eq!(comp.get_layers().expect("no copied music").len(), 2);
    project.undo().expect("undo paste");
    project.undo().expect("undo cut");
    let original = picture.get_clips().expect("original picture");
    assert_eq!(
        comp.cut_remove_span(from, to, vec![cues], true)
            .expect("protect occupied picture"),
        BridgeCutResult::Overlap
    );
    picture.set_switch(BridgeLayerSwitch::ExcludeFromRipple, true)
        .expect("hold picture");
    assert_eq!(
        comp.cut_remove_span(from, to, vec![cues], true)
            .expect("explicit ripple"),
        BridgeCutResult::Done
    );
    let clips = cues.get_clips().expect("rippled cues");
    assert_eq!(clips.last().map(|c| c.end_frame), Some(2 * length));
    assert_eq!(original.last().map(|c| c.end_frame), Some(3 * length));
    project.undo().expect("undo explicit ripple");
    assert_eq!(cues.item().expect("restored cues"), before);
    project.undo().expect("undo picture switch");
    project.undo().expect("undo gain");
    project.undo().expect("undo ripple switch");
    assert!(!cues.get_switches().expect("switches").exclude_from_ripple);
}
