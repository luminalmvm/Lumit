//! Per-effect conversion tests for the colour / blur / generate / temporal
//! half of the table.
//!
//! Every test feeds one synthetic captured instance with its values off their
//! After Effects defaults and at least one parameter keyframed, then asserts
//! the Lumit instance parameter for parameter and the report rows docs/11 §5's
//! row promised. Unit conversions are computed here from the composition size
//! rather than copied, so a comp of another shape would fail a wrong constant.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use lumit_core::anim::{Animation, Property as LumProperty, SideInterp};
use lumit_core::model::{EffectInstance, EffectNamespace, EffectValue};
use lumit_core::time::Rational;
use uuid::Uuid;

use super::*;
use crate::capture::{Ease, Keyframe as AeKey, Property as AeProp};
use crate::map::time::TimeBase;
use crate::report::{ImportReport, Reason};

const W: f64 = 1920.0;
const H: f64 = 1080.0;

fn leaf(match_name: &str, value: serde_json::Value) -> AeProp {
    AeProp {
        match_name: Some(match_name.to_string()),
        name: Some(match_name.to_string()),
        value_type: Some("float".to_string()),
        value: Some(value),
        ..AeProp::default()
    }
}

/// A keyframed leaf: `(seconds, value, out speed)` per key, both sides bezier,
/// so the test can watch a handle's speed cross into the new units with the
/// value.
fn keyed(match_name: &str, keys: &[(f64, f64, f64)]) -> AeProp {
    AeProp {
        match_name: Some(match_name.to_string()),
        name: Some(match_name.to_string()),
        value_type: Some("float".to_string()),
        keyframes: Some(
            keys.iter()
                .map(|(t, v, speed)| AeKey {
                    t: Some(*t),
                    v: Some(serde_json::json!(v)),
                    in_interp: Some("BEZIER".to_string()),
                    out_interp: Some("BEZIER".to_string()),
                    in_ease: Some(vec![Ease {
                        speed: Some(*speed),
                        influence: Some(50.0),
                    }]),
                    out_ease: Some(vec![Ease {
                        speed: Some(*speed),
                        influence: Some(50.0),
                    }]),
                    ..AeKey::default()
                })
                .collect(),
        ),
        ..AeProp::default()
    }
}

fn effect(match_name: &str, name: &str, params: Vec<AeProp>) -> AeProp {
    AeProp {
        match_name: Some(match_name.to_string()),
        name: Some(name.to_string()),
        enabled: Some(true),
        group: Some(params),
        ..AeProp::default()
    }
}

struct Ran {
    inst: EffectInstance,
    report: ImportReport,
    mapped: bool,
}

fn run(node: &AeProp) -> Ran {
    run_with_masks(node, Vec::new())
}

fn run_with_masks(node: &AeProp, masks: Vec<(Uuid, f64)>) -> Ran {
    let mut report = ImportReport::default();
    let mapped;
    let inst = {
        let mut conv = Conv {
            report: &mut report,
            tb: TimeBase::of_fps(Some(25.0)).expect("a rate"),
            offset: Rational::ZERO,
            size: (W, H),
            solids: false,
            span: (Rational::ZERO, Rational::new(4, 1).unwrap()),
            layer_ids: BTreeMap::new(),
            masks,
            self_index: 1,
        };
        let path = crate::report::ItemPath::item("Comp").layer("Layer");
        let out = crate::map::effects::map_effect(&mut conv, &path, node);
        mapped = matches!(out, crate::map::effects::MappedEffect::Mapped(_));
        out.instance()
    };
    Ran {
        inst,
        report,
        mapped,
    }
}

impl Ran {
    fn prop(&self, id: &str) -> &LumProperty {
        match self.inst.param(id) {
            Some(EffectValue::Float(p)) => p,
            other => panic!("{id} is {other:?}, not a float"),
        }
    }

    fn f(&self, id: &str) -> f64 {
        match &self.prop(id).animation {
            Animation::Static(v) => *v,
            other => panic!("{id} is {other:?}, not a still value"),
        }
    }

    fn keys(&self, id: &str) -> Vec<lumit_core::anim::Keyframe> {
        match &self.prop(id).animation {
            Animation::Keyframed(k) => k.clone(),
            other => panic!("{id} is {other:?}, not keyframed"),
        }
    }

