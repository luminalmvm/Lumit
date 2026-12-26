use std::sync::Arc;

use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::expression::ExpressionContext;
use crate::fx::effects::custom_shader::{source_of, EXTRA_KEY};
use crate::fx::{builtins::instantiate, markers::MarkerContext, params::ParamId, params::Value};
use crate::model::{EffectParam, EffectValue};

const NINE: &str = r#"
struct Params {
    /// @slider(0, 200) @default(25) @unit(px) Radius
    radius: f32,
    /// @bounded(0, 1) @default(0.5) Blend point
    blend_point: f32,
    /// @dial @default(0) Angle
    angle: f32,
    /// @counter(1, 16) @default(4) Steps
    steps: i32,
    /// @toggle @default(true) Invert
    invert: u32,
    /// @choice("Soft", "Hard", "Wrapped") @default("Soft") Edge
    edge: u32,
    /// @colour @default(1, 0.5, 0.2, 1) Tint
    tint: vec4<f32>,
    /// @point @default(960, 540) Centre
    centre: vec2<f32>,
    /// @seed Seed
    seed_v: u32,
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    return lumit_sample(uv) * p.radius;
}
"#;

fn program(source: &str) -> &'static ShaderProgram {
    match build(source) {
        Ok(p) => Box::leak(Box::new(p)),
        Err(e) => panic!("expected a program, got: {e}"),
    }
}

fn row<'a>(p: &'a ShaderProgram, id: &str) -> &'a ParamSchema {
    p.params
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no row `{id}` in {:?}", p.params))
}

#[test]
fn a_shader_reading_host_time_cannot_reuse_an_earlier_picture() {
    let animated = r"
        fn shade(uv: vec2<f32>) -> vec4<f32> {
            let host = lumit;
            return lumit_sample(uv) * host.time;
        }
    ";
    assert!(program(animated).reads_time);
    assert!(!program(NINE).reads_time);
}

#[test]
fn the_annotation_reader_derives_every_kind() {
    let p = program(NINE);
    assert_eq!(
        p.params.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![
            "radius",
            "blend_point",
            "angle",
            "steps",
            "invert",
            "edge",
            "tint",
            "centre_x",
            "centre_y",
            "seed_v",
        ],
        "declaration order is the schema order, and a point is two rows"
    );

    let radius = row(p, "radius");
    assert_eq!(radius.label, "Radius");
    assert_eq!(radius.unit, Unit::Px);
    assert_eq!(
        radius.kind,
        ParamKind::Float {
            default: 25.0,
            slider: (0.0, 200.0),
            hard: (None, None)
        }
    );
    assert_eq!(
        row(p, "blend_point").kind,
        ParamKind::Slider {
            default: 0.5,
            range: (0.0, 1.0),
            log: false
        }
    );
    assert_eq!(
        row(p, "angle").kind,
        ParamKind::Angle {
            default: 0.0,
            dial_step: 15.0
        }
    );
    assert_eq!(row(p, "angle").unit, Unit::Degrees, "a dial is degrees");
    assert_eq!(
        row(p, "steps").kind,
        ParamKind::Int {
            default: 4,
            slider: (1, 16),
            hard: (None, None)
        }
    );
    assert_eq!(row(p, "invert").kind, ParamKind::Bool { default: true });
    assert_eq!(
        row(p, "edge").kind,
        ParamKind::Choice {
            options: &["Soft", "Hard", "Wrapped"],
            default: 0,
            dividers_after: &[]
        }
    );
    assert_eq!(
        row(p, "tint").kind,
        ParamKind::Colour {
            default: [1.0, 0.5, 0.2, 1.0],
            range: (0.0, 1.0)
        }
    );
    assert_eq!(row(p, "centre_x").label, "Centre X");
    assert_eq!(row(p, "centre_y").label, "Centre Y");
    assert_eq!(row(p, "centre_x").unit, Unit::Px, "a point is px@comp");
    assert_eq!(row(p, "seed_v").kind, ParamKind::Seed);
    assert!(p.notes.is_empty(), "nothing was skipped: {:?}", p.notes);
}

