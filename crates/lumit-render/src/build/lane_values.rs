use std::fmt::Debug;
use std::sync::Arc;

use lumit_core::anim::lanes::{Blend, Lane, Stack};
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::camera_options::CameraOptions;
use lumit_core::expression::{
    script::{Language, Slot},
    ExpressionContext, OnLayer,
};
use lumit_core::fx::points::{closed, schedule::Schedule, stepped::collider::Collider};
use lumit_core::fx::{builtins::instantiate, drivers};
use lumit_core::fx::{effects::force, effects::timewarp};
use lumit_core::fx::{markers::MarkerContext, resolved::resolve_stack};
use lumit_core::mask::{Mask, MaskPolyline, PathKeyframe};
use lumit_core::model::{
    context_reader, parent_space, placement, Composition, Document, EffectInstance, EffectParam,
    EffectValue, Layer, LayerKind, LinearColour, TextDocument,
};
use lumit_core::shape::{contents_with_origin, modifier::ShapeEntry, ShapeItem};
use lumit_core::text::{glyph_xforms, selector::SelectorKind, TextAnimator};
use lumit_core::time::{CompTime, Rational};
use uuid::Uuid;

use crate::headless::tests::{push_comp, push_footage_item, push_layer, seed_has_audio};

const TIMES: [f64; 4] = [0.0, 0.4, 1.3, 2.7];
const SLOW: SideInterp = SideInterp::Bezier {
    speed: 0.0,
    influence: 0.7,
};

fn tenths(at: i64) -> Rational {
    Rational::new(at, 10).unwrap()
}

fn keyed(values: &[f64]) -> Property {
    let key = |(value, at): (&f64, i64)| Keyframe {
        time: tenths(at * 9),
        value: *value,
        interp_in: SLOW,
        interp_out: if at == 1 { SideInterp::Linear } else { SLOW },
    };
    Property {
        animation: Animation::Keyframed(values.iter().zip(0..).map(key).collect()),
        ..Property::zero()
    }
}

fn said(text: &str) -> Property {
    said_in(Language::JavaScript, text)
}

fn said_in(language: Language, text: &str) -> Property {
    let mut p = Property::fixed(20.0);
    p.set_animation(Animation::Expression(text.into()));
    let slot = Slot::new(&[20.0], 0, 7).in_language(language);
    slot.write(&mut p.extra);
    p
}

fn moving_path(width: f64) -> (lumit_core::mask::BezierPath, Vec<PathKeyframe>) {
    let path = |w: f64| Mask::rectangle(4.0, 3.0, w, 20.0).path;
    let key = |(at, w): (i64, f64)| PathKeyframe {
        time: tenths(at),
        path: path(w),
        interp_in: SLOW,
        interp_out: SLOW,
    };
    let keys = [(0, width), (12, width * 2.0), (24, width * 0.5)];
    (path(width), keys.map(key).to_vec())
}

fn effect(name: &str, rows: &[(&str, EffectValue)]) -> EffectInstance {
    let mut e = instantiate(name).unwrap();
    for row in &mut e.params {
        if let EffectValue::Seed(seed) = &mut row.value {
            *seed = 7;
        }
    }
    for (id, value) in rows {
        let row = e.params.iter_mut().find(|p| p.id == *id);
        row.unwrap_or_else(|| panic!("{name} has {id}")).value = value.clone();
    }
    e
}

fn colour() -> [Property; 4] {
    [
        keyed(&[1.0, 0.0, 0.3]),
        keyed(&[0.1, 0.9, 0.2]),
        Property::fixed(0.4),
        said("0.5 + time * 0.1"),
    ]
}

fn shape() -> LayerKind {
    let (path, keys) = moving_path(30.0);
    let mut card = ShapeItem::filled("Card", path.clone(), LinearColour([1.0; 4]));
    card.primitive = serde_json::from_value(serde_json::json!({
        "kind": 0, "position_x": said("time * 100"), "position_y": keyed(&[0.0, 12.0]),
        "width": 60.0, "height": 40.0, "rotation": said("time * 9"),
    }))
    .unwrap();
    card.fill = Some(colour());
    card.stroke = Some([0.2, 0.3, 0.4, 1.0].map(Property::fixed));
    card.stroke_width = keyed(&[1.0, 6.0]);
    card.opacity = said("90 - time * 5");
    let mut sheet = ShapeItem::filled("Sheet", path, LinearColour([0.5; 4]));
    sheet.path_keys = keys;
    let corner = Mask::rectangle(9.0, 8.0, 7.0, 6.0).path;
    let mut wire = ShapeItem::filled("Wire", corner, LinearColour([0.2; 4]));
    let drawn = "createPath([[0, 0], [20 + time * 5, 0], [20, 30]])";
    wire.path_expression = Some(drawn.into());
    let contents = [card, sheet, wire].map(ShapeEntry::Item).to_vec();
    LayerKind::Shape { contents }
}

fn wall() -> LayerKind {
    let path = Mask::rectangle(0.0, 0.0, 1.0, 1.0).path;
    let mut wall = ShapeItem::filled("Wall", path, LinearColour([1.0; 4]));
    wall.primitive = serde_json::from_value(serde_json::json!({
        "kind": 0, "position_x": keyed(&[0.0, 25.0]), "position_y": 10.0,
        "width": keyed(&[40.0, 90.0, 60.0]), "height": 50.0,
    }))
    .unwrap();
    LayerKind::Shape {
        contents: vec![ShapeEntry::Item(wall)],
    }
}

