//! The Custom shader's GPU-side tests (docs/impl/custom-shader.md §8 items 11,
//! 12, 15, 16, 17, 18, 19 and the line-number half of 10).
//!
//! **In plain terms.** The half of the effect that needs a graphics card, and the
//! half that only needs the shader compiler. The compiler half runs everywhere,
//! including on a machine and a CI runner with no card, which is the whole point
//! of validating a user's text through naga rather than at pipeline creation.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::fx::shader;
use lumit_gpu::fx::{
    common::readback_linear_f32, common::upload_linear_f32, custom_shader::validate,
};

const EVERYTHING: &str = r#"
struct Params {
    /// @slider(0, 2) @default(1) Gain
    gain: f32,
    /// @colour @default(0, 0, 0, 1) Tint
    tint: vec4<f32>,
    /// @point @default(0, 0) Centre
    centre: vec2<f32>,
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let a = lumit_sample(uv);
    let b = lumit_sample2(uv);
    let c = lumit_orig(uv);
    let d = lumit_load(vec2<i32>(0, 0));
    let k = lumit_matte(uv) * lumit.matte_on + lumit.input2_on;
    let t = lumit.time + f32(lumit.seed) + lumit.comp_scale;
    let px = lumit_px(uv) + p.centre;
    let u = lumit_premult(lumit_unpremult(a));
    return (u * p.gain + p.tint + b * 0.0 + c * 0.0 + d * 0.0)
        + vec4<f32>(k * 0.0 + t * 0.0 + px.x * 0.0);
}
"#;

const INVERT: &str = r#"
fn shade(uv: vec2<f32>) -> vec4<f32> {
    let c = lumit_unpremult(lumit_sample(uv));
    return lumit_premult(vec4<f32>(1.0 - c.rgb, c.a));
}
"#;

fn program(source: &str) -> &'static shader::ShaderProgram {
    shader::program_for(source).expect("a program")
}

fn header(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(shader::HEADER_SIZE);
    for v in [0u32, 0, w, h] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&1.0f32.to_le_bytes()); // comp_scale
    out.extend_from_slice(&0.0f32.to_le_bytes()); // time
    out.extend_from_slice(&7u32.to_le_bytes()); // seed
    out.extend_from_slice(&1.0f32.to_le_bytes()); // mix_amt
    out.extend_from_slice(&0.0f32.to_le_bytes()); // matte_on
    out.extend_from_slice(&0.0f32.to_le_bytes()); // input2_on
    for v in [w, h] {
        out.extend_from_slice(&v.to_le_bytes()); // raster_size
    }
    assert_eq!(out.len(), shader::HEADER_SIZE);
    out
}

fn picture(w: u32, h: u32) -> Vec<f32> {
    let mut img = vec![0.0f32; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let g = (x + y) as f32 / (w + h) as f32;
            let a = if x < w / 2 { 1.0 } else { 0.5 };
            img[i] = g * a;
            img[i + 1] = (1.0 - g) * a;
            img[i + 2] = 0.25 * a;
            img[i + 3] = a;
        }
    }
    img
}

#[test]
fn a_broken_shader_refuses_calmly_with_the_users_own_line_number() {
    // A source whose seventh line will not compile, under its own Params and
    // forty-odd lines of host prologue. What the person sees must say seven.
    let source = "struct Params {\n\
         \x20   /// @slider(0, 1) @default(1) Gain\n\
         \x20   gain: f32,\n\
         };\n\
         \n\
         fn shade(uv: vec2<f32>) -> vec4<f32> {\n\
         \x20   return nonsense_function(p.gain);\n\
         }\n";
    let custom = program(source);
    let lfx = shader::build_passes(source, &["shade"]).expect("a program");
    let texts = [(custom, custom.assembled.as_str())]
        .into_iter()
        .chain(lfx.passes.iter().map(|(_, text)| (&lfx, text.as_str())));
    for (p, text) in texts {
        let raw = validate(text).expect_err("a call to nothing must not validate");
        let line = p.prologue_lines + 7;
        assert!(
            raw.contains(&format!("wgsl:{line}:")) && raw.contains(&format!("{line} │")),
            "naga counts from the top of the assembled module: {raw}"
        );
        let shown = p.remap_error(&raw);
        assert!(
            shown.contains("wgsl:7:")
                && shown.lines().any(|l| l.trim_start().starts_with("7 │"))
                && !shown.contains(&line.to_string()),
            "the user is shown their own line, in the header and the gutter: {shown}"
        );
        assert_eq!(
            shown.lines().map(|l| l.find('│')).collect::<Vec<_>>(),
            raw.lines().map(|l| l.find('│')).collect::<Vec<_>>(),
            "the gutter keeps its width: {shown}"
        );
        assert!(
            !shown.starts_with("in the host's own wrapper"),
            "and this one is theirs, not ours: {shown}"
        );
    }
}

