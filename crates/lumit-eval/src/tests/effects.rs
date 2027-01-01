use super::*;

#[test]
fn effect_stacks_feed_the_key_only_while_live() {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::model::{EffectInstance, EffectKey, EffectNamespace, EffectParam, EffectValue};
    let doc = Document::new();
    let plain = comp_with(vec![text_layer("fx", 0.0, 10.0, 0.0)]);
    let base = key(&doc, &plain, 1.0);

    let glow = |radius: lumit_core::anim::Property| EffectInstance {
        id: Uuid::now_v7(),
        effect: EffectKey {
            namespace: EffectNamespace::Builtin,
            match_name: "glow".into(),
            version: 1,
            extra: serde_json::Map::new(),
        },
        roto: None,
        enabled: true,
        params: vec![EffectParam::new("radius", EffectValue::Float(radius))],
        sample_temporally: true,
        custom_name: None,
        linked_pairs: Vec::new(),
        plugin_state: None,
        extra: serde_json::Map::new(),
    };
    let mut with_fx = plain.clone();
    with_fx.layers[0]
        .effects
        .push(glow(lumit_core::anim::Property::fixed(24.0)));
    let fx_key = key(&doc, &with_fx, 1.0);
    assert_ne!(base, fx_key);

    let mut animated = plain.clone();
    let keys = vec![
        Keyframe {
            time: Rational::new(0, 1).unwrap(),
            value: 24.0,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        },
        Keyframe {
            time: Rational::new(2, 1).unwrap(),
            value: 24.0,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        },
        Keyframe {
            time: Rational::new(4, 1).unwrap(),
            value: 80.0,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        },
    ];
    animated.layers[0]
        .effects
        .push(glow(lumit_core::anim::Property {
            animation: Animation::Keyframed(keys),
            extra: serde_json::Map::new(),
        }));
    assert_eq!(key(&doc, &animated, 1.0), fx_key);
    assert_ne!(key(&doc, &animated, 3.0), fx_key);

    let mut bypassed = with_fx.clone();
    bypassed.layers[0].effects[0].enabled = false;
    assert_eq!(base, key(&doc, &bypassed, 1.0));
    let mut fx_off = with_fx.clone();
    fx_off.layers[0].switches.fx = false;
    assert_eq!(base, key(&doc, &fx_off, 1.0));
    let mut v2 = with_fx.clone();
    v2.layers[0].effects[0].effect.version = 2;
    assert_ne!(fx_key, key(&doc, &v2, 1.0));

    let mut opt_out = with_fx.clone();
    opt_out.layers[0].effects[0].sample_temporally = false;
    assert_ne!(fx_key, key(&doc, &opt_out, 1.0));
}

#[test]
fn a_matte_keys_on_its_sources_layer_styles() {
    use lumit_core::model::{LayerInputSource, MatteChannel, MatteRef};
    let doc = Document::new();
    let mut source = text_layer("m", 0.0, 10.0, 0.0);
    source.switches.visible = false;
    let source_id = source.id;
    let mut consumer = text_layer("c", 0.0, 10.0, 0.0);
    consumer.matte = Some(MatteRef {
        layer: source_id,
        channel: MatteChannel::Luma,
        inverted: false,
        source: LayerInputSource::EffectsAndMasks,
    });
    let comp = comp_with(vec![consumer, source]);
    let base = key(&doc, &comp, 1.0);
    let stroke = |size: f64| {
        let mut s = lumit_core::fx::builtins::instantiate("style_stroke").expect("stroke");
        for p in &mut s.params {
            if p.id == "size" {
                p.value =
                    lumit_core::model::EffectValue::Float(lumit_core::anim::Property::fixed(size));
            }
        }
        s
    };
    let mut styled = comp.clone();
    styled.layers[1].styles = vec![stroke(4.0)];
    let styled_key = key(&doc, &styled, 1.0);
    assert_ne!(base, styled_key, "a style on the matte layer is content");
    let mut wider = comp.clone();
    wider.layers[1].styles = vec![stroke(40.0)];
    assert_ne!(styled_key, key(&doc, &wider, 1.0), "and so is its size");
    let mut off = styled.clone();
    off.layers[1].styles[0].enabled = false;
    assert_eq!(
        base,
        key(&doc, &off, 1.0),
        "a style turned off feeds nothing"
    );
}

