//! The layer-styles map stage, checked against hand-built capture nodes
//! (docs/impl/layer-styles.md §9).
//!
//! The golden bundle proves the *negative* half — twenty-two layers carry the
//! group with every slot switched off, and none of them gets a style — because
//! nobody in the fixture project actually added one. The positive half is here:
//! one small AE group per assertion, so the angle formula, the opacity, the
//! order and every report row can be pinned exactly rather than hunted for
//! among a megabyte of JSON.

use std::collections::BTreeMap;

use lumit_core::anim::Animation;
use lumit_core::model::{EffectValue, TransformGroup};

use super::*;
use crate::map::time::TimeBase;
use crate::report::ImportReport;

// ---------------------------------------------------------------------------
// Building an After Effects style group by hand
// ---------------------------------------------------------------------------

/// A leaf: a match name and a still number.
fn leaf(match_name: &str, value: f64) -> Property {
    Property {
        match_name: Some(match_name.to_string()),
        value_type: Some("float".to_string()),
        value: Some(serde_json::json!(value)),
        ..Property::default()
    }
}

/// A colour leaf, in After Effects' display-referred 0..1.
fn colour(match_name: &str, rgba: [f64; 4]) -> Property {
    Property {
        match_name: Some(match_name.to_string()),
        value_type: Some("colour".to_string()),
        value: Some(serde_json::json!(rgba)),
        ..Property::default()
    }
}

/// One style slot, switched on or off.
fn slot(match_name: &str, enabled: bool, children: Vec<Property>) -> Property {
    Property {
        match_name: Some(match_name.to_string()),
        name: Some(match_name.to_string()),
        enabled: Some(enabled),
        group: Some(children),
        ..Property::default()
    }
}

/// The `ADBE Layer Styles` group, as a layer's property list holds it.
fn group_of(slots: Vec<Property>) -> Vec<Property> {
    let mut members = vec![slot(
        "ADBE Blend Options Group",
        true,
        vec![leaf("ADBE Global Angle2", 120.0)],
    )];
    members.extend(slots);
    vec![slot("ADBE Layer Styles", true, members)]
}

/// A layer nobody has turned or squashed, so §3's deviation row stays away.
fn square() -> TransformGroup {
    TransformGroup {
        rotation: lumit_core::anim::Property::fixed(0.0),
        scale_x: lumit_core::anim::Property::fixed(100.0),
        scale_y: lumit_core::anim::Property::fixed(100.0),
        ..TransformGroup::default()
    }
}

fn mapped(slots: Vec<Property>, transform: &TransformGroup) -> (Vec<EffectInstance>, ImportReport) {
    let mut report = ImportReport::default();
    let mut conv = Conv {
        report: &mut report,
        tb: TimeBase::new(lumit_core::time::FrameRate::new(24, 1).expect("24 fps")),
        offset: lumit_core::time::Rational::ZERO,
        size: (1920.0, 1080.0),
        solids: false,
        span: (
            lumit_core::time::Rational::ZERO,
            lumit_core::time::Rational::ZERO,
        ),
        layer_ids: BTreeMap::new(),
        masks: Vec::new(),
        self_index: 0,
    };
    let path = crate::report::ItemPath::item("Scene").layer("Title");
    let out = styles(&mut conv, &path, &group_of(slots), transform);
    (out, report)
}

fn value_of(style: &EffectInstance, id: &str) -> f64 {
    match &style.params.iter().find(|p| p.id == id).expect(id).value {
        EffectValue::Float(p) => match &p.animation {
            Animation::Static(v) => *v,
            other => panic!("{id} is not still: {other:?}"),
        },
        EffectValue::Choice(v) | EffectValue::Seed(v) => f64::from(*v),
        EffectValue::Bool(b) => f64::from(u8::from(*b)),
        other => panic!("{id} is not a number: {other:?}"),
    }
}

