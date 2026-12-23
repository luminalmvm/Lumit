use super::*;

#[test]
fn lens_flare_backfill_restores_missing_params() {
    let mut inst = instantiate("lens_flare").unwrap();
    inst.params
        .retain(|p| !matches!(p.id.as_str(), "source_type" | "blend" | "ignore_camera"));
    assert!(inst.params.iter().all(|p| p.id != "source_type"));
    let mut effects = vec![inst];
    backfill_builtin_params(&mut effects);
    let inst = &effects[0];
    for id in ["source_type", "blend"] {
        assert!(
            inst.params.iter().any(|p| p.id == id),
            "{id} must be backfilled"
        );
    }
    assert_eq!(inst.bool_of("ignore_camera"), Some(true));
    let count = inst.params.len();
    backfill_builtin_params(&mut effects);
    assert_eq!(effects[0].params.len(), count);
}

#[test]
fn dof_pro_depth_rows_merge_on_open() {
    let (pass, metres) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
    for (saved_m, want) in [(None, pass), (Some(metres), metres)] {
        let mut inst = instantiate("dof_pro").unwrap();
        inst.effect.version = 1;
        inst.params.retain(|p| !p.id.starts_with("matte"));
        if let Some(p) = inst.params.iter_mut().find(|p| p.id == "depth") {
            p.value = EffectValue::Layer(Some(pass));
        }
        inst.params.push(crate::model::EffectParam::new(
            "depth_m",
            EffectValue::Layer(saved_m),
        ));
        let mut effects = vec![inst];
        backfill_builtin_params(&mut effects);
        assert!(effects[0].params.iter().all(|p| p.id != "depth_m"));
        assert_eq!(effects[0].layer_ref("depth"), Some(want));
        assert_eq!(
            effects[0].layer_ref("matte"),
            None,
            "the new Matte starts unset"
        );
    }
}

#[test]
fn a_lens_file_as_small_as_a_phones_bakes_a_flare() {
    use crate::fx::lens_flare::{bake::bake_glass, params::*};
    let phone = "name: phone\nfocal_length: 4.1\n\nsurfaces:\n\
        2.1 0.6 1.54 56 0.8 0\nstop 0.2 1.0 0 0.7 0\n-2.1 3.0 1.0 0 0.8 0\n";
    let baked = bake_glass(&default_flare_params(), Some(phone));
    assert_eq!((baked.focal_mm, baked.pupil_mm), (4.1, 0.8));
}