#[test]
fn effects_and_masks_matte_keys_on_the_source_stack() {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::model::{EffectValue, LayerInputSource, MatteChannel, MatteRef};
    use lumit_core::time::Rational;
    let doc = Document::new();
    let mut source = text_layer("m", 0.0, 10.0, 0.0);
    source.switches.visible = false;
    let source_id = source.id;
    let mut consumer = text_layer("c", 0.0, 10.0, 0.0);
    consumer.matte = Some(MatteRef {
        layer: source_id,
        channel: MatteChannel::Alpha,
        inverted: false,
        source: LayerInputSource::None,
    });
    let comp = comp_with(vec![consumer, source]);
    let base = key(&doc, &comp, 1.0);

    let glow = |radius: lumit_core::anim::Property| {
        let mut g = lumit_core::fx::builtins::instantiate("glow").unwrap();
        for p in &mut g.params {
            if p.id == "radius" {
                p.value = EffectValue::Float(radius.clone());
            }
        }
        g
    };

    let mut src_fx = comp.clone();
    src_fx.layers[1]
        .effects
        .push(glow(lumit_core::anim::Property::fixed(24.0)));
    assert_eq!(
        base,
        key(&doc, &src_fx, 1.0),
        "a None/Masks matte ignores the source's effect stack"
    );

    let mut masks = comp.clone();
    masks.layers[0].matte.as_mut().unwrap().source = LayerInputSource::Masks;
    assert_ne!(
        base,
        key(&doc, &masks, 1.0),
        "Masks differs from None (masks now gate the matte)"
    );
    let mut flag_only = comp.clone();
    flag_only.layers[0].matte.as_mut().unwrap().source = LayerInputSource::EffectsAndMasks;
    assert_ne!(
        base,
        key(&doc, &flag_only, 1.0),
        "Effects and masks differs from None even with no source stack"
    );
    assert_ne!(key(&doc, &masks, 1.0), key(&doc, &flag_only, 1.0));

    let mut after = src_fx.clone();
    after.layers[0].matte.as_mut().unwrap().source = LayerInputSource::EffectsAndMasks;
    let after_key = key(&doc, &after, 1.0);
    assert_ne!(base, after_key);
    assert_ne!(key(&doc, &flag_only, 1.0), after_key);

    let mut animated = comp.clone();
    animated.layers[0].matte.as_mut().unwrap().source = LayerInputSource::EffectsAndMasks;
    animated.layers[1]
        .effects
        .push(glow(lumit_core::anim::Property {
            animation: Animation::Keyframed(vec![
                Keyframe {
                    time: Rational::new(0, 1).unwrap(),
                    value: 24.0,
                    interp_in: SideInterp::Linear,
                    interp_out: SideInterp::Linear,
                },
                Keyframe {
                    time: Rational::new(4, 1).unwrap(),
                    value: 80.0,
                    interp_in: SideInterp::Linear,
                    interp_out: SideInterp::Linear,
                },
            ]),
            extra: serde_json::Map::new(),
        }));
    assert_ne!(key(&doc, &animated, 1.0), key(&doc, &animated, 3.0));

    let mut middle = text_layer("middle", 0.0, 10.0, 0.0);
    middle.switches.visible = false;
    middle.matte = animated.layers[0].matte;
    animated.layers[0].matte.as_mut().unwrap().layer = middle.id;
    animated.layers.push(middle);
    assert_ne!(key(&doc, &animated, 1.0), key(&doc, &animated, 3.0));

    let mut bypassed = after.clone();
    bypassed.layers[1].effects[0].enabled = false;
    assert_eq!(
        key(&doc, &flag_only, 1.0),
        key(&doc, &bypassed, 1.0),
        "a bypassed source stack contributes nothing, like the flag alone"
    );
}

