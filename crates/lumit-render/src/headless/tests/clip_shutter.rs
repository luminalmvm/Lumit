use super::*;
use lumit_core::model::{EffectInstance, EffectValue};
use lumit_core::sequence::{Clip, ClipSource};

fn seconds(n: i64) -> Rational {
    Rational::new(n, 1).unwrap()
}

fn blur(mix: f64) -> EffectInstance {
    let mut e = lumit_core::fx::builtins::instantiate("accumulation_mb").expect("effect");
    for p in &mut e.params {
        if p.id == "mix" {
            p.value = EffectValue::Float(Property::fixed(mix));
        }
    }
    e
}

#[test]
fn accumulation_on_a_clip_that_plays_a_composition_is_a_precomps() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (96u32, 16u32);
    let (mut doc, moving, solid) = matrix_base(w, h, LinearColour([1.0; 4]));
    let mut mover = matrix_layer("Mover", LayerKind::Solid { def: solid }, w, h);
    let key = |time, value| lumit_core::anim::Keyframe {
        time: seconds(time),
        value,
        interp_in: lumit_core::anim::SideInterp::Linear,
        interp_out: lumit_core::anim::SideInterp::Linear,
    };
    mover.transform.position_x.animation =
        lumit_core::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 600.0)]);
    doc.comp_mut(moving).unwrap().layers = vec![mover];
    let mut comp_of = |name: &str, layer: lumit_core::model::Layer| {
        let id = push_comp(&mut doc, name, w, h);
        doc.comp_mut(id).unwrap().layers = vec![layer];
        id
    };
    let row_of = |on_clip: bool, on_layer: bool| {
        let source = ClipSource::Comp(moving);
        let mut clip = Clip::new(source, seconds(0), seconds(3), seconds(0), seconds(3));
        clip.effects.extend(on_clip.then(|| blur(100.0)));
        let mut layer = matrix_layer(
            "Row",
            LayerKind::Sequence {
                clips: vec![clip].into(),
            },
            w,
            h,
        );
        layer.effects.extend(on_layer.then(|| blur(100.0)));
        layer
    };
    let mut precomp = matrix_layer("Precomp", LayerKind::Precomp { comp: moving }, w, h);
    precomp.effects.push(blur(100.0));
    let want = comp_of("Precomp", precomp);
    let clip = comp_of("Clip", row_of(true, false));
    let row = comp_of("Row", row_of(false, true));
    let sharp = comp_of("Sharp", row_of(false, false));
    let doc = std::sync::Arc::new(doc);
    let mut line = |comp| -> Vec<u8> {
        let (px, w, _) = r
            .render_preview(&doc, comp, 2, Quality::default(), 1.0)
            .expect("render");
        let at = (h / 2 * w * 4) as usize;
        px[at..at + (w * 4) as usize]
            .chunks_exact(4)
            .map(|p| p[0])
            .collect()
    };
    let part = |line: &[u8]| line.iter().filter(|v| (10..245).contains(*v)).count();
    let want = line(want);
    assert!(part(&want) >= 4, "the edge is smeared: {want:?}");
    assert!(part(&line(sharp)) <= 1, "and sharp without the effect");
    for (name, comp) in [("on the clip", clip), ("on its layer", row)] {
        let got = line(comp);
        let near = want.iter().zip(&got).all(|(a, b)| a.abs_diff(*b) <= 2);
        assert!(near, "{name}\n{want:?}\n{got:?}");
    }
}

fn far(a: &[u8], b: &[u8]) -> usize {
    let apart = |(a, b): &(&u8, &u8)| a.abs_diff(**b) > 4;
    a.iter().zip(b).filter(apart).count()
}

fn eight_times() -> Property {
    let key = |time, value| lumit_core::anim::Keyframe {
        time: Rational::new(time, 4).unwrap(),
        value,
        interp_in: lumit_core::anim::SideInterp::Linear,
        interp_out: lumit_core::anim::SideInterp::Linear,
    };
    Property {
        animation: lumit_core::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 2.0)]),
        extra: serde_json::Map::new(),
    }
}

