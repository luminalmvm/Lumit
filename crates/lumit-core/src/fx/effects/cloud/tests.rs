#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{presets, Cloud, MATCH_NAME};
use crate::fx::builtins;
use crate::fx::presets::{apply, PresetValue};
use crate::fx::registry::EffectMetadata;
use crate::fx::schema::ParamKind;
use crate::model::EffectValue;
use crate::time::Rational;

#[test]
fn every_preset_sets_real_rows_within_their_limits() {
    let rows = <Cloud as EffectMetadata>::SCHEMA.params;
    let all = presets::PRESETS.iter().map(|p| (p.name, p.values));
    for (name, values) in all.chain([("new", presets::FRESH)]) {
        for (id, value) in values {
            let row = rows.iter().find(|r| r.id == *id);
            let row = row.unwrap_or_else(|| panic!("{name} sets {id}"));
            match (*value, &row.kind) {
                (PresetValue::Float(v), ParamKind::Float { slider, .. }) => {
                    assert!((slider.0..=slider.1).contains(&v), "{name}: {id} is {v}");
                }
                (PresetValue::Float(_), ParamKind::Angle { .. })
                | (PresetValue::Colour(_), ParamKind::Colour { .. }) => {}
                (value, kind) => panic!("{name}: {id} is {value:?} for {kind:?}"),
            }
        }
    }
}

#[test]
fn a_cloud_saved_before_the_presets_keeps_its_look() {
    let old = builtins::instantiate(MATCH_NAME).unwrap();
    let mut saved = [old.clone()];
    saved[0].params.truncate(23);
    assert_eq!(saved[0].params.last().unwrap().id, "fade_distance");
    builtins::backfill_builtin_params(&mut saved);
    assert_eq!(saved[0].params, old.params);
    for id in ["height", "altitude", "variety", "anvil", "wisps", "streaks"] {
        assert_eq!(saved[0].float_at(id, 0.0), Some(0.0), "{id}");
    }
}

#[test]
fn a_new_cloud_starts_bolder_and_a_preset_starts_from_there() {
    let fresh = builtins::instantiate_for_raster(MATCH_NAME, 1920.0, 1080.0).unwrap();
    let (id, PresetValue::Float(v)) = presets::FRESH[0] else {
        panic!("the first row is a number");
    };
    assert_eq!(fresh.float_at(id, 0.0), Some(v));
    let mut e = fresh.clone();
    let seed = e.params.iter_mut().find(|p| p.id == "seed").unwrap();
    seed.value = EffectValue::Float(crate::anim::Property::fixed(7.0));
    apply(
        &mut e,
        &presets::PRESETS[0],
        Rational::ZERO,
        (1920.0, 1080.0),
    );
    assert_eq!(e.float_at("quality", 0.0), fresh.float_at("quality", 0.0));
    for (id, value) in presets::PRESETS[0].values {
        if let PresetValue::Float(v) = value {
            assert_eq!(e.float_at(id, 0.0), Some(*v), "{id}");
        }
    }
}
