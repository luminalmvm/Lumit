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
        let mut layer = matrix_layer("Row", LayerKind::Sequence { clips: vec![clip] }, w, h);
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
    let row = matrix_layer("Row", LayerKind::Sequence { clips: vec![clip] }, w, h);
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
    let row = matrix_layer("Row", LayerKind::Sequence { clips: vec![clip] }, w, h);
    for (name, layer) in [("a Precomp", nested), ("a clip", row)] {
        let got = draw(vec![above(), layer]);
        let off = far(&got, &below);
        assert!(
            off < plain.len() / 400,
            "footage inside {name} blurs: {off}"
        );
    }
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
