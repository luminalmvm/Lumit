use super::*;

/// **A 3D viewport's ground is hidden by the layers in front of it, pixel
/// by pixel.** Looking down at the floor: not one pixel of the red card
/// standing on it changes when the ground goes in, while the blue card
/// lying under the floor takes lines over it, and so does open floor. A 2D
/// layer stacked above them all, a title, draws over the floor.
#[test]
fn a_viewport_ground_hides_behind_nearer_layers_only() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let mut doc = Document::new();
    let comp_id = push_comp(&mut doc, "Floor", 128, 128);
    let mut camera = matrix_layer(
        "Camera",
        LayerKind::Camera {
            zoom: Property::fixed(120.0),
            solve_link: None,
            correction_base: None,
            options: Default::default(),
        },
        128,
        128,
    );
    let back = 120.0 * std::f64::consts::FRAC_1_SQRT_2;
    camera.transform.position_x = Property::fixed(64.0);
    camera.transform.position_y = Property::fixed(64.0 - back);
    camera.transform.position_z = Property::fixed(40.0 - back);
    camera.transform.rotation_x = Property::fixed(-45.0);
    let mut card = |colour: [f32; 4], at: (f64, f64, f64), turn: f64| {
        let def = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Card".into(),
            colour: LinearColour(colour),
            width: 40,
            height: 32,
            extra: serde_json::Map::new(),
        }));
        let mut l = matrix_layer("Card", LayerKind::Solid { def }, 40, 32);
        l.switches.three_d = true;
        l.transform.position_x = Property::fixed(at.0);
        l.transform.position_y = Property::fixed(at.1);
        l.transform.position_z = Property::fixed(at.2);
        l.transform.rotation_x = Property::fixed(turn);
        l
    };
    let standing = card([1.0, 0.0, 0.0, 1.0], (40.0, 48.0, 40.0), 0.0);
    let under = card([0.0, 0.0, 1.0, 1.0], (88.0, 84.0, 40.0), 90.0);
    let mut title = card([1.0, 1.0, 0.0, 1.0], (64.0, 112.0, 0.0), 0.0);
    title.switches.three_d = false;
    doc.comp_mut(comp_id).unwrap().layers = vec![title, camera, standing, under];
    let doc = Arc::new(doc);
    let bare = r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame").0;
    r.set_ground(Some(crate::realise::ViewGround {
        colour: [1.0, 1.0, 1.0, 1.0],
        middle: 64.0,
        floor: 64.0,
        step: 20.0,
    }));
    let floored = r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame").0;
    r.set_ground(None);

    let px = |i: usize| &bare[i * 4..i * 4 + 3];
    let inside = |i: usize, rgb: [u8; 3]| {
        let (x, y) = (i % 128, i / 128);
        x > 0
            && y > 0
            && x < 127
            && y < 127
            && [i, i - 1, i + 1, i - 128, i + 128]
                .iter()
                .all(|&j| px(j) == rgb)
    };
    let changed = |i: usize| bare[i * 4..i * 4 + 4] != floored[i * 4..i * 4 + 4];
    let (mut red, mut red_changed, mut blue_changed, mut open_changed) = (0, 0, 0, 0);
    let (mut title_px, mut title_changed) = (0, 0);
    for i in 0..128 * 128 {
        if inside(i, [255, 255, 0]) {
            title_px += 1;
            title_changed += usize::from(changed(i));
        } else if inside(i, [255, 0, 0]) {
            red += 1;
            red_changed += usize::from(changed(i));
        } else if inside(i, [0, 0, 255]) {
            blue_changed += usize::from(changed(i));
        } else if px(i) == [0, 0, 0] {
            open_changed += usize::from(changed(i));
        }
    }
    assert!(red > 100, "the standing card is in view ({red} pixels)");
    assert_eq!(
        red_changed, 0,
        "the ground shows through the card in front of it"
    );
    assert!(blue_changed > 0, "the card under the floor is drawn over");
    assert!(open_changed > 0, "the open floor has lines");
    assert!(title_px > 100, "the title is in view ({title_px} pixels)");
    assert_eq!(title_changed, 0, "the ground is drawn over a 2D title");
}