#[test]
fn effects_and_masks_depth_input_keys_on_the_source_stack() {
    use lumit_core::model::{EffectParam, EffectValue, LayerInputSource};
    let doc = Document::new();
    let mut depth = text_layer("d", 0.0, 10.0, 0.0);
    depth.switches.visible = false;
    let depth_id = depth.id;
    let mut consumer = text_layer("c", 0.0, 10.0, 0.0);
    let mut dof = lumit_core::fx::builtins::instantiate("dof").unwrap();
    for p in &mut dof.params {
        if p.id == "depth" {
            p.value = EffectValue::Layer(Some(depth_id));
        }
    }
    consumer.effects.push(dof);
    let comp = comp_with(vec![consumer, depth]);
    let with_source = |comp: &Composition, mode: LayerInputSource| {
        let mut c = comp.clone();
        let params = &mut c.layers[0].effects[0].params;
        params.retain(|p| p.id != "depth_source");
        params.push(EffectParam::new(
            "depth_source",
            EffectValue::Choice(mode.to_choice()),
        ));
        c
    };
    let blur = || lumit_core::fx::builtins::instantiate("blur").unwrap();

    let none_comp = with_source(&comp, LayerInputSource::None);
    let base = key(&doc, &none_comp, 1.0);
    let mut none_blur = none_comp.clone();
    none_blur.layers[1].effects.push(blur());
    assert_eq!(
        base,
        key(&doc, &none_blur, 1.0),
        "a None depth input ignores the depth layer's stack"
    );

    let after = {
        let mut c = with_source(&comp, LayerInputSource::EffectsAndMasks);
        c.layers[1].effects.push(blur());
        c
    };
    assert_ne!(base, key(&doc, &after, 1.0));
    let mut styled = after.clone();
    styled.layers[1]
        .styles
        .push(lumit_core::fx::builtins::instantiate("style_stroke").unwrap());
    assert_ne!(
        key(&doc, &after, 1.0),
        key(&doc, &styled, 1.0),
        "and so are its layer styles"
    );

    let masks = with_source(&comp, LayerInputSource::Masks);
    let flag_only = with_source(&comp, LayerInputSource::EffectsAndMasks);
    assert_ne!(base, key(&doc, &masks, 1.0));
    assert_ne!(base, key(&doc, &flag_only, 1.0));
    assert_ne!(key(&doc, &masks, 1.0), key(&doc, &flag_only, 1.0));
    assert_ne!(key(&doc, &flag_only, 1.0), key(&doc, &after, 1.0));

    let legacy_bool = |comp: &Composition| {
        let mut c = comp.clone();
        c.layers[0].effects[0].params.push(EffectParam::new(
            "depth_after_effects",
            EffectValue::Bool(true),
        ));
        c
    };
    let mut legacy_src = comp.clone();
    legacy_src.layers[1].effects.push(blur());
    let legacy = legacy_bool(&legacy_src);
    let legacy_no_stack = legacy_bool(&comp);
    assert_ne!(
        key(&doc, &legacy, 1.0),
        key(&doc, &legacy_no_stack, 1.0),
        "the legacy after-effects bool still folds the depth layer's stack"
    );
}

#[test]
fn a_borrowed_layer_keys_whether_it_is_there_to_draw() {
    use lumit_core::model::EffectValue;
    let doc = Document::new();
    let mut depth = text_layer("d", 0.0, 10.0, 0.0);
    depth.id = Uuid::from_u128(1);
    let mut consumer = text_layer("c", 0.0, 10.0, 0.0);
    consumer.id = Uuid::from_u128(2);
    let mut dof = lumit_core::fx::builtins::instantiate("dof").unwrap();
    let row = dof.params.iter().position(|p| p.id == "depth").unwrap();
    dof.params[row].value = EffectValue::Layer(Some(depth.id));
    consumer.effects.push(dof);
    let mut whole = comp_with(vec![consumer, depth]);
    whole.id = Uuid::from_u128(3);
    let before_this_was_keyed = 117_218_123_261_458_211_550_684_233_850_424_561_040;
    assert_ne!(key(&doc, &whole, 3.0).0, before_this_was_keyed);

    let mut trimmed = whole.clone();
    trimmed.layers[1].out_point = secs(2.0);
    assert_eq!(key(&doc, &whole, 1.0), key(&doc, &trimmed, 1.0));
    assert_ne!(key(&doc, &whole, 3.0), key(&doc, &trimmed, 3.0));

    let mut gone = whole.clone();
    gone.layers.pop();
    let mut unset = gone.clone();
    unset.layers[0].effects[0].params[row].value = EffectValue::Layer(None);
    assert_ne!(key(&doc, &gone, 1.0), key(&doc, &unset, 1.0));
}

#[test]
fn clone_to_points_keys_the_other_moments_it_shows() {
    use lumit_core::model::EffectValue;
    let doc = Document::new();
    let stops =
        |middle: f64| EffectValue::Float(linear_retime(&[(0.0, 0.0), (1.0, middle), (2.0, -6.0)]));
    let set = |e: &mut lumit_core::model::EffectInstance, id: &str, value: EffectValue| {
        for p in &mut e.params {
            if p.id == id {
                p.value = value.clone();
            }
        }
    };
    let mut cloned = text_layer("c", 0.0, 10.0, 0.0);
    cloned.switches.visible = false;
    let mut darken = lumit_core::fx::builtins::instantiate("exposure").unwrap();
    set(&mut darken, "stops", stops(-1.0));
    cloned.effects.push(darken);
    let mut host = text_layer("h", 0.0, 10.0, 0.0);
    let mut clone = lumit_core::fx::builtins::instantiate("clone_to_points").unwrap();
    set(
        &mut clone,
        "clone_layer",
        EffectValue::Layer(Some(cloned.id)),
    );
    set(
        &mut clone,
        "time_step",
        EffectValue::Float(lumit_core::anim::Property::fixed(0.2)),
    );
    host.effects.push(clone);
    let off = comp_with(vec![host, cloned]);
    let with = |comp: &Composition, time_offset: u32, middle: f64| {
        let mut c = comp.clone();
        set(
            &mut c.layers[0].effects[0],
            "time_offset",
            EffectValue::Choice(time_offset),
        );
        set(&mut c.layers[1].effects[0], "stops", stops(middle));
        c
    };

    assert_eq!(
        key(&doc, &with(&off, 0, -1.0), 2.5),
        key(&doc, &with(&off, 0, -3.0), 2.5),
        "with no time offset the edit moves nothing this frame shows"
    );
    assert_ne!(
        key(&doc, &with(&off, 1, -1.0), 2.5),
        key(&doc, &with(&off, 1, -3.0), 2.5),
        "a stamp shows the moment the edit moved, so the frame is renamed"
    );

    let mut indexed = off.clone();
    indexed.layers[1]
        .graph
        .nodes
        .push(lumit_core::fx::builtins::instantiate("clone_index").unwrap());
    assert_ne!(
        key(&doc, &off, 2.5),
        key(&doc, &indexed, 2.5),
        "an unwired Clone index still renders the copies one per clone"
    );
}