#[test]
fn the_reader_never_panics() {
    let mut cases: Vec<String> = vec![
        String::new(),
        "struct".to_owned(),
        "struct Params".to_owned(),
        "struct Params {".to_owned(),
        "struct Params { a".to_owned(),
        "struct Params { a: }".to_owned(),
        "struct Params { : f32, }".to_owned(),
        "fn shade(".to_owned(),
        "}}}}{{{{".to_owned(),
        "/* unterminated".to_owned(),
        "/// @".to_owned(),
        "struct Params { /// @slider( \n a: f32, }".to_owned(),
        "структ Пар { }".to_owned(),
        "fn shade(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); } // 🎛".to_owned(),
        "var<uniform> \u{0}: f32;".to_owned(),
    ];
    for i in 0..NINE.len() {
        if NINE.is_char_boundary(i) {
            cases.push(NINE[..i].to_owned());
        }
    }
    for c in &cases {
        // A refusal is an answer; a panic is not. `build` returning at all is
        // the assertion.
        let _ = build(c);
    }
}

#[test]
fn a_shader_that_declares_its_own_binding_is_refused_at_the_edit() {
    let err = build(
        "@group(0) @binding(7) var<uniform> mine: f32;\n\
         fn shade(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }",
    )
    .unwrap_err();
    assert_eq!(err, ShaderRefusal::OwnBinding);
    assert!(err.to_string().contains("the host declares the bindings"));
}

#[test]
fn the_packed_bytes_land_where_the_struct_says() {
    let p = program(NINE);
    let entries = vec![
        (ParamId::new("radius"), Value::Float(12.5)),
        (ParamId::new("steps"), Value::Int(7)),
        (ParamId::new("invert"), Value::Bool(true)),
        (ParamId::new("edge"), Value::Choice(2)),
        (ParamId::new("tint"), Value::Colour([0.25, 0.5, 0.75, 1.0])),
        (ParamId::new("centre_x"), Value::Float(960.0)),
        (ParamId::new("centre_y"), Value::Float(540.0)),
    ];
    let bytes = p.pack(crate::fx::params::Params::new(&entries));
    assert_eq!(bytes.len(), 64);
    let f32_at = |o: usize| f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let i32_at = |o: usize| i32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    assert_eq!(f32_at(0), 12.5);
    assert_eq!(f32_at(4), 0.5, "blend_point's declared default");
    assert_eq!(i32_at(12), 7);
    assert_eq!(u32_at(16), 1);
    assert_eq!(u32_at(20), 2);
    assert_eq!(f32_at(32), 0.25);
    assert_eq!(f32_at(44), 1.0);
    assert_eq!(f32_at(48), 960.0);
    assert_eq!(f32_at(52), 540.0);
    assert_eq!(&bytes[60..64], &[0, 0, 0, 0]);
}

fn key(t: i64, v: f64) -> Keyframe {
    Keyframe {
        time: crate::time::Rational::new(t, 1).unwrap(),
        value: v,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    }
}

fn instance_with_shader() -> crate::model::EffectInstance {
    let mut inst = instantiate("custom_shader").unwrap();
    let mut block = serde_json::Map::new();
    block.insert("language".into(), "wgsl".into());
    block.insert("source".into(), NINE.into());
    inst.extra
        .insert(EXTRA_KEY.to_owned(), serde_json::Value::Object(block));
    inst.params.push(EffectParam {
        id: "radius".to_owned(),
        value: EffectValue::Float(Property {
            animation: Animation::Keyframed(vec![key(0, 10.0), key(1, 20.0)]),
            extra: serde_json::Map::new(),
        }),
        seed_keys: None,
        extra: serde_json::Map::new(),
    });
    inst
}