/// **A wire reaches the picture.**
///
/// The matrix above proves the two walks agree; this proves there is
/// something to agree *about*. The same comp is rendered three times: with
/// no graph, with a Remap driving the blur radius to twenty, and with the
/// driver bypassed. The driven frame differs from the other two, and the
/// bypassed frame is the undriven one exactly — which is what says the
/// substitution happens where it claims to and stops when the `B` badge
/// says so.
#[test]
fn a_driven_radius_changes_the_picture_and_a_bypassed_driver_does_not() {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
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

    // **Exposure, not a blur.** `matrix_top` builds a flat solid, and this
    // effect renders on the layer's own raster before the transform - so a
    // Gaussian blur, whose edges clamp, is the identity here at every radius,
    // and the frames were rightly byte-identical on every conformant adapter.
    // This desk's discrete card was the one machine that "passed", by a single
    // least-significant bit of rounding on a handful of texels. A gain on a
    // constant field is a real change, which is what this test needs to be
    // about a wire at all.
    //
    // `stops` is the number under test: 0 is what the stack stores, and a wire
    // is supposed to substitute 2 for it. The same 2 is also rendered *without*
    // a wire below, so a frame that does not change can say which half is at
    // fault rather than only that the two agree.
    let build = |graph: Option<bool>, stops: f64| -> (Document, Uuid) {
        let (mut doc, comp_id, _) = matrix_base(cw, ch, red);
        let (_, top) = matrix_top(&mut doc, comp_id, blue);
        let mut blur = lumit_core::fx::builtins::instantiate("exposure").unwrap();
        for p in &mut blur.params {
            if p.id == "stops" {
                p.value = lumit_core::model::EffectValue::Float(Property::fixed(stops));
            }
        }
        let blur_id = blur.id;

        let mut remap = lumit_core::fx::builtins::instantiate("remap").unwrap();
        for p in &mut remap.params {
            let v = match p.id.as_str() {
                "value" | "in_high" => 1.0,
                "in_low" | "out_low" => 0.0,
                "out_high" => 2.0,
                _ => continue,
            };
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
        }
        let remap_id = remap.id;

        let comp = doc.comp_mut(comp_id).unwrap();
        let l = comp.layers.iter_mut().find(|l| l.id == top).unwrap();
        l.transform.rotation = Property::fixed(20.0);
        l.effects = vec![blur];
        if let Some(enabled) = graph {
            remap.enabled = enabled;
            l.graph = LayerGraph {
                widths: Vec::new(),
                notes: Vec::new(),
                ties: Vec::new(),
                looks: Default::default(),
                out_unwired: false,
                groups: Vec::new(),
                nodes: vec![remap],
                edges: vec![Edge {
                    from: OutputRef::Driver {
                        node: remap_id,
                        port: "value".into(),
                    },
                    to: InputRef::Param {
                        node: NodeRef::Effect(blur_id),
                        port: "stops".into(),
                    },
                }],
                layout: Vec::new(),
                exposed: Vec::new(),
            };
        }
        (doc, comp_id)
    };

    let render = |r: &mut HeadlessRenderer, graph: Option<bool>, radius: f64| {
        let (doc, comp_id) = build(graph, radius);
        let doc = DocumentStore::new(doc).snapshot();
        r.render_rgba(&doc, comp_id, 0, 1.0)
            .expect("the comp renders")
            .0
    };

    let plain = render(&mut r, None, 0.0);
    let driven = render(&mut r, Some(true), 0.0);
    let bypassed = render(&mut r, Some(false), 0.0);
    // The control: the same two stops, typed into the parameter rather than
    // wired to it. If this frame matches `plain` too then the effect is what
    // did not happen, and the wire is not on trial at all - which is exactly
    // the mistake this test made for as long as it drove a blur.
    let stamped = render(&mut r, None, 2.0);

    let worst = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0)
    };
    assert!(
        worst(&plain, &stamped) > 4,
        "two stops typed straight into the parameter must change the picture \
         before a wire can be blamed for anything (worst channel difference \
         {})",
        worst(&plain, &stamped),
    );
    assert_eq!(
        driven,
        stamped,
        "a wire driving the stops to two must render what typing two renders \
         (worst channel difference driven {} vs stamped {})",
        worst(&plain, &driven),
        worst(&plain, &stamped),
    );
    assert_eq!(
        plain, bypassed,
        "a bypassed driver hands the parameter back to its keyframes"
    );
}