fn answering(answer: &str) -> &'static shader::ShaderProgram {
    program(&format!(
        "fn shade(uv: vec2<f32>) -> vec4<f32> {{\n    {answer}\n}}\n"
    ))
}

#[test]
fn a_shader_that_nests_too_deeply_is_refused_with_its_line_number() {
    let many = 20_000;
    let ladder = "else if (uv.x > 0.5) { return vec4<f32>(1.0); }\n".repeat(many);
    for (name, answer) in [
        (
            "brackets",
            format!(
                "return vec4<f32>({}1.0{});",
                "(".repeat(many),
                ")".repeat(many)
            ),
        ),
        (
            "indexes",
            format!(
                "return vec4<f32>({}0{});",
                "uv[".repeat(many),
                "]".repeat(many)
            ),
        ),
        (
            "signs",
            format!("return vec4<f32>({}1.0);", "- ".repeat(many)),
        ),
        (
            "a sum",
            format!("return vec4<f32>(uv.x{});", " + uv.x".repeat(many)),
        ),
        (
            "a sum in steps",
            format!(
                "return vec4<f32>({}uv.x{});",
                "(".repeat(150),
                format!("{})", " * uv.x".repeat(20)).repeat(150)
            ),
        ),
        ("members", format!("return uv{};", ".xy".repeat(many))),
        (
            "branches",
            format!("if (uv.x > 0.9) {{ return vec4<f32>(0.0); }}\n{ladder}return vec4<f32>(0.5);"),
        ),
    ] {
        let custom = answering(&answer);
        let raw = validate(&custom.assembled).expect_err(name);
        let shown = custom.remap_error(&raw);
        assert!(
            shown.starts_with("error: the shader nests too deeply\n") && shown.contains("wgsl:"),
            "{name}: {}",
            shown.chars().take(200).collect::<String>()
        );
        assert!(
            name == "branches" || shown.contains("wgsl:2:"),
            "{name} names the line it is on"
        );
    }
}

#[test]
fn a_long_shader_that_does_not_nest_deeply_is_accepted() {
    let table = "vec2<f32>(0.25 * 2.0, -1.0), ".repeat(2_000);
    let steps = "c = c * 0.5 + vec4<f32>(uv.x, -uv.y, (1.0 - uv.x) * 0.5, 1.0);\n".repeat(300);
    let blur = " + lumit_sample(uv + vec2<f32>(1.0, -1.0) * 0.01).rgba * 0.01".repeat(25);
    let checks =
        "if (uv.x > 0.5) { c.x += 1.0; } else if (uv.y > 0.5) { c.y += 1.0; }\n".repeat(300);
    let source = format!(
        "const TABLE = array<vec2<f32>, 2000>({table});\n\
         /* ((((( /* else if */ ((((( */\n\
         fn shade(uv: vec2<f32>) -> vec4<f32> {{\n\
         \x20   var c = vec4<f32>(TABLE[3], 0.0, 1.0){blur};\n\
         {steps}{checks}\x20   return c; // {}\n\
         }}\n",
        "(".repeat(500)
    );
    let custom = program(&source);
    assert_eq!(validate(&custom.assembled), Ok(()));
}