#[test]
fn a_clone_index_is_reached_through_a_clip() {
    use lumit_core::fx::drivers::clone_index::reaches;
    use lumit_core::sequence::{Clip, ClipSource};
    let r = |n| Rational::new(n, 1).unwrap();
    let mut numbered = text_layer("n", 0.0, 10.0, 0.0);
    let index = lumit_core::fx::builtins::instantiate("clone_index").unwrap();
    numbered.graph.nodes.push(index);
    let inner = comp_with(vec![numbered]);
    let mut row = text_layer("", 0.0, 10.0, 0.0);
    row.kind = LayerKind::Sequence {
        clips: vec![Clip::new(
            ClipSource::Comp(inner.id),
            r(0),
            r(2),
            r(0),
            r(2),
        )]
        .into(),
    };
    let mut doc = Document::new();
    assert!(!reaches(&doc, &row));
    doc.items.push(ProjectItem::Composition(Arc::new(inner)));
    assert!(reaches(&doc, &row));
}

#[test]
fn trail_keys_the_earlier_moments_it_reads_its_stream_at() {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
    use lumit_core::model::EffectValue;
    let doc = Document::new();
    let fixed = |v: f64| EffectValue::Float(lumit_core::anim::Property::fixed(v));
    let slide =
        |middle: f64| EffectValue::Float(linear_retime(&[(0.0, 0.0), (1.0, middle), (2.0, 100.0)]));
    let set = |e: &mut lumit_core::model::EffectInstance, id: &str, value: EffectValue| {
        for p in &mut e.params {
            if p.id == id {
                p.value = value.clone();
            }
        }
    };
    let into_points = |to: Uuid| InputRef::Param {
        node: NodeRef::Effect(to),
        port: "points".into(),
    };
    let grid = || {
        let mut g = lumit_core::fx::builtins::instantiate("grid").unwrap();
        set(&mut g, "position_x", slide(50.0));
        g
    };
    let trail = |samples: f64| {
        let mut t = lumit_core::fx::builtins::instantiate("trail").unwrap();
        set(&mut t, "back_samples", fixed(samples));
        set(&mut t, "back_step", fixed(0.2));
        t
    };

    let same_stack = |samples: f64, middle: f64| {
        let mut l = text_layer("t", 0.0, 10.0, 0.0);
        let (mut g, t) = (grid(), trail(samples));
        set(&mut g, "position_x", slide(middle));
        l.graph = LayerGraph {
            edges: vec![Edge {
                from: OutputRef::EffectData {
                    effect: g.id,
                    port: "points".into(),
                },
                to: into_points(t.id),
            }],
            ..LayerGraph::default()
        };
        l.effects = vec![g, t];
        l
    };
    let base = comp_with(vec![same_stack(8.0, 50.0)]);
    let with = |samples: f64, middle: f64| {
        let mut c = base.clone();
        set(&mut c.layers[0].effects[0], "position_x", slide(middle));
        set(&mut c.layers[0].effects[1], "back_samples", fixed(samples));
        c
    };
    assert_eq!(
        key(&doc, &with(1.0, 50.0), 2.5),
        key(&doc, &with(1.0, 20.0), 2.5),
        "with no tail the edit moves nothing this frame shows"
    );
    assert_ne!(
        key(&doc, &with(8.0, 50.0), 2.5),
        key(&doc, &with(8.0, 20.0), 2.5),
        "a tail sample reads the moment the edit moved"
    );

    let mut far = text_layer("far", 0.0, 10.0, 0.0);
    far.switches.visible = false;
    far.effects = vec![grid()];
    let mut near = text_layer("near", 0.0, 10.0, 0.0);
    let t = trail(8.0);
    let mut tap = lumit_core::fx::builtins::instantiate("layer_points").unwrap();
    set(&mut tap, "source", EffectValue::Layer(Some(far.id)));
    near.graph = LayerGraph {
        edges: vec![Edge {
            from: OutputRef::Driver {
                node: tap.id,
                port: "points".into(),
            },
            to: into_points(t.id),
        }],
        nodes: vec![tap],
        ..LayerGraph::default()
    };
    near.effects = vec![t];
    let tapped = comp_with(vec![near, far]);
    let mut edited = tapped.clone();
    set(&mut edited.layers[1].effects[0], "position_x", slide(20.0));
    assert_ne!(
        key(&doc, &tapped, 2.5),
        key(&doc, &edited, 2.5),
        "a tail read through a tap keys the far layer's earlier moments"
    );

    let mut late = tapped.clone();
    late.layers[1].start_offset = secs(1.0);
    let mut edited = late.clone();
    set(&mut edited.layers[1].effects[0], "position_x", slide(20.0));
    assert_ne!(
        key(&doc, &late, 3.5),
        key(&doc, &edited, 3.5),
        "a layer that starts later is keyed at its own time"
    );

    let mut slow = tapped;
    slow.groups.push(lumit_core::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Slowed".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(linear_retime(&[(0.0, 0.0), (10.0, 5.0)])),
        members: vec![slow.layers[0].id],
        effects: Vec::new(),
    });
    let clone = lumit_core::fx::builtins::instantiate("clone_to_points").unwrap();
    slow.layers[0].graph.edges[0].to = into_points(clone.id);
    slow.layers[0].effects = vec![clone];
    let mut edited = slow.clone();
    set(&mut edited.layers[1].effects[0], "position_x", slide(20.0));
    assert_ne!(
        key(&doc, &slow, 2.5),
        key(&doc, &edited, 2.5),
        "a reader in a slowed group reads the other layer earlier"
    );
}

