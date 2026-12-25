#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::model::{
    BlendMode, Composition, Document, Layer, LayerKind, LinearColour, ProjectItem, SolidDef,
    Switches, TransformGroup,
};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use std::sync::Arc;
use uuid::Uuid;

const COMP: u32 = 64;

fn solid(def: Uuid, name: &str, colour: [f32; 4], w: u32, h: u32) -> ProjectItem {
    ProjectItem::Solid(SolidDef {
        id: def,
        name: name.into(),
        colour: LinearColour(colour),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    })
}

fn layer(name: &str, kind: LayerKind) -> Layer {
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: name.into(),
        kind,
        in_point: CompTime(Rational::ZERO),
        out_point: CompTime(Rational::new(10, 1).unwrap()),
        start_offset: CompTime(Rational::ZERO),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn comp_of(name: &str, layers: Vec<Layer>) -> Composition {
    Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: name.into(),
        width: COMP,
        height: COMP,
        frame_rate: FrameRate::new(60, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers,
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

fn rgb(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let d = ((y * w + x) * 4) as usize;
    [rgba[d], rgba[d + 1], rgba[d + 2]]
}

struct Stub;
impl lumit_eval::SourceStamper for Stub {
    fn stamp(&self, item: Uuid, lt: f64, _native: bool) -> Option<(String, u64)> {
        Some((format!("stub:{item}"), (lt * 60.0).round().max(0.0) as u64))
    }
}

fn key_of(doc: &Arc<Document>, comp: Uuid, t: f64) -> lumit_eval::FrameKey {
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.id == comp => Some(c.clone()),
            _ => None,
        })
        .unwrap();
    lumit_eval::comp_frame_key(doc, &comp, t, lumit_eval::Quality::default(), &Stub)
        .expect("a solid comp is always keyable")
}

fn two_clips(dress: impl Fn(&mut Clip)) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let (red, grey) = (Uuid::now_v7(), Uuid::now_v7());
    doc.items
        .push(solid(red, "red", [1.0, 0.0, 0.0, 1.0], COMP, COMP));
    doc.items
        .push(solid(grey, "grey", [0.5, 0.5, 0.5, 1.0], COMP, COMP));
    let inner = comp_of("Inner", vec![layer("red", LayerKind::Solid { def: red })]);
    let inner_id = inner.id;
    doc.items.push(ProjectItem::Composition(inner.into()));
    let second = |n: i64| Rational::new(n, 1).unwrap();
    let clip = |at: i64| {
        Clip::new(
            ClipSource::Comp(inner_id),
            Rational::ZERO,
            second(1),
            second(at),
            second(1),
        )
    };
    let mut first = clip(0);
    dress(&mut first);
    let row = layer(
        "row",
        LayerKind::Sequence {
            clips: vec![first, clip(1)],
        },
    );
    let comp = comp_of(
        "Comp",
        vec![row, layer("plate", LayerKind::Solid { def: grey })],
    );
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), id)
}

#[test]
fn a_clips_effects_and_blend_reach_that_clip_alone() {
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut centre = |doc: &Arc<Document>, comp: Uuid, frame: u64| {
        let (px, w, _) = r.render_rgba(doc, comp, frame, 1.0).unwrap();
        rgb(&px, w, COMP / 2, COMP / 2)
    };

    let (plain, plain_comp) = two_clips(|_| {});
    let red = centre(&plain, plain_comp, 30);
    assert!(red[0] > 200 && red[1] < 30, "the clip is red: {red:?}");

    let (inverted, comp) = two_clips(|c| {
        c.effects
            .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
    });
    let cyan = centre(&inverted, comp, 30);
    assert!(
        cyan[0] < 30 && cyan[1] > 200,
        "the first clip is inverted: {cyan:?}"
    );
    assert_eq!(centre(&inverted, comp, 90), red, "and the second is not");
    assert_ne!(
        key_of(&inverted, comp, 0.5),
        key_of(&plain, plain_comp, 0.5),
        "a clip's effect names the frame it is on"
    );
    assert_eq!(
        key_of(&inverted, comp, 1.5),
        key_of(&plain, plain_comp, 1.5),
        "and leaves the frames of the next clip alone"
    );

    let (bypassed, comp) = two_clips(|c| {
        c.effects
            .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
        c.fx = false;
    });
    assert_eq!(centre(&bypassed, comp, 30), red);

    let (multiplied, comp) = two_clips(|c| c.blend = Some(BlendMode::Multiply));
    let dark = centre(&multiplied, comp, 30);
    assert!(dark[0] < red[0] - 20, "red times grey is darker: {dark:?}");
    assert_eq!(centre(&multiplied, comp, 90), red);
}

