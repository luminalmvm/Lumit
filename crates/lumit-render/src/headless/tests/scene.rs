use super::*;

/// **A 2D layer inside a collapsed 3D precomp is seen by the camera**, on
/// the precomp's plane, and like any 2D layer it keeps its stack order, as
/// in After Effects. Pushed back to twice the camera's distance, the red
/// 32 px solid shows at 16 px, where drawn flat it filled 32. It stays over
/// the blue 3D card below it inside, though the card is nearer.
#[test]
fn a_2d_layer_in_a_collapsed_3d_precomp_is_seen_by_the_camera() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (base, _) = cards_scene(&[], 100.0);
    let mut doc = (*base).clone();
    let comp_id = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) => Some(c.id),
            _ => None,
        })
        .unwrap();
    let mut solid = |colour: [f32; 4]| {
        let def = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Solid".into(),
            colour: LinearColour(colour),
            width: 32,
            height: 32,
            extra: serde_json::Map::new(),
        }));
        matrix_layer("Solid", LayerKind::Solid { def }, 32, 32)
    };
    let flat = solid([1.0, 0.0, 0.0, 1.0]);
    let mut card = solid([0.0, 0.0, 1.0, 1.0]);
    card.switches.three_d = true;
    card.transform.position_z = Property::fixed(-64.0);
    let inner = push_comp(&mut doc, "Inner", 32, 32);
    doc.comp_mut(inner).unwrap().layers = vec![flat, card];
    let mut nested = matrix_layer("Nested", LayerKind::Precomp { comp: inner }, 32, 32);
    nested.switches.three_d = true;
    nested.switches.collapse = true;
    nested.transform.position_x = Property::fixed(32.0);
    nested.transform.position_y = Property::fixed(32.0);
    nested.transform.position_z = Property::fixed(128.0);
    doc.comp_mut(comp_id).unwrap().layers.push(nested);
    let (rgba, w, _) = r
        .render_rgba(&Arc::new(doc), comp_id, 0, 1.0)
        .expect("a frame");
    let at = |x: u32| &rgba[((32 * w + x) * 4) as usize..][..3];
    assert!(
        at(32)[0] > 200 && at(41)[2] > 200 && at(44)[2] < 50,
        "the red solid should show 16 px wide over the blue card, got {:?} {:?} {:?}",
        at(32),
        at(41),
        at(44)
    );
}

/// **The nearer 3D layer covers the farther one, wherever they sit in the
/// stack**, as in After Effects. Red is at the bottom but nearer the
/// camera. Drawn in stack order, blue would cover it.
#[test]
fn a_nearer_3d_layer_lower_in_the_stack_draws_in_front() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (doc, comp_id) = cards_scene(
        &[
            ([0.0, 0.0, 1.0, 1.0], 40.0, 0.0, false),
            ([1.0, 0.0, 0.0, 1.0], -40.0, 0.0, false),
        ],
        100.0,
    );
    let (rgba, w, _) = r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame");
    let i = ((32 * w + 32) * 4) as usize;
    assert!(
        rgba[i] > 200 && rgba[i + 2] < 50,
        "the centre should be the near red card, got {:?}",
        &rgba[i..i + 4]
    );
}

/// **3D layers that pass through each other cut where they meet**, as in
/// After Effects, and come out right at any opacity. Three see-through
/// cards crossing on one axis, which no order of the three can draw, must
/// match the same star built from six half cards that only touch.
#[test]
fn crossing_3d_layers_cut_through_each_other() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let colours = [
        [0.0, 0.0, 1.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
    ];
    let turn = |k: usize| -40.0 + 40.0 * (k % 3) as f64;
    let whole: Vec<_> = (0..3).map(|k| (colours[k], 0.0, turn(k), false)).collect();
    let halves: Vec<_> = (0..6)
        .map(|k| (colours[k % 3], 0.0, turn(k) + 180.0 * (k / 3) as f64, true))
        .collect();
    let mut frame = |cards: &[([f32; 4], f64, f64, bool)]| {
        let (doc, comp_id) = cards_scene(cards, 60.0);
        r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame").0
    };
    let (star, truth) = (frame(&whole), frame(&halves));
    let worst = star
        .iter()
        .zip(&truth)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(
        worst <= 2,
        "the cut star is {worst} levels off the one made of halves"
    );
}