#[test]
fn particulate_keys_earlier_emission_and_camera_motion() {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
    use lumit_core::model::EffectValue;
    let doc = Document::new();
    let rate =
        |middle: f64| EffectValue::Float(linear_retime(&[(0.0, 10.0), (1.0, middle), (2.0, 50.0)]));
    let set = |e: &mut lumit_core::model::EffectInstance, id: &str, value: EffectValue| {
        e.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
    };
    let set_rate = |e: &mut _, middle| set(e, "physical_rate", rate(middle));
    let particulate = || {
        let mut p = lumit_core::fx::builtins::instantiate("particulate").unwrap();
        set_rate(&mut p, 30.0);
        p
    };

    let mut own = text_layer("p", 0.0, 10.0, 0.0);
    own.effects = vec![particulate()];
    let own = comp_with(vec![own]);
    let mut edited = own.clone();
    set_rate(&mut edited.layers[0].effects[0], 90.0);
    assert_ne!(
        key(&doc, &own, 2.5),
        key(&doc, &edited, 2.5),
        "an earlier rate changes which particles this frame holds"
    );

    let mut far = text_layer("far", 0.0, 10.0, 0.0);
    far.switches.visible = false;
    far.effects = vec![particulate()];
    let mut near = text_layer("near", 0.0, 10.0, 0.0);
    let clone = lumit_core::fx::builtins::instantiate("clone_to_points").unwrap();
    let mut tap = lumit_core::fx::builtins::instantiate("layer_points").unwrap();
    set(&mut tap, "source", EffectValue::Layer(Some(far.id)));
    near.graph = LayerGraph {
        edges: vec![Edge {
            from: OutputRef::Driver {
                node: tap.id,
                port: "points".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(clone.id),
                port: "points".into(),
            },
        }],
        nodes: vec![tap],
        ..LayerGraph::default()
    };
    near.effects = vec![clone];
    let tapped = comp_with(vec![near, far]);
    let mut edited = tapped.clone();
    set_rate(&mut edited.layers[1].effects[0], 90.0);
    assert_ne!(
        key(&doc, &tapped, 2.5),
        key(&doc, &edited, 2.5),
        "a tap keys the far layer's whole emission history"
    );

    let mut trail = text_layer("trail", 0.0, 10.0, 0.0);
    trail.switches.three_d = true;
    let mut p = particulate();
    set(
        &mut p,
        "persistence",
        EffectValue::Float(Property::fixed(80.0)),
    );
    trail.effects = vec![p];
    let mut camera = text_layer("camera", 0.0, 10.0, 0.0);
    camera.kind = LayerKind::Camera {
        zoom: Property::fixed(1000.0),
        solve_link: None,
        correction_base: None,
        options: Box::new(lumit_core::camera_options::CameraOptions::fresh(
            1000.0,
            (0.0, 0.0, 0.0),
        )),
    };
    camera.transform.position_x = linear_retime(&[(0.0, 0.0), (1.0, 100.0), (2.0, 0.0)]);
    let trailed = comp_with(vec![trail, camera]);
    let mut edited = trailed.clone();
    edited.layers[1].transform.position_x = linear_retime(&[(0.0, 0.0), (1.0, 300.0), (2.0, 0.0)]);
    assert_ne!(
        key(&doc, &trailed, 2.5),
        key(&doc, &edited, 2.5),
        "an earlier camera key changes a 3D trail"
    );
}