#[test]
fn a_golden_shader_renders_deterministically() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (16u32, 12u32);
    let img = picture(w, h);
    let tex = upload_linear_f32(&ctx, &img, w, h);
    let p = program(INVERT);
    let (pipeline, badge) = fx
        .shader_pipeline(&ctx, 1, &p.assembled)
        .expect("invert compiles");
    assert!(badge.is_none(), "a shader that compiles wears no badge");
    let params = p.pack(lumit_core::fx::params::Params::new(&[]));
    let draw = || {
        let out = fx.custom_shader(
            &ctx,
            &pipeline,
            &tex,
            &tex,
            None,
            None,
            w,
            h,
            &header(w, h),
            &params,
        );
        readback_linear_f32(&ctx, &out, w, h).expect("readback")
    };
    let first = draw();
    let second = draw();
    assert_eq!(
        first, second,
        "the same inputs render bit-identically twice"
    );
    for i in (0..first.len()).step_by(4) {
        let a = img[i + 3];
        let want = if a > 0.0 { (1.0 - img[i] / a) * a } else { 0.0 };
        assert!(
            (first[i] - want).abs() < 2e-3,
            "pixel {i}: {} vs {want}",
            first[i]
        );
        assert!((first[i + 3] - a).abs() < 2e-3, "alpha is left alone");
    }
}

fn gnode(id: u32, kind: &str) -> lumit_core::fx::shader::graph::ShaderNode {
    lumit_core::fx::shader::graph::ShaderNode {
        id,
        kind: kind.to_owned(),
        settings: serde_json::Map::new(),
    }
}

fn gedge(
    from: u32,
    from_port: u32,
    to: u32,
    to_port: u32,
) -> lumit_core::fx::shader::graph::ShaderEdge {
    lumit_core::fx::shader::graph::ShaderEdge {
        from,
        from_port,
        to,
        to_port,
    }
}

fn at_defaults(
    ctx: &lumit_gpu::test_support::Lease,
    (source, passes): (&str, &[&str]),
    img: &[f32],
    w: u32,
    h: u32,
) -> Vec<f32> {
    let fx = ctx.fx();
    let tex = upload_linear_f32(ctx, img, w, h);
    let p = shader::build_passes(source, passes).expect("a program");
    let shade = &p.passes.last().expect("a pass").1;
    let pipeline = fx.lfx_pipeline(ctx, shade, true).expect("compiles");
    let params = p.pack(lumit_core::fx::params::Params::new(&[]));
    let head = header(w, h);
    let out = fx.lfx_pass(
        ctx,
        (&pipeline, true),
        &tex,
        None,
        None,
        &[],
        w,
        h,
        &head,
        &params,
    );
    readback_linear_f32(ctx, &out, w, h).expect("readback")
}

fn with(source: &str, changes: &[(&str, &str)]) -> String {
    changes
        .iter()
        .fold(source.to_owned(), |source, (from, to)| {
            assert!(source.contains(from), "{from}");
            source.replace(from, to)
        })
}

#[test]
fn a_hard_falloff_covers_the_whole_shape() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (16u32, 12u32);
    let draw = |shape: &str| {
        let mut source =
            include_str!("../../../lumit-extensions/builtin/siceliot/falloff.wgsl").to_owned();
        for (from, to) in [
            (
                "@default(\"Circle\") Shape",
                format!("@default(\"{shape}\") Shape"),
            ),
            ("@default(960, 540)", "@default(8, 6)".to_owned()),
            (
                "@default(800) @unit(px) Width",
                "@default(8) @unit(px) Width".to_owned(),
            ),
            (
                "@default(800) @unit(px) Height",
                "@default(6) @unit(px) Height".to_owned(),
            ),
            ("@default(50) Softness", "@default(0) Softness".to_owned()),
        ] {
            assert!(source.contains(from), "{from}");
            source = source.replace(from, &to);
        }
        at_defaults(&ctx, (&source, &["shade"]), &picture(w, h), w, h)
    };
    let boxed = draw("Box");
    for (i, px) in boxed.chunks(4).enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let inside = (4..12).contains(&x) && (3..9).contains(&y);
        let want = f32::from(u8::from(inside));
        assert!((px[0] - want).abs() < 1e-4, "pixel {x}, {y}: {}", px[0]);
    }
    let area: f32 = draw("Circle").chunks(4).map(|px| px[0]).sum();
    let want = std::f32::consts::PI * 4.0 * 3.0;
    assert!((area - want).abs() < 1.0, "{area} for {want}");
}