#[test]
fn accumulation_on_a_footage_clip_is_a_layers_and_follows_its_mix() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_fixture_dir, file)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    let (w, h) = (320u32, 240u32);
    let (mut doc, comp_id, _) = matrix_base(w, h, LinearColour([1.0; 4]));
    let inner = push_comp(&mut doc, "Inner", w, h);
    let item = push_footage_item(&mut doc, file.to_str().unwrap());
    let footage = || {
        let mut layer = matrix_layer("Clip", LayerKind::Footage { item }, w, h);
        layer.retime = Some(eight_times());
        layer
    };
    doc.comp_mut(inner).unwrap().layers = vec![footage()];
    let mut draw = |layers: Vec<lumit_core::model::Layer>| -> Vec<u8> {
        let mut doc = doc.clone();
        doc.comp_mut(comp_id).unwrap().layers = layers;
        r.render_rgba(&std::sync::Arc::new(doc), comp_id, 2, 1.0)
            .expect("render")
            .0
    };
    let mut layered = |mix: Option<f64>| {
        let mut layer = footage();
        layer.effects.extend(mix.map(blur));
        draw(vec![layer])
    };
    let (blurred, none, plain) = (layered(Some(100.0)), layered(Some(0.0)), layered(None));
    assert!(far(&blurred, &plain) > plain.len() / 400, "it smears");
    assert_eq!(far(&none, &plain), 0, "and Mix at 0 takes it off");

    let source = ClipSource::Footage(item);
    let mut clip = Clip::new(source, seconds(0), seconds(1), seconds(0), seconds(1));
    clip.retime = Some(eight_times());
    clip.effects.push(blur(100.0));
    let row = matrix_layer(
        "Row",
        LayerKind::Sequence {
            clips: vec![clip].into(),
        },
        w,
        h,
    );
    let row = draw(vec![row]);
    assert_eq!(far(&row, &blurred), 0, "a clip blurs as the layer does");

    let above = || {
        let mut layer = matrix_layer("Above", LayerKind::Adjustment, w, h);
        layer.effects.push(blur(100.0));
        layer
    };
    let below = draw(vec![above(), footage()]);
    assert!(far(&below, &plain) > plain.len() / 400);
    let nested = matrix_layer("Nested", LayerKind::Precomp { comp: inner }, w, h);
    let clip = Clip::new(
        ClipSource::Comp(inner),
        seconds(0),
        seconds(1),
        seconds(0),
        seconds(1),
    );
    let row = matrix_layer(
        "Row",
        LayerKind::Sequence {
            clips: vec![clip].into(),
        },
        w,
        h,
    );
    for (name, layer) in [("a Precomp", nested), ("a clip", row)] {
        let got = draw(vec![above(), layer]);
        let off = far(&got, &below);
        assert!(
            off < plain.len() / 400,
            "footage inside {name} blurs: {off}"
        );
    }
}

fn with(name: &str, set: &[(&str, f64)]) -> EffectInstance {
    let mut e = lumit_core::fx::builtins::instantiate(name).expect("effect");
    for p in &mut e.params {
        if let Some((_, value)) = set.iter().find(|(id, _)| *id == p.id) {
            p.value = EffectValue::Float(Property::fixed(*value));
        }
    }
    e
}

