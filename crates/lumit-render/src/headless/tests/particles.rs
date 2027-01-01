use super::*;

/// **A trail is drawn without a frame of history being kept**.
///
/// The strong claim, and the one the whole design rests on: the same frame,
/// rendered from a cold start, with no frame before it ever having been
/// rendered. A Trail that remembered anything would draw nothing here — and
/// would draw something different on the second pass, which the last
/// assertion catches too.
#[test]
fn a_trail_is_drawn_from_a_cold_start_and_needs_no_frame_before_it() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 16u32);
    let red = LinearColour([0.8, 0.1, 0.1, 1.0]);
    let blue = LinearColour([0.1, 0.2, 0.9, 1.0]);

    let build = |wired: bool| {
        use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
        let (mut doc, comp_id, _) = matrix_base(cw, ch, red);
        let (_, top) = matrix_top(&mut doc, comp_id, blue);
        let set = |inst: &mut lumit_core::model::EffectInstance, id: &str, v: f64| {
            for p in &mut inst.params {
                if p.id == id {
                    p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
                    return;
                }
            }
            panic!("no parameter {id}");
        };

        let mut producer = particle_field(cw, ch, 120.0, 2.0, 2000.0);
        set(&mut producer, "particle_speed", 20.0);
        set(&mut producer, "mix", 0.0);
        let producer_id = producer.id;

        let mut consumer = lumit_core::fx::builtins::instantiate("trail").unwrap();
        for (id, v) in [
            ("back_samples", 6.0),
            ("back_step", 0.05),
            ("scale", 100.0),
            ("fade", 100.0),
        ] {
            set(&mut consumer, id, v);
        }
        let consumer_id = consumer.id;

        let graph = LayerGraph {
            out_unwired: false,
            edges: if wired {
                vec![Edge {
                    from: OutputRef::EffectData {
                        effect: producer_id,
                        port: "points".into(),
                    },
                    to: InputRef::Param {
                        node: NodeRef::Effect(consumer_id),
                        port: "points".into(),
                    },
                }]
            } else {
                Vec::new()
            },
            ..LayerGraph::default()
        };
        let comp = doc.comp_mut(comp_id).unwrap();
        let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
        l.effects = vec![producer, consumer];
        l.graph = graph;
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    // One document per arm, rendered from it twice: a fresh instance rolls
    // a fresh seed (§2.4), so two *builds* are two different particle
    // fields and would say nothing about determinism.
    let wired = build(true);
    let cut_built = build(false);
    let mut frame_of = |(doc, comp_id): &(Arc<lumit_core::model::Document>, Uuid)| {
        r.render_rgba(doc, *comp_id, 20, 1.0)
            .expect("the export path renders")
            .0
    };
    let tailed = frame_of(&wired);
    let cut = frame_of(&cut_built);
    assert_ne!(
        tailed, cut,
        "a wired stream must put a tail on the frame, from a cold start"
    );
    assert_eq!(tailed, frame_of(&wired), "two renders of one frame differ");
}

/// Scatter's points depend on the picture, so they are read back from the
/// card during the walk. This checks they reach an effect further down,
/// through one that changes the stream on the way.
#[test]
fn scatter_points_reach_the_effects_below_it() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 16u32);
    let build = |wired: bool| {
        use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
        let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
        let (_, top) = matrix_top(&mut doc, comp_id, LinearColour([0.1, 0.2, 0.9, 1.0]));
        let set = |inst: &mut lumit_core::model::EffectInstance, id: &str, v: f64| {
            for p in &mut inst.params {
                if p.id == id {
                    p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
                    return;
                }
            }
            panic!("no parameter {id}");
        };
        let mut scatter = lumit_core::fx::builtins::instantiate("scatter").unwrap();
        set(&mut scatter, "density", 5000.0);
        set(&mut scatter, "mix", 0.0);
        let mut pick = lumit_core::fx::builtins::instantiate("pick_points").unwrap();
        set(&mut pick, "mix", 0.0);
        let mut connect = lumit_core::fx::builtins::instantiate("connect_points").unwrap();
        set(&mut connect, "max_distance", 6.0);
        let wire = |from: Uuid, to: Uuid| Edge {
            from: OutputRef::EffectData {
                effect: from,
                port: "points".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(to),
                port: "points".into(),
            },
        };
        let mut edges = vec![wire(pick.id, connect.id)];
        if wired {
            edges.push(wire(scatter.id, pick.id));
        }
        let comp = doc.comp_mut(comp_id).unwrap();
        let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
        l.effects = vec![scatter, pick, connect];
        l.graph = LayerGraph {
            edges,
            ..LayerGraph::default()
        };
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    let wired = build(true);
    let cut = build(false);
    let mut frame_of = |(doc, comp_id): &(Arc<lumit_core::model::Document>, Uuid)| {
        r.render_rgba(doc, *comp_id, 15, 1.0)
            .expect("the export path renders")
            .0
    };
    let webbed = frame_of(&wired);
    assert_ne!(webbed, frame_of(&cut), "Scatter's points drew no lines");
    assert_eq!(webbed, frame_of(&wired), "two renders of one frame differ");
}