#[test]
fn a_light_sweep_thinner_than_a_pixel_fades_with_its_width() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (16u32, 12u32);
    let img = [0.0, 0.0, 0.0, 1.0].repeat((w * h) as usize);
    let light = |width: &str| {
        let source = with(
            include_str!("../../../lumit-extensions/builtin/siceliot/light-sweep.wgsl"),
            &[
                ("@default(960, 540)", "@default(8, 6)"),
                ("@default(30) Angle", "@default(0) Angle"),
                ("@default(160)", &format!("@default({width})")),
            ],
        );
        let out = at_defaults(&ctx, (&source, &["shade"]), &img, w, h);
        out.chunks(4).map(|px| px[0]).sum::<f32>() / h as f32
    };
    for (width, want) in [("0", 0.0), ("0.5", 0.5), ("1", 1.0)] {
        let got = light(width);
        assert!((got - want).abs() < 2e-3, "{width}: {got} for {want}");
    }
}

#[test]
fn a_new_water_drop_leaves_the_earlier_rings_spreading() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (96u32, 4u32);
    let img = [0.0, 0.0, 0.0, 1.0].repeat((w * h) as usize);
    let at = |fell: &str| {
        let source = with(
            include_str!("../../../lumit-extensions/builtin/siceliot/water-drop.wgsl"),
            &[
                ("@default(960, 540)", "@default(0, 2)"),
                ("@default(60) @unit(px)", "@default(12) @unit(px)"),
                ("@default(400) Speed", "@default(24) Speed"),
                (
                    "@default(0) @unit(s) Start",
                    &format!("@default({fell}) @unit(s) Start"),
                ),
                ("@default(0) @unit(s) Repeat", "@default(1) @unit(s) Repeat"),
                ("lumit.time", "0.0"),
            ],
        );
        at_defaults(&ctx, (&source, &["shade"]), &img, w, h)
    };
    let (before, after) = (at("-9.9999"), at("-10.0001"));
    let apart = before.iter().zip(&after).map(|(a, b)| (a - b).abs());
    let apart = apart.fold(0.0, f32::max);
    assert!(apart < 0.02, "the picture jumped by {apart}");
    let far = after.chunks(4).take(w as usize).skip(70).map(|px| px[0]);
    let (low, high) = far.fold((1.0f32, 0.0f32), |(l, h), v| (l.min(v), h.max(v)));
    assert!(
        high - low > 0.1,
        "the oldest rings are gone: {low} to {high}"
    );
}

#[test]
fn lighting_with_no_length_casts_no_shadow() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (16u32, 12u32);
    let source = with(
        include_str!("../../../lumit-extensions/builtin/siceliot/lighting.wgsl"),
        &[(
            "@default(400) @unit(px) Length",
            "@default(0) @unit(px) Length",
        )],
    );
    let empty = vec![0.0; (w * h * 4) as usize];
    let passes = ["squares", "blocks", "shade"];
    let out = at_defaults(&ctx, (&source, &passes), &empty, w, h);
    assert_eq!(out, empty);
}

#[test]
fn a_conical_gradient_with_no_width_draws_nothing() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (16u32, 12u32);
    let img = [0.0, 0.0, 0.0, 1.0].repeat((w * h) as usize);
    let alpha = |end_centre: &str, end_radius: &str| -> Vec<f32> {
        let source = with(
            include_str!("../../../lumit-extensions/builtin/siceliot/conical-gradient.wgsl"),
            &[
                (
                    "@default(960, 540) Start centre",
                    "@default(2.5, 2.5) Start centre",
                ),
                (
                    "@default(960, 540) End centre",
                    &format!("@default({end_centre}) End centre"),
                ),
                (
                    "@default(800) @unit(px) End radius",
                    &format!("@default({end_radius}) @unit(px) End radius"),
                ),
            ],
        );
        let out = at_defaults(&ctx, (&source, &["shade"]), &img, w, h);
        out.chunks(4).map(|px| px[3]).collect()
    };
    let line = alpha("12.5, 8.5", "0");
    assert!(line.iter().all(|a| *a == 0.0), "{line:?}");
    let cone = alpha("12.5, 8.5", "3");
    assert!(cone.contains(&0.0) && cone.contains(&1.0), "{cone:?}");
    let round = alpha("2.5, 2.5", "8");
    assert!(round.iter().all(|a| *a == 1.0), "{round:?}");
}

