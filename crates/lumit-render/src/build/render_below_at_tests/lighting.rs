use super::*;

// An expression-driven text layer must actually rasterise the line the
// expression works out, at the time the frame is being drawn — otherwise
// the feature is a document field the picture never reads. The two times
// give lines of different lengths, so the raster's own size proves it
// without inspecting glyphs.
#[test]
fn expression_driven_text_rasterises_the_line_at_this_time() {
    let mut l = text_layer(0.0);
    if let LayerKind::Text { document } = &mut l.kind {
        document.expression = Some("time * 100000".into());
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
        id: Uuid::now_v7(),
        name: "c".into(),
        width: 320,
        height: 180,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![l],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let doc = Document::new();
    let pixels: HashMap<Uuid, &CompLayerPixels> = HashMap::new();

    let width_at = |t: f64| {
        let mut visited = vec![comp.id];
        let draws = build_comp_draws(
            &std::sync::Arc::new(doc.clone()),
            &comp,
            t,
            &pixels,
            &mut visited,
        );
        match &draws.first().expect("one draw").source {
            DrawSource::Pixels { tex_w, .. } => *tex_w,
            _ => panic!("a text layer draws its own pixels"),
        }
    };

    assert!(width_at(5.0) > width_at(0.0));
    assert_eq!(width_at(5.0), width_at(5.0), "and it is deterministic");
}

/// A Light layer in a comp must actually change the picture — and a comp
/// with no lights must render byte-for-byte as it did before lighting
/// existed (docs/06). The second half is the compatibility promise:
/// every project ever saved has no Light layers, and none of them may
/// shift by a byte.
///
/// Also pinned here: the Accepts lights switch really switches off. That
/// is the escape hatch a compositor reaches for when a layer must not be
/// touched, and a switch that quietly does nothing is worse than none.
#[test]
fn a_light_layer_lights_the_comp_and_no_lights_changes_nothing() {
    use lumit_core::model::{LightDef, LightKind};

    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return;
    };
    let engine = ctx.colour();
    let compositor = ctx.compositor();
    let fx = ctx.fx();
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = Realiser {
        ctx: ctx.clone_handle(),
        engine,
        compositor,
        fx,
        lut_cache: &lut_cache,
        fx_cache: &fx_cache,
        render_scale: 1.0,
        samples: 1,
        profiler: None,
        colour_inputs: None,
        colour_config: None,
        flow: None,
        late_clones: None,
        graph_reach: None,
    };
    let mut light = text_layer(160.0);
    light.kind = LayerKind::Light {
        light: Box::new(LightDef {
            kind: LightKind::Area,
            size: [Property::fixed(240.0), Property::fixed(160.0)],
            ..LightDef::default()
        }),
    };
    light.transform.position_z = Property::fixed(-200.0);

    let comp_with = |layers: Vec<Layer>| Composition {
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
        name: "c".into(),
        width: 320,
        height: 180,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour([0.1, 0.1, 0.1, 1.0]),
        work_area: None,
        layers,
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let doc = std::sync::Arc::new(Document::new());
    let pixels: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
    let t = 0.3;
    let render = |comp: &Composition| {
        let mut visited = vec![comp.id];
        let draws = build_comp_draws(&doc, comp, t, &pixels, &mut visited);
        let tex = realiser.realise(
            comp.camera_pose(t),
            comp.width,
            comp.height,
            comp.background.0.map(f64::from),
            &draws,
        );
        engine
            .readback8(
                &ctx,
                &engine.display(&ctx, &tex, lumit_gpu::DisplayParams::NEUTRAL),
            )
            .unwrap()
    };

    let subject = text_layer(160.0);
    let dark = render(&comp_with(vec![subject.clone()]));
    let dark_again = render(&comp_with(vec![subject.clone()]));
    assert_eq!(
        dark, dark_again,
        "a comp with no lights is deterministic, as it always was"
    );

    let lit = render(&comp_with(vec![subject.clone(), light.clone()]));
    assert_ne!(dark, lit, "a Light layer must actually light the comp");
    assert!(
        lit.iter().zip(&dark).all(|(a, b)| a >= b),
        "light adds, so no channel may come out darker than it went in"
    );

    let mut unlit_subject = subject.clone();
    unlit_subject.switches.accepts_lights = false;
    let unlit = render(&comp_with(vec![unlit_subject, light]));
    assert_eq!(
        dark, unlit,
        "Accepts lights off must render byte-identically to no light at all"
    );
}

/// A plain solid is drawn from a small tile, which is no picture to light:
/// a spot falling on one must come out as it does on the same solid made
/// full size by a mask that covers it, and not as the tile's light
/// stretched over the layer.
#[test]
fn a_lit_plain_solid_is_lit_at_its_own_size() {
    use lumit_core::model::{LightDef, LightKind, ProjectItem, SolidDef};

    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return;
    };
    let engine = ctx.colour();
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = Realiser {
        ctx: ctx.clone_handle(),
        engine,
        compositor: ctx.compositor(),
        fx: ctx.fx(),
        lut_cache: &lut_cache,
        fx_cache: &fx_cache,
        render_scale: 1.0,
        samples: 1,
        profiler: None,
        colour_inputs: None,
        colour_config: None,
        flow: None,
        late_clones: None,
        graph_reach: None,
    };
    let (w, h) = (320u32, 180u32);
    let def = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "grey".into(),
        colour: LinearColour([0.2, 0.2, 0.2, 1.0]),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let doc = std::sync::Arc::new(doc);

    let mut spot = text_layer(100.0);
    spot.kind = LayerKind::Light {
        light: Box::new(LightDef {
            kind: LightKind::Spot,
            cone_angle: Property::fixed(40.0),
            ..LightDef::default()
        }),
    };
    spot.transform.position_y = Property::fixed(90.0);
    spot.transform.position_z = Property::fixed(-150.0);
    let solid = |masked: bool| {
        let mut l = text_layer(f64::from(w) / 2.0);
        l.kind = LayerKind::Solid { def };
        l.transform.anchor_x = Property::fixed(f64::from(w) / 2.0);
        l.transform.anchor_y = Property::fixed(f64::from(h) / 2.0);
        l.transform.position_y = Property::fixed(f64::from(h) / 2.0);
        if masked {
            l.masks.push(lumit_core::mask::Mask::rectangle(
                0.0,
                0.0,
                f64::from(w),
                f64::from(h),
            ));
        }
        l
    };
    let render = |layers: Vec<Layer>| {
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
            id: Uuid::now_v7(),
            name: "c".into(),
            width: w,
            height: h,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(10, 1).unwrap()),
            background: LinearColour([0.0, 0.0, 0.0, 1.0]),
            work_area: None,
            layers,
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        let pixels: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
        let mut visited = vec![comp.id];
        let draws = build_comp_draws(&doc, &comp, 0.0, &pixels, &mut visited);
        let tex = realiser.realise(None, w, h, [0.0, 0.0, 0.0, 1.0], &draws);
        engine
            .readback8(
                &ctx,
                &engine.display(&ctx, &tex, lumit_gpu::DisplayParams::NEUTRAL),
            )
            .unwrap()
    };

    let plain = render(vec![spot.clone(), solid(false)]);
    let masked = render(vec![spot.clone(), solid(true)]);
    assert_ne!(plain, render(vec![solid(false)]), "the spot lights it");
    // The mask's own antialiased edge is the one place the two may
    // differ, so the outermost pixels are left out.
    let worst = (2..h - 2)
        .flat_map(|y| (2..w - 2).map(move |x| ((y * w + x) * 4) as usize))
        .flat_map(|i| (0..3).map(move |c| i + c))
        .map(|i| plain[i].abs_diff(masked[i]))
        .max()
        .unwrap_or(0);
    assert!(worst <= 1, "a plain solid lit as a tile, {worst}/255 off");
}