#[test]
fn seeded_effects_key_the_local_time() {
    let mut doc = Document::new();
    let def_id = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def_id,
        name: "s".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    }));
    let with_fx = |name: &str| {
        let mut l = text_layer("x", 0.0, 10.0, 0.0);
        l.kind = LayerKind::Solid { def: def_id };
        l.effects
            .push(lumit_core::fx::builtins::instantiate(name).unwrap());
        comp_with(vec![l])
    };

    let shaken = with_fx("shake");
    assert_ne!(key(&doc, &shaken, 1.0), key(&doc, &shaken, 2.0));

    let glitched = with_fx("block_glitch");
    assert_ne!(key(&doc, &glitched, 1.0), key(&doc, &glitched, 2.0));

    let blurred = with_fx("blur");
    assert_eq!(key(&doc, &blurred, 1.0), key(&doc, &blurred, 2.0));

    let still = with_fx("scanlines");
    assert_eq!(key(&doc, &still, 1.0), key(&doc, &still, 2.0));
    let mut rolling = still.clone();
    let mut rows = rolling.layers[0].effects[0].params.iter_mut();
    rows.find(|p| p.id == "scanline_roll").unwrap().value =
        lumit_core::model::EffectValue::Float(lumit_core::anim::Property::fixed(4.0));
    assert_ne!(key(&doc, &rolling, 1.0), key(&doc, &rolling, 2.0));

    let mut reseeded = shaken.clone();
    for p in &mut reseeded.layers[0].effects[0].params {
        if p.id == "seed" {
            use lumit_core::model::EffectValue;
            let old = match p.value {
                EffectValue::Seed(s) => s,
                _ => 0,
            };
            p.value = EffectValue::Seed(old.wrapping_add(1));
        }
    }
    assert_ne!(key(&doc, &shaken, 1.0), key(&doc, &reseeded, 1.0));
}

#[test]
fn a_keyed_rate_names_a_frame_by_how_far_it_has_run() {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp::Linear};
    use lumit_core::model::EffectValue;
    let mut doc = Document::new();
    let mut comp = comp_with(vec![text_layer("x", 0.0, 10.0, 0.0)]);
    doc.items
        .push(ProjectItem::Composition(comp.clone().into()));
    let context = Arc::new(ExpressionContext {
        document: Arc::new(doc.clone()),
        comp: Some(comp.id),
        layer: Some(comp.layers[0].id),
        comp_time: 3.0,
        current_depth: 0,
        inputs: None,
    });
    let mut found = 0;
    for schema in lumit_core::fx::catalogue::BUILTINS {
        let name = schema.match_name;
        let def = lumit_core::fx::builtins::def(name).unwrap();
        let fresh = lumit_core::fx::builtins::instantiate(name).unwrap();
        for (at, row) in fresh.params.iter().enumerate() {
            let EffectValue::Float(now) = &row.value else {
                continue;
            };
            let last = now.value_at(0.0) + 1.0;
            let mut seen = |first: f64| {
                let keys = [(0, first), (1, last), (2, last)].map(|(time, value)| Keyframe {
                    time: Rational::new(time, 1).unwrap(),
                    value,
                    interp_in: Linear,
                    interp_out: Linear,
                });
                let mut inst = fresh.clone();
                inst.params[at].value = EffectValue::Float(Property {
                    animation: Animation::Keyframed(keys.to_vec()),
                    extra: serde_json::Map::new(),
                });
                let mut drawn = Vec::new();
                let cx = lumit_core::fx::registry::ResolveCx {
                    inst: &inst,
                    lt: 3.0,
                    diag_px: 100.0,
                    px_scale: 1.0,
                    markers: &lumit_core::fx::markers::MarkerContext::NONE,
                    context: context.clone(),
                };
                def.resolve_derived(&cx, &mut |id, value| {
                    drawn.push(format!("{id:?} {value:?}"))
                });
                comp.layers[0].effects = vec![inst];
                (drawn, key(&doc, &comp, 3.0))
            };
            let (one, other) = (seen(last + 1.0), seen(last + 2.5));
            if one.0 != other.0 {
                found += 1;
                assert_ne!(one.1, other.1, "{name} {}", row.id);
            }
        }
    }
    assert!(found > 20, "{found}");
}