#[test]
fn a_sweep_gradient_of_one_colour_shows_no_seam() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (16u32, 12u32);
    let img = [0.0, 0.0, 0.0, 1.0].repeat((w * h) as usize);
    let source = with(
        include_str!("../../../lumit-extensions/builtin/siceliot/sweep-gradient.wgsl"),
        &[
            ("@default(960, 540)", "@default(4, 5.8)"),
            (
                "@default(\"Linear\") Interpolation",
                "@default(\"Constant\") Interpolation",
            ),
            ("@default(50) Position 2", "@default(0) Position 2"),
        ],
    );
    let out = at_defaults(&ctx, (&source, &["shade"]), &img, w, h);
    for px in out.chunks(4) {
        assert!((px[0] - 0.9).abs() < 2e-3 && px[2] < 0.03, "{px:?}");
    }
}

#[test]
fn a_colour_thinner_than_a_pixel_keeps_its_share() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (16u32, 12u32);
    let img = [0.0, 0.0, 0.0, 1.0].repeat((w * h) as usize);
    let source = with(
        include_str!("../../../lumit-extensions/builtin/siceliot/sweep-gradient.wgsl"),
        &[
            ("@default(960, 540)", "@default(8, 5.8)"),
            (
                "@default(\"Linear\") Interpolation",
                "@default(\"Constant\") Interpolation",
            ),
            ("@default(100) Position 3", "@default(51) Position 3"),
        ],
    );
    let out = at_defaults(&ctx, (&source, &["shade"]), &img, w, h);
    let column = |channel: usize| -> f32 {
        (0..h as usize)
            .map(|y| out[(y * w as usize + 4) * 4 + channel])
            .sum()
    };
    let orange = (0.4 * column(0) + 0.6 * h as f32 - column(2)) / 0.94;
    assert!((orange - 0.22).abs() < 0.03, "{orange} pixels of orange");
}

#[test]
fn waves_finer_than_a_pixel_even_out_to_the_whole_ramp() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (16u32, 12u32);
    let img = [0.0, 0.0, 0.0, 1.0].repeat((w * h) as usize);
    for profile in ["Saw", "Triangle"] {
        let source = with(
            include_str!("../../../lumit-extensions/builtin/siceliot/wave-pattern.wgsl"),
            &[
                (
                    "@default(\"Sine\") Profile",
                    &format!("@default(\"{profile}\") Profile"),
                ),
                ("@default(120) @unit(px)", "@default(1) @unit(px)"),
            ],
        );
        let out = at_defaults(&ctx, (&source, &["shade"]), &img, w, h);
        for px in out.chunks(4) {
            for (got, want) in px.iter().zip([0.7, 0.545, 0.41, 1.0]) {
                assert!((got - want).abs() < 2e-3, "{profile}: {px:?}");
            }
        }
    }
}