#[test]
fn a_card_casts_its_shadow_and_only_hides_the_card() {
    use lumit_core::model::{LightDef, LightKind, Material, ProjectItem, ShadowMode, SolidDef};

    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return;
    };
    let engine = ctx.colour();
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = Realiser {
        ctx: ctx.clone_handle(),
        engine,
        compositor: ctx.compositor(),
        fx: ctx.fx(),
        lut_cache: &lut_cache,
        fx_cache: &fx_cache,
        render_scale: 1.0,
        samples: 1,
        profiler: None,
        colour_inputs: None,
        colour_config: None,
        flow: None,
        late_clones: None,
        graph_reach: None,
    };
    let (w, h) = (320u32, 180u32);
    let mut doc = Document::new();
    let mut solid = |size: (u32, u32), rgb: [f32; 3]| {
        let def = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "grey".into(),
            colour: LinearColour([rgb[0], rgb[1], rgb[2], 1.0]),
            width: size.0,
            height: size.1,
            extra: serde_json::Map::new(),
        }));
        def
    };
    let (floor_def, card_def) = (
        solid((w, h), [0.5, 0.5, 0.5]),
        solid((80, 60), [0.9, 0.1, 0.05]),
    );
    let doc = std::sync::Arc::new(doc);
    let mut light = text_layer(40.0);
    light.kind = LayerKind::Light {
        light: Box::new(LightDef {
            kind: LightKind::Point,
            casts_shadows: true,
            ..LightDef::default()
        }),
    };
    light.transform.position_y = Property::fixed(90.0);
    light.transform.position_z = Property::fixed(-200.0);
    let card_layer = |def: Uuid, size: (u32, u32), z: f64, casts, accepts, through| {
        let mut l = text_layer(f64::from(w) / 2.0);
        l.kind = LayerKind::Solid { def };
        l.switches.three_d = true;
        l.transform.anchor_x = Property::fixed(f64::from(size.0) / 2.0);
        l.transform.anchor_y = Property::fixed(f64::from(size.1) / 2.0);
        l.transform.position_y = Property::fixed(f64::from(h) / 2.0);
        l.transform.position_z = Property::fixed(z);
        l.transform.material = Box::new(Material {
            casts_shadows: casts,
            accepts_shadows: accepts,
            light_transmission: Property::fixed(through),
            ..Material::default()
        });
        l
    };
    let render = |casts: ShadowMode, floor_takes: ShadowMode, through: f64| {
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
            id: Uuid::now_v7(),
            name: "c".into(),
            width: w,
            height: h,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(10, 1).unwrap()),
            background: LinearColour([0.2, 0.2, 0.2, 1.0]),
            work_area: None,
            layers: vec![
                light.clone(),
                card_layer(card_def, (80, 60), -80.0, casts, ShadowMode::On, through),
                card_layer(floor_def, (w, h), 0.0, ShadowMode::Off, floor_takes, 0.0),
            ],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        let pixels: HashMap<Uuid, &CompLayerPixels> = HashMap::new();
        let mut visited = vec![comp.id];
        let draws = build_comp_draws(&doc, &comp, 0.0, &pixels, &mut visited);
        let tex = realiser.realise(None, w, h, [0.2, 0.2, 0.2, 1.0], &draws);
        engine
            .readback8(
                &ctx,
                &engine.display(&ctx, &tex, lumit_gpu::DisplayParams::NEUTRAL),
            )
            .unwrap()
    };

    let none = render(ShadowMode::Off, ShadowMode::On, 0.0);
    let cast = render(ShadowMode::On, ShadowMode::On, 0.0);
    let only = render(ShadowMode::Only, ShadowMode::On, 0.0);
    assert_ne!(none, cast, "the card's shadow falls on the floor");
    assert!(
        cast.iter().zip(&none).all(|(a, b)| a <= b),
        "a shadow only ever takes light away"
    );
    assert_ne!(only, cast, "Only hides the card");
    assert_eq!(
        cast,
        render(ShadowMode::On, ShadowMode::On, 0.0),
        "deterministic"
    );
    assert_eq!(
        none,
        render(ShadowMode::On, ShadowMode::Off, 0.0),
        "a floor that takes no shadows is lit as if none were cast"
    );
    let tinted = render(ShadowMode::On, ShadowMode::Only, 100.0);
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        tinted[i..i + 4].to_vec()
    };
    let plate = at(10, 170);
    assert!(
        plate[0] == plate[1] && plate[1] == plate[2] && plate[0] > 100,
        "{plate:?}"
    );
    let red = at(260, 90);
    assert!(
        red[0] <= plate[0] && red[0] > red[1] + 60 && red[1] < 40 && red[2] < 40,
        "red where the light comes through the card: {red:?} over {plate:?}"
    );
}