fn words() -> LayerKind {
    let mut wiggly = TextAnimator::new("Wiggly");
    wiggly.selector.kind = SelectorKind::Wiggly;
    wiggly.selector.wiggles = keyed(&[2.0, 6.0]);
    wiggly.position_y = keyed(&[30.0, -10.0]);
    let mut range = TextAnimator::new("Range");
    range.selector.offset = keyed(&[-20.0, 60.0]);
    range.position_x = said("time * 40");
    let document = TextDocument {
        text: "Values".into(),
        expression: None,
        keys: None,
        number: None,
        size: 30.0,
        fill: LinearColour([1.0; 4]),
        path: None,
        path_offset: Property::zero(),
        animators: vec![wiggly, range],
        style: Default::default(),
        paragraph: Default::default(),
        captions: None,
        extra: Default::default(),
    };
    LayerKind::Text { document }
}

fn looks() -> Vec<EffectInstance> {
    let float = EffectValue::Float;
    let mut old_shake = effect("shake", &[("amplitude", float(keyed(&[0.0, 24.0, 8.0])))]);
    old_shake.effect.version = 2;
    vec![
        effect("fill", &[("colour", EffectValue::Colour(colour()))]),
        effect(
            "radial_blur",
            &[
                ("centre_x", float(said("time * 50"))),
                ("centre_y", float(keyed(&[10.0, 70.0]))),
            ],
        ),
        effect(
            "shake",
            &[
                ("amplitude", float(keyed(&[10.0, 40.0]))),
                ("frequency", float(keyed(&[2.0, 9.0]))),
            ],
        ),
        old_shake,
        effect("flash", &[("trigger", float(keyed(&[0.4, 1.0, 0.0])))]),
        effect("flash", &[("trigger", float(said("time * 0.3")))]),
        effect(
            "scanlines",
            &[("scanline_roll", float(keyed(&[0.0, 60.0, 20.0])))],
        ),
        effect("light_leak", &[("drift", float(said("10 + time * 5")))]),
        effect("timewarp", &[("speed", float(keyed(&[100.0, 20.0, 60.0])))]),
        effect("timewarp", &[("speed", float(said("50 + time * 50")))]),
    ]
}

fn project() -> (Document, Uuid) {
    let mut doc = Document::new();
    doc.colour_mixing = lumit_core::oklab::OKLAB;
    let id = push_comp(&mut doc, "Values", 320, 180);
    let song = push_footage_item(&mut doc, "song.wav");
    let solid = || LayerKind::Shape {
        contents: Vec::new(),
    };
    let light = lumit_core::model::LightDef {
        colour: [keyed(&[1.0, 0.0]), keyed(&[0.0, 1.0]), Property::fixed(0.2)],
        intensity: said("80 + time * 10"),
        two_node: true,
        point_of_interest: [keyed(&[0.0, 90.0]), Property::zero(), said("time * -20")],
        ..Default::default()
    };
    let mut options = CameraOptions::fresh(800.0, (160.0, 90.0, 0.0));
    options.two_node = true;
    options.point_of_interest[0] = keyed(&[100.0, 220.0]);
    let camera = LayerKind::Camera {
        zoom: keyed(&[800.0, 500.0]),
        solve_link: None,
        correction_base: None,
        options: Box::new(options),
    };
    let kinds = [
        ("Eye", camera),
        (
            "Lamp",
            LayerKind::Light {
                light: Box::new(light),
            },
        ),
        ("Follower", solid()),
        ("Box", shape()),
        ("Child", solid()),
        ("Mover", solid()),
        ("Looks", solid()),
        ("Words", words()),
        ("Song", LayerKind::Footage { item: song }),
        ("Dust", solid()),
        ("Wall", wall()),
    ];
    for (_, kind) in &kinds {
        push_layer(&mut doc, id, kind.clone());
    }
    seed_has_audio(&doc, song);
    let comp = doc.comp_mut(id).unwrap();
    comp.id = Uuid::from_u128(100);
    for ((layer, (name, _)), n) in comp.layers.iter_mut().zip(&kinds).zip(1..) {
        layer.id = Uuid::from_u128(n);
        layer.name = (*name).into();
    }
    let parent = comp.layers[3].id;
    let [eye, lamp, follower, card, child, mover, looks, words, song, dust, wall] =
        &mut comp.layers[..]
    else {
        unreachable!()
    };
    eye.transform.position_z = said("-800 + time * 30");
    lamp.transform.position_x = keyed(&[0.0, 300.0, 100.0]);

    let tr = &mut follower.transform;
    tr.position_x = said("thisComp.layer('Box').toComp([10, 5])[0]");
    tr.position_y = said("thisComp.layer('Box').toWorld([10, 5])[1]");
    tr.rotation = said("thisComp.layer('Box').fromComp([10, 5])[0]");

    card.start_offset = CompTime(tenths(5));
    card.transform.position_x = keyed(&[20.0, 120.0]);
    card.transform.rotation = said("wiggle(2, 30)");
    card.retime = Some(said("time * 0.5"));

    child.parent = Some(parent);
    child.transform.position_x = said("wiggle(1, 40) + index");
    let lands = "layer(\"Wall\").to_comp([10.0, 5.0])[0]";
    child.transform.position_y = said_in(Language::Rhai, lands);
    child.transform.scale_x = keyed(&[100.0, 40.0]);

    mover.switches.three_d = true;
    let tr = &mut mover.transform;
    tr.orientation = [&[0.0, 170.0][..], &[10.0, -60.0], &[5.0, 5.0]].map(keyed);
    tr.rotation_x = keyed(&[0.0, 45.0]);
    tr.rotation_y = keyed(&[10.0, 80.0]);
    tr.position_x = keyed(&[0.0, 200.0, 50.0]);
    tr.position_y = keyed(&[0.0, 90.0, 20.0]);
    tr.position_z = said("time * 25");
    tr.anchor_x = said_in(Language::Rhai, "layer(\"Lamp\").x * 0.1 + time * 3.0");
    tr.opacity = keyed(&[0.0, 100.0]);
    mover.retime = Some(keyed(&[0.0, 2.0]));
    let (path, path_keys) = moving_path(16.0);
    mover.masks = vec![Mask {
        path,
        path_keys,
        feather: keyed(&[0.0, 6.0]),
        opacity: said("100 - time * 10"),
        ..Mask::rectangle(0.0, 0.0, 1.0, 1.0)
    }];

    looks.start_offset = CompTime(tenths(-3));
    looks.effects = looks_with_ids();
    words.start_offset = CompTime(tenths(2));

    song.volume_db = keyed(&[-20.0, 0.0, -6.0]);
    song.pan = said("time * 20");
    let gain = [("gain", EffectValue::Float(said("time * -8")))];
    song.effects = vec![effect("audio_gain", &gain)];
    song.effects[0].id = Uuid::from_u128(50);

    let float = EffectValue::Float;
    let rate = ("emit_rate", float(keyed(&[80.0, 10.0, 120.0])));
    let life = ("life", float(said("1 + time * 0.2")));
    let hits = ("physical_collide_with", EffectValue::Layer(Some(wall.id)));
    dust.effects = vec![effect("particulate", &[rate, life, hits])];
    dust.effects[0].id = Uuid::from_u128(60);
    dust.transform.position_x = keyed(&[10.0, 40.0]);
    let strength = ("strength", float(keyed(&[900.0, 3000.0])));
    let radius = ("radius", float(said("200 + time * 30")));
    wall.effects = vec![effect("force", &[strength, radius])];
    wall.effects[0].id = Uuid::from_u128(61);
    wall.transform.position_x = keyed(&[30.0, 140.0]);
    (doc, Uuid::from_u128(100))
}