#[test]
fn a_clips_effects_run_on_its_own_picture_through_a_dissolve() {
    let second = |n: i64| Rational::new(n, 1).unwrap();
    let clip = |at: i64, length: i64| {
        Clip::new(
            ClipSource::Comp(Uuid::now_v7()),
            Rational::ZERO,
            second(length),
            second(at),
            second(length),
        )
    };
    let mut first = clip(0, 2);
    first
        .effects
        .push(lumit_core::fx::builtins::instantiate("echo").unwrap());
    let row = layer(
        "row",
        LayerKind::Sequence {
            clips: vec![first, clip(1, 2)],
        },
    );
    let mix = |lt: f64| {
        lumit_core::sequence::worn::at(&Document::new(), &row, lt, false)
            .and_then(|worn| worn.effects.first()?.float_at("mix", lt))
    };
    assert_eq!(mix(0.5), Some(100.0), "whole before the dissolve");
    assert_eq!(
        mix(1.5),
        None,
        "a time effect runs on its own clip in the dissolve"
    );
    assert_eq!(mix(2.5), None, "and is gone with the clip");

    let invert = lumit_core::fx::builtins::instantiate("invert").unwrap();
    let id = invert.id;
    let (doc, comp) = two_clips(|c| {
        c.effects.push(invert.clone());
        (c.source_out, c.place_duration) = (second(2), second(2));
    });
    let comp = doc.comp(comp).unwrap();
    let draws = lumit_render::build::build_comp_draws(
        &doc,
        comp,
        1.5,
        &Default::default(),
        &mut Vec::new(),
    );
    let row = draws.iter().find(|d| d.layer == comp.layers[0].id).unwrap();
    let lumit_render::draw::DrawSource::Nested { draws: parts, .. } = &row.source else {
        panic!("a dissolve is drawn as a mix");
    };
    assert!(row.fx_ids.is_empty(), "the mix wears no clip's stack");
    assert_eq!(parts[0].fx_ids, [id], "the Invert runs on its own clip");
    assert!(parts[1].fx_ids.is_empty(), "and not on the next");
}

#[test]
fn a_grade_groups_grade_reaches_its_member_and_names_the_frame() {
    use lumit_core::fx::effects::grade_group::{reference, Part};
    use lumit_core::grade::groups::GradeGroup;
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let group = Uuid::now_v7();
    let (member, comp) = two_clips(|c| c.effects.push(reference(group, Part::Pre).unwrap()));
    let with = |pre: Vec<lumit_core::model::EffectInstance>| {
        let mut doc = (*member).clone();
        doc.grade_groups.push(GradeGroup {
            id: group,
            name: "Night".into(),
            pre,
            post: Vec::new(),
            shared: false,
        });
        Arc::new(doc)
    };
    let inverted = with(vec![
        lumit_core::fx::builtins::instantiate("invert").unwrap()
    ]);
    let empty = with(Vec::new());
    let mut centre = |doc: &Arc<Document>, frame: u64| {
        let (px, w, _) = r.render_rgba(doc, comp, frame, 1.0).unwrap();
        rgb(&px, w, COMP / 2, COMP / 2)
    };

    let cyan = centre(&inverted, 30);
    assert!(
        cyan[0] < 30 && cyan[1] > 200,
        "the group's Invert reaches the member: {cyan:?}"
    );
    let red = centre(&inverted, 90);
    assert!(
        red[0] > 200 && red[1] < 30,
        "and not the clip after: {red:?}"
    );
    assert_eq!(centre(&empty, 30), red, "an empty group changes nothing");
    assert_eq!(centre(&member, 30), red, "nor does one that has gone");
    assert_ne!(
        key_of(&inverted, comp, 0.5),
        key_of(&empty, comp, 0.5),
        "the group's effects name the member's frame"
    );
}