#[test]
fn a_time_loop_shows_its_source_at_the_loops_moment() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let build = |looped: bool| {
        use lumit_core::model::EffectValue;
        let (mut doc, comp_id, _) = matrix_base(32, 16, LinearColour([0.8, 0.1, 0.1, 1.0]));
        let (_, top) = matrix_top(&mut doc, comp_id, LinearColour([0.1, 0.2, 0.9, 1.0]));
        let comp = doc.comp_mut(comp_id).unwrap();
        let mut darken = lumit_core::fx::builtins::instantiate("exposure").unwrap();
        for p in &mut darken.params {
            if p.id == "stops" {
                p.value = EffectValue::Float(ramp(0.0, -6.0, 1));
            }
        }
        comp.layers[0].effects = vec![darken];
        comp.layers[0].switches.visible = false;
        let mut time_loop = lumit_core::fx::builtins::instantiate("time_loop").unwrap();
        for p in &mut time_loop.params {
            match p.id.as_str() {
                "source" => p.value = EffectValue::Layer(Some(top)),
                "duration" => p.value = EffectValue::Float(Property::fixed(0.5)),
                _ => {}
            }
        }
        time_loop.enabled = looped;
        comp.layers[1].effects = vec![time_loop];
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    let mut frame = |(doc, comp_id): &(Arc<lumit_core::model::Document>, Uuid), f: u64| {
        r.render_rgba(doc, *comp_id, f, 1.0)
            .expect("the export path renders")
            .0
    };
    let looped = build(true);
    assert_eq!(
        frame(&looped, 20),
        frame(&looped, 5),
        "a lap later, the same picture"
    );
    assert_ne!(
        frame(&looped, 5),
        frame(&looped, 10),
        "the source moves within a lap"
    );
    let plain = build(false);
    assert_ne!(
        frame(&plain, 5),
        frame(&looped, 5),
        "the loop lays the source over"
    );
}

#[test]
fn a_time_loop_with_no_source_loops_its_own_layer() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let build = |looped: bool, itself: bool| {
        use lumit_core::model::EffectValue;
        let (mut doc, comp_id, _) = matrix_base(32, 16, LinearColour([0.8, 0.1, 0.1, 1.0]));
        matrix_top(&mut doc, comp_id, LinearColour([0.1, 0.2, 0.9, 1.0]));
        let comp = doc.comp_mut(comp_id).unwrap();
        let own = comp.layers[1].id;
        let mut darken = lumit_core::fx::builtins::instantiate("exposure").unwrap();
        for p in &mut darken.params {
            if p.id == "stops" {
                p.value = EffectValue::Float(ramp(0.0, -6.0, 1));
            }
        }
        let mut time_loop = lumit_core::fx::builtins::instantiate("time_loop").unwrap();
        for p in &mut time_loop.params {
            match p.id.as_str() {
                "duration" => p.value = EffectValue::Float(Property::fixed(0.5)),
                "source" if itself => p.value = EffectValue::Layer(Some(own)),
                _ => {}
            }
        }
        time_loop.enabled = looped;
        comp.layers[1].effects = vec![darken, time_loop];
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    let mut frame = |(doc, comp_id): &(Arc<lumit_core::model::Document>, Uuid), f: u64| {
        r.render_rgba(doc, *comp_id, f, 1.0)
            .expect("the export path renders")
            .0
    };
    let looped = build(true, false);
    let plain = build(false, false);
    assert_eq!(
        frame(&looped, 20),
        frame(&plain, 5),
        "a lap later, the layer as it was"
    );
    assert_eq!(
        frame(&build(true, true), 20),
        frame(&plain, 5),
        "Source layer naming the layer itself loops it too"
    );
    assert_eq!(
        frame(&looped, 5),
        frame(&plain, 5),
        "the loop takes the layer's place rather than lying over it"
    );
    assert_ne!(
        frame(&looped, 20),
        frame(&plain, 20),
        "the loop comes round"
    );
}