fn looks_with_ids() -> Vec<EffectInstance> {
    let mut looks = looks();
    for (e, n) in looks.iter_mut().zip(20..) {
        e.id = Uuid::from_u128(n);
    }
    looks
}

fn lay(value: &mut serde_json::Value, onto: &dyn Fn(Property) -> Property, kept: &[&str]) {
    use serde_json::Value::{Array, Object};
    let id = value.get("id").and_then(|id| id.as_str());
    if id.is_some_and(|id| kept.contains(&id)) {
        return;
    }
    if value.get("animation").is_some() {
        let p = serde_json::from_value(value.take()).unwrap();
        *value = serde_json::to_value(onto(p)).unwrap();
        return;
    }
    match value {
        Array(all) => all.iter_mut().for_each(|v| lay(v, onto, kept)),
        Object(all) => {
            for (_, v) in all.iter_mut().filter(|(k, _)| !kept.contains(&k.as_str())) {
                lay(v, onto, kept);
            }
        }
        _ => {}
    }
}

fn lane(blend: Blend, value: Property, weight: f64) -> Lane {
    Lane {
        id: Uuid::nil(),
        name: String::new(),
        enabled: true,
        linked: false,
        blend,
        value,
        weight: Property::fixed(weight),
    }
}

fn off() -> Lane {
    Lane {
        enabled: false,
        ..lane(Blend::Additive, keyed(&[5.0, -9.0, 2.0]), 100.0)
    }
}

fn under(p: Property, base: Animation, lanes: Vec<Lane>) -> Property {
    Property {
        animation: Animation::Layered(Box::new(Stack { base, lanes })),
        extra: p.extra,
    }
}

fn laned<T: serde::Serialize + serde::de::DeserializeOwned>(what: &T) -> T {
    let still = |p: Property| {
        let lanes = vec![
            lane(Blend::Additive, Property::fixed(0.0), 100.0),
            off(),
            lane(Blend::Multiply, Property::fixed(100.0), 100.0),
            lane(Blend::Override, Property::fixed(77.0), 0.0),
        ];
        let base = p.animation.clone();
        under(p, base, lanes)
    };
    let mut value = serde_json::to_value(what).unwrap();
    lay(&mut value, &still, &[]);
    serde_json::from_value(value).unwrap()
}

fn shared_out(p: Property) -> Property {
    let part = |by: f64| {
        let mut animation = p.animation.clone();
        animation.scale_values(by);
        animation
    };
    let (base, lane) = match &p.animation {
        Animation::Static(v) => (
            Animation::Static(v * 2.0),
            lane(Blend::Multiply, Property::fixed(50.0), 100.0),
        ),
        Animation::Keyframed(_) => {
            let value = Property {
                animation: part(0.8),
                ..Property::zero()
            };
            (part(0.6), lane(Blend::Additive, value, 50.0))
        }
        _ => (
            Animation::Static(123.0),
            lane(Blend::Override, p.clone(), 100.0),
        ),
    };
    under(p, base, vec![off(), lane])
}