/// **With no camera, 3D layers are seen through After Effects' default
/// camera**: pushed back, turned and cutting through each other exactly as
/// through a fresh camera layer.
#[test]
fn no_camera_draws_like_a_fresh_camera() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (doc, comp_id) = cards_scene(
        &[
            ([0.0, 0.0, 1.0, 1.0], 0.0, 0.0, false),
            ([1.0, 0.0, 0.0, 1.0], 0.0, 50.0, false),
            ([0.0, 1.0, 0.0, 1.0], 300.0, 0.0, false),
        ],
        100.0,
    );
    let mut fresh = (*doc).clone();
    let zoom = lumit_core::camera::default_zoom(64.0);
    let camera = &mut fresh.comp_mut(comp_id).unwrap().layers[0];
    camera.kind = LayerKind::Camera {
        zoom: Property::fixed(zoom),
        solve_link: None,
        correction_base: None,
        options: Box::new(lumit_core::camera_options::CameraOptions::fresh(
            zoom,
            (32.0, 32.0, 0.0),
        )),
    };
    camera.transform.position_z = Property::fixed(-zoom);
    let mut none = fresh.clone();
    none.comp_mut(comp_id).unwrap().layers.remove(0);
    let mut frame = |doc: Document| {
        let doc = Arc::new(doc);
        r.render_rgba(&doc, comp_id, 0, 1.0).expect("a frame").0
    };
    let seen = frame(fresh);
    assert_eq!(frame(none), seen);
}