#[test]
fn a_time_loop_reuses_the_precomps_inside_it() {
    use lumit_core::model::EffectValue;
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let build = |looped: bool| {
        let (mut doc, comp_id, _) = matrix_base(64, 64, LinearColour([0.8, 0.1, 0.1, 1.0]));
        let (mut inner, inner_id, _) = matrix_base(16, 16, LinearColour([0.1, 0.1, 0.8, 1.0]));
        inner.comp_mut(inner_id).unwrap().layers[0]
            .transform
            .position_x = ramp(2.0, 14.0, 1);
        let corner = |x: f64, y: f64| lumit_core::mask::Vertex {
            pos: (x, y),
            tan_in: (0.0, 0.0),
            tan_out: (0.0, 0.0),
        };
        let path = lumit_core::mask::BezierPath {
            vertices: vec![corner(1.0, 2.0), corner(15.0, 5.0), corner(6.0, 14.0)],
            closed: true,
        };
        let contents = vec![lumit_core::shape::modifier::ShapeEntry::Item(
            lumit_core::shape::ShapeItem::filled("Art", path, LinearColour([1.0; 4])),
        )];
        let art = matrix_layer("Art", LayerKind::Shape { contents }, 16, 16);
        inner.comp_mut(inner_id).unwrap().layers.insert(0, art);
        doc.items.extend(inner.items);
        let held_id = push_comp(&mut doc, "Held", 32, 32);
        let mut small = matrix_layer("Small", LayerKind::Precomp { comp: inner_id }, 16, 16);
        small.transform.scale_x = Property::fixed(80.0);
        small.transform.scale_y = Property::fixed(80.0);
        doc.comp_mut(held_id).unwrap().layers = vec![small];
        let mid_id = push_comp(&mut doc, "Middle", 32, 32);
        let mut nested = matrix_layer("Nested", LayerKind::Precomp { comp: held_id }, 32, 32);
        let mut time_loop = lumit_core::fx::builtins::instantiate("time_loop").unwrap();
        for p in &mut time_loop.params {
            if p.id == "duration" {
                p.value = EffectValue::Float(Property::fixed(0.5));
            }
        }
        time_loop.enabled = looped;
        nested.effects = vec![time_loop];
        doc.comp_mut(mid_id).unwrap().layers = vec![nested];
        let mut middle = matrix_layer("Middle", LayerKind::Precomp { comp: mid_id }, 32, 32);
        middle.transform.scale_x = Property::fixed(170.0);
        middle.transform.scale_y = Property::fixed(170.0);
        doc.comp_mut(comp_id).unwrap().layers.insert(0, middle);
        (Arc::new(doc), comp_id)
    };
    let (looped, plain) = (build(true), build(false));
    let mut frame = |(doc, comp_id): &(Arc<lumit_core::model::Document>, Uuid), f: u64| {
        let shown = r.render_rgba(doc, *comp_id, f, 1.0).expect("render").0;
        (shown, r.nested_frame_counts())
    };
    let (own, _) = frame(&plain, 5);
    let (at_five, (made, served)) = frame(&looped, 5);
    assert_eq!(at_five, own, "a loop is as sharp as the comp it loops");
    let (lap, counts) = frame(&looped, 20);
    assert_eq!(lap, own, "a lap later, the same picture");
    assert_eq!(
        counts,
        (made + 1, served + 1),
        "the looped comp is served, and what the loop replaces is not made"
    );
}