fn numbers(value: &serde_json::Value, read: &dyn Fn(&Property) -> f64, into: &mut Vec<f64>) {
    use serde_json::Value::{Array, Number, Object};
    if value.get("animation").is_some() {
        let p: Property = serde_json::from_value(value.clone()).unwrap();
        return into.push(read(&p));
    }
    match value {
        Number(n) => into.extend(n.as_f64()),
        Array(all) => all.iter().for_each(|v| numbers(v, read, into)),
        Object(all) => all.values().for_each(|v| numbers(v, read, into)),
        _ => {}
    }
}

fn rows(e: &EffectInstance, lt: f64, context: &Arc<ExpressionContext>) -> Vec<f64> {
    let mut all = Vec::new();
    let params = serde_json::to_value(&e.params).unwrap();
    numbers(&params, &|p| p.value_in(lt, context), &mut all);
    all
}

fn weighed(numbers: impl IntoIterator<Item = f64>) -> f64 {
    let kept = numbers.into_iter().filter(|v| v.abs() < 1e7);
    (kept.zip(0..))
        .map(|(v, i)| v * f64::from(i % 97 + 1))
        .sum()
}

fn told(seen: &impl Debug) -> f64 {
    let text = format!("{seen:?}");
    let words = text.split(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c)));
    let all: Vec<f64> = words.filter_map(|word| word.parse().ok()).collect();
    assert!(!all.is_empty(), "nothing to read in {text}");
    weighed(all)
}

fn on(doc: &Arc<Document>, comp: &Composition, layer: &Layer, t: f64) -> Arc<ExpressionContext> {
    Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp.id),
        layer: Some(layer.id),
        comp_time: t,
        ..ExpressionContext::detached()
    })
}

fn seen(doc: Document, comp: Composition) -> Vec<(String, f64)> {
    let mut doc = doc;
    doc.items
        .retain(|i| !matches!(i, lumit_core::model::ProjectItem::Composition(_)));
    doc.items
        .push(lumit_core::model::ProjectItem::Composition(comp.into()));
    let doc = Arc::new(doc);
    let comp = doc.comp(Uuid::from_u128(100)).unwrap();
    let mut out = Vec::new();
    for t in TIMES {
        let mut add = |name: String, v: f64| out.push((format!("{name} at {t}"), v));
        let context = lumit_core::model::comp_context(&doc, comp, t);
        let _on = OnLayer::at(context.clone(), t);
        let read = context_reader(&context, t);
        let lights = comp.lights_at(t, &read, None, doc.colour_mixing);
        add("lights".into(), told(&lights));
        let camera = lumit_core::track::active_camera_pose(&doc, comp, t);
        add("camera".into(), told(&camera));
        for layer in comp.layers.iter() {
            let name = &layer.name;
            let context = on(&doc, comp, layer, t);
            let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
            add(format!("{name} place"), told(&placement(layer, t, &read)));
            let space = parent_space(comp, layer, t, &read, None);
            if let Some(space) = space {
                add(
                    format!("{name} parents"),
                    told(&space.point((3.0, 5.0, 7.0))),
                );
            }
            let opacity = read(layer, &layer.transform.opacity);
            add(format!("{name} opacity"), opacity);
            if layer.retime.is_some() {
                add(format!("{name} retime"), layer.source_time_at(lt));
            }
            if !layer.masks.is_empty() {
                let _on = OnLayer::of(layer, lt);
                let (cover, ..) = super::kept_raster::coverage(&layer.masks, (48, 32), lt);
                let bytes = cover.iter().map(|b| f64::from(*b));
                add(format!("{name} masks"), weighed(bytes));
            }
            for (e, n) in layer.effects.iter().zip(0..) {
                let markers = MarkerContext {
                    beats: vec![0.5, 1.0],
                    fps: 30.0,
                    drawn: 30.0,
                    cues: vec![0.8],
                };
                let one = std::slice::from_ref(e);
                let stack = resolve_stack(one, lt, 367.0, 1.0, &markers, context.clone());
                let row = format!("{name} {} {n}", e.effect.match_name);
                if stack.get(0).is_some() {
                    add(row.clone(), told(&stack));
                }
                add(format!("{row} rows"), weighed(rows(e, lt, &context)));
                if e.effect.match_name == "timewarp" {
                    let _on = OnLayer::of(layer, lt);
                    let time = timewarp::source_time(e, lt, 30.0).unwrap();
                    add(format!("{row} time"), time);
                }
            }
            match &layer.kind {
                LayerKind::Shape { contents } if !contents.is_empty() => {
                    let (drawn, origin) = contents_with_origin(contents, lt, &context);
                    let mut all = Vec::new();
                    let drawn = serde_json::to_value(&drawn).unwrap();
                    numbers(&drawn, &|p| p.value_at(0.0), &mut all);
                    add(format!("{name} art"), weighed(all));
                    if name == "Box" {
                        add(format!("{name} origin"), told(&origin.unwrap()));
                    }
                }
                LayerKind::Text { document } => {
                    let _on = OnLayer::of(layer, lt);
                    let glyphs = glyph_xforms(&document.animators, &document.text, lt, &[]);
                    add(format!("{name} letters"), told(&glyphs));
                }
                _ => {}
            }
        }
        let (dust, wall) = (&comp.layers[9], &comp.layers[10]);
        let own = on(&doc, comp, dust, t);
        let hit = Collider::of_in_3d(&doc, comp, dust, wall, t, &own);
        add("wall edges".into(), told(&hit.edges()));
        let at = hit.to_layer();
        add("wall from dust".into(), told(&(at.m, at.t)));
        assert_eq!(at.lean, lumit_core::camera::UPRIGHT);
        let forces = force::placed(&doc, comp, dust, t);
        add("forces on dust".into(), told(&forces));
        let (e, none) = (&dust.effects[0], drivers::NO_CLONE);
        let inputs = drivers::walk::rows_at(&dust.graph, e.id, t, own.clone(), None, none);
        let (rows, dt) = (inputs.unwrap().rows, 1.0 / 30.0);
        let rate = |lt: f64| {
            let context = on(&doc, comp, dust, lt);
            e.float_at_with_context("emit_rate", lt, context).unwrap()
        };
        let (frame, window) = ((t / dt).floor() as i64, rows.window_frames(dt));
        let births = Schedule::scan(dt, frame, window, &rate);
        let points = closed::evaluate(&rows.points(), &births, t, &MaskPolyline::default());
        assert!(t == 0.0 || !points.is_empty());
        add("dust".into(), told(&(points.len(), &points.age)));
    }
    let mover = &comp.layers[5];
    let rows = mover.transform.rotations_in_order(true).unwrap();
    for (prop, animation) in rows {
        let p = Property {
            animation,
            ..Property::zero()
        };
        let values = TIMES.map(|t| p.value_at(t));
        out.push((format!("{prop:?} reordered"), weighed(values)));
    }
    let lamp = &comp.layers[1];
    let context = on(&doc, comp, mover, 0.4);
    let traced = lumit_core::motion_path::trace(comp, mover, lamp, &context);
    assert!(traced.len() > 1);
    let path = weighed(traced.into_iter().flatten());
    out.push(("traced".into(), path));

    let rate = 48_000;
    let jobs = crate::headless::AudioJobsBuilder::new().audio_jobs(&doc, comp);
    assert_eq!(jobs.len(), 1);
    let (level, envelope) = crate::mix::bake::volume_bake(&jobs[0], 0, 3 * rate as usize, rate);
    out.push(("loudness".into(), told(&level)));
    out.push(("envelope".into(), told(&envelope)));
    let dry = vec![0.5f32; rate as usize];
    let chain = jobs[0].chain.as_ref().unwrap();
    let (wet, _) = crate::mix::bake::chain_bake(chain, &dry, 0, rate, true).unwrap();
    let some = wet.iter().step_by(997).map(|v| f64::from(*v));
    out.push(("sound".into(), weighed(some)));
    out
}