#[test]
fn a_held_layer_shows_the_frames_its_time_effects_read_and_is_never_empty() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_fixture_dir, file)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    let (w, h) = (320u32, 240u32);
    let (mut doc, comp_id, _) = matrix_base(w, h, LinearColour([1.0; 4]));
    let inner = push_comp(&mut doc, "Inner", w, h);
    let deep = push_comp(&mut doc, "Deep", w, h);
    let item = push_footage_item(&mut doc, file.to_str().unwrap());
    let mut footage = matrix_layer("Clip", LayerKind::Footage { item }, w, h);
    footage.retime = Some(eight_times());
    let nested = |comp| matrix_layer("Nested", LayerKind::Precomp { comp }, w, h);
    doc.comp_mut(inner).unwrap().layers = vec![footage.clone()];
    doc.comp_mut(deep).unwrap().layers = vec![nested(inner)];
    let mut clip = Clip::new(
        ClipSource::Footage(item),
        seconds(0),
        seconds(1),
        seconds(0),
        seconds(1),
    );
    clip.retime = Some(eight_times());
    let row = matrix_layer(
        "Row",
        LayerKind::Sequence {
            clips: vec![clip].into(),
        },
        w,
        h,
    );
    let mut draw = |layers: Vec<lumit_core::model::Layer>, frame: u64| -> Vec<u8> {
        let mut doc = doc.clone();
        doc.comp_mut(comp_id).unwrap().layers = layers;
        r.render_rgba(&std::sync::Arc::new(doc), comp_id, frame, 1.0)
            .expect("render")
            .0
    };
    let hold = || with("posterize_time", &[("rate", 6.0)]);
    let echo = || with("echo", &[("echoes", 4.0), ("decay", 0.7)]);
    let layers = [
        ("footage", footage),
        ("a clip", row),
        ("a Precomp", nested(inner)),
        ("a Precomp in a Precomp", nested(deep)),
    ];
    for (name, layer) in layers {
        let mut shown = |effects: Vec<EffectInstance>, frame| {
            let mut layer = layer.clone();
            layer.effects = effects;
            draw(vec![layer], frame)
        };
        let plain = shown(vec![with("blur", &[("radius", 0.0)])], 5);
        let (held, trail) = (shown(vec![hold()], 7), shown(vec![echo()], 5));
        let few = plain.len() / 400;
        assert!(far(&held, &plain) < few, "{name} holds its frame");
        assert!(far(&trail, &plain) > few, "{name} leaves a trail");
        for frame in [5, 7] {
            let got = shown(vec![echo(), hold()], frame);
            let off = far(&got, &trail);
            assert!(off < few, "{name} at {frame} keeps its trail: {off}");
        }
        let mut above = matrix_layer("Above", LayerKind::Adjustment, w, h);
        above.effects.push(hold());
        for frame in [5, 7] {
            shown_first(&mut draw, &layer);
            let got = draw(vec![above.clone(), layer.clone()], frame);
            let off = far(&got, &plain);
            assert!(off < few, "{name} at {frame} is there under a hold: {off}");
        }
    }
}

fn shown_first(
    draw: &mut impl FnMut(Vec<lumit_core::model::Layer>, u64) -> Vec<u8>,
    layer: &lumit_core::model::Layer,
) {
    let mut layer = layer.clone();
    layer.effects = vec![with("blur", &[("radius", 0.0)])];
    draw(vec![layer], 5);
}

fn slowed(
    retime: Property,
    members: &[&lumit_core::model::Layer],
) -> lumit_core::group::LayerGroup {
    lumit_core::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Slow".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(retime),
        members: members.iter().map(|l| l.id).collect(),
        effects: Vec::new(),
    }
}

#[test]
fn datamosh_in_a_slowed_group_steps_the_groups_own_frames() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_fixture_dir, file)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    let (w, h) = (320u32, 240u32);
    let (mut doc, comp_id, _) = matrix_base(w, h, LinearColour([1.0; 4]));
    let inner = push_comp(&mut doc, "Inner", w, h);
    let item = push_footage_item(&mut doc, file.to_str().unwrap());
    let footage = matrix_layer("Clip", LayerKind::Footage { item }, w, h);
    doc.comp_mut(inner).unwrap().layers = vec![footage.clone()];
    let clip = |source| {
        let row = Clip::new(source, seconds(0), seconds(1), seconds(0), seconds(1));
        matrix_layer(
            "Row",
            LayerKind::Sequence {
                clips: vec![row].into(),
            },
            w,
            h,
        )
    };
    let mut masked = footage.clone();
    let mut mask = lumit_core::mask::Mask::rectangle(120.0, 80.0, 60.0, 60.0);
    mask.expansion = ramp(0.0, 200.0, 1);
    masked.masks = vec![mask];
    let layers = [
        ("footage", footage),
        ("masked footage", masked),
        (
            "a Precomp",
            matrix_layer("Nested", LayerKind::Precomp { comp: inner }, w, h),
        ),
        ("a clip of footage", clip(ClipSource::Footage(item))),
        ("a clip of a composition", clip(ClipSource::Comp(inner))),
    ];
    for (name, layer) in layers {
        let mut shown = |effects: Vec<EffectInstance>, slow: bool, frame: u64| {
            let mut doc = doc.clone();
            let mut layer = layer.clone();
            layer.effects = effects;
            let comp = doc.comp_mut(comp_id).unwrap();
            if slow {
                comp.groups.push(slowed(ramp(0.0, 0.5, 1), &[&layer]));
            }
            comp.layers = vec![layer];
            r.render_rgba(&std::sync::Arc::new(doc), comp_id, frame, 1.0)
                .expect("render")
                .0
        };
        let mosh = || vec![with("datamosh", &[])];
        let (plain, moshed) = (shown(Vec::new(), false, 10), shown(mosh(), false, 10));
        let few = plain.len() / 400;
        assert!(far(&moshed, &plain) > few, "{name} is moshed");
        let off = far(&shown(mosh(), true, 20), &moshed);
        assert!(off < few, "{name} moshes as it does at full speed: {off}");
    }
}

