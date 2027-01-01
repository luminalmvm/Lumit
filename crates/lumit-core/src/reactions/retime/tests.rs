#![allow(clippy::unwrap_used, clippy::panic)]
use super::super::tests::{scene, Hits};
use super::*;
use crate::model::*;
use crate::time::Rational;

fn bare_layer(kind: LayerKind) -> Layer {
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "layer".into(),
        kind,
        in_point: secs(0),
        out_point: secs(4),
        start_offset: secs(0),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        volume_db: crate::anim::Property::zero(),
        pan: crate::anim::Property::zero(),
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
        blend: BlendMode::Normal,
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        tracking: Default::default(),
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}
fn secs(s: i64) -> CompTime {
    CompTime(Rational::new(s, 1).unwrap())
}

fn footage(comp: &mut Composition, retime: Option<Property>) -> Layer {
    let mut layer = bare_layer(LayerKind::Footage {
        item: Uuid::now_v7(),
    });
    layer.out_point = CompTime(comp.duration.0);
    layer.retime = retime;
    comp.layers.push(layer.clone());
    layer
}

fn baked(recipe: &Recipe, comp: &Composition, layer: &Layer) -> Layer {
    let mut document = Document::new();
    let items = &mut document.items;
    items.push(ProjectItem::Composition(comp.clone().into()));
    let doc = Arc::new(document);
    let map = recipe.bake(&doc, comp.frame_rate, comp.id, layer, &Hits);
    let mut made = layer.clone();
    made.retime = Some(map.unwrap());
    made
}

fn at(layer: &Layer, times: &[f64], want: &[f64]) {
    for (t, want) in times.iter().zip(want) {
        let got = layer.source_time_at(*t);
        assert!((got - want).abs() < 0.03, "{t}: {got} for {want}");
    }
}

fn changed(layer: &Layer, comp: &Composition, change: Change<'_>) -> Recipe {
    Recipe::changed(layer, comp, change).unwrap()
}

#[test]
fn a_gate_plays_faster_while_the_sound_is_on_and_reads_back() {
    let mut comp = scene();
    let layer = footage(&mut comp, None);
    let gate = changed(&layer, &comp, Change::React(Reaction::Gate, Hearing::Comp));
    let fast = baked(&gate, &comp, &layer);
    at(&fast, &[1.0, 1.5, 2.0, 9.0], &[1.0, 2.0, 2.5, 11.5]);
    let map = fast.retime.as_ref().unwrap();
    let Animation::Keyframed(keys) = &map.animation else {
        panic!("not keyframes");
    };
    assert!(keys.len() < 40, "{}", keys.len());

    let stored: Property = serde_json::from_str(&serde_json::to_string(map).unwrap()).unwrap();
    let mut opened = fast.clone();
    opened.retime = Some(stored);
    assert_eq!(Recipe::of(&opened).unwrap(), gate);

    let still = changed(&opened, &comp, Change::Tune(Dial::Base, 0.0));
    let held = baked(&still, &comp, &opened);
    at(&held, &[1.0, 1.5, 2.0, 3.0], &[0.0, 0.5, 0.5, 1.0]);
    let swapped = changed(&held, &comp, Change::Swap(Reaction::Pulse));
    let now = live::live(&swapped.graph, SUBJECT, SPEED).unwrap();
    assert_eq!((now.base, now.amount), (Some(0.0), Some(100.0)));
}