/// **A Particulate above a Time loop loops its particles.** The layer drawn
/// again at the loop's moment carries its own birth schedules, so a lap
/// later the particles are where they were, not gone.
#[test]
fn a_time_loop_loops_the_particles_above_it() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    use lumit_core::model::EffectValue;
    // In the middle of this small comp, large and many: an emitter at a
    // 1080p centre would draw nothing here. One instance for both comps,
    // so both draw from the same seed.
    let particles = particle_field(64, 64, 400.0, 6.0, 2000.0);
    let build = |looped: bool| {
        let (mut doc, comp_id, _) = matrix_base(64, 64, LinearColour([0.0, 0.0, 0.0, 1.0]));
        matrix_top(&mut doc, comp_id, LinearColour([0.0, 0.0, 0.0, 0.0]));
        let comp = doc.comp_mut(comp_id).unwrap();
        let particles = particles.clone();
        let mut time_loop = lumit_core::fx::builtins::instantiate("time_loop").unwrap();
        for p in &mut time_loop.params {
            if p.id == "duration" {
                p.value = EffectValue::Float(Property::fixed(0.5));
            }
        }
        time_loop.enabled = looped;
        comp.layers[1].effects = vec![particles, time_loop];
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    let mut frame = |(doc, comp_id): &(Arc<lumit_core::model::Document>, Uuid), f: u64| {
        r.render_rgba(doc, *comp_id, f, 1.0)
            .expect("the export path renders")
            .0
    };
    let plain = build(false);
    let looped = build(true);
    assert_ne!(frame(&plain, 5), frame(&plain, 20), "the particles move");
    assert_eq!(
        frame(&looped, 20),
        frame(&plain, 5),
        "a lap later, the particles as they were"
    );
}

/// **A stamp shown at another moment is rendered at that moment.**
///
/// The clone layer darkens over its first second and is stamped on a
/// lattice half a second in. With a time offset each stamp steps further
/// back, so the frame is not the one every stamp makes at this moment. A
/// render path that drew one moment everywhere would pass every other
/// test and fail this one.
#[test]
fn a_time_offset_stamps_other_moments_of_the_clone_layer() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 16u32);
    let build = |time_offset: u32| {
        use lumit_core::model::EffectValue;
        let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
        let (_, top) = matrix_top(&mut doc, comp_id, LinearColour([0.1, 0.2, 0.9, 1.0]));
        let comp = doc.comp_mut(comp_id).unwrap();
        let source = comp.layers[1].id;
        let mut darken = lumit_core::fx::builtins::instantiate("exposure").unwrap();
        for p in &mut darken.params {
            if p.id == "stops" {
                p.value = EffectValue::Float(ramp(0.0, -6.0, 1));
            }
        }
        comp.layers[1].effects = vec![darken];
        let (mut effects, graph) = cloned_lattice(12, 10, source);
        for p in &mut effects[1].params {
            if p.id == "time_offset" {
                p.value = EffectValue::Choice(time_offset);
            }
        }
        let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
        l.effects = effects;
        l.graph = graph;
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    let off = build(0);
    let in_order = build(1);
    let mut frame_of = |(doc, comp_id): &(Arc<lumit_core::model::Document>, Uuid)| {
        r.render_rgba(doc, *comp_id, 15, 1.0)
            .expect("the export path renders")
            .0
    };
    let cascade = frame_of(&in_order);
    assert_ne!(cascade, frame_of(&off), "every stamp showed one moment");
    assert_eq!(
        cascade,
        frame_of(&in_order),
        "two renders of one frame differ"
    );
}