fn ae_drop_shadow(enabled: bool) -> Property {
    slot(
        "dropShadow/enabled",
        enabled,
        vec![
            leaf("dropShadow/mode2", 5.0),
            colour("dropShadow/color", [0.0, 0.0, 0.0, 1.0]),
            leaf("dropShadow/opacity", 75.0),
            leaf("dropShadow/useGlobalAngle", 0.0),
            leaf("dropShadow/localLightingAngle", 120.0),
            leaf("dropShadow/distance", 5.0),
            leaf("dropShadow/chokeMatte", 0.0),
            leaf("dropShadow/blur", 5.0),
            leaf("dropShadow/noise", 0.0),
            leaf("dropShadow/layerConceals", 1.0),
        ],
    )
}

#[test]
fn only_the_styles_after_effects_reports_as_on_are_imported() {
    let (styles, report) = mapped(vec![ae_drop_shadow(false)], &square());
    assert!(styles.is_empty());
    assert!(
        report.rows.is_empty(),
        "a layer that wears nothing has nothing to report: {:?}",
        report.rows
    );
}

#[test]
fn a_drop_shadow_maps_its_angle_opacity_and_distances() {
    let (styles, _) = mapped(vec![ae_drop_shadow(true)], &square());
    let shadow = styles.first().expect("one style");
    assert_eq!(shadow.effect.match_name, "style_drop_shadow");
    assert!(shadow.enabled);

    assert!((value_of(shadow, "direction") - 150.0).abs() < 1e-9);
    assert!((value_of(shadow, "opacity") - 75.0).abs() < 1e-9);
    assert!((value_of(shadow, "distance") - 5.0).abs() < 1e-9);
    assert!((value_of(shadow, "softness") - 5.0).abs() < 1e-9);
    assert!((value_of(shadow, "spread")).abs() < 1e-9);
    assert!(
        (value_of(shadow, "knockout") - 1.0).abs() < 1e-9,
        "Layer Knocks Out Drop Shadow is on by default in both"
    );
}

#[test]
fn the_styles_come_out_in_the_pinned_painting_order() {
    let stroke = slot(
        "frameFX/enabled",
        true,
        vec![
            leaf("frameFX/mode2", 1.0),
            colour("frameFX/color", [1.0, 0.0, 0.0, 1.0]),
            leaf("frameFX/size", 3.0),
            leaf("frameFX/opacity", 100.0),
            leaf("frameFX/style", 1.0),
        ],
    );
    let fill = slot(
        "solidFill/enabled",
        true,
        vec![
            leaf("solidFill/mode2", 1.0),
            colour("solidFill/color", [1.0, 0.0, 0.0, 1.0]),
            leaf("solidFill/opacity", 100.0),
        ],
    );
    let (styles, _) = mapped(vec![stroke, fill, ae_drop_shadow(true)], &square());
    assert_eq!(
        styles
            .iter()
            .map(|s| s.effect.match_name.as_str())
            .collect::<Vec<_>>(),
        vec!["style_drop_shadow", "style_colour_overlay", "style_stroke",]
    );
    let stroke = styles.last().expect("the stroke");
    assert!(value_of(stroke, "position").abs() < 1e-9);
}

#[test]
fn a_style_left_at_its_defaults_comes_in_at_after_effects_own() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/ae-bridge/fixtures/fixture.lum-bundle/capture.json"
    );
    let capture: crate::capture::Capture =
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let mut said = capture
        .comps
        .iter()
        .flat_map(|comp| &comp.layers)
        .map(|layer| group(&layer.properties, "ADBE Layer Styles"))
        .find(|styles| !styles.is_empty())
        .unwrap()
        .to_vec();
    let mut bare = said.clone();
    for (said, bare) in said.iter_mut().zip(&mut bare) {
        said.enabled = Some(true);
        bare.enabled = Some(true);
        bare.group = Some(Vec::new());
    }
    let (said, bare) = (mapped(said, &square()).0, mapped(bare, &square()).0);
    assert_eq!(said.len(), 9);
    for (said, bare) in said.iter().zip(&bare) {
        for param in &said.params {
            let mine = format!("{:?}", bare.param(&param.id).unwrap());
            let theirs = format!("{:?}", param.value);
            assert_eq!(mine, theirs, "{} {}", said.effect.match_name, param.id);
        }
    }
}