#[test]
fn marker_driven_flash_keys_the_window_it_reads() {
    use lumit_core::markers::Marker;
    use lumit_core::model::{EffectValue, ProjectItem, SolidDef};
    let mut doc = Document::new();
    let def_id = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def_id,
        name: "s".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    }));
    let beat = |s: i64| Marker::beat(Uuid::now_v7(), Rational::new(s, 1).unwrap(), 0.9);
    let flashed = |mode: u32| {
        let mut l = text_layer("x", 0.0, 10.0, 0.0);
        l.kind = LayerKind::Solid { def: def_id };
        let mut fx = lumit_core::fx::builtins::instantiate("flash").unwrap();
        for p in &mut fx.params {
            if p.id == "mode" {
                p.value = EffectValue::Choice(mode);
            }
        }
        l.effects.push(fx);
        let mut c = comp_with(vec![l]);
        c.markers = vec![beat(1), beat(2)];
        c
    };

    let comp = flashed(1);
    assert_ne!(key(&doc, &comp, 1.0), key(&doc, &comp, 1.5));

    let mut far = comp.clone();
    far.markers.push(beat(9));
    assert_eq!(key(&doc, &comp, 1.2), key(&doc, &far, 1.2));
    let mut near = comp.clone();
    near.markers.push(Marker::beat(
        Uuid::now_v7(),
        Rational::new(11, 10).unwrap(),
        0.9,
    ));
    assert_ne!(key(&doc, &comp, 1.2), key(&doc, &near, 1.2));

    let manual = flashed(0);
    assert_eq!(key(&doc, &manual, 1.0), key(&doc, &manual, 2.0));
}

#[test]
fn switching_a_plugin_off_or_updating_it_renames_the_frames_it_draws() {
    use lumit_core::fx::registry::EffectDef;
    use lumit_core::fx::schema::{EffectSchema, EffectTraits};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    static OFF: AtomicBool = AtomicBool::new(false);
    static BUILD: AtomicU64 = AtomicU64::new(1);
    struct Plugin(&'static EffectSchema);
    impl EffectDef for Plugin {
        fn schema(&self) -> &'static EffectSchema {
            self.0
        }
        fn switched_off(&self) -> bool {
            OFF.load(Ordering::SeqCst)
        }
        fn build(&self) -> u64 {
            BUILD.load(Ordering::SeqCst)
        }
    }
    let blur = lumit_core::fx::builtins::schema("blur").unwrap();
    let schema = Box::leak(Box::new(EffectSchema {
        match_name: "ofx:test.switched",
        label: "Switched",
        version: 1,
        category: blur.category,
        traits: EffectTraits { ..blur.traits },
        params: &[],
        groups: &[],
        enabled_when: &[],
        matte: lumit_core::fx::schema::MatteRole::None,
    }));
    let def = Box::leak(Box::new(Plugin(schema)));
    assert!(lumit_core::fx::catalogue::BUILTIN_DEFS.register(def));
    let doc = Document::new();
    let mut comp = comp_with(vec![text_layer("fx", 0.0, 10.0, 0.0)]);
    let plugin = lumit_core::fx::builtins::instantiate("ofx:test.switched").unwrap();
    comp.layers[0].effects.push(plugin);
    let on = key(&doc, &comp, 1.0);
    OFF.store(true, Ordering::SeqCst);
    let off = key(&doc, &comp, 1.0);
    OFF.store(false, Ordering::SeqCst);
    assert_ne!(on, off);
    assert_eq!(on, key(&doc, &comp, 1.0));
    BUILD.store(2, Ordering::SeqCst);
    assert_ne!(on, key(&doc, &comp, 1.0));
}

#[test]
fn a_read_layer_is_named_with_its_hidden_parent() {
    let doc = Document::new();
    let mut parent = text_layer("p", 0.0, 10.0, 0.0);
    let mut map = text_layer("m", 0.0, 10.0, 0.0);
    (parent.switches.visible, map.switches.visible) = (false, false);
    map.parent = Some(parent.id);
    let mut reader = text_layer("r", 0.0, 10.0, 0.0);
    let mut fx = lumit_core::fx::builtins::instantiate("displacement_map").unwrap();
    let mut rows = 0;
    for p in &mut fx.params {
        if let lumit_core::model::EffectValue::Layer(id) = &mut p.value {
            *id = Some(map.id);
            rows += 1;
        }
    }
    assert!(rows > 0);
    reader.effects.push(fx);
    let comp = comp_with(vec![reader, map, parent]);
    let mut moved = comp.clone();
    moved.layers[2].transform.position_x = lumit_core::anim::Property::fixed(40.0);
    assert_ne!(key(&doc, &comp, 1.0), key(&doc, &moved, 1.0));
}