#[test]
fn every_kind_of_value_reads_as_it_did_before_lanes() {
    let (doc, id) = project();
    let comp = Composition::clone(doc.comp(id).unwrap());
    let plain = seen(doc.clone(), comp.clone());
    let rows = || {
        let row = |(name, v): &(String, f64)| format!("    ({name:?}, {v:?}),\n");
        plain.iter().map(row).collect::<String>()
    };
    assert_eq!(plain.len(), BEFORE_LANES.len(), "\n{}", rows());
    for ((name, now), (then, was)) in plain.iter().zip(BEFORE_LANES) {
        assert_eq!(name, then, "\n{}", rows());
        let near = 1e-6 * was.abs() + 1e-4;
        assert!(
            (now - was).abs() < near,
            "{name}: {now}, not {was}\n{}",
            rows()
        );
    }
}

#[test]
fn every_kind_of_value_reads_the_same_with_and_without_lanes() {
    let (doc, id) = project();
    let comp = Composition::clone(doc.comp(id).unwrap());
    let plain = seen(doc.clone(), comp.clone());
    let with = seen(doc, laned(&comp));
    let told: Vec<_> = (plain.iter().zip(&with))
        .filter(|(a, b)| a != b)
        .map(|(a, b)| format!("{}: {} became {}", a.0, a.1, b.1))
        .collect();
    assert!(told.is_empty(), "{told:#?}");
}

#[test]
fn a_value_shared_out_between_its_base_and_its_lanes_reads_as_it_did_whole() {
    let (doc, id) = project();
    let mut comp = Composition::clone(doc.comp(id).unwrap());
    let old = |e: &EffectInstance| e.effect.match_name == "shake" && e.effect.version == 2;
    comp.layers[6].effects.retain(|e| !old(e));
    let mut value = serde_json::to_value(&comp).unwrap();
    let kept = [
        "orientation",
        "colour",
        "fill",
        "stroke",
        "Colour",
        "trigger",
    ];
    lay(&mut value, &shared_out, &kept);
    let shared: Composition = serde_json::from_value(value).unwrap();
    let whole = seen(doc.clone(), comp);
    let told: Vec<_> = (whole.iter().zip(&seen(doc, shared)))
        .filter(|((name, was), (_, now))| {
            (now - was).abs() > 1e-5 * was.abs() + 1e-3 && !name.ends_with("reordered")
        })
        .map(|(a, b)| format!("{}: {} became {}", a.0, a.1, b.1))
        .collect();
    assert!(told.is_empty(), "{told:#?}");
}