#[test]
fn a_graph_of_every_node_assembles_and_validates() {
    use lumit_core::fx::shader::graph::{ShaderGraph, ShaderNode};
    let mut nodes = vec![gnode(1, "picture"), gnode(2, "luminance")];
    let mut edges = vec![gedge(1, 0, 2, 0)];
    let mut id = 100u32;
    let mut spine = 1u32;
    for kind in ["premultiply", "unpremultiply", "tint", "blend"] {
        id += 1;
        let mut n = gnode(id, kind);
        if kind == "blend" {
            n.settings = serde_json::json!({"mode": "screen"})
                .as_object()
                .expect("an object")
                .clone();
        }
        nodes.push(n);
        edges.push(gedge(spine, 0, id, 0));
        spine = id;
    }
    let mut scalar = 2u32;
    for kind in [
        "add",
        "subtract",
        "multiply",
        "divide",
        "modulo",
        "mix",
        "clamp",
        "saturate",
        "pow",
        "sqrt",
        "abs",
        "sign",
        "min",
        "max",
        "floor",
        "ceil",
        "fract",
        "step",
        "smoothstep",
        "sin",
        "cos",
        "atan2",
        "length",
        "distance",
    ] {
        id += 1;
        nodes.push(gnode(id, kind));
        edges.push(gedge(scalar, 0, id, 0));
        scalar = id;
    }
    nodes.push(gnode(3, "uv"));
    nodes.push(gnode(4, "split"));
    edges.push(gedge(3, 0, 4, 0));
    nodes.push(gnode(5, "combine2"));
    edges.push(gedge(4, 0, 5, 0));
    edges.push(gedge(4, 1, 5, 1));
    nodes.push(gnode(6, "normalize"));
    edges.push(gedge(5, 0, 6, 0));
    nodes.push(gnode(7, "dot"));
    edges.push(gedge(6, 0, 7, 0));
    edges.push(gedge(5, 0, 7, 1));
    let mut sw = gnode(8, "swizzle");
    sw.settings = serde_json::json!({"pattern": "yx"})
        .as_object()
        .expect("an object")
        .clone();
    nodes.push(sw);
    edges.push(gedge(5, 0, 8, 0));
    nodes.push(gnode(9, "picture2"));
    nodes.push(gnode(10, "sample"));
    edges.push(gedge(9, 1, 10, 0));
    edges.push(gedge(8, 0, 10, 1));
    nodes.push(gnode(11, "matte"));
    nodes.push(gnode(12, "time"));
    nodes.push(gnode(13, "seed"));
    nodes.push(gnode(14, "combine3"));
    edges.push(gedge(11, 0, 14, 0));
    edges.push(gedge(12, 0, 14, 1));
    edges.push(gedge(13, 0, 14, 2));
    let mut param: ShaderNode = gnode(15, "param");
    param.settings = serde_json::json!({
        "id": "amount", "kind": "slider", "min": 0, "max": 1, "default": 1
    })
    .as_object()
    .expect("an object")
    .clone();
    nodes.push(param);
    edges.push(gedge(15, 0, spine, 2));
    edges.push(gedge(scalar, 0, spine, 1));
    nodes.push(gnode(16, "result"));
    edges.push(gedge(spine, 0, 16, 0));

    let text = lumit_core::fx::shader::compile::compile(&ShaderGraph {
        nodes,
        edges,
        layout: Vec::new(),
    })
    .expect("the whole vocabulary compiles");
    let p = program(&text);
    if let Err(why) = validate(&p.assembled) {
        panic!("the vocabulary did not validate:\n{why}\n\n{}", p.assembled);
    }
}

#[test]
fn a_box_added_before_it_is_wired_leaves_the_shader_working() {
    use lumit_core::fx::shader::graph::{GraphTy, ShaderGraph, NODE_SPECS};
    for spec in NODE_SPECS.iter().filter(|s| s.kind != "result") {
        let mut loose = gnode(3, spec.kind);
        if spec.kind == "param" {
            loose.settings = serde_json::json!({
                "id": "amount", "kind": "slider", "min": 0, "max": 1, "default": 1
            })
            .as_object()
            .expect("an object")
            .clone();
        }
        let shown = matches!(spec.outputs[0].1, GraphTy::F32 | GraphTy::Vec4)
            && !matches!(spec.kind, "swizzle");
        for wired in [false, true] {
            let from = if wired && shown { 3 } else { 1 };
            let text = lumit_core::fx::shader::compile::compile(&ShaderGraph {
                nodes: vec![gnode(1, "picture"), gnode(2, "result"), loose.clone()],
                edges: vec![gedge(from, 0, 2, 0)],
                layout: Vec::new(),
            })
            .unwrap_or_else(|why| panic!("{} did not compile: {why:?}", spec.kind));
            let p = program(&text);
            if let Err(why) = validate(&p.assembled) {
                panic!("{} did not validate:\n{why}", spec.kind);
            }
        }
    }
}

