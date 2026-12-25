use super::*;

/// The preview-equals-export matrix. It gated the comp-walk unification
/// (preview vs the old `render_comp_linear`, byte for byte, before the old
/// walk could be deleted); with one walk left it now proves that walk
/// renders every construction deterministically — a retained-pixel
/// recomposite and a fresh render must still agree exactly. Each row is a
/// document the model builds without a media file; the footage rows are the
/// test below.
#[test]
fn the_preview_and_export_paths_agree_across_the_matrix() {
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

    // Each scenario builds its own document from scratch, so a row can
    // never lean on another's state.
    type Build = fn(u32, u32, LinearColour, LinearColour) -> (Document, Uuid, u64);
    let scenarios: Vec<(&str, Build)> = vec![
        ("stacked blends and opacity", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.blend = lumit_core::model::BlendMode::Multiply;
            l.transform.opacity = Property::fixed(60.0);
            l.transform.rotation = Property::fixed(25.0);
            (doc, comp_id, 0)
        }),
        ("nested precomp", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (child_doc, child_id, _) = matrix_base(16, 16, blue);
            for item in child_doc.items {
                doc.items.push(item);
            }
            let layer = matrix_layer("Nested", LayerKind::Precomp { comp: child_id }, 16, 16);
            doc.comp_mut(comp_id).unwrap().layers.insert(0, layer);
            (doc, comp_id, 0)
        }),
        ("collapsed precomp", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (child_doc, child_id, _) = matrix_base(16, 16, blue);
            for item in child_doc.items {
                doc.items.push(item);
            }
            let mut layer =
                matrix_layer("Collapsed", LayerKind::Precomp { comp: child_id }, 16, 16);
            layer.switches.collapse = true;
            doc.comp_mut(comp_id).unwrap().layers.insert(0, layer);
            (doc, comp_id, 0)
        }),
        ("matte source none", |w, h, red, blue| {
            matte_doc(w, h, red, blue, lumit_core::model::LayerInputSource::None)
        }),
        ("matte source masks", |w, h, red, blue| {
            matte_doc(w, h, red, blue, lumit_core::model::LayerInputSource::Masks)
        }),
        ("matte source effects and masks", |w, h, red, blue| {
            matte_doc(
                w,
                h,
                red,
                blue,
                lumit_core::model::LayerInputSource::EffectsAndMasks,
            )
        }),
        ("adjustment layer with an effect", |w, h, red, _blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let mut adj = matrix_layer("Adjust", LayerKind::Adjustment, w, h);
            adj.effects
                .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
            doc.comp_mut(comp_id).unwrap().layers.insert(0, adj);
            (doc, comp_id, 0)
        }),
        ("per-layer motion blur", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let comp = doc.comp_mut(comp_id).unwrap();
            comp.motion_blur = lumit_core::model::MotionBlur {
                enabled: true,
                shutter_angle: 180.0,
                shutter_phase: -90.0,
                samples: 8,
                ..lumit_core::model::MotionBlur::default()
            };
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.switches.motion_blur = true;
            l.transform.rotation = ramp(0.0, 180.0, 1);
            (doc, comp_id, 15)
        }),
        ("posterize time holds the stack below", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.transform.rotation = ramp(0.0, 180.0, 1);
            let mut adj = matrix_layer("Hold", LayerKind::Adjustment, w, h);
            adj.effects
                .push(lumit_core::fx::builtins::instantiate("posterize_time").unwrap());
            comp.layers.insert(0, adj);
            (doc, comp_id, 15)
        }),
        ("a layer turned along its path", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.transform.orient = lumit_core::orient::Orient::AlongPath;
            l.transform.position_x = ramp(0.0, 64.0, 1);
            l.transform.position_y = ramp(0.0, 32.0, 1);
            (doc, comp_id, 15)
        }),
        // The anti-aliasing row (docs/impl/anti-aliasing.md §5,
        // test 3): the count is a PROJECT property, so both walks read the
        // same one — an export that anti-aliased differently from the
        // preview is exactly what this matrix exists to catch. A rotated
        // layer, because a rotated edge is what the setting changes.
        ("anti-aliasing on a rotated layer", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            doc.anti_aliasing = lumit_core::model::AntiAliasing::X4;
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.transform.rotation = Property::fixed(17.0);
            (doc, comp_id, 0)
        }),
        // **Particulate**: a whole field of particles, drawn
        // at a frame partway in. The effect keeps nothing between frames
        // and reads no clock, so preview and export must agree exactly —
        // and the degradation rung is never on this path, because
        // nothing on it can turn the rung on. A particle system that
        // disagreed with itself would show here as two pictures.
        ("particulate draws its particles", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let fx = particle_field(w, h, 400.0, 6.0, 2000.0);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.effects = vec![fx];
            (doc, comp_id, 7)
        }),
        // A **driven parameter**: the top layer's blur radius comes
        // off a Wiggle rather than off its keyframes, so both walks have to
        // resolve the same driver graph at the same layer time and get the
        // same number. A driver that read a clock, or that depended on
        // which render ran first, would show up here as two different
        // pictures — which is the whole of §2.2's determinism promise.
        ("a wiggle-driven blur radius", |w, h, red, blue| {
            use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);

            let blur = lumit_core::fx::builtins::instantiate("blur").unwrap();
            let blur_id = blur.id;
            let mut wiggle = lumit_core::fx::builtins::instantiate("wiggle").unwrap();
            for p in &mut wiggle.params {
                if p.id == "amount" {
                    p.value = lumit_core::model::EffectValue::Float(Property::fixed(6.0));
                }
                if p.id == "frequency" {
                    p.value = lumit_core::model::EffectValue::Float(Property::fixed(3.0));
                }
            }
            let wiggle_id = wiggle.id;

            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.effects = vec![blur];
            l.graph = LayerGraph {
                widths: Vec::new(),
                notes: Vec::new(),
                ties: Vec::new(),
                looks: Default::default(),
                out_unwired: false,
                groups: Vec::new(),
                nodes: vec![wiggle],
                edges: vec![Edge {
                    from: OutputRef::Driver {
                        node: wiggle_id,
                        port: "value".into(),
                    },
                    to: InputRef::Param {
                        node: NodeRef::Effect(blur_id),
                        port: "radius".into(),
                    },
                }],
                layout: Vec::new(),
                exposed: Vec::new(),
            };
            (doc, comp_id, 7)
        }),
        ("a points-driven exposure", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let (effects, graph) = points_driven_exposure(w, h);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.effects = effects;
            l.graph = graph;
            (doc, comp_id, 7)
        }),
        // A **stack effect reading another's stream**: the first
        // wire whose two ends are both ops. Both walks have to build the
        // same carriage — the same lattice, at the same layer time, in the
        // same units — and stamp it in the same order, or the two pictures
        // part company here.
        ("a layer cloned to a wired stream", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let source = doc.comp(comp_id).unwrap().layers[1].id;
            let (effects, graph) = cloned_lattice(w, h, source);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.effects = effects;
            l.graph = graph;
            (doc, comp_id, 7)
        }),
        // **A node graph placed as a Precomp layer** (docs/impl/
        // node-graph-comp.md §2.3). The whole of such a comp's draw list is
        // one draw at identity placement, so the Precomp arm reaches the
        // graph walk through the call it already makes - and both paths
        // must reach it the same way.
        ("a node graph placed as a layer", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let graph_id = push_read_graph(&mut doc, w, h, blue);
            let layer = matrix_layer("Graph", LayerKind::Precomp { comp: graph_id }, w, h);
            doc.comp_mut(comp_id).unwrap().layers.insert(0, layer);
            (doc, comp_id, 0)
        }),
        // **The Node graph effect on a layer** (§2.4): `run_ops` calls the
        // realiser's own walk where a kernel would have dispatched, so a
        // stack is still one walk on both paths.
        ("a node graph effect on a solid", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let inst = push_preset_graph(&mut doc, w, h);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.effects = vec![inst];
            (doc, comp_id, 0)
        }),
        // **A placed graph with its own Input values** (§5.3): the layer
        // carries a `node_graph` instance, and both paths must lower the
        // graph under it and name the nested frame by it.
        (
            "a node graph placed with its own values",
            |w, h, red, blue| {
                let (mut doc, comp_id, _) = matrix_base(w, h, red);
                let (graph_id, inst) = push_valued_graph(&mut doc, w, h, blue);
                let mut layer =
                    matrix_layer("Graph", LayerKind::Precomp { comp: graph_id }, w, h);
                layer.graph_inputs = Some(inst);
                doc.comp_mut(comp_id).unwrap().layers.insert(0, layer);
                (doc, comp_id, 0)
            },
        ),
        // **A retimed Precomp** (§5.6): the nested comp is evaluated at
        // the moment the map points at, on both paths and in the name the
        // texture is filed under.
        ("retimed precomp", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (mut child_doc, child_id, _) = matrix_base(16, 16, blue);
            // Something inside that moves, so the map picks a picture
            // rather than the same still at every frame.
            if let Some(c) = child_doc.comp_mut(child_id) {
                c.layers[0].transform.position_x = ramp(0.0, 12.0, 2);
            }
            for item in child_doc.items {
                doc.items.push(item);
            }
            let mut layer =
                matrix_layer("Nested", LayerKind::Precomp { comp: child_id }, 16, 16);
            layer.retime = Some(ramp(0.0, 1.0, 2));
            doc.comp_mut(comp_id).unwrap().layers.insert(0, layer);
            (doc, comp_id, 8)
        }),
        ("camera over a 3d layer", |w, h, red, blue| {
            let (mut doc, comp_id, _) = matrix_base(w, h, red);
            let (_, top) = matrix_top(&mut doc, comp_id, blue);
            let comp = doc.comp_mut(comp_id).unwrap();
            let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
            l.switches.three_d = true;
            l.transform.rotation_y = Property::fixed(35.0);
            l.transform.position_z = Property::fixed(40.0);
            let mut camera = matrix_layer(
                "Camera",
                LayerKind::Camera {
                    zoom: Property::fixed(f64::from(h) * 2.0),
                    solve_link: None,
                    correction_base: None,
                    options: Default::default(),
                },
                w,
                h,
            );
            // The default camera: its eye the zoom behind the comp centre.
            camera.transform.position_z = Property::fixed(-f64::from(h) * 2.0);
            comp.layers.insert(0, camera);
            (doc, comp_id, 0)
        }),
    ];

    for (name, build) in scenarios {
        let (doc, comp_id, frame) = build(cw, ch, red, blue);
        let store = DocumentStore::new(doc);
        let doc = store.snapshot();
        let (preview, pw, ph) = r
            .render_preview(&doc, comp_id, frame, crate::plan::Quality::default(), 1.0)
            .unwrap_or_else(|e| panic!("{name}: preview render failed: {e}"));
        let (export, ew, eh) = r
            .render_rgba(&doc, comp_id, frame, 1.0)
            .unwrap_or_else(|e| panic!("{name}: export render failed: {e}"));
        assert_eq!(
            (pw, ph),
            (ew, eh),
            "{name}: the two paths render at different sizes"
        );
        assert_eq!(
            preview, export,
            "{name}: the interactive and export paths must be bit-identical"
        );
    }
}