/// **A lattice drawn at half resolution is the same lattice, smaller.**
/// The Viewer draws a drag at a reduced resolution, so a size that missed
/// the raster factor showed dots of the wrong size until the drag ended.
#[test]
fn a_lattice_keeps_its_size_at_half_resolution() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (128u32, 64u32);
    let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.0, 0.0, 0.0, 1.0]));
    let comp = doc.comp_mut(comp_id).unwrap();
    let mut grid = lumit_core::fx::builtins::instantiate("grid").unwrap();
    for p in &mut grid.params {
        let v = match p.id.as_str() {
            "position_x" => 64.0,
            "position_y" => 32.0,
            "spacing_x" => 32.0,
            "spacing_y" => 24.0,
            "size" => 12.0,
            "columns" => 3.0,
            "rows" => 2.0,
            "planes" => 1.0,
            _ => continue,
        };
        p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
    }
    comp.layers[0].effects = vec![grid];
    let doc = DocumentStore::new(doc).snapshot();
    let lit = |scale: f32, r: &mut HeadlessRenderer| {
        let (px, w, h) = r.render_rgba(&doc, comp_id, 0, scale).expect("renders");
        let n = px.chunks(4).filter(|c| c[0] > 128).count();
        (n, w, h)
    };
    let (full, fw, fh) = lit(1.0, &mut r);
    let (half, hw, hh) = lit(0.5, &mut r);
    eprintln!("DEBUG full {full} ({fw}x{fh}) half {half} ({hw}x{hh})");
    assert!(full > 0, "the lattice drew nothing");
    let ratio = half as f32 * 4.0 / full as f32;
    assert!(
        (0.7..1.3).contains(&ratio),
        "half resolution drew {ratio} of the area"
    );

    let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.0, 0.0, 0.0, 1.0]));
    let (_, top) = matrix_top(&mut doc, comp_id, LinearColour([1.0, 1.0, 1.0, 1.0]));
    let comp = doc.comp_mut(comp_id).unwrap();
    let (mut effects, graph) = cloned_lattice(cw, ch, top);
    for p in &mut effects[0].params {
        let v = match p.id.as_str() {
            "spacing_x" => 32.0,
            "spacing_y" => 24.0,
            "size" => 100.0,
            _ => continue,
        };
        p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
    }
    for p in &mut effects[1].params {
        if p.id == "scale" {
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(150.0));
        }
    }
    let l = &mut comp.layers[1];
    l.effects = effects;
    l.graph = graph;
    // The source hidden, so only the stamps are lit, and in the middle
    // of the comp: a copy carries the layer's place, so moved out of
    // frame it would take the copies with it.
    let t = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
    t.switches.visible = false;
    t.transform.position_x = Property::fixed(f64::from(cw) * 0.5);
    t.transform.position_y = Property::fixed(f64::from(ch) * 0.5);
    let doc = DocumentStore::new(doc).snapshot();
    let lit = |scale: f32, r: &mut HeadlessRenderer| {
        let (px, _, _) = r.render_rgba(&doc, comp_id, 0, scale).expect("renders");
        px.chunks(4).filter(|c| c[0] > 128).count() as f32 / (scale * scale)
    };
    let full = lit(1.0, &mut r);
    assert!(full > 0.0, "the stamps drew nothing");
    for scale in [0.5, 0.25] {
        let ratio = lit(scale, &mut r) / full;
        eprintln!("DEBUG stamps at {scale}: {ratio}");
        assert!(
            (0.7..1.3).contains(&ratio),
            "stamps at {scale} drew {ratio} of the area"
        );
    }
}

/// **Clone pictures made inside the walk reach the stamps.**
///
/// Scatter's points exist only once the render has made them, so with a
/// Clone index on the clone layer the pictures cannot be made before the
/// walk: there is no count to number them by. The realiser asks for them
/// when the stream exists. Each copy turns its hue by its own number, so
/// the frame is not the one Per clone off makes, where every copy is the
/// first of one. Nor is it the frame with the wire cut, which is what a
/// walk that never asked for the pictures would draw.
#[test]
fn clone_pictures_for_a_stream_made_during_the_render_are_numbered() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 16u32);
    let build = |per_clone: u32, wired: bool| {
        use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
        use lumit_core::model::EffectValue;
        let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
        let (_, top) = matrix_top(&mut doc, comp_id, LinearColour([0.1, 0.2, 0.9, 1.0]));
        let fixed = |v: f64| EffectValue::Float(Property::fixed(v));
        let set = |inst: &mut lumit_core::model::EffectInstance, id: &str, v: EffectValue| {
            for p in &mut inst.params {
                if p.id == id {
                    p.value = v;
                    return;
                }
            }
            panic!("no parameter {id}");
        };
        let comp = doc.comp_mut(comp_id).unwrap();

        let hue = lumit_core::fx::builtins::instantiate("hue_shift").unwrap();
        let index = lumit_core::fx::builtins::instantiate("clone_index").unwrap();
        let mut remap = lumit_core::fx::builtins::instantiate("remap").unwrap();
        set(&mut remap, "out_high", fixed(300.0));
        let source = &mut comp.layers[1];
        let source_id = source.id;
        source.graph = LayerGraph {
            edges: vec![
                Edge {
                    from: OutputRef::Driver {
                        node: index.id,
                        port: "normalised".into(),
                    },
                    to: InputRef::Param {
                        node: NodeRef::Driver(remap.id),
                        port: "value".into(),
                    },
                },
                Edge {
                    from: OutputRef::Driver {
                        node: remap.id,
                        port: "value".into(),
                    },
                    to: InputRef::Param {
                        node: NodeRef::Effect(hue.id),
                        port: "angle".into(),
                    },
                },
            ],
            nodes: vec![index, remap],
            ..LayerGraph::default()
        };
        source.effects = vec![hue];

        let mut scatter = lumit_core::fx::builtins::instantiate("scatter").unwrap();
        set(&mut scatter, "density", fixed(5000.0));
        set(&mut scatter, "mix", fixed(0.0));
        let mut clone = lumit_core::fx::builtins::instantiate("clone_to_points").unwrap();
        set(
            &mut clone,
            "clone_layer",
            EffectValue::Layer(Some(source_id)),
        );
        set(&mut clone, "per_clone", EffectValue::Choice(per_clone));
        let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
        let wire = Edge {
            from: OutputRef::EffectData {
                effect: scatter.id,
                port: "points".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(clone.id),
                port: "points".into(),
            },
        };
        l.graph = LayerGraph {
            edges: if wired { vec![wire] } else { Vec::new() },
            ..LayerGraph::default()
        };
        l.effects = vec![scatter, clone];
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    let auto = build(0, true);
    let off = build(1, true);
    let cut = build(0, false);
    let mut frame_of = |(doc, comp_id): &(Arc<lumit_core::model::Document>, Uuid)| {
        r.render_rgba(doc, *comp_id, 15, 1.0)
            .expect("the export path renders")
            .0
    };
    let numbered = frame_of(&auto);
    assert_ne!(numbered, frame_of(&off), "every copy was the first of one");
    assert_ne!(numbered, frame_of(&cut), "nothing was stamped");
    assert_eq!(numbered, frame_of(&auto), "two renders of one frame differ");
}