#[test]
fn a_nan_returned_by_a_shader_never_leaves_the_effect() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (8u32, 8u32);
    let tex = upload_linear_f32(&ctx, &picture(w, h), w, h);
    let p = program(
        "fn shade(uv: vec2<f32>) -> vec4<f32> {\n\
         \x20   let z = uv.x * 0.0;\n\
         \x20   return vec4<f32>(z / z, 1.0 / z, -1.0 / z, z / z);\n\
         }\n",
    );
    let (pipeline, _) = fx
        .shader_pipeline(&ctx, 2, &p.assembled)
        .expect("it compiles; it is the answer that is nonsense");
    let out = fx.custom_shader(
        &ctx,
        &pipeline,
        &tex,
        &tex,
        None,
        None,
        w,
        h,
        &header(w, h),
        &p.pack(lumit_core::fx::params::Params::new(&[])),
    );
    let back = readback_linear_f32(&ctx, &out, w, h).expect("readback");
    assert!(
        back.iter().all(|v| v.is_finite()),
        "one poisoned pixel becomes a black composition three effects later"
    );
}

#[test]
fn a_shader_never_covers_more_than_all_of_a_pixel() {
    let source = "fn first(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(3.0); }\n\
         fn shade(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.5, 2.0, 0.0, uv.x * 4.0 - 1.0); }\n";
    let wide = "3.4e38, 3.4e38, 3.4e38, 3.4e38)";
    let passes = shader::build_passes(source, &["first", "shade"]).expect("a program");
    assert!(passes.passes[0].1.contains(wide) && !passes.passes[1].1.contains(wide));
    for (_, text) in &passes.passes {
        validate(text).expect("both passes compile");
    }
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (8u32, 8u32);
    let tex = upload_linear_f32(&ctx, &picture(w, h), w, h);
    let p = program(source);
    let (pipeline, _) = fx
        .shader_pipeline(&ctx, 3, &p.assembled)
        .expect("it compiles");
    let out = fx.custom_shader(
        &ctx,
        &pipeline,
        &tex,
        &tex,
        None,
        None,
        w,
        h,
        &header(w, h),
        &p.pack(lumit_core::fx::params::Params::new(&[])),
    );
    let back = readback_linear_f32(&ctx, &out, w, h).expect("readback");
    assert_eq!(&back[..4], &[0.5, 2.0, 0.0, 0.0]);
    assert_eq!(&back[28..32], &[0.5, 2.0, 0.0, 1.0]);
}

#[test]
fn a_broken_edit_keeps_the_last_good_pipeline_interactively_and_never_on_export() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let good = program(EVERYTHING);
    // The export and headless answer, which is the default: no fallback at all.
    let (original, _) = fx
        .shader_pipeline(&ctx, 30, &good.assembled)
        .expect("the good one compiles");
    let edited = program(&EVERYTHING.replace(" Gain", " Exposure"));
    assert_ne!(edited.source_hash, good.source_hash);
    let (renamed, _) = fx
        .shader_pipeline(&ctx, 30, &edited.assembled)
        .expect("changing a control label keeps the shader");
    assert!(std::sync::Arc::ptr_eq(&original, &renamed));
    let broken = program("fn shade(uv: vec2<f32>) -> vec4<f32> { return nope(uv); }");
    let refused = fx.shader_pipeline(&ctx, 30, &broken.assembled);
    assert!(
        refused.is_err(),
        "an export renders identity and logs the error, never yesterday's shader"
    );

    // Interactively, the last pipeline that compiled keeps drawing, with the
    // compiler's message beside it — and the caller is told, which is what makes
    // such a frame showable but not cacheable.
    fx.allow_stale_shaders(true);
    let (_, badge) = fx
        .shader_pipeline(&ctx, 30, &broken.assembled)
        .expect("the last good one is still there");
    let badge = badge.expect("a stale picture always says so");
    assert!(!badge.is_empty(), "and carries the compiler's own sentence");

    assert!(fx.shader_pipeline(&ctx, 31, &broken.assembled).is_err());
}