#[test]
fn a_parented_adjustment_grades_where_its_parent_puts_it() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (w, h) = (32u32, 16u32);
    let mut frames = Vec::new();
    for parented in [false, true] {
        let (mut doc, comp_id, _) = matrix_base(w, h, LinearColour([0.8, 0.2, 0.1, 1.0]));
        let mut adj = matrix_layer("Adjust", LayerKind::Adjustment, w, h);
        adj.effects
            .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
        let mut parent = matrix_layer("Parent", LayerKind::Null, w, h);
        let right = Property::fixed(f64::from(w));
        if parented {
            parent.transform.position_x = right;
            adj.parent = Some(parent.id);
        } else {
            adj.transform.position_x = right;
        }
        let comp = doc.comp_mut(comp_id).unwrap();
        comp.layers.insert(0, parent);
        comp.layers.insert(0, adj);
        let doc = DocumentStore::new(doc).snapshot();
        frames.push(r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame").0);
    }
    let px = |f: &[u8], x: u32| f[(x * 4) as usize];
    assert_ne!(
        px(&frames[0], 0),
        px(&frames[0], w - 1),
        "half the frame inverted"
    );
    assert_eq!(frames[0], frames[1], "the parent moved the adjustment");
}

#[test]
fn an_adjustment_layer_over_everything_skips_its_blend_and_looks_the_same() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (64u32, 32u32);
    let mut frame = |scale: f64, turned: f64| {
        let (mut doc, comp_id, solid) = matrix_base(w, h, LinearColour([0.1, 0.4, 0.7, 1.0]));
        let mut card = matrix_layer("Card", LayerKind::Solid { def: solid }, w, h);
        card.transform.scale_x = Property::fixed(50.0);
        let mut adj = matrix_layer("Adjust", LayerKind::Adjustment, w, h);
        adj.effects
            .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
        adj.transform.scale_x = Property::fixed(scale);
        adj.transform.scale_y = Property::fixed(scale);
        adj.transform.rotation = Property::fixed(turned);
        doc.comp_mut(comp_id).unwrap().layers = vec![adj, card];
        let doc = DocumentStore::new(doc).snapshot();
        r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame").0
    };
    let whole = frame(100.0, 0.0);
    assert_eq!(whole, frame(200.0, 360.0), "the blend over everything");
    assert_ne!(whole, frame(50.0, 0.0), "the blend over the middle only");
}

