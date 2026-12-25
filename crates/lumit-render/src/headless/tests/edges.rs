use super::*;

/// **A Tile whose output window is wider than the frame reaches past the
/// layer's own edges** (docs/08 §3.39), and the composite puts the
/// wider picture in the same place.
///
/// An 8×8 solid in a 32×32 comp covers the middle eight pixels and nothing
/// else. Give it a Tile with a 24-pixel output window and it covers
/// twenty-four: the
/// effect stack grew its working raster, the copies landed in the margin,
/// and the layer transform placed the result so that not one of the original
/// pixels moved. Without the growth the margin is still the comp background,
/// which is what this test fails on.
#[test]
fn a_tile_past_full_output_extends_the_layer_past_its_edges() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    // The output window is px@comp and the layer is 8 x 8, so the
    // frame's own size is 8 and the old 300 % is 24.
    let comp_with_tile = |output_px: f64| {
        let mut doc = Document::new();
        let solid_id = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: solid_id,
            name: "Solid".into(),
            colour: LinearColour([1.0, 0.0, 0.0, 1.0]),
            width: 8,
            height: 8,
            extra: serde_json::Map::new(),
        }));
        let mut tile = lumit_core::fx::builtins::instantiate_for_raster("tile", 8.0, 8.0)
            .expect("tile is a builtin");
        for p in &mut tile.params {
            if p.id == "output_width" || p.id == "output_height" {
                p.value = lumit_core::model::EffectValue::Float(Property::fixed(output_px));
            }
        }
        let comp_id = Uuid::now_v7();
        let layer = lumit_core::model::Layer {
            adjustment: false,
            pitch_follows_speed: false,
            audio_routes: Default::default(),
            audio_gain_db: 0.0,
            automation: Default::default(),
            duck: None,
            graph: Default::default(),
            markers: Vec::new(),
            id: Uuid::now_v7(),
            name: "Solid".into(),
            kind: LayerKind::Solid { def: solid_id },
            in_point: CompTime(Rational::new(0, 1).unwrap()),
            out_point: CompTime(Rational::new(5, 1).unwrap()),
            start_offset: CompTime(Rational::new(0, 1).unwrap()),
            transform: TransformGroup {
                anchor_x: Property::fixed(4.0),
                anchor_y: Property::fixed(4.0),
                position_x: Property::fixed(16.0),
                position_y: Property::fixed(16.0),
                ..Default::default()
            },
            matte: None,
            parent: None,
            label: 0,
            volume_db: Property::zero(),
            pan: Property::zero(),
            audio_only: false,
            audio_streams: Default::default(),
            retime: None,
            interpolation: Default::default(),
            parked_flow: None,
            grade_versions: None,
            graph_inputs: None,
            blend: Default::default(),
            masks: Vec::new(),
            paint: Vec::new(),
            puppet: None,
            effects: vec![tile],
            styles: Vec::new(),
            switches: Switches::default(),
            extra: serde_json::Map::new(),
        };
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
            width: 32,
            height: 32,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(5, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![layer],
            markers: Vec::new(),
            motion_blur: lumit_core::model::MotionBlur::default(),
            extra: serde_json::Map::new(),
        };
        doc.items.push(ProjectItem::Composition(comp.into()));
        (DocumentStore::new(doc), comp_id)
    };

    let red_at = |rgba: &[u8], x: u32, y: u32| rgba[((y * 32 + x) * 4) as usize];

    let (store, comp_id) = comp_with_tile(8.0);
    let (flat, w, h) = r
        .render_rgba(&store.snapshot(), comp_id, 0, 1.0)
        .expect("render");
    assert_eq!((w, h), (32, 32));
    assert!(red_at(&flat, 16, 16) > 200, "the solid itself is red");
    assert!(
        red_at(&flat, 6, 16) < 40,
        "at a whole-frame output window nothing reaches outside the layer"
    );

    let (store, comp_id) = comp_with_tile(24.0);
    let (grown, _, _) = r
        .render_rgba(&store.snapshot(), comp_id, 0, 1.0)
        .expect("render");
    assert!(
        red_at(&grown, 6, 16) > 200,
        "a later pass must find picture past the layer's edge, not background"
    );
    assert!(
        red_at(&grown, 1, 16) < 40,
        "and it must stop at three frames wide, not fill the comp"
    );
    for y in 12..20 {
        for x in 12..20 {
            assert_eq!(
                red_at(&grown, x, y),
                red_at(&flat, x, y),
                "the original picture moved at ({x}, {y})"
            );
        }
    }
}