#[test]
fn a_row_of_compositions_read_as_a_matte_keeps_to_its_slowed_group() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (32u32, 32u32);
    let (mut doc, comp_id, white) = matrix_base(w, h, LinearColour([1.0; 4]));
    let full = push_comp(&mut doc, "Full", w, h);
    let empty = push_comp(&mut doc, "Empty", w, h);
    let solid = || matrix_layer("Solid", LayerKind::Solid { def: white }, w, h);
    doc.comp_mut(full).unwrap().layers = vec![solid()];
    doc.comp_mut(empty).unwrap().layers = Vec::new();
    let half = Rational::new(1, 2).unwrap();
    let clips = [(empty, 0), (full, 1)].map(|(comp, at)| {
        let start = Rational::new(at, 2).unwrap();
        Clip::new(ClipSource::Comp(comp), seconds(0), half, start, half)
    });
    let kind = LayerKind::Sequence {
        clips: Vec::from(clips).into(),
    };
    let mut row = matrix_layer("Row", kind, w, h);
    row.switches.visible = false;
    let mut shown = solid();
    shown.matte = Some(lumit_core::model::MatteRef {
        layer: row.id,
        channel: lumit_core::model::MatteChannel::Alpha,
        inverted: false,
        source: Default::default(),
    });
    let mut lit = |slow: bool, frame: u64| {
        let mut doc = doc.clone();
        let comp = doc.comp_mut(comp_id).unwrap();
        comp.background = LinearColour::BLACK;
        if slow {
            comp.groups.push(slowed(ramp(0.0, 1.0, 2), &[&shown, &row]));
        }
        comp.layers = vec![shown.clone(), row.clone()];
        let doc = std::sync::Arc::new(doc);
        let (rgba, ..) = r.render_rgba(&doc, comp_id, frame, 1.0).expect("render");
        rgba.chunks_exact(4).filter(|p| p[0] > 200).count()
    };
    let all = (w * h) as usize;
    assert_eq!((lit(false, 10), lit(false, 25)), (0, all));
    assert_eq!((lit(true, 20), lit(true, 50)), (0, all));
}

#[test]
fn a_shutter_inside_a_shutter_draws_each_moment_once() {
    use crate::build::shared_moments::testing::{APART, REUSED};
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (96u32, 32u32);
    let (mut doc, moving, solid) = matrix_base(w, h, LinearColour([1.0; 4]));
    let key = |time, value| lumit_core::anim::Keyframe {
        time: seconds(time),
        value,
        interp_in: lumit_core::anim::SideInterp::Linear,
        interp_out: lumit_core::anim::SideInterp::Linear,
    };
    let mut mover = matrix_layer("Mover", LayerKind::Solid { def: solid }, w, h);
    mover.transform.position_x.animation =
        lumit_core::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 600.0)]);
    mover.transform.rotation.animation =
        lumit_core::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 300.0)]);
    let shutter = || {
        let mut l = matrix_layer("Shutter", LayerKind::Adjustment, w, h);
        l.effects.push(blur(100.0));
        l
    };
    doc.comp_mut(moving).unwrap().layers = vec![shutter(), mover];
    let outer = push_comp(&mut doc, "Outer", w, h);
    let nested = || matrix_layer("Inner", LayerKind::Precomp { comp: moving }, w, h);
    doc.comp_mut(outer).unwrap().layers = vec![shutter(), nested(), nested()];
    let doc = std::sync::Arc::new(doc);
    let mut draw = |frame, apart| {
        APART.set(apart);
        REUSED.set(0);
        let drawn = r.render_preview(&doc, outer, frame, Quality::default(), 1.0);
        APART.set(false);
        (drawn.expect("render").0, REUSED.get())
    };
    for frame in [0, 2, 9] {
        let (want, none) = draw(frame, true);
        let (got, reused) = draw(frame, false);
        assert_eq!(none, 0);
        assert!(reused > 70, "{reused} moments were found again");
        let apart = want.iter().zip(&got).map(|(a, b)| a.abs_diff(*b)).max();
        assert_eq!(apart, Some(0), "frame {frame}");
    }
}