#[test]
fn an_adjustment_layer_reads_the_depth_of_the_3d_layers_below() {
    use lumit_core::model::EffectValue;
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (w, h) = (64u32, 32u32);
    let (mut doc, comp_id, solid) = matrix_base(w, h, LinearColour([1.0, 1.0, 1.0, 1.0]));
    let card = |x: f64, z: f64| {
        let mut l = matrix_layer("Card", LayerKind::Solid { def: solid }, w, h);
        l.switches.three_d = true;
        l.transform.scale_x = Property::fixed(20.0);
        l.transform.scale_y = Property::fixed(40.0);
        l.transform.position_x = Property::fixed(x);
        l.transform.position_z = Property::fixed(z);
        l
    };
    let mut adj = matrix_layer("Adjust", LayerKind::Adjustment, w, h);
    let mut dof = lumit_core::fx::builtins::instantiate("dof_pro").unwrap();
    for (id, value) in [
        ("depth", EffectValue::Layer(Some(adj.id))),
        ("display", EffectValue::Choice(1)),
        ("near_m", EffectValue::Float(Property::fixed(0.05))),
        ("far_m", EffectValue::Float(Property::fixed(0.5))),
    ] {
        if let Some(p) = dof.params.iter_mut().find(|p| p.id == id) {
            p.value = value;
        }
    }
    adj.effects.push(dof);
    let comp = doc.comp_mut(comp_id).unwrap();
    // The far card lands at x = 48 through the default camera.
    comp.layers = vec![adj, card(16.0, 0.0), card(66.0, 100.0)];
    let mut moving = doc.clone();
    let doc = DocumentStore::new(doc).snapshot();
    let (rgba, w, _) = r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame");
    let grey = |x: u32| i32::from(rgba[((h / 2 * w + x) * 4) as usize]);
    assert!(
        (grey(16) - grey(48)).abs() > 20,
        "the near card reads {} and the far one {}",
        grey(16),
        grey(48)
    );

    let key = |seconds: i64, value: f64| lumit_core::anim::Keyframe {
        time: lumit_core::time::Rational::new(seconds, 1).unwrap(),
        value,
        interp_in: lumit_core::anim::SideInterp::Linear,
        interp_out: lumit_core::anim::SideInterp::Linear,
    };
    let comp = moving.comp_mut(comp_id).unwrap();
    comp.motion_blur.enabled = true;
    comp.layers[1].switches.motion_blur = true;
    comp.layers[1].transform.position_x = Property {
        animation: lumit_core::anim::Animation::Keyframed(vec![key(0, 16.0), key(1, 316.0)]),
        extra: serde_json::Map::new(),
    };
    let moving = DocumentStore::new(moving).snapshot();
    let (blurred, _, _) = r.render_rgba(&moving, comp_id, 0, 1.0).expect("a frame");
    let near = i32::from(blurred[((h / 2 * w + 16) * 4) as usize]);
    assert!(
        (near - grey(16)).abs() <= 2,
        "the near card reads {near} blurred and {} still",
        grey(16)
    );
}