/// **A blur with Repeat edge pixels off spreads past the layer's own
/// edges**, and one with it on stays inside them.
///
/// The same 8×8 solid in the middle of a 32×32 comp. Held, the blur has
/// nothing but red to read and the layer is its own eight pixels. Let go,
/// the stack is given room round the layer and the red runs out into it.
/// Without the room the pixels past the edge are still the background,
/// which is what this test fails on.
///
/// A Mirror after the blur still folds the layer about its own middle,
/// though the picture it is handed now starts six pixels further out.
#[test]
fn a_blur_with_repeat_edge_pixels_off_spreads_past_the_layers_edges() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let comp_with_blur = |repeat: bool, mirror: Option<f64>| {
        let mut doc = Document::new();
        let solid_id = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: solid_id,
            name: "Solid".into(),
            colour: LinearColour([1.0, 0.0, 0.0, 1.0]),
            width: 8,
            height: 8,
            extra: serde_json::Map::new(),
        }));
        let mut blur =
            lumit_core::fx::builtins::instantiate("blur").expect("blur is a builtin");
        for p in &mut blur.params {
            match p.id.as_str() {
                "radius" => {
                    p.value = lumit_core::model::EffectValue::Float(Property::fixed(6.0));
                }
                "repeat_edge_pixels" => {
                    p.value = lumit_core::model::EffectValue::Bool(repeat);
                }
                _ => {}
            }
        }
        let comp_id = push_comp(&mut doc, "Scene", 32, 32);
        let mut layer = matrix_layer("Solid", LayerKind::Solid { def: solid_id }, 8, 8);
        layer.transform.position_x = Property::fixed(16.0);
        layer.transform.position_y = Property::fixed(16.0);
        layer.effects = vec![blur];
        if let Some(angle) = mirror {
            let mut fold =
                lumit_core::fx::builtins::instantiate("mirror").expect("mirror is a builtin");
            for p in &mut fold.params {
                let v = match p.id.as_str() {
                    "centre_x" | "centre_y" => 4.0,
                    "angle" => angle,
                    _ => continue,
                };
                p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
            }
            layer.effects.push(fold);
        }
        doc.comp_mut(comp_id).unwrap().layers.push(layer);
        (DocumentStore::new(doc), comp_id)
    };
    let red_at = |rgba: &[u8], x: u32, y: u32| rgba[((y * 32 + x) * 4) as usize];

    let (store, comp_id) = comp_with_blur(true, None);
    let (held, _, _) = r
        .render_rgba(&store.snapshot(), comp_id, 0, 1.0)
        .expect("render");
    assert!(red_at(&held, 16, 16) > 200, "held, the solid stays solid");
    assert_eq!(red_at(&held, 10, 16), 0, "and nothing leaves the layer");

    let (store, comp_id) = comp_with_blur(false, None);
    let (spread, _, _) = r
        .render_rgba(&store.snapshot(), comp_id, 0, 1.0)
        .expect("render");
    assert!(
        red_at(&spread, 10, 16) > 20,
        "let go, the blur must reach past the layer's edge"
    );
    assert!(
        red_at(&spread, 12, 16) < red_at(&held, 12, 16),
        "and the edge itself must fall away"
    );
    assert_eq!(red_at(&spread, 3, 16), 0, "but no further than its Radius");

    // The blurred solid is the same either side of its middle, so a fold
    // about the middle changes nothing, whichever half it keeps. A fold
    // about anywhere else would.
    for angle in [0.0, 180.0] {
        let (store, comp_id) = comp_with_blur(false, Some(angle));
        let (folded, _, _) = r
            .render_rgba(&store.snapshot(), comp_id, 0, 1.0)
            .expect("render");
        for x in [10, 13, 18, 21] {
            assert!(
                red_at(&folded, x, 16).abs_diff(red_at(&spread, x, 16)) <= 2,
                "the Mirror's centre moved off the layer's middle at {x}, angle {angle}"
            );
        }
    }
}