fn keyed(keys: &[(i64, f64)]) -> lumit_core::anim::Property {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp::Linear};
    let keys = keys.iter().map(|&(at, value)| Keyframe {
        time: Rational::new(at, 24).unwrap(),
        value,
        interp_in: Linear,
        interp_out: Linear,
    });
    Property {
        animation: Animation::Keyframed(keys.collect()),
        extra: serde_json::Map::new(),
    }
}

#[test]
fn a_film_strip_is_named_by_where_it_sits() {
    use lumit_core::anim::Property;
    use lumit_core::model::EffectValue;
    let fresh = lumit_core::fx::builtins::instantiate("film_strip").unwrap();
    let shown = comp_with(vec![text_layer("x", 0.0, 10.0, 0.0)]);
    let named = |rows: &[(&str, Property)], from: i64| {
        let (mut comp, mut strip) = (shown.clone(), fresh.clone());
        for p in &mut strip.params {
            if let Some((_, value)) = rows.iter().find(|(id, _)| *id == p.id) {
                p.value = EffectValue::Float(value.clone());
            }
            if p.id == "shows" {
                p.value = EffectValue::Choice(1);
            }
        }
        comp.layers[0].effects = vec![strip];
        comp.layers[0].in_point = CompTime(Rational::new(from, 240).unwrap());
        let mut doc = Document::new();
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        key(&doc, &comp, 3.0)
    };
    let still = |v: f64| Property::fixed(v);
    assert_eq!(named(&[], 0), named(&[], 0));
    assert_ne!(named(&[], 0), named(&[], 11), "the in point");
    let speeds = |first: f64| keyed(&[(0, first), (24, 0.8), (48, 0.8)]);
    let ran = [0.8, 0.81].map(|first| named(&[("speed", speeds(first))], 0));
    assert_ne!(ran[0], ran[1], "an earlier Speed key");
    let places = |next: f64| keyed(&[(0, 1.0), (72, 1.0), (75, next)]);
    let blurred =
        [1.0, 1.1].map(|next| named(&[("position", places(next)), ("speed", still(0.0))], 0));
    assert_ne!(blurred[0], blurred[1], "the next Position key");
}

#[test]
fn a_film_on_a_path_is_named_by_the_whole_path() {
    let strip = lumit_core::fx::builtins::instantiate("film_strip").unwrap();
    let mut shown = comp_with(vec![text_layer("x", 0.0, 10.0, 0.0)]);
    shown.layers[0].switches.three_d = true;
    shown.layers[0].effects = vec![strip];
    let named = |follow: u32, bend: f64, roll: f64| {
        let mut comp = shown.clone();
        let layer = &mut comp.layers[0];
        let rows = layer.effects[0].params.iter_mut();
        for p in rows.filter(|p| p.id == "follow") {
            p.value = lumit_core::model::EffectValue::Choice(follow);
        }
        let tr = &mut layer.transform;
        tr.position_x = keyed(&[(0, 0.0), (96, 400.0), (144, 650.0), (192, 900.0)]);
        tr.position_y = keyed(&[(0, 0.0), (96, 0.0), (144, bend), (192, 0.0)]);
        tr.rotation_x = keyed(&[(0, 0.0), (96, 0.0), (144, roll), (192, 0.0)]);
        let mut doc = Document::new();
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        key(&doc, &comp, 1.0)
    };
    for (bend, roll) in [(80.0, 0.0), (0.0, 30.0)] {
        assert_eq!(named(0, bend, roll), named(0, 0.0, 0.0), "{bend} {roll}");
        assert_ne!(named(1, bend, roll), named(1, 0.0, 0.0), "{bend} {roll}");
    }
}

#[test]
fn a_film_strip_is_named_by_the_frames_its_cells_are_cleaned_with() {
    let fresh = |name| lumit_core::fx::builtins::instantiate(name).unwrap();
    let mut strip = fresh("film_strip");
    for p in strip.params.iter_mut().filter(|p| p.id == "shows") {
        p.value = lumit_core::model::EffectValue::Choice(1);
    }
    let mut over = text_layer("over", 0.0, 10.0, 0.0);
    over.kind = LayerKind::Adjustment;
    over.effects = vec![fresh("denoise"), strip];
    let mut shown = comp_with(vec![over, text_layer("x", 0.0, 10.0, 0.0)]);
    shown.frame_rate = FrameRate::new(24, 1).unwrap();
    let named = |moved: f64| {
        let mut comp = shown.clone();
        comp.layers[1].transform.position_x = keyed(&[(76, 0.0), (77, moved), (78, 0.0)]);
        let mut doc = Document::new();
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        key(&doc, &comp, 3.0)
    };
    assert_eq!(named(0.0), named(0.0));
    assert_ne!(named(0.0), named(40.0));
}