#[test]
fn the_keys_the_layer_had_keep_their_place_and_come_back() {
    let mut comp = scene();
    let key = |time: i64, value| Keyframe {
        time: Rational::new(time, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut own = Property::zero();
    own.animation = Animation::Keyframed(vec![key(0, 0.0), key(2, 1.0), key(10, 9.0)]);
    let layer = footage(&mut comp, Some(own.clone()));
    let gate = changed(&layer, &comp, Change::React(Reaction::Gate, Hearing::Comp));
    let both = baked(&gate, &comp, &layer);
    at(&both, &[1.0, 1.5, 2.0, 2.5], &[0.5, 1.0, 1.25, 2.25]);
    let again = changed(&both, &comp, Change::React(Reaction::Step, Hearing::Comp));
    assert_eq!(again.was, Some(own));
}

#[test]
fn a_second_half_goes_on_from_the_frame_it_showed() {
    let mut comp = scene();
    let layer = footage(&mut comp, None);
    let gate = changed(&layer, &comp, Change::React(Reaction::Gate, Hearing::Comp));
    let mut half = baked(&gate, &comp, &layer);
    half.in_point = CompTime(Rational::new(4, 1).unwrap());
    let showed = half.source_time_at(4.0);
    let gate = changed(&half, &comp, Change::Again);
    let next = baked(&gate, &comp, &half);
    at(&next, &[4.0, 4.5], &[showed, showed + 1.0]);
}

#[test]
fn a_rows_own_keys_stay_and_the_sound_adds_to_them() {
    let mut comp = scene();
    let mut blur = crate::fx::builtins::instantiate("blur").unwrap();
    let key = |time: i64, value| Keyframe {
        time: Rational::new(time, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    for row in blur.params.iter_mut().filter(|p| p.id == "radius") {
        let mut keyed = Property::zero();
        keyed.animation = Animation::Keyframed(vec![key(0, 0.0), key(10, 100.0)]);
        row.value = EffectValue::Float(keyed);
    }
    let gate = Ask {
        amount: Some(8.0),
        ..ask(Reaction::Gate, Hearing::Comp)
    };
    let none = LayerGraph::default();
    let graph = super::super::react(&comp, &none, &blur, &["radius"], gate).unwrap();
    let mut layer = footage(&mut comp, None);
    layer.effects = vec![blur.clone()];
    comp.layers = vec![layer.clone()];
    let mut document = Document::new();
    let id = comp.id;
    document.items.push(ProjectItem::Composition(comp.into()));
    let context = Arc::new(ExpressionContext {
        document: Arc::new(document),
        comp: Some(id),
        layer: Some(layer.id),
        comp_time: 0.0,
        current_depth: 0,
        inputs: None,
    });
    for (t, want) in [(0.5, 5.0), (1.2, 20.0), (1.7, 17.0), (9.0, 90.0)] {
        let got = driven_param(
            &graph,
            blur.id,
            "radius",
            (t, t),
            context.clone(),
            Some(&Hits),
        );
        assert!((got.unwrap() - want).abs() < 1e-3, "{t}: {got:?}");
    }
}

#[test]
fn a_clips_reaction_survives_cuts_and_gives_the_clip_back() {
    use super::clip::{as_layer, put, undo};
    use crate::sequence::{Clip, ClipSource};
    let mut comp = scene();
    let r = |n: i64| Rational::new(n, 1).unwrap();
    let source = ClipSource::Footage(Uuid::now_v7());
    let plain = Clip::new(source, r(10), r(14), r(1), r(4));
    let mut row = bare_layer(LayerKind::Sequence {
        clips: vec![plain.clone()].into(),
    });
    row.out_point = CompTime(comp.duration.0);
    comp.layers.push(row.clone());
    let again = |clip: &Clip, change: Change<'_>| {
        let layer = as_layer(&row, clip).unwrap();
        let recipe = changed(&layer, &comp, change);
        let mut made = clip.clone();
        put(&mut made, baked(&recipe, &comp, &layer).retime.unwrap()).unwrap();
        made
    };
    let made = again(&plain, Change::React(Reaction::Gate, Hearing::Comp));
    assert!((made.source_time(1.0) - 10.0).abs() < 0.03);
    assert!(made.source_time(4.9) > plain.source_time(4.9) + 0.1);
    let back = undo(&made).unwrap();
    assert_eq!(
        (back.retime.as_ref(), back.source_in),
        (None, plain.source_in)
    );
    assert_eq!(back.source_out, plain.source_out);

    let (left, right) = made.cut(r(3)).unwrap();
    for (half, at) in [(&left, 2.0), (&right, 3.5), (&right, 4.5)] {
        let same = again(half, Change::Again);
        let (got, want) = (same.source_time(at), made.source_time(at));
        assert!((got - want).abs() < 0.03, "{at}: {got} for {want}");
    }
    let half = undo(&right).unwrap();
    assert_eq!((half.retime.as_ref(), half.source_in), (None, r(12)));
}

#[test]
fn a_stretched_clip_gives_back_the_stretched_clip() {
    use super::clip::{as_layer, put, undo};
    use crate::sequence::{Clip, ClipSource};
    let mut comp = scene();
    let r = |n: i64| Rational::new(n, 1).unwrap();
    let source = ClipSource::Footage(Uuid::now_v7());
    let plain = Clip::new(source, r(10), r(14), r(1), r(4));
    let row = bare_layer(LayerKind::Sequence {
        clips: vec![plain.clone()].into(),
    });
    comp.layers.push(row.clone());
    let layer = as_layer(&row, &plain).unwrap();
    let gate = Change::React(Reaction::Gate, Hearing::Comp);
    let recipe = changed(&layer, &comp, gate);
    let mut made = plain.clone();
    put(&mut made, baked(&recipe, &comp, &layer).retime.unwrap()).unwrap();
    let (_, right) = made.cut(r(3)).unwrap();
    for (clip, bare) in [(made, plain.clone()), (right, plain.cut(r(3)).unwrap().1)] {
        let to = clip.place_start.checked_add(r(8)).unwrap();
        let back = undo(&clip.stretched(clip.place_start, to).unwrap()).unwrap();
        let want = bare.stretched(bare.place_start, to).unwrap();
        for t in [0.0, 3.0, 7.5] {
            let (got, want) = (back.source_time(t), want.source_time(t));
            assert!((got - want).abs() < 1e-6, "{t}: {got} for {want}");
        }
    }
}

#[test]
fn a_copied_retime_reaction_hears_the_copy() {
    let mut comp = scene();
    let sound = footage(&mut comp, None);
    let layer = footage(&mut comp, None);
    let hears = Change::React(Reaction::Gate, Hearing::Layer(sound.id));
    let made = baked(&changed(&layer, &comp, hears), &comp, &layer);
    let copies = crate::edits::identity::layers(&[&sound, &made]);
    let heard = |layer: &Layer| {
        let nodes = Recipe::of(layer).unwrap().graph.nodes;
        nodes.iter().find_map(|n| n.layer_ref("audio"))
    };
    assert_eq!(heard(&made), Some(sound.id));
    assert_eq!(heard(&copies[1]), Some(copies[0].id));
}