#[test]
fn a_time_effect_on_a_clip_is_drawn_once() {
    let (doc, comp) = two_clips(|c| {
        c.effects
            .push(lumit_core::fx::builtins::instantiate("echo").unwrap());
    });
    let comp = doc.comp(comp).unwrap();
    let draws = lumit_render::build::build_comp_draws(
        &doc,
        comp,
        0.5,
        &Default::default(),
        &mut Vec::new(),
    );
    assert!(draws.iter().any(|d| d.layer == comp.layers[0].id));
}

#[test]
fn a_clips_effects_are_seen_by_whatever_reads_its_layer() {
    use lumit_core::model::{EffectValue, LayerInputSource, MatteChannel, MatteRef};
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let read = |invert: bool, by_effect: bool| {
        let (doc, comp) = two_clips(|c| {
            if invert {
                c.effects
                    .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
            }
        });
        let mut doc = (*doc).clone();
        for item in &mut doc.items {
            let ProjectItem::Composition(c) = item else {
                continue;
            };
            if c.id != comp {
                continue;
            }
            let mut c2 = (**c).clone();
            let row = c2.layers[0].id;
            c2.layers[0].switches.visible = false;
            if by_effect {
                let mut e = lumit_core::fx::builtins::instantiate("set_matte").unwrap();
                for p in &mut e.params {
                    match (p.id.as_str(), &mut p.value) {
                        ("matte", v) => *v = EffectValue::Layer(Some(row)),
                        ("channel", EffectValue::Choice(v)) => *v = 0,
                        _ => {}
                    }
                }
                c2.layers[1].effects.push(e);
            } else {
                c2.layers[1].matte = Some(MatteRef {
                    layer: row,
                    channel: MatteChannel::Luma,
                    inverted: false,
                    source: LayerInputSource::EffectsAndMasks,
                });
            }
            *c = c2.into();
        }
        (Arc::new(doc), comp)
    };
    for by_effect in [false, true] {
        let (plain, plain_comp) = read(false, by_effect);
        let (inverted, comp) = read(true, by_effect);
        let bypassed = {
            let mut doc = (*inverted).clone();
            for item in &mut doc.items {
                if let ProjectItem::Composition(c) = item {
                    let mut c2 = (**c).clone();
                    for l in &mut c2.layers {
                        if let LayerKind::Sequence { clips } = &mut l.kind {
                            clips.iter_mut().for_each(|c| c.fx = false);
                        }
                    }
                    *c = c2.into();
                }
            }
            Arc::new(doc)
        };
        let mut centre = |doc: &Arc<Document>, comp: Uuid, frame: u64| {
            let (px, w, _) = r.render_rgba(doc, comp, frame, 1.0).unwrap();
            rgb(&px, w, COMP / 2, COMP / 2)
        };
        let (red, cyan) = (centre(&plain, plain_comp, 30), centre(&inverted, comp, 30));
        assert!(
            cyan[0] > red[0] + 30,
            "by an effect {by_effect}: red gates {red:?}, cyan {cyan:?}"
        );
        assert_eq!(centre(&inverted, comp, 90), red);
        let names = |t: f64| (key_of(&inverted, comp, t), key_of(&bypassed, comp, t));
        let (on, off) = names(0.5);
        assert_ne!(on, off, "the clip's effect names the frame it gates");
        let (on, off) = names(1.5);
        assert_eq!(on, off, "and leaves the next clip's alone");
    }
}