#[test]
fn solid_comp_renders_its_colour_in_the_centre() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([1.0, 0.0, 0.0, 1.0]), 8, 8);
    let doc = store.snapshot();
    let (rgba, w, h) = r.render_rgba(&doc, comp_id, 0, 1.0).expect("render");
    assert_eq!((w, h), (8, 8));
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    // Centre pixel: strongly red, weak green/blue, opaque. sRGB-encoded, so
    // the exact byte depends on the transfer function; assert the channel
    // ordering and that red dominates rather than an exact value.
    let idx = (((h / 2) * w + w / 2) * 4) as usize;
    let (red, green, blue, alpha) = (rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]);
    assert!(red > 200, "red channel should dominate, got {red}");
    assert!(green < 60, "green should be low, got {green}");
    assert!(blue < 60, "blue should be low, got {blue}");
    assert_eq!(alpha, 255, "the solid is opaque");
}

/// An effect's picture wired into the Matte of one further down is the
/// picture that effect made, not whatever the walk drew since. Black, then
/// white twice over it, then red held back by the black: the red should
/// not show. Two whites, so a freed black would be drawn over by the second.
#[test]
fn an_effects_picture_can_matte_one_further_down() {
    use lumit_core::anim::Property;
    use lumit_core::graph::{Edge, InputRef, OutputRef};
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let fill = |rgb: [f64; 3]| {
        let mut inst = lumit_core::fx::builtins::instantiate("fill").expect("fill");
        for p in &mut inst.params {
            if p.id == "colour" {
                p.value = lumit_core::model::EffectValue::Colour(
                    [rgb[0], rgb[1], rgb[2], 1.0].map(Property::fixed),
                );
            }
        }
        inst
    };
    let (black, red) = (fill([0.0; 3]), fill([1.0, 0.0, 0.0]));
    let edge = Edge {
        from: OutputRef::EffectOutput { effect: black.id },
        to: InputRef::Matte { effect: red.id },
    };
    let (mut doc, comp_id, _) = matrix_base(8, 8, LinearColour([0.5, 0.5, 0.5, 1.0]));
    let layer = &mut doc.comp_mut(comp_id).expect("comp").layers[0];
    layer.effects = vec![black, fill([1.0; 3]), fill([1.0; 3]), red];
    let mut centre = |doc: &Document| {
        let (rgba, w, h) = r
            .render_rgba(&Arc::new(doc.clone()), comp_id, 0, 1.0)
            .expect("render");
        let i = (((h / 2) * w + w / 2) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let [_, unmatted, _] = centre(&doc);
    assert!(
        unmatted < 60,
        "with no wire the red fill shows, got green {unmatted}"
    );
    doc.comp_mut(comp_id).expect("comp").layers[0].graph.edges = vec![edge];
    let [_, green, blue] = centre(&doc);
    assert!(
        green > 200 && blue > 200,
        "the black matte holds the red back to white, got {green} {blue}"
    );
}

#[test]
fn a_node_graph_box_takes_a_matte() {
    use lumit_core::comp_graph::{CompGraph, GraphNode};
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let mut doc = Document::new();
    let mut solid = |name: &str, grey: f32| {
        let id = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id,
            name: name.into(),
            colour: LinearColour([grey, grey, grey, 1.0]),
            width: 8,
            height: 8,
            extra: serde_json::Map::new(),
        }));
        id
    };
    let (plate, black) = (solid("Plate", 0.2), solid("Black", 0.0));
    let inst = push_preset_graph(&mut doc, 8, 8);
    let (box_id, a, b, out) = (inst.id, Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let read = |id, item| GraphNode::Read {
        id,
        item,
        custom_name: None,
    };
    let outer = graph_composition(
        8,
        8,
        CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes: vec![
                read(a, plate),
                read(b, black),
                GraphNode::Fx(inst),
                GraphNode::Output { id: out },
            ],
            edges: vec![
                graph_wire(a, "output", box_id, "input"),
                graph_wire(box_id, "output", out, "input"),
            ],
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        },
    );
    let comp_id = outer.id;
    doc.items.push(ProjectItem::Composition(outer.into()));
    let mut centre = |doc: &Document| {
        let (rgba, w, h) = r
            .render_rgba(&Arc::new(doc.clone()), comp_id, 0, 1.0)
            .expect("render");
        rgba[(((h / 2) * w + w / 2) * 4) as usize]
    };
    let brightened = centre(&doc);
    if let Some(c) = doc.comp_mut(comp_id) {
        if let Some(g) = c.graph.as_mut() {
            g.edges.push(graph_wire(b, "output", box_id, "matte"));
        }
    }
    let held = centre(&doc);
    let mut bare = doc.clone();
    if let Some(c) = bare.comp_mut(comp_id) {
        if let Some(g) = c.graph.as_mut() {
            g.edges = vec![graph_wire(a, "output", out, "input")];
        }
    }
    let plate = centre(&bare);
    assert!(
        brightened > plate + 20,
        "the box brightens, {brightened} over {plate}"
    );
    assert!(
        held.abs_diff(plate) <= 1,
        "the black matte holds it back, {held} for {plate}"
    );
}