#[test]
fn depth_of_field_on_the_part_that_is_seen_is_the_same_picture() {
    use crate::realise::dof::CUTS;
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut doc = Document::new();
    let tile = push_comp(&mut doc, "Tile", 900, 600);
    for i in 0..24u32 {
        let id = Uuid::now_v7();
        let shade = |n: u32| f32::from(((i * 7 + n * 5) % 11) as u8) / 10.0;
        doc.items.push(ProjectItem::Solid(SolidDef {
            id,
            name: "Square".into(),
            colour: LinearColour([shade(1), shade(2), shade(3), 1.0]),
            width: 90,
            height: 110,
            extra: serde_json::Map::new(),
        }));
        let mut square = matrix_layer("Square", LayerKind::Solid { def: id }, 90, 110);
        square.transform.position_x = Property::fixed(f64::from(i % 6) * 150.0 + 70.0);
        square.transform.position_y = Property::fixed(f64::from(i / 6) * 150.0 + 70.0);
        doc.comp_mut(tile).unwrap().layers.push(square);
    }
    let comp_id = push_comp(&mut doc, "Scene", 256, 144);
    let mut options = lumit_core::camera_options::CameraOptions::fresh(200.0, (128.0, 72.0, 0.0));
    (options.depth_of_field, options.aperture) = (true, Property::fixed(300.0));
    let kind = LayerKind::Camera {
        zoom: Property::fixed(200.0),
        solve_link: None,
        correction_base: None,
        options: Box::new(options),
    };
    let mut camera = matrix_layer("Camera", kind, 256, 144);
    camera.transform.position_z = Property::fixed(-200.0);
    doc.comp_mut(comp_id).unwrap().layers.push(camera);
    let at = |z: f64, tilt: (f64, f64)| {
        let mut l = matrix_layer("Tile", LayerKind::Precomp { comp: tile }, 900, 600);
        l.switches.three_d = true;
        l.transform.position_x = Property::fixed(150.0);
        l.transform.position_y = Property::fixed(60.0);
        l.transform.position_z = Property::fixed(z);
        l.transform.rotation_x = Property::fixed(tilt.0);
        l.transform.rotation_y = Property::fixed(tilt.1);
        l
    };
    let mut masked = at(60.0, (10.0, 10.0));
    let hole = lumit_core::mask::Mask::ellipse(450.0, 300.0, 120.0, 90.0);
    masked.masks.push(hole);
    let turned = |by: f64| {
        let mut wall = at(120.0, (0.0, by));
        wall.transform.position_x = Property::fixed(0.0);
        wall.transform.scale_y = Property::fixed(300.0);
        vec![wall]
    };
    let cases = [
        ("turned", turned(30.0), 1.0, true),
        ("turned the other way", turned(-30.0), 1.0, true),
        ("large", vec![at(60.0, (0.0, 0.0))], 1.0, true),
        ("past the eye", vec![at(0.0, (-80.0, 0.0))], 1.0, false),
        ("masked", vec![masked], 1.0, true),
        (
            "crossing",
            vec![at(60.0, (0.0, 9.0)), at(60.0, (0.0, -9.0))],
            1.0,
            true,
        ),
        ("half", vec![at(60.0, (12.0, 0.0))], 0.5, true),
    ];
    for (name, layers, scale, cuts) in cases {
        let mut doc = doc.clone();
        doc.comp_mut(comp_id).unwrap().layers.extend(layers);
        let doc = Arc::new(doc);
        let mut frame = |cut| {
            CUTS.set((cut, 0));
            let (rgba, ..) = r.render_rgba(&doc, comp_id, 0, scale).expect("a frame");
            assert_eq!(CUTS.get().1 > 0, cuts, "{name}, cut {cut}");
            rgba
        };
        let (whole, cut) = (frame(false), frame(true));
        CUTS.set((true, 0));
        assert!(whole.iter().any(|v| (40..220).contains(v)), "{name}");
        assert!(whole == cut, "{name}");
    }
}