#[test]
fn halving_max_particles_changes_the_picture() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 24u32);
    let red = LinearColour([0.8, 0.1, 0.1, 1.0]);
    let blue = LinearColour([0.1, 0.2, 0.9, 1.0]);

    // Far more particles born than the cap admits, so the cap is what
    // decides the field and halving it is visibly half a field.
    let build = |cap: f64| {
        let (mut doc, comp_id, _) = matrix_base(cw, ch, red);
        let (_, top) = matrix_top(&mut doc, comp_id, blue);
        let fx = particle_field(cw, ch, 12_000.0, 1.0, cap);
        let comp = doc.comp_mut(comp_id).unwrap();
        let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
        l.effects = vec![fx];
        (DocumentStore::new(doc).snapshot(), comp_id)
    };

    let declared = 2000.0;
    let (doc, comp_id) = build(declared);
    let (whole, _, _) = r
        .render_preview(&doc, comp_id, 7, crate::plan::Quality::default(), 1.0)
        .expect("the declared cap renders");

    let (halved_doc, halved_comp) = build(declared / 2.0);
    let (halved, _, _) = r
        .render_preview(
            &halved_doc,
            halved_comp,
            7,
            crate::plan::Quality::default(),
            1.0,
        )
        .expect("the halved declaration renders");

    assert_ne!(whole, halved, "half the cap drew the same picture");
}