/// **A camera and a light follow their parent**, the After Effects rig of
/// a camera on a turned 3D null.
///
/// The same scene is drawn through a camera and a light parented to the
/// null, then through an unparented pair holding the poses the null puts
/// them at, worked out here with the compositor's own matrices. The two
/// pictures match. Dropping the parent changes the picture, so a camera
/// that ignored its parent would fail. A two-node camera aims at its point
/// of interest read in the null's space too. The null is turned by an
/// expression on time, as a handheld rig's wiggle is, and placed by one
/// reading another layer, as a null linked to a scene marker is.
#[test]
fn a_camera_and_a_light_on_a_turned_null_see_what_their_poses_say() {
    use lumit_core::{
        camera_options::CameraOptions,
        model::{LightDef, LightKind},
    };
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (128u32, 64u32);
    let place = |l: &lumit_core::model::Layer| {
        let tr = &l.transform;
        let v = |p: &Property| p.value_at(0.0) as f32;
        glam::Mat4::from_cols_array_2d(&lumit_gpu::composite::place_matrix(
            (v(&tr.position_x), v(&tr.position_y)),
            (v(&tr.anchor_x), v(&tr.anchor_y)),
            (v(&tr.scale_x), v(&tr.scale_y)),
            v(&tr.rotation),
            v(&tr.position_z),
            v(&tr.rotation_x),
            v(&tr.rotation_y),
        ))
    };

    for two_node in [false, true] {
        let mut doc = Document::new();
        let comp_id = push_comp(&mut doc, "Scene", cw, ch);
        let mut solids = Vec::new();
        for (colour, (w, h), at, turn) in [
            ([0.25, 0.25, 0.25], (60, 40), (40.0, 32.0, 0.0), 20.0),
            ([0.05, 0.1, 0.3], (40, 40), (90.0, 30.0, 80.0), -30.0),
        ] {
            let id = Uuid::now_v7();
            doc.items.push(ProjectItem::Solid(SolidDef {
                id,
                name: "Card".into(),
                colour: LinearColour([colour[0], colour[1], colour[2], 1.0]),
                width: w,
                height: h,
                extra: serde_json::Map::new(),
            }));
            let mut l = matrix_layer("Card", LayerKind::Solid { def: id }, w, h);
            l.switches.three_d = true;
            l.transform.position_x = Property::fixed(at.0);
            l.transform.position_y = Property::fixed(at.1);
            l.transform.position_z = Property::fixed(at.2);
            l.transform.rotation_y = Property::fixed(turn);
            solids.push(l);
        }

        // A 100 px null, anchored in its middle as After Effects makes one.
        let mut null = matrix_layer("Null", LayerKind::Null, 100, 100);
        null.switches.three_d = true;
        null.transform.position_x = Property {
            animation: lumit_core::anim::Animation::Expression("layer(\"Marker\").x".into()),
            ..Property::fixed(0.0)
        };
        let mut marker = matrix_layer("Marker", LayerKind::Null, 100, 100);
        marker.transform.position_x = Property::fixed(64.0);
        null.transform.position_y = Property::fixed(32.0);
        null.transform.position_z = Property::fixed(10.0);
        null.transform.rotation_x = Property::fixed(10.0);
        null.transform.rotation_y = Property {
            animation: lumit_core::anim::Animation::Expression("-35.0 + time * 30.0".into()),
            ..Property::fixed(0.0)
        };
        null.transform.rotation = Property::fixed(15.0);
        let mut still = null.clone();
        still.transform.rotation_y = Property::fixed(-20.0);
        still.transform.position_x = Property::fixed(64.0);

        let mut camera = matrix_layer(
            "Camera",
            LayerKind::Camera {
                zoom: Property::fixed(150.0),
                solve_link: None,
                correction_base: None,
                options: Box::new(CameraOptions {
                    two_node,
                    ..CameraOptions::fresh(150.0, (55.0, 45.0, 0.0))
                }),
            },
            cw,
            ch,
        );
        camera.transform = TransformGroup::default();
        camera.transform.position_x = ramp(50.0, 60.0, 5);
        camera.transform.position_y = Property::fixed(50.0);
        camera.transform.position_z = Property::fixed(-150.0);
        camera.transform.rotation_x = Property::fixed(3.0);
        camera.transform.rotation_y = Property::fixed(-4.0);
        camera.transform.rotation = Property::fixed(6.0);

        let mut light = matrix_layer(
            "Light",
            LayerKind::Light {
                light: Box::new(LightDef {
                    kind: LightKind::Point,
                    falloff_px: Property::fixed(160.0),
                    ..LightDef::default()
                }),
            },
            cw,
            ch,
        );
        light.transform = TransformGroup::default();
        light.transform.position_x = Property::fixed(-10.0);
        light.transform.position_y = Property::fixed(110.0);
        light.transform.position_z = Property::fixed(-30.0);

        // Where the null puts the two, by the compositor's matrices. The
        // camera's local turn is its aim on a two-node camera.
        let mut seen = camera.clone();
        if two_node {
            let aim = lumit_core::camera::look_at(
                (51.0, 50.0, -150.0),
                (55.0, 45.0, 0.0),
                (3.0, -4.0, 6.0),
            )
            .expect("an aim");
            seen.transform.rotation_x = Property::fixed(aim.0);
            seen.transform.rotation_y = Property::fixed(aim.1);
            seen.transform.rotation = Property::fixed(aim.2);
            if let LayerKind::Camera { options, .. } = &mut seen.kind {
                options.two_node = false;
            }
        }
        seen.transform.position_x = Property::fixed(51.0);
        let world = |l: &lumit_core::model::Layer| {
            lumit_gpu::composite::unplace_matrix(
                (place(&still) * place(l)).to_cols_array_2d(),
                (0.0, 0.0),
            )
        };
        let put = |l: &mut lumit_core::model::Layer, at: lumit_gpu::composite::MbSample| {
            let tr = &mut l.transform;
            tr.position_x = Property::fixed(f64::from(at.position.0));
            tr.position_y = Property::fixed(f64::from(at.position.1));
            tr.position_z = Property::fixed(f64::from(at.z));
            tr.rotation_x = Property::fixed(f64::from(at.rotation_x_deg));
            tr.rotation_y = Property::fixed(f64::from(at.rotation_y_deg));
            tr.rotation = Property::fixed(f64::from(at.rotation_deg));
        };
        let at = world(&seen);
        put(&mut seen, at);
        let mut lit = light.clone();
        let at = world(&light);
        put(&mut lit, at);

        let mut draw = |camera: &lumit_core::model::Layer, light: &lumit_core::model::Layer| {
            let mut doc = doc.clone();
            let scene = doc.comp_mut(comp_id).unwrap();
            scene.layers = vec![camera.clone(), light.clone(), null.clone(), marker.clone()];
            scene.layers.extend(solids.iter().cloned());
            r.render_rgba(&Arc::new(doc), comp_id, 15, 1.0)
                .expect("a frame")
                .0
        };
        let mut on_null = (camera.clone(), light.clone());
        on_null.0.parent = Some(null.id);
        on_null.1.parent = Some(null.id);
        let parented = draw(&on_null.0, &on_null.1);
        let placed = draw(&seen, &lit);
        let unparented = draw(&camera, &light);
        let light_unparented = draw(&on_null.0, &light);

        let worst = |a: &[u8], b: &[u8]| {
            a.iter()
                .zip(b)
                .map(|(x, y)| x.abs_diff(*y))
                .max()
                .unwrap_or(0)
        };
        let off = |a: &[u8], b: &[u8]| {
            a.chunks(4)
                .zip(b.chunks(4))
                .filter(|(x, y)| worst(x, y) > 8)
                .count()
        };
        assert!(
            off(&placed, &unparented) > 200,
            "two_node {two_node}: the null moves too little to tell"
        );
        assert!(
            off(&parented, &light_unparented) > 100,
            "two_node {two_node}: the light on the null lights nothing differently"
        );
        // Edges land within f32 noise of each other, so a few pixels of
        // antialiasing may differ by a step or two.
        assert!(
            off(&parented, &placed) <= 8,
            "two_node {two_node}: the parented camera and light drew {} pixels off \
             the poses their null puts them at",
            off(&parented, &placed)
        );
    }
}