#[test]
fn a_time_loop_on_a_clip_shows_the_moment_it_loops_to() {
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let shown = |looped: bool| {
        let (doc, comp) = two_clips(|c| {
            if looped {
                let mut e = lumit_core::fx::builtins::instantiate("time_loop").unwrap();
                for p in e.params.iter_mut().filter(|p| p.id == "duration") {
                    p.value = lumit_core::model::EffectValue::Float(
                        lumit_core::anim::Property::fixed(0.25),
                    );
                }
                c.effects.push(e);
            }
        });
        let mut doc = (*doc).clone();
        for item in &mut doc.items {
            let ProjectItem::Composition(c) = item else {
                continue;
            };
            if c.name == "Inner" {
                let mut inner = (**c).clone();
                inner.layers[0].out_point = CompTime(Rational::new(2, 5).unwrap());
                *c = inner.into();
            }
        }
        (Arc::new(doc), comp)
    };
    let mut centre = |(doc, comp): &(Arc<Document>, Uuid)| {
        let (px, w, _) = r.render_rgba(doc, *comp, 54, 1.0).unwrap();
        rgb(&px, w, COMP / 2, COMP / 2)
    };
    let (plain, looped) = (shown(false), shown(true));
    let over = centre(&plain);
    assert!(over[1] > 100, "the picture has gone by then: {over:?}");
    let back = centre(&looped);
    assert!(
        back[0] > 200 && back[1] < 30,
        "the loop shows it again: {back:?}"
    );
}

#[test]
fn a_clips_effect_keeps_its_matte_through_a_transition() {
    use lumit_core::fx::schema::MATTE_PARAM;
    use lumit_core::model::EffectValue;
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let second = |n: i64| Rational::new(n, 1).unwrap();
    let id = Uuid::now_v7();
    let mut invert = lumit_core::fx::builtins::instantiate("invert").unwrap();
    for p in &mut invert.params {
        if p.id == MATTE_PARAM {
            p.value = EffectValue::Layer(Some(id));
        }
    }
    let (doc, comp) = two_clips(|c| {
        c.effects.push(invert.clone());
        (c.source_out, c.place_duration) = (second(2), second(2));
    });
    let wiped = |level: f32| {
        let mut doc = Document::clone(&doc);
        let def = Uuid::from_u128(1);
        doc.items
            .push(solid(def, "level", [level, level, level, 1.0], COMP, COMP));
        let mut gate = layer("gate", LayerKind::Solid { def });
        gate.id = id;
        gate.switches.visible = false;
        let comp = doc.comp_mut(comp).unwrap();
        comp.layers.push(gate);
        let LayerKind::Sequence { clips } = &mut comp.layers[0].kind else {
            panic!("a row");
        };
        let size = f64::from(COMP);
        clips[1].transition =
            lumit_core::sequence::transition::fresh("linear_wipe", None, size, size);
        assert!(clips[1].drawn_transition().is_some());
        Arc::new(doc)
    };
    let (shut, open) = (wiped(0.0), wiped(1.0));
    let mut inverted = |doc: &Arc<Document>| {
        let (px, ..) = r.render_rgba(doc, comp, 75, 1.0).unwrap();
        px.chunks_exact(4)
            .filter(|p| p[0] < 30 && p[1] > 200)
            .count()
    };
    assert!(inverted(&open) > 100, "the outgoing clip is inverted");
    assert_eq!(inverted(&shut), 0, "and a black matte holds it back");
    assert_ne!(key_of(&shut, comp, 1.25), key_of(&open, comp, 1.25));

    let bypassed = |doc: &Arc<Document>| {
        let mut doc = Document::clone(doc);
        doc.comp_mut(comp).unwrap().layers[0].switches.fx = false;
        Arc::new(doc)
    };
    let (shut, open) = (bypassed(&shut), bypassed(&open));
    assert_eq!(inverted(&open), 0, "a bypassed row runs no clip effect");
    assert_eq!(key_of(&shut, comp, 1.25), key_of(&open, comp, 1.25));

    let faded = |doc: &Arc<Document>| {
        let mut doc = Document::clone(doc);
        let comp = doc.comp_mut(comp).unwrap();
        let LayerKind::Sequence { clips } = &mut comp.layers[0].kind else {
            panic!("a row");
        };
        clips[0].effects.clear();
        let size = f64::from(COMP);
        let mut fade =
            lumit_core::sequence::transition::fresh("luma_fade", None, size, size).unwrap();
        for p in fade.params.iter_mut().filter(|p| p.id == MATTE_PARAM) {
            p.value = EffectValue::Layer(Some(id));
        }
        clips[1].transition = Some(fade);
        Arc::new(doc)
    };
    for on in [true, false] {
        let set = |doc: &Arc<Document>| {
            let mut doc = Document::clone(&faded(doc));
            doc.comp_mut(comp).unwrap().layers[0].switches.fx = on;
            key_of(&Arc::new(doc), comp, 1.25)
        };
        assert_ne!(set(&shut), set(&open), "row effects {on}");
    }
}