#[test]
fn every_effect_reads_the_same_with_and_without_lanes() {
    let (doc, id) = project();
    let doc = Arc::new(doc);
    let comp = doc.comp(id).unwrap();
    let layer = &comp.layers[2];
    let moving = |p: &mut Property, n: usize| {
        let v = p.value_at(0.0);
        *p = match n % 2 {
            0 => keyed(&[v, v * 1.2 + 0.1, v * 0.7]),
            _ => said(&format!("{v} + time * 0.1")),
        };
    };
    let mut told = Vec::new();
    for schema in lumit_core::fx::catalogue::BUILTINS {
        let name = schema.match_name;
        let Some(mut e) = instantiate(name) else {
            continue;
        };
        for (n, row) in e.params.iter_mut().enumerate() {
            match &mut row.value {
                EffectValue::Float(p) => moving(p, n),
                EffectValue::Point(x, y) => [x, y].into_iter().for_each(|p| moving(p, n)),
                EffectValue::Colour(all) => all.iter_mut().for_each(|p| moving(p, n)),
                _ => {}
            }
        }
        let read = |e: &EffectInstance| {
            TIMES.map(|t| {
                let context = on(&doc, comp, layer, t);
                let (one, held) = (std::slice::from_ref(e), rows(e, t, &context));
                let stack = resolve_stack(one, t, 367.0, 1.0, &MarkerContext::NONE, context);
                (format!("{stack:?}"), held)
            })
        };
        let plain = read(&e);
        let moves = |row: &EffectParam| {
            use EffectValue::{Colour, Float, Point};
            matches!(row.value, Float(_) | Point(..) | Colour(_))
        };
        let empty = plain.iter().any(|(_, held)| held.is_empty());
        assert!(!empty || !e.params.iter().any(moves), "{name} was not read");
        if plain != read(&laned(&e)) {
            told.push(name);
        }
    }
    assert!(told.is_empty(), "{told:?}");
}