#[test]
fn a_mirrored_or_turned_card_is_lit_on_the_side_that_shows() {
    use lumit_core::model::{LightDef, LightKind};
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut doc = Document::new();
    let comp_id = push_comp(&mut doc, "Scene", 64, 64);
    let card = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: card,
        name: "Card".into(),
        colour: LinearColour([0.1, 0.1, 0.1, 1.0]),
        width: 40,
        height: 40,
        extra: serde_json::Map::new(),
    }));
    let kind = LayerKind::Light {
        light: Box::new(LightDef {
            kind: LightKind::Point,
            falloff_px: Property::fixed(400.0),
            ..LightDef::default()
        }),
    };
    let mut light = matrix_layer("Light", kind, 64, 64);
    light.transform = TransformGroup::default();
    light.transform.position_x = Property::fixed(32.0);
    light.transform.position_y = Property::fixed(32.0);
    let mut middle = |three_d: bool, scale: f64, turn: f64, light_z: f64| {
        let mut l = matrix_layer("Card", LayerKind::Solid { def: card }, 40, 40);
        l.switches.three_d = three_d;
        l.transform.position_x = Property::fixed(32.0);
        l.transform.position_y = Property::fixed(32.0);
        l.transform.scale_x = Property::fixed(scale);
        l.transform.rotation_y = Property::fixed(turn);
        let mut light = light.clone();
        light.transform.position_z = Property::fixed(light_z);
        let mut doc = doc.clone();
        doc.comp_mut(comp_id).unwrap().layers = vec![light, l];
        let frame = r.render_rgba(&Arc::new(doc), comp_id, 0, 1.0).unwrap().0;
        frame[(32 * 64 + 32) * 4]
    };
    let plain = middle(true, 100.0, 0.0, -60.0);
    let unlit = middle(true, 100.0, 0.0, 60.0);
    assert!(plain > unlit + 20, "{plain} beside {unlit}");
    for (three_d, scale, turn) in [(true, -100.0, 0.0), (true, 100.0, 180.0)] {
        assert!(middle(three_d, scale, turn, -60.0).abs_diff(plain) <= 1);
        assert!(middle(three_d, scale, turn, 60.0).abs_diff(unlit) <= 1);
    }
    let flat = middle(false, 100.0, 0.0, -60.0);
    assert!(middle(false, -100.0, 0.0, -60.0).abs_diff(flat) <= 1);
}