#[test]
fn a_time_effect_on_a_clip_reads_that_clip_alone_from_its_own_start() {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::model::EffectValue;
    let Ok(mut r) = lumit_render::headless::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let second = |n: i64| Rational::new(n, 1).unwrap();
    let mut doc = Document::new();
    let (red, white) = (Uuid::now_v7(), Uuid::now_v7());
    doc.items
        .push(solid(red, "red", [1.0, 0.0, 0.0, 1.0], COMP, COMP));
    doc.items
        .push(solid(white, "white", [1.0, 1.0, 1.0, 1.0], 12, 12));
    let mut moving = layer("moving", LayerKind::Solid { def: white });
    let key = |at: i64, value: f64| Keyframe {
        time: second(at),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    moving.transform.position_x = Property {
        animation: Animation::Keyframed(vec![key(0, 4.0), key(2, 60.0)]),
        ..Property::zero()
    };
    moving.transform.position_y = Property::fixed(30.0);
    let [still, moving] = [layer("red", LayerKind::Solid { def: red }), moving].map(|l| {
        let comp = comp_of("Inner", vec![l]);
        let id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        id
    });
    let clip = |comp: Uuid, at: i64| {
        let source = ClipSource::Comp(comp);
        Clip::new(source, Rational::ZERO, second(1), second(at), second(1))
    };
    let mut shown = |clips: Vec<Clip>, frame: u64| {
        let comp = comp_of("Comp", vec![layer("row", LayerKind::Sequence { clips })]);
        let (mut doc, id) = (doc.clone(), comp.id);
        doc.items.push(ProjectItem::Composition(comp.into()));
        r.render_rgba(&Arc::new(doc), id, frame, 1.0).unwrap().0
    };
    for (name, speed) in [
        ("timewarp", Some(50.0)),
        ("timewarp", Some(200.0)),
        ("time_loop", None),
        ("echo", None),
        ("motion_blur", None),
        ("posterize_time", None),
    ] {
        let mut effect = lumit_core::fx::builtins::instantiate(name).unwrap();
        for p in &mut effect.params {
            match (p.id.as_str(), speed) {
                ("speed", Some(v)) => p.value = EffectValue::Float(Property::fixed(v)),
                ("duration", _) => p.value = EffectValue::Float(Property::fixed(0.25)),
                ("rate", _) => p.value = EffectValue::Float(Property::fixed(3.5)),
                _ => {}
            }
        }
        let worn = |at| {
            let mut clip = clip(moving, at);
            clip.effects = vec![effect.clone()];
            clip
        };
        let mut before = Vec::new();
        for frame in [0, 20, 40, 59] {
            let first = match name {
                "posterize_time" => shown(vec![worn(1)], frame + 60),
                _ => shown(vec![worn(0)], frame),
            };
            let later = shown(vec![clip(still, 0), worn(1)], frame + 60);
            let apart = first.iter().zip(&later).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(apart <= Some(1), "{name} at {speed:?}, frame {frame}");
            assert!(first != before, "{name} at {speed:?} moves on at {frame}");
            before = first;
        }
        for ramp in [false, true] {
            let mut whole = clip(moving, 0);
            (whole.source_out, whole.place_duration) = (second(2), second(2));
            whole.effects = vec![effect.clone()];
            if ramp {
                whole = whole.with_ramp(second(1), Rational::new(1, 2).unwrap());
            }
            let (left, right) = whole.cut(second(1)).unwrap();
            for frame in [30, 58, 59, 60, 61, 75, 118] {
                let uncut = shown(vec![whole.clone()], frame);
                let cut = shown(vec![left.clone(), right.clone()], frame);
                let apart = uncut.iter().zip(&cut).map(|(a, b)| a.abs_diff(*b)).max();
                let at = format!("frame {frame}, ramp {ramp}");
                assert!(apart <= Some(1), "{name} at {speed:?}, {at}: {apart:?}");
            }
        }
    }
}