/// **Accumulation motion blur samples the footage between its frames**
/// (docs/08 §3.26). A clip playing under the adjustment used to give every
/// sample the same frame-time pixels, so the average was the plain frame
/// back and the effect did nothing on footage. Now each sample reads the
/// clip at its own moment, so the averaged frame differs from the plain
/// one, and it is still a picture. Fails without the shutter decodes.
#[test]
fn accumulation_samples_the_footage_between_frames() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some((_fixture_dir, clip)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    #[derive(Clone, Copy, PartialEq)]
    enum Carrier {
        None,
        Adjustment,
        Clip,
    }
    let render = |r: &mut HeadlessRenderer, carrier: Carrier| -> Vec<u8> {
        let mut doc = Document::new();
        let item = Uuid::now_v7();
        doc.items
            .push(ProjectItem::Footage(lumit_core::model::FootageItem {
                sequence: None,
                id: item,
                name: "fixture.mp4".into(),
                media: lumit_core::model::MediaRef {
                    relative_path: "fixture.mp4".into(),
                    absolute_path: clip.to_string_lossy().into_owned(),
                    fingerprint: None,
                    extra: serde_json::Map::new(),
                },
                extra: serde_json::Map::new(),
                colour_space: None,
                source_layer: None,
                interpretation: Default::default(),
            }));
        let comp_id = Uuid::now_v7();
        let mut clip_layer = matrix_layer("Clip", LayerKind::Footage { item }, 320, 240);
        // Played eight times faster: the test pattern barely moves between
        // its own 60 fps frames, and a shutter that spans a comp frame then
        // spans six source frames, which is motion a byte count can see.
        let key = |time: Rational, value: f64| lumit_core::anim::Keyframe {
            time,
            value,
            interp_in: lumit_core::anim::SideInterp::Linear,
            interp_out: lumit_core::anim::SideInterp::Linear,
        };
        clip_layer.retime = Some(Property {
            animation: lumit_core::anim::Animation::Keyframed(vec![
                key(Rational::ZERO, 0.0),
                key(Rational::new(1, 4).unwrap(), 2.0),
            ]),
            extra: serde_json::Map::new(),
        });
        let mut mb = lumit_core::fx::builtins::instantiate("accumulation_mb").expect("registered");
        for p in &mut mb.params {
            let v = match p.id.as_str() {
                "samples" => 4.0,
                // A whole frame open: the test pattern's clock and bar
                // move a source frame per sample at 60 fps under 30.
                "shutter_angle" => 360.0,
                "shutter_phase" => -180.0,
                _ => continue,
            };
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
        }
        if carrier == Carrier::Clip {
            clip_layer.effects = vec![mb.clone()];
        }
        let mut layers = vec![clip_layer];
        if carrier == Carrier::Adjustment {
            let mut adjust = matrix_layer("Adjust", LayerKind::Adjustment, 320, 240);
            adjust.effects = vec![mb];
            layers.insert(0, adjust);
        }
        let comp = Composition {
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
            id: comp_id,
            name: "Scene".into(),
            width: 320,
            height: 240,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(2, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers,
            markers: Vec::new(),
            motion_blur: lumit_core::model::MotionBlur::default(),
            extra: serde_json::Map::new(),
        };
        doc.items.push(ProjectItem::Composition(comp.into()));
        let store = DocumentStore::new(doc);
        let doc = store.snapshot();
        r.render_rgba(&doc, comp_id, 2, 1.0).expect("render").0
    };
    let plain = render(&mut r, Carrier::None);
    for (carrier, name) in [
        (Carrier::Adjustment, "an adjustment above"),
        (Carrier::Clip, "the clip itself"),
    ] {
        let blurred = render(&mut r, carrier);
        assert!(
            blurred
                .chunks_exact(4)
                .any(|px| px[0] > 8 || px[1] > 8 || px[2] > 8),
            "the accumulated frame is still a picture ({name})"
        );
        let differing = plain
            .iter()
            .zip(&blurred)
            .filter(|(a, b)| a.abs_diff(**b) > 4)
            .count();
        assert!(
            differing > plain.len() / 200,
            "footage under accumulation motion blur on {name} must smear, not \
             average back to the plain frame: {differing} of {} bytes differ",
            plain.len()
        );
    }
}

#[test]
fn a_retimed_group_slows_the_words_inside_it() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let build = |counts: bool, slow: bool| {
        let (mut doc, comp_id, _) = matrix_base(64, 32, LinearColour([0.1, 0.1, 0.1, 1.0]));
        let mut number = lumit_core::text::number::TextNumber::start("0");
        number.value = ramp(0.0, 90.0, 1);
        let mut drops = lumit_core::text::TextAnimator::new("Drop");
        drops.position_y = ramp(0.0, 24.0, 1);
        let document = lumit_core::model::TextDocument {
            text: "40".into(),
            expression: None,
            keys: None,
            number: counts.then(|| Box::new(number)),
            size: 16.0,
            fill: LinearColour([1.0; 4]),
            path: None,
            path_offset: Property::zero(),
            animators: if counts { Vec::new() } else { vec![drops] },
            style: Default::default(),
            paragraph: Default::default(),
            captions: None,
            extra: serde_json::Map::new(),
        };
        let words = matrix_layer("Words", LayerKind::Text { document }, 64, 32);
        let comp = doc.comp_mut(comp_id).unwrap();
        if slow {
            comp.groups.push(lumit_core::group::LayerGroup {
                id: Uuid::now_v7(),
                name: "Slow".into(),
                label: 0,
                position: None,
                pass_through: false,
                retime: Some(ramp(0.0, 0.5, 1)),
                members: vec![words.id],
                effects: Vec::new(),
            });
        }
        comp.layers.insert(0, words);
        (DocumentStore::new(doc).snapshot(), comp_id)
    };
    for counts in [true, false] {
        let mut frame = |slow: bool, f: u64| {
            let (doc, comp) = build(counts, slow);
            r.render_rgba(&doc, comp, f, 1.0).unwrap().0
        };
        assert_eq!(frame(true, 20), frame(false, 10), "counts: {counts}");
        assert_ne!(frame(false, 20), frame(false, 10), "counts: {counts}");
    }
}