/// **The preview scale is real.** Under auto resolution the COMPOSITE
/// itself runs on the scaled raster — the display texture comes back at
/// comp × scale, not comp size shrunk afterwards. This is what makes a
/// coarser realtime tier actually cheaper; before the fix this texture was
/// always full comp size whatever the preview scale, so this test fails
/// without it. The read-back still carries the right picture at the right
/// size, with no second resize pass to disagree with.
#[test]
fn auto_resolution_composites_at_the_scaled_size() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([1.0, 0.0, 0.0, 1.0]), 16, 16);
    let doc = store.snapshot();
    let q = crate::plan::Quality {
        auto_res: true,
        display_scale: 0.5,
        ..Default::default()
    };
    let (shown, cw, ch) = r
        .preview_display_texture(&doc, comp_id, 0, q)
        .expect("preview texture");
    assert_eq!((cw, ch), (16, 16), "the reported dims stay logical");
    assert_eq!(
        (shown.width(), shown.height()),
        (8, 8),
        "the composite ran at the preview scale, not at comp size"
    );
    let (rgba, w, h) = r.render_preview(&doc, comp_id, 0, q, 0.5).expect("preview");
    assert_eq!((w, h), (8, 8));
    let idx = (((h / 2) * w + w / 2) * 4) as usize;
    assert!(rgba[idx] > 200, "red solid stays red at the scaled size");
}

#[test]
fn a_puppet_bent_past_its_layers_edges_is_drawn_whole() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    use lumit_core::puppet::{PuppetBlock, PuppetPin, PuppetPinKind};
    let mut doc = Document::new();
    let comp_id = push_comp(&mut doc, "Scene", 64, 64);
    let solid = |doc: &mut Document, colour, side: u32| {
        let def = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Solid".into(),
            colour: LinearColour(colour),
            width: side,
            height: side,
            extra: serde_json::Map::new(),
        }));
        let mut layer = matrix_layer("Solid", LayerKind::Solid { def }, side, side);
        layer.transform.position_x = Property::fixed(32.0);
        layer.transform.position_y = Property::fixed(32.0);
        layer
    };
    let mut bent = solid(&mut doc, [1.0, 0.0, 0.0, 1.0], 16);
    let mut puppet = PuppetBlock::new(Rational::ZERO);
    puppet.pins = [4.0, 12.0]
        .map(|x| {
            let mut pin = PuppetPin::new(PuppetPinKind::Position, "Pin", x + 16.0, 8.0);
            pin.rest = Some([x, 8.0]);
            pin
        })
        .to_vec();
    bent.puppet = Some(puppet);
    let mut blur = lumit_core::fx::builtins::instantiate("blur").unwrap();
    for p in &mut blur.params {
        match p.id.as_str() {
            "radius" => p.value = lumit_core::model::EffectValue::Float(Property::fixed(2.0)),
            "repeat_edge_pixels" => p.value = lumit_core::model::EffectValue::Bool(false),
            _ => {}
        }
    }
    let mut blurred = bent.clone();
    blurred.effects = vec![blur];
    let mut gated = solid(&mut doc, [1.0, 0.0, 0.0, 1.0], 64);
    gated.matte = Some(lumit_core::model::MatteRef {
        layer: blurred.id,
        channel: lumit_core::model::MatteChannel::Alpha,
        inverted: false,
        source: lumit_core::model::LayerInputSource::EffectsAndMasks,
    });
    let mut hidden = blurred.clone();
    hidden.switches.visible = false;
    for (name, layers) in [
        ("alone", vec![bent]),
        ("blurred", vec![blurred]),
        ("as a matte", vec![gated, hidden]),
    ] {
        doc.comp_mut(comp_id).unwrap().layers = layers;
        let doc = Arc::new(doc.clone());
        let (rgba, ..) = r.render_rgba(&doc, comp_id, 0, 1.0).unwrap();
        let red = |x: usize| rgba[(32 * 64 + x) * 4];
        assert!(red(48) > 240, "{name}: past the edge, {}", red(48));
        assert!(red(34) < 40, "{name}: where it was, {}", red(34));
        assert!(red(60) < 40, "{name}: past the bend, {}", red(60));
    }
}
