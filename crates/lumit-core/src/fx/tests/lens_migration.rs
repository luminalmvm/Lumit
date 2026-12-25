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
    use crate::fx::lens_flare::bake::bake_glass;
    let phone = "name: phone\nfocal_length: 4.1\n\nsurfaces:\n\
        2.1 0.6 1.54 56 0.8 0\nstop 0.2 1.0 0 0.7 0\n-2.1 3.0 1.0 0 0.8 0\n";
    let baked = bake_glass(&default_flare_params(), Some(phone));
    assert_eq!((baked.focal_mm, baked.pupil_mm), (4.1, 0.4));
}

#[test]
fn a_flare_from_lights_takes_the_tint_and_the_white_switch() {
    use effects::lens_flare::LensFlare;
    use lens_flare::params::{manual_light, FlareLight, LensFlareParams};
    let light = FlareLight {
        pos: [10.0, 10.0],
        rgb: [2.0, 1.0, 0.5],
        extent: [0.0; 2],
    };
    let mut lights = LensFlare::lights_of(Params::EMPTY).0;
    lights[0] = light;
    let mut p = LensFlare::read(Params::EMPTY).packed(lights, 1);
    p.source = 2;
    p.extras.hood = 0.0;
    let rgb = |p: &LensFlareParams| manual_light(p, 100, 100)[0].rgb;
    assert_eq!(rgb(&p), light.rgb);
    p.light_tint = [0.5, 1.0, 0.0];
    assert_eq!(rgb(&p), [1.0, 1.0, 0.0]);
    p.use_source_colour = false;
    assert_eq!(rgb(&p), [1.0, 2.0, 0.0], "white, as bright as it was");
}

#[test]
fn films_seed_is_open_while_anything_reads_it() {
    let mut film = instantiate("film").unwrap();
    for (grain, weave, flicker) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (false, false, false),
    ] {
        for (id, on) in [("grain", grain), ("weave", weave), ("flicker", flicker)] {
            let row = film.params.iter_mut().find(|p| p.id == id).unwrap();
            row.value = EffectValue::Bool(on);
        }
        assert_eq!(
            enabled::param_enabled(&film, "seed"),
            grain || weave || flicker
        );
    }
    film.params
        .iter_mut()
        .find(|p| p.id == "dust")
        .unwrap()
        .value = EffectValue::Float(Property::fixed(20.0));
    assert!(enabled::param_enabled(&film, "seed"));
    assert!(enabled::param_enabled(&film, "animate"));
}

#[test]
fn a_black_tint_is_no_tint() {
    use effects::black_and_white::BlackAndWhite;
    let mut fx = BlackAndWhite::read(Params::EMPTY);
    fx.tint = true;
    fx.tint_colour = [0.0, 0.0, 0.0, 1.0];
    assert_eq!(fx.packed().tint, [1.0; 3]);
}