#[test]
fn an_earlier_moment_is_drawn_once_for_all_the_frames_that_show_it() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (64, 16);
    let (mut doc, inner, solid) = matrix_base(w, h, LinearColour([0.2, 0.2, 0.2, 1.0]));
    let mut mover = matrix_layer("Mover", LayerKind::Solid { def: solid }, 8, 8);
    mover.transform.position_x = ramp(0.0, 640.0, 2);
    let mut below = vec![mover];
    let fixture = footage_fixture();
    if let Some((_, file)) = &fixture {
        let item = push_footage_item(&mut doc, file.to_str().unwrap());
        let mut footage = matrix_layer("Clip", LayerKind::Footage { item }, w, h);
        footage.retime = Some(eight_times());
        below.push(footage);
    }
    doc.comp_mut(inner).unwrap().layers = below.clone();
    let echo = || with("echo", &[("echoes", 4.0)]);
    let hold = || with("posterize_time", &[("rate", 6.0)]);
    let above = |effect| {
        let mut above = matrix_layer("Above", LayerKind::Adjustment, w, h);
        above.effects = vec![effect];
        [vec![above], below.clone()].concat()
    };
    let on_nested = |effect| {
        let mut nested = matrix_layer("Nested", LayerKind::Precomp { comp: inner }, w, h);
        nested.effects = vec![effect];
        vec![nested]
    };
    let rows = [
        ("Echo above", above(echo()), 12),
        ("Echo on a Precomp", on_nested(echo()), 12),
        ("Posterize time above", above(hold()), 3),
        ("Posterize time on a Precomp", on_nested(hold()), 3),
        ("Timewarp on a Precomp", on_nested(with("timewarp", &[])), 3),
        (
            "Motion blur on a Precomp",
            on_nested(with("motion_blur", &[])),
            3,
        ),
    ];
    for (name, layers, again) in rows {
        let comp = push_comp(&mut doc, name, w, h);
        doc.comp_mut(comp).unwrap().layers = layers;
        let mut edited = doc.clone();
        for id in [inner, comp] {
            for layer in &mut edited.comp_mut(id).unwrap().layers {
                if layer.name == "Mover" {
                    layer.transform.position_x = ramp(64.0, 0.0, 1);
                }
            }
        }
        let docs = [doc.clone(), edited].map(std::sync::Arc::new);
        let draw = |r: &mut HeadlessRenderer, (doc, frame): (usize, u64)| {
            let quality = crate::plan::Quality::default();
            let shown = r.render_preview(&docs[doc], comp, frame, quality, 1.0);
            shown.expect("render").0
        };
        r.clear_frame_textures();
        let before = r.nested_frame_counts().1;
        let in_order = [6, 7, 8, 9].map(|frame| (0, frame));
        let mut played: Vec<_> = in_order.map(|at| (at, draw(&mut r, at))).into();
        let reused = r.nested_frame_counts().1 - before;
        assert!(reused >= again, "{name} used {reused} again");
        let jumping = [(1, 9), (1, 7), (0, 8), (1, 8), (0, 6)];
        played.extend(jumping.map(|at| (at, draw(&mut r, at))));
        for (at, played) in played {
            r.clear_frame_textures();
            let alone = draw(&mut r, at);
            assert!(alone == played, "{name} at {at:?} is the same alone");
        }
    }
}