    fn choice(&self, id: &str) -> u32 {
        match self.inst.param(id) {
            Some(EffectValue::Choice(v)) => *v,
            other => panic!("{id} is {other:?}, not a choice"),
        }
    }

    fn dropped(&self, param: &str) -> bool {
        self.report.rows.iter().any(
            |r| matches!(&r.reason, Reason::EffectParamNotCarried { param: p, .. } if p == param),
        )
    }

    fn approximated(&self, param: &str) -> bool {
        self.report.rows.iter().any(
            |r| matches!(&r.reason, Reason::EffectParamApproximated { param: p, .. } if p == param),
        )
    }

    fn rebased(&self, param: &str) -> bool {
        self.report
            .rows
            .iter()
            .any(|r| matches!(&r.reason, Reason::EffectParamRebased { param: p, .. } if p == param))
    }

    fn differs(&self) -> bool {
        self.report
            .rows
            .iter()
            .any(|r| matches!(r.reason, Reason::EffectDiffers { .. }))
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// **A blur radius carries as pixels — on the still value, on every key, and
/// on the handles.** After Effects' raster pixels are Lumit's px@comp (docs/08
/// §2.3): the number is the same, and Lumit's preview scaling is what
/// keeps a Half preview looking like the export.
#[test]
fn gaussian_blur_carries_its_radius_and_its_keyframes() {
    let ran = run(&effect(
        "ADBE Gaussian Blur 2",
        "Gaussian Blur",
        vec![
            keyed(
                "ADBE Gaussian Blur 2-0001",
                &[(0.0, 22.0, 5.0), (2.0, 88.0, 5.0)],
            ),
            leaf("ADBE Gaussian Blur 2-0002", serde_json::json!(2)),
            leaf("ADBE Gaussian Blur 2-0003", serde_json::json!(1)),
        ],
    ));

    assert!(ran.mapped);
    assert_eq!(ran.inst.effect.match_name, "blur");
    assert_eq!(ran.inst.effect.namespace, EffectNamespace::Builtin);

    let keys = ran.keys("radius");
    assert_eq!(keys.len(), 2);
    assert!(close(keys[0].value, 22.0));
    assert!(close(keys[1].value, 88.0));
    assert!(matches!(
        keys[0].interp_out,
        SideInterp::Bezier { speed, influence }
            if close(speed, 5.0) && close(influence, 0.5)
    ));

    assert!(
        !ran.rebased("Blurriness"),
        "pixels are pixels: nothing to report"
    );
    assert!(ran.dropped("Blur Dimensions"));
    assert!(!ran.dropped("Repeat Edge Pixels"));
    assert!(matches!(
        ran.inst.param("repeat_edge_pixels"),
        Some(EffectValue::Bool(true))
    ));
}

/// **Levels writes the group its Channel picker named.** The scripting DOM
/// exposes one set of five numbers, so a green-channel grade would land on the
/// master lane if the picker were ignored — and the master lane is the one
/// thing it must not touch.
#[test]
fn levels_writes_the_channel_its_picker_named() {
    let ran = run(&effect(
        "ADBE Easy Levels2",
        "Levels",
        vec![
            leaf("ADBE Easy Levels2-0001", serde_json::json!(3)),
            keyed("ADBE Easy Levels2-0003", &[(0.0, 0.1, 0.0)]),
            leaf("ADBE Easy Levels2-0004", serde_json::json!(0.9)),
            leaf("ADBE Easy Levels2-0005", serde_json::json!(1.4)),
            leaf("ADBE Easy Levels2-0006", serde_json::json!(0.05)),
            leaf("ADBE Easy Levels2-0007", serde_json::json!(0.95)),
        ],
    ));

    assert_eq!(ran.inst.effect.match_name, "levels");
    assert!(close(ran.keys("green_in_black")[0].value, 0.1));
    assert!(close(ran.f("green_in_white"), 0.9));
    assert!(close(ran.f("green_gamma"), 1.4));
    assert!(close(ran.f("green_out_black"), 0.05));
    assert!(close(ran.f("green_out_white"), 0.95));
    assert!(close(ran.f("master_in_white"), 1.0));
    assert!(ran.differs());
    assert!(ran.dropped("Clip To Output Black"));
}

#[test]
fn a_keyframed_dropdown_imports_its_first_key_and_reports_it() {
    let ran = run(&effect(
        "ADBE Photo Filter",
        "Photo Filter",
        vec![keyed(
            "ADBE Photo Filter-0001",
            &[(0.0, 21.0, 0.0), (1.0, 2.0, 0.0)],
        )],
    ));
    assert_eq!(ran.choice("filter"), 20);
    assert!(ran.approximated("ADBE Photo Filter-0001"));
}

/// A definition that arrived at run time, the way a scanned OFX plug-in's does.
/// Declared here rather than driven by a real bundle because what is under
/// test is the *importer's* half of the seam: given a catalogue entry under a
/// plug-in identifier, does an After Effects match name find it.
struct PluginDef(&'static lumit_core::fx::schema::EffectSchema);

impl lumit_core::fx::registry::EffectDef for PluginDef {
    fn schema(&self) -> &'static lumit_core::fx::schema::EffectSchema {
        self.0
    }
}

/// Register a plug-in under `identifier`, as the OFX host does when it finds
/// one, and answer nothing — the catalogue is a process-global, so this is
/// idempotent across a test binary that runs its tests in one process.
fn a_discovered_plugin(
    identifier: &'static str,
    label: &'static str,
    params: &'static [lumit_core::fx::schema::ParamSchema],
) {
    use lumit_core::fx::{
        schema::CostClass, schema::EffectTraits, schema::FxCategory, schema::MatteRole, schema::Roi,
    };
    let match_name: &'static str = Box::leak(format!("ofx:{identifier}").into_boxed_str());
    if lumit_core::fx::builtins::schema(match_name).is_some() {
        return;
    }
    let schema: &'static lumit_core::fx::schema::EffectSchema =
        Box::leak(Box::new(lumit_core::fx::schema::EffectSchema {
            match_name,
            label,
            version: 1,
            category: FxCategory::Utility,
            traits: EffectTraits {
                cost: CostClass::Heavy,
                roi: Roi::FullFrame,
                temporal: &[0],
                premultiplied: true,
                seeded: false,
                beat_input: false,
            },
            params,
            groups: &[],
            enabled_when: &[],
            matte: MatteRole::None,
        }));
    assert!(
        lumit_core::fx::catalogue::BUILTIN_DEFS.register(Box::leak(Box::new(PluginDef(schema)))),
        "the plug-in registered"
    );
}

const fn control(
    id: &'static str,
    label: &'static str,
    default: f64,
) -> lumit_core::fx::schema::ParamSchema {
    lumit_core::fx::schema::ParamSchema {
        id,
        label,
        kind: lumit_core::fx::schema::ParamKind::Float {
            default,
            slider: (0.0, 100.0),
            hard: (None, None),
        },
        unit: lumit_core::fx::params::Unit::Raw,
    }
}

/// S_Glow's three: one the After Effects side hands over as a colour, and one
/// it keeps in pixels where the plug-in reads a share of the width.
const GLOW_CONTROLS: &[lumit_core::fx::schema::ParamSchema] = &[
    control("brightness", "Brightness", 1.0),
    control("centre_x", "Centre", 0.5),
    lumit_core::fx::schema::ParamSchema {
        unit: lumit_core::fx::params::Unit::FrameWidth,
        ..control("width", "Width", 0.1)
    },
    lumit_core::fx::schema::ParamSchema {
        unit: lumit_core::fx::params::Unit::Px,
        ..control("pivot_x", "Pivot X", 0.0)
    },
    lumit_core::fx::schema::ParamSchema {
        unit: lumit_core::fx::params::Unit::Px,
        ..control("pivot_y", "Pivot Y", 0.0)
    },
];

const DISSOLVE_CONTROLS: &[lumit_core::fx::schema::ParamSchema] =
    &[control("dissolve_percent", "Dissolve Percent", 0.0)];

/// One After Effects leaf of a third-party effect: a numbered match name, which
/// is why the *displayed* name is what the two builds share.
fn vendor_leaf(match_name: &str, name: &str, kind: &str, value: serde_json::Value) -> AeProp {
    AeProp {
        match_name: Some(match_name.to_string()),
        name: Some(name.to_string()),
        value_type: Some(kind.to_string()),
        value: Some(value),
        ..AeProp::default()
    }
}

#[test]
fn a_third_party_effect_maps_direct_to_the_ofx_plugin_the_user_has_installed() {
    a_discovered_plugin(
        "com.genarts.sapphire.Lighting.S_Glow",
        "S_Glow",
        GLOW_CONTROLS,
    );

    let ran = run(&effect(
        "S_Glow",
        "S_Glow",
        vec![
            vendor_leaf("S_Glow-0004", "Brightness", "float", serde_json::json!(2.5)),
            vendor_leaf("S_Glow-0005", "Width", "float", serde_json::json!(192.0)),
            vendor_leaf(
                "S_Glow-0009",
                "Centre",
                "colour",
                serde_json::json!([1.0, 0.0, 0.0, 1.0]),
            ),
            vendor_leaf(
                "S_Glow-0010",
                "Pivot",
                "point",
                serde_json::json!([960.0, 240.0]),
            ),
        ],
    ));

    assert!(ran.mapped, "an installed plug-in is a mapped effect");
    assert_eq!(
        ran.inst.effect.match_name, "ofx:com.genarts.sapphire.Lighting.S_Glow",
        "it is the plug-in itself, not Lumit's nearest likeness"
    );
    assert_eq!(ran.inst.effect.namespace, EffectNamespace::Ofx);
    assert_eq!(
        ran.inst
            .params
            .iter()
            .find(|p| p.id == "brightness")
            .map(|p| p.value.clone()),
        Some(EffectValue::Float(LumProperty::fixed(2.5))),
        "the control both builds name Brightness carried across"
    );
    assert_eq!(
        ran.inst
            .params
            .iter()
            .find(|p| p.id == "width")
            .map(|p| p.value.clone()),
        Some(EffectValue::Float(LumProperty::fixed(0.1))),
        "192 pixels of a 1920 wide layer is a tenth of its width"
    );
    assert_eq!(
        ran.inst
            .params
            .iter()
            .find(|p| p.id == "pivot_y")
            .map(|p| p.value.clone()),
        Some(EffectValue::Float(LumProperty::fixed(840.0))),
        "a point lands on the plug-in's pair of rows, measured up from the bottom"
    );
    assert!(
        ran.report.rows.iter().any(|r| matches!(
            &r.reason,
            Reason::EffectAsPlugin { match_name, carried, controls, .. }
                if match_name == "S_Glow" && *carried == 3 && *controls == 4
        )),
        "the report says which plug-in, and three of its four controls carried"
    );
    assert!(
        ran.report.rows.iter().any(|r| matches!(
            &r.reason,
            Reason::EffectParamNotCarried { param, .. } if param == "Centre"
        )),
        "the mismatched control is named rather than coerced"
    );
}

const CURVE: &[(f64, f64)] = &[
    (0.0, 0.0),
    (10.0, 20.0),
    (25.0, 50.0),
    (49.0, 98.0),
    (50.0, 100.0),
    (75.0, 100.0),
    (100.0, 100.0),
];

fn a_dissolve(percent: f64) -> AeProp {
    effect(
        "S_DissolveLuma",
        "S_DissolveLuma",
        vec![vendor_leaf(
            "S_DissolveLuma-0052",
            "Dissolve Percent",
            "float",
            serde_json::json!(percent),
        )],
    )
}

fn dissolve_percent(inst: &EffectInstance) -> Option<LumProperty> {
    inst.params
        .iter()
        .find(|p| p.id == "dissolve_percent")
        .and_then(|p| match &p.value {
            EffectValue::Float(v) => Some(v.clone()),
            _ => None,
        })
}

/// **Without the plug-in a Sapphire dissolve is a placeholder, and with it the
/// dissolve curve drives the plug-in's own Dissolve Percent.**
///
/// One test rather than two, and the order inside it is the point: the OFX
/// catalogue is a process-global, so registering the plug-in changes the
/// answer for the rest of the binary.
#[test]
fn a_sapphire_dissolve_carries_its_amount_through_the_dissolve_curve() {
    let ran = run(&a_dissolve(25.0));
    assert!(
        !ran.mapped,
        "without the plug-in it is a placeholder, not one of our effects"
    );

    a_discovered_plugin(
        "com.genarts.sapphire.Transitions.S_DissolveLuma",
        "S_DissolveLuma",
        DISSOLVE_CONTROLS,
    );
    for (input, expected) in CURVE {
        let ran = run(&a_dissolve(*input));
        assert_eq!(
            ran.inst.effect.match_name, "ofx:com.genarts.sapphire.Transitions.S_DissolveLuma",
            "the installed plug-in is the effect itself"
        );
        assert_eq!(
            dissolve_percent(&ran.inst),
            Some(LumProperty::fixed(*expected)),
            "Dissolve Percent {input} is the curve's {expected}"
        );
        assert!(
            ran.report.rows.iter().any(|r| matches!(
                &r.reason,
                Reason::EffectParamApproximated { param, .. } if param == "Dissolve Percent"
            )),
            "the curve is named in the report rather than applied silently"
        );
    }

    let mut amount = keyed(
        "S_DissolveLuma-0052",
        &[(0.0, 0.0, 3.0), (1.0, 25.0, 3.0), (2.0, 60.0, 3.0)],
    );
    amount.name = Some("Dissolve Percent".to_string());
    let ran = run(&effect("S_DissolveLuma", "S_DissolveLuma", vec![amount]));
    let Some(LumProperty {
        animation: Animation::Keyframed(keys),
        ..
    }) = dissolve_percent(&ran.inst)
    else {
        panic!("a keyframed Dissolve Percent stays keyframed");
    };
    assert_eq!(
        keys.iter().map(|k| k.value).collect::<Vec<_>>(),
        vec![0.0, 50.0, 100.0],
        "each key's value went through the curve"
    );
    for (key, speed) in keys.iter().zip([3.0, 6.0, 3.0 * 50.0 / 35.0]) {
        assert!(
            matches!(key.interp_in, SideInterp::Bezier { speed: got, .. } if (got - speed).abs() < 1e-9),
            "the ease keeps its shape over the new values"
        );
    }
    assert!(
        ran.report.rows.iter().any(|r| matches!(
            &r.reason,
            Reason::EffectParamApproximated { imported_as, .. }
                if imported_as.contains("keyframe")
        )),
        "the report says the curve is met at the keys and approximated between them"
    );
}

/// **Every mapping the table held when it was Rust still resolves to the same
/// Lumit effect.**
///
/// The list below is the sixty-two rows as they stood on the day the table moved
/// out of `fx_colour`/`fx_distort` and into `ae-effect-map.toml`, written down
/// once so that the move could not quietly change one of them. It is the point
/// of the file's existence turned into an assertion: an editable table is only
/// worth having if editing it is the *only* way a mapping changes.
///
/// Each row is a claim about the seam end to end rather than about the file:
/// the match name goes through [`crate::map::effects::map_effect`] exactly as an import
/// does, and the Lumit effect that comes back is compared. The two deliberate
/// placeholders are on the list too, as the effects that must NOT map.
#[test]
fn every_mapping_the_table_started_with_still_resolves() {
    const ROWS: &[(&str, &str)] = &[
        ("ADBE Gaussian Blur 2", "blur"),
        ("ADBE Motion Blur", "directional_blur"),
        ("ADBE Radial Blur", "radial_blur"),
        ("ADBE Glo2", "glow"),
        ("ADBE Easy Levels2", "levels"),
        ("ADBE HUE SATURATION", "hue_saturation"),
        ("ADBE Brightness & Contrast 2", "brightness"),
        ("ADBE Tint", "tint"),
        ("ADBE Photo Filter", "photo_filter"),
        ("ADBE Black&White", "black_and_white"),
        ("ADBE ShadowHighlight", "shadow_highlight"),
        ("ADBE Tritone", "tritone"),
        ("ADBE Posterize", "posterize"),
        ("ADBE Threshold", "threshold"),
        ("ADBE Broadcast Colors", "broadcast_safe"),
        ("ADBE Fill", "fill"),
        ("ADBE Ramp", "gradient"),
        ("ADBE Noise", "noise"),
        ("ADBE Fractal Noise", "fractal_noise"),
        ("ADBE Laser", "beam"),
        ("ADBE Lightning 2", "lightning"),
        ("APC Radio Waves", "radio_waves"),
        ("APC Vegas", "vegas"),
        ("VISINF Grain Implant", "add_grain"),
        ("ADBE Scribble Fill", "scribble"),
        ("ADBE Stroke", "stroke"),
        ("VIDEOCOPILOT LightSaber", "energy_line"),
        ("ADBE AudSpect", "audio_spectrum"),
        ("ADBE AudWave", "audio_spectrum"),
        ("ADBE Echo", "echo"),
        ("ADBE Posterize Time", "posterize_time"),
        ("ADBE Geometry2", "transform"),
        ("ADBE Set Matte3", "set_matte"),
        ("ADBE Tile", "tile"),
        ("ADBE Offset", "offset"),
        ("ADBE Mirror", "mirror"),
        ("ADBE Optics Compensation", "lens_distort"),
        ("ADBE Turbulent Displace", "turbulent_displace"),
        ("ADBE Corner Pin", "corner_pin"),
        ("ADBE Displacement Map", "displacement_map"),
        ("ADBE Polar Coordinates", "polar_coordinates"),
        ("ADBE Twirl", "twirl"),
        ("ADBE Spherize", "spherize"),
        ("ADBE Ripple", "ripple"),
        ("ADBE Wave Warp", "wave_warp"),
        ("ADBE BEZMESH", "bezier_warp"),
        ("ADBE WRPMESH", "warp"),
        ("ADBE SubspaceStabilizer", "stabilise"),
        ("ADBE Drop Shadow", "drop_shadow"),
        ("ADBE Roughen Edges", "roughen_edges"),
        ("ADBE Median", "median"),
        ("ADBE Minimax", "minimax"),
        ("ADBE Mosaic", "mosaic"),
        ("ADBE Find Edges", "find_edges"),
        ("ADBE Emboss", "emboss"),
        ("ADBE Texturize", "texturize"),
        ("ADBE Channel Blur", "channel_blur"),
        ("ADBE Linear Wipe", "linear_wipe"),
        ("ADBE Radial Wipe", "radial_wipe"),
        ("ADBE IRIS_WIPE", "iris_wipe"),
        ("ADBE Venetian Blinds", "venetian_blinds"),
        ("APC CardWipeCam", "card_wipe"),
        ("ADBE Gradient Wipe", "luma_fade"),
        ("ADBE Timewarp", "timewarp"),
        ("ADBE Slider Control", "slider_control"),
        ("ADBE Angle Control", "angle_control"),
        ("ADBE Checkbox Control", "checkbox_control"),
        ("ADBE Color Control", "colour_control"),
        ("ADBE Point Control", "point_control"),
        ("VISINF Grain Removal", "denoise"),
    ];

    for (ae, lumit) in ROWS {
        let ran = run(&effect(ae, ae, Vec::new()));
        if lumit.is_empty() {
            assert!(!ran.mapped, "{ae} must stay a placeholder");
            assert_eq!(ran.inst.effect.namespace, EffectNamespace::Placeholder);
            continue;
        }
        assert!(ran.mapped, "{ae} must still map");
        assert_eq!(
            ran.inst.effect.match_name, *lumit,
            "{ae} used to become {lumit}"
        );
        assert_eq!(ran.inst.effect.namespace, EffectNamespace::Builtin);
    }
}

#[test]
fn invert_complements_its_blend_and_reports_a_channel_it_cannot_keep() {
    let rgb = run(&effect(
        "ADBE Invert",
        "Invert",
        vec![
            leaf("ADBE Invert-0001", serde_json::json!(1)),
            keyed("ADBE Invert-0002", &[(0.0, 0.0, 4.0), (2.0, 75.0, 4.0)]),
        ],
    ));
    assert!(rgb.mapped);
    assert_eq!(rgb.inst.effect.match_name, "invert");
    let keys = rgb.keys("mix");
    assert!(close(keys[0].value, 100.0));
    assert!(close(keys[1].value, 25.0));
    assert!(matches!(
        keys[0].interp_out,
        SideInterp::Bezier { speed, .. } if close(speed, -4.0)
    ));
    assert!(
        !rgb.approximated("Channel"),
        "RGB is the channel set Lumit inverts: nothing to say"
    );

    let red = run(&effect(
        "ADBE Invert",
        "Invert",
        vec![
            leaf("ADBE Invert-0001", serde_json::json!(2)),
            leaf("ADBE Invert-0002", serde_json::json!(0)),
        ],
    ));
    assert!(
        red.mapped,
        "it still imports — the control is reported, not the effect dropped"
    );
    assert!(red.approximated("Channel"));
}

#[test]
fn sharpen_converts_its_amount_onto_the_kernel_coefficient() {
    let ran = run(&effect(
        "ADBE Sharpen",
        "Sharpen",
        vec![keyed(
            "ADBE Sharpen-0001",
            &[(0.0, 0.0, 20.0), (2.0, 150.0, 20.0)],
        )],
    ));
    assert!(ran.mapped);
    assert_eq!(ran.inst.effect.match_name, "sharpen_simple");
    let keys = ran.keys("amount");
    assert!(close(keys[0].value, 0.0), "zero is zero on both sides");
    assert!(close(keys[1].value, 1.5));
    assert!(matches!(
        keys[0].interp_out,
        SideInterp::Bezier { speed, .. } if close(speed, 0.2)
    ));
    assert!(ran.rebased("Sharpen Amount"));
    assert!(close(ran.f("radius"), 1.0));
}

#[test]
fn the_sabre_plugin_maps_its_controls_by_name() {
    let m = |i: u32| format!("VIDEOCOPILOT LightSaber-{i:04}");
    let node = effect(
        "VIDEOCOPILOT LightSaber",
        "Saber",
        vec![
            vendor_leaf(&m(73), "Glow Spread", "float", serde_json::json!(0.5)),
            vendor_leaf(&m(5), "Core Size", "float", serde_json::json!(3.0)),
            vendor_leaf(&m(4), "Glow Intensity", "float", serde_json::json!(50.0)),
            vendor_leaf(&m(40), "Distortion Amount", "float", serde_json::json!(2.0)),
            vendor_leaf(&m(55), "Distortion Amount", "float", serde_json::json!(3.0)),
            vendor_leaf(
                &m(70),
                "Composite Settings",
                "float",
                serde_json::json!(3.0),
            ),
            vendor_leaf(&m(10), "Core Type", "float", serde_json::json!(2.0)),
        ],
    );
    let ran = run(&node);
    assert!(ran.mapped);
    let f = |id: &str| match ran.inst.param(id) {
        Some(EffectValue::Float(p)) => p.value_at(0.0),
        other => panic!("{id}: {other:?}"),
    };
    assert!((f("glow_size") - 60.0).abs() < 1e-4);
    assert!((f("core_size") - 10.0).abs() < 1e-4);
    assert!((f("glow_intensity") - 100.0).abs() < 1e-4);
    assert!((f("glow_distortion") - 2.0).abs() < 1e-4);
    assert!((f("core_distortion") - 3.0).abs() < 1e-4);
    assert_eq!(ran.inst.param("source"), Some(&EffectValue::Choice(1)));
    assert_eq!(
        ran.inst.param("composite_on_original"),
        Some(&EffectValue::Bool(true))
    );
}

#[test]
fn an_audio_spectrum_keeps_its_numbers_and_its_ring() {
    let named = |name: &str, value: f64| AeProp {
        name: Some(name.to_string()),
        ..leaf(name, serde_json::json!(value))
    };
    let r = run(&effect(
        "ADBE AudSpect",
        "Audio Spectrum",
        vec![
            named("Start Frequency", 20.0),
            named("End Frequency", 2000.0),
            named("Frequency bands", 64.0),
            named("Thickness", 3.0),
            named("Use Polar Path", 1.0),
            named("Display Options", 1.0),
        ],
    ));
    assert_eq!(r.f("start_frequency"), 20.0);
    assert_eq!(r.f("end_frequency"), 2000.0);
    assert_eq!(r.f("bands"), 64.0);
    assert_eq!(r.f("thickness"), 3.0);
    assert_eq!(
        r.choice("shape"),
        lumit_core::fx::effects::audio_spectrum::SHAPE_RING
    );
}

#[test]
fn a_preset_key_between_frames_keeps_its_time() {
    let mut params = keyed(
        "ADBE Gaussian Blur 2-0001",
        &[(0.0, 5.0, 0.0), (2.0 / 30.0, 9.0, 0.0)],
    );
    for key in params.keyframes.iter_mut().flatten() {
        key.out_interp = Some("HOLD".to_string());
    }
    let (made, _) = crate::map::map_preset(
        "Preset",
        &[effect(
            "ADBE Gaussian Blur 2",
            "Gaussian Blur",
            vec![params],
        )],
        (W, H),
    );
    let Some(EffectValue::Float(p)) = made[0].param("radius") else {
        panic!("no radius");
    };
    let Animation::Keyframed(keys) = &p.animation else {
        panic!("not keyed");
    };
    assert!(keys[1].time <= Rational::new(2, 30).unwrap());
}