fn resolved_radius(inst: &crate::model::EffectInstance, lt: f64, px_scale: f32) -> Option<f32> {
    let ops = crate::fx::resolved::resolve_stack(
        std::slice::from_ref(inst),
        lt,
        2202.9,
        px_scale,
        &MarkerContext::NONE,
        Arc::new(ExpressionContext::detached()),
    );
    let fx = ops.get(0)?;
    match fx.params.get(ParamId::new("radius"))? {
        Value::Float(v) => Some(v),
        _ => None,
    }
}

#[test]
fn a_derived_parameter_animates_and_serialises_like_a_declared_one() {
    let inst = instance_with_shader();
    assert_eq!(resolved_radius(&inst, 0.0, 1.0), Some(10.0));
    assert_eq!(resolved_radius(&inst, 1.0, 1.0), Some(20.0));
    // `@unit(px)` means px@comp, so the preview factor moves it exactly as it
    // moves a declared pixel count.
    assert_eq!(resolved_radius(&inst, 1.0, 0.5), Some(10.0));
    let json = serde_json::to_string(&inst).unwrap();
    let back: crate::model::EffectInstance = serde_json::from_str(&json).unwrap();
    assert_eq!(source_of(&back), Some(NINE));
    assert_eq!(resolved_radius(&back, 1.0, 1.0), Some(20.0));
}

#[test]
fn removing_a_shader_uniform_leaves_its_parameter_and_its_expression_alive() {
    let mut inst = instance_with_shader();
    let shorter = "struct Params {\n  /// Steps\n  steps: i32,\n}\n\
                   fn shade(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }";
    let mut block = serde_json::Map::new();
    block.insert("source".into(), shorter.into());
    inst.extra
        .insert(EXTRA_KEY.to_owned(), serde_json::Value::Object(block));
    assert!(
        inst.params.iter().any(|p| p.id == "radius"),
        "the stored row outlives the uniform it was derived from"
    );
    let def = crate::fx::catalogue::BUILTIN_DEFS
        .get("custom_shader")
        .unwrap();
    assert_eq!(
        def.derived(&inst).iter().map(|r| r.id).collect::<Vec<_>>(),
        vec!["steps"],
        "and the offered set is the source's, not the document's"
    );
    assert_eq!(resolved_radius(&inst, 1.0, 1.0), None);
}

/// **A fresh Custom shader opens with an example that compiles** (owner,
/// 2026-09-01). The starter exists to show the format, so a starter the host
/// refuses would teach the wrong one — and it is neutral on purpose, which is
/// the second half of what it promises.
#[test]
fn the_starter_shader_compiles_and_changes_nothing() {
    let inst = crate::fx::builtins::instantiate_for_raster("custom_shader", 1920.0, 1080.0)
        .expect("the catalogue knows it");
    let source =
        crate::fx::effects::custom_shader::source_of(&inst).expect("a fresh instance has one");
    assert!(
        crate::fx::shader::program_for(source).is_ok(),
        "the starter must pass every refusal the host makes"
    );

    let program = crate::fx::shader::program_for(source).expect("compiled");
    let ids: Vec<String> = program.params.iter().map(|p| p.id.to_string()).collect();
    assert_eq!(ids, vec!["gain", "tint"], "the example declares both kinds");

    assert_eq!(
        crate::fx::builtins::instantiate("custom_shader")
            .map(|plain| crate::fx::effects::custom_shader::source_of(&plain).is_none()),
        Some(true),
        "the pure schema default is still empty - presets and tests keep it"
    );
}