#[test]
fn motion_blur_reads_an_expression_at_the_time_of_its_group() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let mut frame = |turn: Property| {
        let (mut doc, comp_id, _) = matrix_base(64, 64, LinearColour([0.1, 0.1, 0.1, 1.0]));
        let comp = doc.comp_mut(comp_id).unwrap();
        comp.motion_blur.enabled = true;
        let layer = &mut comp.layers[0];
        layer.switches.motion_blur = true;
        layer.transform.position_x = turn;
        let group = lumit_core::group::LayerGroup {
            id: Uuid::now_v7(),
            name: "Fast".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime: Some(ramp(0.0, 3.0, 1)),
            members: vec![layer.id],
            effects: Vec::new(),
        };
        comp.groups.push(group);
        let doc = DocumentStore::new(doc).snapshot();
        r.render_rgba(&doc, comp_id, 10, 1.0).unwrap().0
    };
    let mut driven = Property::fixed(0.0);
    driven.animation = lumit_core::anim::Animation::Expression("time * 40.0".into());
    let keyed = frame(ramp(0.0, 120.0, 3));
    assert_ne!(keyed, frame(Property::fixed(40.0)));
    let off = keyed
        .iter()
        .zip(&frame(driven))
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(off < Some(3), "{off:?}");
}
