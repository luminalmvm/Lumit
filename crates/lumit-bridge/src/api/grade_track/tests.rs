use super::*;
use crate::api::state::LumitBridgeState;

#[test]
fn a_correction_window_follows_a_placed_video() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let Some(file) = lumit_media::index::tests_support::fixture(dir.path()) else {
        return Ok(());
    };
    let project = LumitBridgeState::new_project(None)?;
    let comp = project.new_composition("Scene".into(), None)?;
    let footage = project.import_footage(file.to_string_lossy().into_owned())?;
    comp.add_footage_layer(&footage, None, None)?;
    let layer = comp.get_layers()?.remove(0);
    layer.add_effect(CORRECTION.into())?;
    let mut effects = layer.item()?.effects;
    let effect = effects[0].id;
    for row in &mut effects[0].params {
        if row.id == "win1_shape" {
            row.value = EffectValue::Choice(1);
        }
    }
    layer.commit(lumit_core::ops::Op::SetLayerEffects {
        comp: comp.id(),
        layer: layer.id(),
        effects,
    })?;
    let plan = layer.window_plan(None, effect, 1, 0, BridgeTrackRun::Forwards)?;
    assert!(plan.frames.len() > 1);
    Ok(())
}