/// The shader draws as you type, so every settle of the keyboard asks for a new
/// distinct source. Without a ceiling that is a slow leak with a person on the
/// other end of it, since the cache cannot let anything go while its entries are
/// `&'static` (see `program_for`).
///
/// Driven against a cache of this test's own, with a ceiling of three: the
/// shipped one is process-wide and holds four thousand, so a test that filled it
/// would leave every test scheduled after it unable to read a shader. The lines
/// under test are the same ones.
#[test]
fn a_session_may_not_read_shaders_without_end() {
    use crate::fx::shader::{program_in, ProgramCache, ShaderRefusal};

    let cache = ProgramCache::default();
    let source = |n: usize| {
        format!(
            "// {n}\nfn shade(uv: vec2<f32>) -> vec4<f32> {{ return vec4<f32>(uv, 0.0, 1.0); }}\n"
        )
    };

    for n in 0..3 {
        assert!(
            program_in(&cache, &source(n), 3).is_ok(),
            "an ordinary shader was refused below the ceiling"
        );
    }

    let refused = program_in(&cache, &source(3), 3);
    assert!(
        matches!(refused, Err(ShaderRefusal::TooManyPrograms { limit: 3 })),
        "{refused:?}"
    );
    let words = ShaderRefusal::TooManyPrograms { limit: 3 }.to_string();
    assert!(words.contains('3'), "{words}");

    assert!(
        program_in(&cache, &source(0), 3).is_ok(),
        "a source already read must still be served after the ceiling"
    );
}

#[test]
fn a_parameter_can_carry_a_comment_or_share_a_line() {
    let source = |fields: &str| {
        format!(
            "struct Params {{ {fields}\n}}\nfn shade(uv: vec2<f32>) -> vec4<f32> {{ return lumit_sample(uv); }}"
        )
    };
    let names = |fields: &str| -> Vec<&str> {
        build(&source(fields))
            .unwrap()
            .fields
            .iter()
            .map(|f| f.name)
            .collect()
    };
    assert_eq!(names("\nradius: f32, // blur, in pixels"), ["radius"]);
    assert_eq!(
        names("a: f32, /* one */ b: vec2<f32>, c: u32"),
        ["a", "b", "c"]
    );
    let program = build(&source(
        "\n/// @choice(\"Red, green\", \"Blue\") Pick\npick: u32,",
    ))
    .unwrap();
    assert!(matches!(
        program.fields[0].params[0].kind,
        ParamKind::Choice { options, .. } if options.len() == 2
    ));
}

#[test]
fn a_length_reaches_the_shader_in_composition_pixels() {
    let source = "struct Params {\n\
        /// @slider(0, 100) @default(20) @unit(px) Radius\n\
        radius: f32,\n\
        /// @slider(0, 100) @default(7) Amount\n\
        amount: f32,\n\
        /// @point Centre\n\
        centre: vec2<f32>,\n\
        };\n\
        fn shade(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(p.radius); }";
    let mut e = instantiate("custom_shader").unwrap();
    e.extra.insert(
        EXTRA_KEY.to_owned(),
        serde_json::json!({ "language": "wgsl", "source": source }),
    );
    let resolve = |px_scale: f32| {
        crate::fx::resolved::resolve_stack(
            std::slice::from_ref(&e),
            0.0,
            1000.0 * px_scale,
            px_scale,
            &MarkerContext::NONE,
            std::sync::Arc::new(crate::expression::ExpressionContext::detached()),
        )
    };
    let program = program(source);
    let packed = |ops: &crate::fx::params::ResolvedStack| program.pack(ops.get(0).unwrap().params);
    let full = packed(&resolve(1.0));
    assert_eq!(full[..4], 20.0f32.to_le_bytes());
    assert_eq!(packed(&resolve(0.5)), full);
    let mut moved = resolve(1.0);
    moved.rescale_spatial(0.25);
    assert_eq!(packed(&moved), full);
}

#[test]
fn a_counter_on_a_float_keeps_its_ends() {
    let p = program(
        r#"
struct Params {
    /// @counter(1, 32) @default(1) Iterations
    iterations: f32,
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    return lumit_sample(uv) * p.iterations;
}
"#,
    );
    let ParamKind::Float { slider, .. } = row(p, "iterations").kind else {
        panic!("a number");
    };
    assert_eq!(slider, (1.0, 32.0));
}