/// **Depth of field reaches the picture** (docs/impl/camera.md §5).
///
/// One comp, one camera focused on its own zoom, and the same nested tile
/// shown twice: once on the focus plane and once at twice the distance.
///
/// The far tile draws at half size, so a pixel or two of its edge is
/// intermediate however sharp it is; the gate is the width of the ramp, not
/// its presence. A bare solid's outline blurs too, as wide as After Effects
/// blurs it. And the aperture is in the frame's name, or a frame banked at
/// one aperture would be handed back at another.
#[test]
fn depth_of_field_softens_the_layer_off_the_focus_plane() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    const ZOOM: f64 = 200.0;
    let (cw, ch) = (128u32, 64u32);

    let mut doc = Document::new();
    let white = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: white,
        name: "Square".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 24,
        height: 24,
        extra: serde_json::Map::new(),
    }));
    let tile = push_comp(&mut doc, "Tile", 48, 48);
    let mut square = matrix_layer("Square", LayerKind::Solid { def: white }, 24, 24);
    square.transform.position_x = Property::fixed(24.0);
    square.transform.position_y = Property::fixed(24.0);
    doc.comp_mut(tile).unwrap().layers.push(square);

    let comp_id = push_comp(&mut doc, "Scene", cw, ch);
    let mut camera = matrix_layer(
        "Camera",
        LayerKind::Camera {
            zoom: Property::fixed(ZOOM),
            solve_link: None,
            correction_base: None,
            options: Box::new(lumit_core::camera_options::CameraOptions {
                depth_of_field: true,
                aperture: Property::fixed(105.0),
                ..lumit_core::camera_options::CameraOptions::fresh(
                    ZOOM,
                    (f64::from(cw) * 0.5, f64::from(ch) * 0.5, 0.0),
                )
            }),
        },
        cw,
        ch,
    );
    camera.transform.position_z = Property::fixed(-ZOOM);

    let at = |x: f64, z: f64| {
        let mut l = matrix_layer("Tile", LayerKind::Precomp { comp: tile }, 48, 48);
        l.switches.three_d = true;
        l.transform.position_x = Property::fixed(x);
        l.transform.position_y = Property::fixed(f64::from(ch) * 0.5);
        l.transform.position_z = Property::fixed(z);
        l
    };
    let near = at(32.0, 0.0);
    let far = at(96.0, ZOOM);
    let scene = doc.comp_mut(comp_id).unwrap();
    scene.layers.push(camera);
    scene.layers.push(near);
    scene.layers.push(far);

    let doc = Arc::new(doc);
    let (rgba, w, _) = r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame");
    let ramp = |from: u32, to: u32| {
        (from..to)
            .filter(|x| {
                let v = rgba[((ch / 2 * w + x) * 4) as usize];
                (25..230).contains(&v)
            })
            .count()
    };
    let (sharp, soft) = (ramp(8, 56), ramp(68, 92));
    assert!(
        sharp <= 2,
        "the layer on the focus plane came out with a {sharp}-pixel edge"
    );
    assert!(
        soft >= 5,
        "the layer at twice the focus distance came out with a {soft}-pixel edge"
    );

    // A tile turned away from the camera about its square's left edge,
    // which is on the focus plane: that edge stays sharp and the far one
    // goes soft.
    let mut turned_doc = (*doc).clone();
    let scene = turned_doc.comp_mut(comp_id).unwrap();
    if let LayerKind::Camera { options, .. } = &mut scene.layers[0].kind {
        options.aperture = Property::fixed(1050.0);
    }
    scene.layers.truncate(1);
    let mut turned = at(40.0, 0.0);
    turned.transform.anchor_x = Property::fixed(12.0);
    turned.transform.rotation_y = Property::fixed(60.0);
    scene.layers.push(turned);
    let (rgba, w, _) = r
        .render_rgba(&Arc::new(turned_doc), comp_id, 0, 1.0)
        .expect("a frame");
    let ramp = |from: u32, to: u32| {
        (from..to)
            .filter(|x| (25..230).contains(&rgba[((ch / 2 * w + x) * 4) as usize]))
            .count()
    };
    let (near, far) = (ramp(30, 46), ramp(46, 64));
    assert!(
        near <= 2 && far >= 4,
        "a turned layer came out {near} pixels soft at its near edge and {far} at its far one"
    );

    // A floor whose far edge is on the focus plane and which runs on under
    // the camera: the bottom of the frame, nearest the eye, goes soft.
    let mut under_doc = (*doc).clone();
    let scene = under_doc.comp_mut(comp_id).unwrap();
    scene.layers.truncate(1);
    let mut floor = at(f64::from(cw) * 0.5, 0.0);
    floor.transform.position_y = Property::fixed(f64::from(ch) * 0.5 + 8.0);
    floor.transform.anchor_y = Property::fixed(0.0);
    floor.transform.scale_x = Property::fixed(50.0);
    floor.transform.scale_y = Property::fixed(1000.0);
    floor.transform.rotation_x = Property::fixed(-90.0);
    scene.layers.push(floor);
    let (rgba, w, _) = r
        .render_rgba(&Arc::new(under_doc), comp_id, 0, 1.0)
        .expect("a frame");
    let soft = (0..cw / 2)
        .filter(|x| (25..230).contains(&rgba[(((ch - 4) * w + x) * 4) as usize]))
        .count();
    assert!(
        soft >= 6,
        "a floor running under the camera came out {soft} pixels soft near the eye"
    );

    // A bare solid, which has no edge inside its own picture. After Effects
    // blurs one 36.37 px either side with a box at zoom 1200, focus 600,
    // aperture 400 and depth 2200; this is that camera a sixth the size,
    // and its softer edge has to spread about as far.
    let mut bare_doc = (*doc).clone();
    let big = Uuid::now_v7();
    bare_doc.items.push(ProjectItem::Solid(SolidDef {
        id: big,
        name: "Square".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 96,
        height: 96,
        extra: serde_json::Map::new(),
    }));
    let scene = bare_doc.comp_mut(comp_id).unwrap();
    scene.background = LinearColour([0.0; 4]);
    if let LayerKind::Camera { options, .. } = &mut scene.layers[0].kind {
        options.aperture = Property::fixed(400.0 / 6.0);
        options.focus_distance = Property::fixed(ZOOM / 2.0);
    }
    scene.layers.truncate(1);
    let mut bare = matrix_layer("Square", LayerKind::Solid { def: big }, 96, 96);
    bare.switches.three_d = true;
    bare.transform.position_x = Property::fixed(f64::from(cw) * 0.5);
    bare.transform.position_y = Property::fixed(f64::from(ch) * 0.5);
    bare.transform.position_z = Property::fixed(2200.0 / 6.0 - ZOOM);
    let mut nested_doc = bare_doc.clone();
    let inner = push_comp(&mut nested_doc, "Inner", cw, ch);
    nested_doc
        .comp_mut(inner)
        .unwrap()
        .layers
        .push(bare.clone());
    let mut collapsed = matrix_layer("Inner", LayerKind::Precomp { comp: inner }, cw, ch);
    collapsed.switches.three_d = true;
    collapsed.switches.collapse = true;
    nested_doc.comp_mut(comp_id).unwrap().layers.push(collapsed);
    let mut beside = bare_doc.clone();
    let mut off_frame = bare.clone();
    off_frame.transform.position_x = Property::fixed(232.0);
    beside.comp_mut(comp_id).unwrap().layers.push(off_frame);
    let (lin, w, _) = r
        .render_preview_linear(&Arc::new(beside), comp_id, 0, Quality::default())
        .expect("a frame");
    let spill = f64::from(lin[((ch / 2 * w + w - 1) * 4 + 3) as usize]);
    assert!(
        (0.1..0.6).contains(&spill),
        "a soft layer just off the frame covers {spill} of the pixel at its edge"
    );
    bare_doc.comp_mut(comp_id).unwrap().layers.push(bare);
    for (how, d) in [("straight", bare_doc), ("collapsed", nested_doc)] {
        let (lin, w, _) = r
            .render_preview_linear(&Arc::new(d), comp_id, 0, Quality::default())
            .expect("a frame");
        let lit = |x: u32| f64::from(lin[((ch / 2 * w + x) * 4 + 3) as usize]);
        let rise: Vec<f64> = (0..cw / 2)
            .map(|x| (lit(x + 1) - lit(x)).max(0.0))
            .collect();
        let total: f64 = rise.iter().sum();
        let mean = rise
            .iter()
            .enumerate()
            .map(|(x, d)| x as f64 * d)
            .sum::<f64>()
            / total;
        let spread = rise
            .iter()
            .enumerate()
            .map(|(x, d)| (x as f64 - mean).powi(2) * d)
            .sum::<f64>()
            / total;
        let half_width = (12.0 * spread).sqrt() / 2.0;
        let edge = mean + 1.0;
        assert!(
            (edge - (64.0 - 48.0 * ZOOM * 6.0 / 2200.0)).abs() < 1.0,
            "a bare solid {how} had its edge at {edge}"
        );
        assert!(
            (half_width / (36.37 / 6.0) - 1.0).abs() < 0.1,
            "a bare solid {how} blurred {half_width} px either side, not After Effects' {}",
            36.37 / 6.0
        );
    }

    // The aperture is content, so it is part of the frame's name.
    let q = Quality::default();
    let wide = r.frame_key(&doc, comp_id, 0, q).expect("a nameable frame");
    let mut narrower = (*doc).clone();
    if let LayerKind::Camera { options, .. } =
        &mut narrower.comp_mut(comp_id).unwrap().layers[0].kind
    {
        options.aperture = Property::fixed(26.0);
    }
    assert_ne!(
        wide,
        r.frame_key(&Arc::new(narrower), comp_id, 0, q)
            .expect("still nameable"),
        "a different aperture is a different picture and takes a different name"
    );
}