const BEFORE_LANES: &[(&str, f64)] = &[
    ("lights at 0", 28523.0),
    ("camera at 0", -2389.09805),
    ("Eye place at 0", 14.6788896),
    ("Eye opacity at 0", 100.0),
    ("Lamp place at 0", 2400.0),
    ("Lamp opacity at 0", 100.0),
    ("Follower place at 0", 2700.373),
    ("Follower opacity at 0", 100.0),
    ("Box place at 0", 2443.21391),
    ("Box opacity at 0", 100.0),
    ("Box retime at 0", 0.0),
    ("Box art at 0", 3128.6),
    ("Box origin at 0", -121.5),
    ("Child place at 0", 2511.48574),
    ("Child parents at 0", 53.6530762),
    ("Child opacity at 0", 100.0),
    ("Mover place at 0", 2670.01108),
    ("Mover opacity at 0", 0.0),
    ("Mover retime at 0", 0.0),
    ("Mover masks at 0", 60633135.0),
    ("Looks place at 0", 2400.0),
    ("Looks opacity at 0", 100.0),
    ("Looks fill 0 at 0", 504.473406),
    ("Looks fill 0 rows at 0", 504.479352),
    ("Looks radial_blur 1 at 0", 808.8056),
    ("Looks radial_blur 1 rows at 0", 808.805599),
    ("Looks shake 2 at 0", 13917.9026),
    ("Looks shake 2 rows at 0", 13767.9191),
    ("Looks shake 3 at 0", 13915.3609),
    ("Looks shake 3 rows at 0", 13767.2741),
    ("Looks flash 4 at 0", 3490.48405),
    ("Looks flash 4 rows at 0", 3489.9587),
    ("Looks flash 5 at 0", 3489.0),
    ("Looks flash 5 rows at 0", 3489.0),
    ("Looks scanlines 6 at 0", 458.734547),
    ("Looks scanlines 6 rows at 0", 430.155599),
    ("Looks light_leak 7 at 0", 2750.73),
    ("Looks light_leak 7 rows at 0", 2565.63),
    ("Looks timewarp 8 at 0", 2901.86138),
    ("Looks timewarp 8 rows at 0", 2879.83947),
    ("Looks timewarp 8 time at 0", 0.291047433),
    ("Looks timewarp 9 at 0", 2816.6),
    ("Looks timewarp 9 rows at 0", 2801.0),
    ("Looks timewarp 9 time at 0", 0.15),
    ("Words place at 0", 2400.0),
    ("Words opacity at 0", 100.0),
    ("Words letters at 0", 4343.88665),
    ("Song place at 0", 2400.0),
    ("Song opacity at 0", 100.0),
    ("Song audio_gain 0 rows at 0", 0.0),
    ("Dust place at 0", 2410.0),
    ("Dust opacity at 0", 100.0),
    ("Dust particulate 0 at 0", 85657631.4),
    ("Dust particulate 0 rows at 0", 53579684.3),
    ("Wall place at 0", 2430.0),
    ("Wall opacity at 0", 100.0),
    ("Wall force 0 rows at 0", 3506.66665),
    ("Wall art at 0", 5450.0),
    ("wall edges at 0", 386435.781),
    ("wall from dust at 0", 215.0),
    ("forces on dust at 0", 9984.33331),
    ("dust at 0", 0.0),
    ("lights at 0.4", 26787.6859),
    ("camera at 0.4", -2422.63955),
    ("Eye place at 0.4", 82.2774935),
    ("Eye opacity at 0.4", 100.0),
    ("Lamp place at 0.4", 1436.21619),
    ("Lamp opacity at 0.4", 100.0),
    ("Follower place at 0.4", 2350.81626),
    ("Follower opacity at 0.4", 100.0),
    ("Box place at 0.4", 2654.29651),
    ("Box opacity at 0.4", 100.0),
    ("Box retime at 0.4", 0.2),
    ("Box art at 0.4", 17875.16),
    ("Box origin at 0.4", -81.5),
    ("Child place at 0.4", 2433.74756),
    ("Child parents at 0.4", 53.5866801),
    ("Child opacity at 0.4", 100.0),
    ("Mover place at 0.4", 4106.4751),
    ("Mover opacity at 0.4", 32.9328402),
    ("Mover retime at 0.4", 0.658656804),
    ("Mover masks at 0.4", 61126824.0),
    ("Looks place at 0.4", 2400.0),
    ("Looks opacity at 0.4", 100.0),
    ("Looks fill 0 at 0.4", 505.129835),
    ("Looks fill 0 rows at 0.4", 505.132169),
    ("Looks radial_blur 1 at 0.4", 996.65058),
    ("Looks radial_blur 1 rows at 0.4", 996.650579),
    ("Looks shake 2 at 0.4", 13865.7925),
    ("Looks shake 2 rows at 0.4", 13804.059),
    ("Looks shake 3 at 0.4", 13913.0651),
    ("Looks shake 3 rows at 0.4", 13786.9867),
    ("Looks flash 4 at 0.4", 3490.96308),
    ("Looks flash 4 rows at 0.4", 3490.94434),
    ("Looks flash 5 at 0.4", 3491.16),
    ("Looks flash 5 rows at 0.4", 3489.24),
    ("Looks scanlines 6 at 0.4", 998.055514),
    ("Looks scanlines 6 rows at 0.4", 578.000579),
    ("Looks light_leak 7 at 0.4", 2817.53),
    ("Looks light_leak 7 rows at 0.4", 2589.63),
    ("Looks timewarp 8 at 0.4", 2763.86106),
    ("Looks timewarp 8 rows at 0.4", 2748.42171),
    ("Looks timewarp 8 time at 0.4", 0.497725955),
    ("Looks timewarp 9 at 0.4", 2864.8),
    ("Looks timewarp 9 rows at 0.4", 2841.0),
    ("Looks timewarp 9 time at 0.4", 0.49),
    ("Words place at 0.4", 2400.0),
    ("Words opacity at 0.4", 100.0),
    ("Words letters at 0.4", 7336.35601),
    ("Song place at 0.4", 2400.0),
    ("Song opacity at 0.4", 100.0),
    ("Song audio_gain 0 rows at 0.4", -3.2),
    ("Dust place at 0.4", 2419.87985),
    ("Dust opacity at 0.4", 100.0),
    ("Dust particulate 0 at 0.4", 85657151.7),
    ("Dust particulate 0 rows at 0.4", 53579204.6),
    ("Wall place at 0.4", 2466.22612),
    ("Wall opacity at 0.4", 100.0),
    ("Wall force 0 rows at 0.4", 4925.84594),
    ("Wall art at 0.4", 6923.7446),
    ("wall edges at 0.4", 588633.534),
    ("wall from dust at 0.4", 478.462722),
    ("forces on dust at 0.4", 14974.1531),
    ("dust at 0.4", 99.3000007),
    ("lights at 1.3", 26525.0362),
    ("camera at 1.3", -2479.66342),
    ("Eye place at 1.3", 229.548927),
    ("Eye opacity at 1.3", 100.0),
    ("Lamp place at 1.3", 1304.54418),
    ("Lamp opacity at 1.3", 100.0),
    ("Follower place at 1.3", 1258.37105),
    ("Follower opacity at 1.3", 100.0),
    ("Box place at 1.3", 2525.26701),
    ("Box opacity at 1.3", 100.0),
    ("Box retime at 1.3", 0.65),
    ("Box art at 1.3", 46171.2643),
    ("Box origin at 1.3", -18.1842731),
    ("Child place at 1.3", 2305.87869),
    ("Child parents at 1.3", 153.068543),
    ("Child opacity at 1.3", 100.0),
    ("Mover place at 1.3", 4605.03904),
    ("Mover opacity at 1.3", 100.0),
    ("Mover retime at 1.3", 2.0),
    ("Mover masks at 1.3", 63943514.0),
    ("Looks place at 1.3", 2400.0),
    ("Looks opacity at 1.3", 100.0),
    ("Looks fill 0 at 1.3", 504.445396),
    ("Looks fill 0 rows at 1.3", 504.44978),
    ("Looks radial_blur 1 at 1.3", 1095.0),
    ("Looks radial_blur 1 rows at 1.3", 1095.0),
    ("Looks shake 2 at 1.3", 13930.8599),
    ("Looks shake 2 rows at 1.3", 13806.1),
    ("Looks shake 3 at 1.3", 13904.6157),
    ("Looks shake 3 rows at 1.3", 13772.5332),
    ("Looks flash 4 at 1.3", 3489.101),
    ("Looks flash 4 rows at 1.3", 3489.05414),
    ("Looks flash 5 at 1.3", 3496.02),
    ("Looks flash 5 rows at 1.3", 3489.78),
    ("Looks scanlines 6 at 1.3", 1901.09504),
    ("Looks scanlines 6 rows at 1.3", 469.598686),
    ("Looks light_leak 7 at 1.3", 2967.83),
    ("Looks light_leak 7 rows at 1.3", 2643.63),
    ("Looks timewarp 8 at 1.3", 2831.1198),
    ("Looks timewarp 8 rows at 1.3", 2818.83421),
    ("Looks timewarp 8 time at 1.3", 0.8436865),
    ("Looks timewarp 9 at 1.3", 2960.9),
    ("Looks timewarp 9 rows at 1.3", 2931.0),
    ("Looks timewarp 9 time at 1.3", 1.84),
    ("Words place at 1.3", 2400.0),
    ("Words opacity at 1.3", 100.0),
    ("Words letters at 1.3", 6890.51543),
    ("Song place at 1.3", 2400.0),
    ("Song opacity at 1.3", 100.0),
    ("Song audio_gain 0 rows at 1.3", -10.4),
    ("Dust place at 1.3", 2440.0),
    ("Dust opacity at 1.3", 100.0),
    ("Dust particulate 0 at 1.3", 85657902.8),
    ("Dust particulate 0 rows at 1.3", 53579955.7),
    ("Wall place at 1.3", 2495.14103),
    ("Wall opacity at 1.3", 100.0),
    ("Wall force 0 rows at 1.3", 7823.66665),
    ("Wall art at 1.3", 9005.39109),
    ("wall edges at 1.3", 994125.519),
    ("wall from dust at 1.3", 1127.14743),
    ("forces on dust at 1.3", 25178.7628),
    ("dust at 1.3", 625.158332),
    ("lights at 2.7", 25407.9181),
    ("camera at 2.7", -2308.04946),
    ("Eye place at 2.7", 361.887983),
    ("Eye opacity at 2.7", 100.0),
    ("Lamp place at 2.7", 635.406247),
    ("Lamp opacity at 2.7", 100.0),
    ("Follower place at 2.7", 1324.86998),
    ("Follower opacity at 2.7", 100.0),
    ("Box place at 2.7", 2692.86507),
    ("Box opacity at 2.7", 100.0),
    ("Box retime at 2.7", 1.35),
    ("Box art at 2.7", 55986.1727),
    ("Box origin at 2.7", -18.0),
    ("Child place at 2.7", 2336.20242),
    ("Child parents at 2.7", 153.65303),
    ("Child opacity at 2.7", 100.0),
    ("Mover place at 2.7", 4633.46936),
    ("Mover opacity at 2.7", 100.0),
    ("Mover retime at 2.7", 2.0),
    ("Mover masks at 2.7", 58569613.0),
    ("Looks place at 2.7", 2400.0),
    ("Looks opacity at 2.7", 100.0),
    ("Looks fill 0 at 2.7", 504.98),
    ("Looks fill 0 rows at 2.7", 504.98),
    ("Looks radial_blur 1 at 2.7", 1235.0),
    ("Looks radial_blur 1 rows at 2.7", 1235.0),
    ("Looks shake 2 at 2.7", 13871.2705),
    ("Looks shake 2 rows at 2.7", 13806.1),
    ("Looks shake 3 at 2.7", 13829.1139),
    ("Looks shake 3 rows at 2.7", 13772.1),
    ("Looks flash 4 at 2.7", 3489.0),
    ("Looks flash 4 rows at 2.7", 3489.0),
    ("Looks flash 5 at 2.7", 3503.58),
    ("Looks flash 5 rows at 2.7", 3490.62),
    ("Looks scanlines 6 at 2.7", 2655.70099),
    ("Looks scanlines 6 rows at 2.7", 466.35),
    ("Looks light_leak 7 at 2.7", 3201.63),
    ("Looks light_leak 7 rows at 2.7", 2727.63),
    ("Looks timewarp 8 at 2.7", 2835.76985),
    ("Looks timewarp 8 rows at 2.7", 2821.0),
    ("Looks timewarp 8 time at 2.7", 1.68299961),
    ("Looks timewarp 9 at 2.7", 3124.4),
    ("Looks timewarp 9 rows at 2.7", 3071.0),
    ("Looks timewarp 9 time at 2.7", 5.55),
    ("Words place at 2.7", 2400.0),
    ("Words opacity at 2.7", 100.0),
    ("Words letters at 2.7", 14787.0223),
    ("Song place at 2.7", 2400.0),
    ("Song opacity at 2.7", 100.0),
    ("Song audio_gain 0 rows at 2.7", -21.6),
    ("Dust place at 2.7", 2440.0),
    ("Dust opacity at 2.7", 100.0),
    ("Dust particulate 0 at 2.7", 85658501.1),
    ("Dust particulate 0 rows at 2.7", 53580554.0),
    ("Wall place at 2.7", 2480.0),
    ("Wall opacity at 2.7", 100.0),
    ("Wall force 0 rows at 2.7", 7949.66665),
    ("Wall art at 2.7", 8695.0),
    ("wall edges at 2.7", 992005.784),
    ("wall from dust at 2.7", 1165.0),
    ("forces on dust at 2.7", 25522.3333),
    ("dust at 2.7", 4663.62362),
    ("RotationX reordered", 613.833101),
    ("RotationY reordered", 361.436134),
    ("Rotation reordered", -582.043043),
    ("traced", 2323.61824),
    ("loudness", 3.0),
    ("envelope", 15959.7711),
    ("sound", 458.276502),
];