#[test]
fn a_retimed_group_plays_the_other_moments_inside_it_on_its_own_clock() {
    use lumit_core::model::EffectValue;
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let build = |kind: &str, slow: bool| {
        let (mut doc, comp_id, _) = matrix_base(32, 16, LinearColour([0.8, 0.1, 0.1, 1.0]));
        let (_, top) = matrix_top(&mut doc, comp_id, LinearColour([0.1, 0.2, 0.9, 1.0]));
        let comp = doc.comp_mut(comp_id).unwrap();
        let source = comp.layers[1].id;
        let mut darken = lumit_core::fx::builtins::instantiate("exposure").unwrap();
        for p in &mut darken.params {
            if p.id == "stops" {
                p.value = EffectValue::Float(ramp(0.0, -6.0, 1));
            }
        }
        comp.layers[1].effects = vec![darken];
        let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
        if kind == "clone_to_points" {
            (l.effects, l.graph) = cloned_lattice(12, 10, source);
        } else {
            l.effects = vec![lumit_core::fx::builtins::instantiate(kind).unwrap()];
        }
        for p in l.effects.iter_mut().flat_map(|e| &mut e.params) {
            p.value = match p.id.as_str() {
                "time_offset" => EffectValue::Choice(1),
                "source" | "sprite_layer" => EffectValue::Layer(Some(source)),
                "duration" => EffectValue::Float(Property::fixed(0.2)),
                "particle_shape" => EffectValue::Choice(2),
                "sprite_time" => EffectValue::Choice(4),
                _ => continue,
            };
        }
        if slow {
            comp.groups.push(lumit_core::group::LayerGroup {
                id: Uuid::now_v7(),
                name: "Slow".into(),
                label: 0,
                position: None,
                pass_through: false,
                retime: Some(ramp(0.0, 0.5, 1)),
                members: vec![top, source],
                effects: Vec::new(),
            });
        }
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    for kind in ["clone_to_points", "time_loop", "particulate"] {
        let mut frame = |slow: bool, f: u64| {
            let (doc, comp) = build(kind, slow);
            r.render_rgba(&doc, comp, f, 1.0).unwrap().0
        };
        assert_eq!(frame(true, 20), frame(false, 10), "{kind}");
        assert_ne!(frame(false, 20), frame(false, 10), "{kind} moves");
    }
}

#[test]
fn points_picked_by_a_picture_follow_it_when_it_changes() {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
    use lumit_core::model::{EffectInstance, EffectValue, TextDocument};
    let Ok(mut warm) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let build = |text: &str, x: f64, spacing: f64| {
        let (mut doc, comp_id, _) = matrix_base(64, 32, LinearColour([0.8, 0.1, 0.1, 1.0]));
        let set = |inst: &mut EffectInstance, id: &str, value: EffectValue| {
            let row = inst.params.iter_mut().find(|p| p.id == id);
            row.unwrap_or_else(|| panic!("no parameter {id}")).value = value;
        };
        let float = |v: f64| EffectValue::Float(Property::fixed(v));
        let document = TextDocument {
            text: text.into(),
            expression: None,
            keys: None,
            number: None,
            size: 40.0,
            fill: LinearColour([1.0; 4]),
            path: None,
            path_offset: Property::zero(),
            animators: Vec::new(),
            style: Box::default(),
            paragraph: Default::default(),
            captions: None,
            extra: serde_json::Map::new(),
        };
        let mut words = matrix_layer("Words", LayerKind::Text { document }, 0, 0);
        words.switches.visible = false;
        words.transform.position_x = Property::fixed(x);
        words.transform.position_y = Property::fixed(30.0);
        let mut grid = lumit_core::fx::builtins::instantiate("grid").unwrap();
        for (id, v) in [
            ("columns", 16.0),
            ("rows", 8.0),
            ("spacing_x", spacing),
            ("spacing_y", 4.0),
            ("position_x", 32.0),
            ("position_y", 16.0),
            ("size", 3.0),
            ("mix", 0.0),
        ] {
            set(&mut grid, id, float(v));
        }
        let mut pick = lumit_core::fx::builtins::instantiate("pick_points").unwrap();
        set(&mut pick, "pattern", EffectValue::Choice(8));
        set(&mut pick, "from", float(1.0));
        set(&mut pick, "image_layer", EffectValue::Layer(Some(words.id)));
        set(&mut pick, "image_layer_placement", EffectValue::Choice(0));
        let edges = vec![Edge {
            from: OutputRef::EffectData {
                effect: grid.id,
                port: "points".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(pick.id),
                port: "points".into(),
            },
        }];
        let comp = doc.comp_mut(comp_id).unwrap();
        comp.layers[0].effects = vec![grid, pick];
        comp.layers[0].graph = LayerGraph {
            edges,
            ..LayerGraph::default()
        };
        comp.layers.push(words);
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    let kept = || (crate::gpufx::SAMPLED.lock().unwrap().take()).map_or(0, |shelf| shelf.len());
    let shot = |r: &mut HeadlessRenderer, (doc, id): &(Arc<Document>, Uuid)| {
        r.render_rgba(doc, *id, 0, 1.0).unwrap().0
    };
    let looks = [
        build("M", 8.0, 4.0),
        build("I", 8.0, 4.0),
        build("M", 20.0, 4.0),
        build("M", 8.0, 3.0),
    ];
    kept();
    let after: Vec<_> = looks.iter().map(|look| shot(&mut warm, look)).collect();
    assert_eq!(kept(), looks.len(), "each picture of still text is kept");
    for (i, look) in looks.iter().enumerate() {
        kept();
        let mut cold = HeadlessRenderer::new().unwrap();
        assert!(after[i] == shot(&mut cold, look), "look {i} reads as new");
        assert!(!after[..i].contains(&after[i]), "look {i} draws its own");
    }
}

#[test]
fn particles_walk_again_after_the_card_ran_out() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (mut doc, comp, _) = matrix_base(64, 64, LinearColour([0.0, 0.0, 0.0, 1.0]));
    matrix_top(&mut doc, comp, LinearColour([0.0, 0.0, 0.0, 0.0]));
    doc.comp_mut(comp).unwrap().layers[1].effects = vec![particle_field(64, 64, 400.0, 6.0, 2e3)];
    let doc = DocumentStore::new(doc).snapshot();
    let mut frame = |starved: u32| {
        crate::sim::start_again(&r.gpu);
        lumit_gpu::test_support::starve_frames(starved);
        r.render_rgba(&doc, comp, 20, 1.0).unwrap().0
    };
    let whole = frame(0);
    assert!(whole.iter().any(|v| *v != whole[0] && *v != 255), "drawn");
    assert_eq!(frame(1), whole);
}

fn alone(test: &str) -> bool {
    const ALONE: &str = "LUMIT_PARTICLES_TEST_ALONE";
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let name = format!("headless::tests::particles::{test}");
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env(ALONE, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&run.stdout);
    let passed = run.status.success() && said.contains("1 passed");
    assert!(passed, "{said}{}", String::from_utf8_lossy(&run.stderr));
    false
}

fn with_and_without_trails() -> Vec<lumit_core::model::EffectInstance> {
    let plain = particle_field(64, 64, 400.0, 6.0, 2e3);
    let mut trails = particle_field(64, 64, 400.0, 6.0, 2e3);
    let row = trails.params.iter_mut().find(|p| p.id == "persistence");
    row.unwrap().value = lumit_core::model::EffectValue::Float(Property::fixed(80.0));
    vec![plain, trails]
}

#[test]
fn a_closed_project_leaves_no_particles_on_the_card() {
    if !alone("a_closed_project_leaves_no_particles_on_the_card") {
        return;
    }
    let Ok(mut r) = HeadlessRenderer::new() else {
        lumit_gpu::no_adapter();
        return;
    };
    let ledger = std::sync::Arc::clone(r.ledger());
    let held = || [lumit_budget::Tier::Vram, lumit_budget::Tier::Ram].map(|tier| ledger.used(tier));
    let black = LinearColour([0.0, 0.0, 0.0, 1.0]);
    let (mut doc, comp, _) = matrix_base(64, 64, black);
    matrix_top(&mut doc, comp, LinearColour([0.0, 0.0, 0.0, 0.0]));
    doc.comp_mut(comp).unwrap().layers[1].effects = with_and_without_trails();
    let doc = DocumentStore::new(doc).snapshot();
    r.render_rgba(&doc, comp, 20, 1.0).unwrap();
    assert!(
        held()[0] > 0,
        "the walks are kept while the project is open"
    );
    let engines = r.into_engines().unwrap();
    engines.settle();
    assert_eq!(held()[0], 0);
    assert!(
        held()[1] > 0,
        "the next project uploads through the same room"
    );
    HeadlessRenderer::reusing(engines).rest_once();
    assert_eq!(held(), [0, 0]);
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
#[test]
fn a_closed_renderer_takes_its_particles_with_it() {
    if !alone("a_closed_renderer_takes_its_particles_with_it") {
        return;
    }
    let Ok(_window) = lumit_gpu::desktop_device::DesktopDevice::open(None) else {
        lumit_gpu::no_adapter();
        return;
    };
    let viewer = HeadlessRenderer::new().unwrap();
    let left = || viewer.ledger().others(lumit_budget::Tier::Vram);
    let before = left();
    let black = LinearColour([0.0, 0.0, 0.0, 1.0]);
    let (mut doc, comp, _) = matrix_base(64, 64, black);
    matrix_top(&mut doc, comp, LinearColour([0.0, 0.0, 0.0, 0.0]));
    doc.comp_mut(comp).unwrap().layers[1].effects = with_and_without_trails();
    let doc = DocumentStore::new(doc).snapshot();
    let mut export = HeadlessRenderer::new().unwrap();
    export.render_rgba(&doc, comp, 20, 1.0).unwrap();
    assert!(left() > before, "the export keeps its walk while it runs");
    drop(export);
    assert_eq!(left(), before, "and nothing after it");
}
