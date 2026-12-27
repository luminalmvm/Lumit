use super::*;

fn comp() -> Composition {
    use crate::time::{Duration, FrameRate, Rational};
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
        id: uuid::Uuid::now_v7(),
        name: "Smoke".into(),
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(30, 1).unwrap()),
        background: crate::model::LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

#[test]
fn looks_and_moves_keep_the_walk_and_physics_rename_it() {
    let e = crate::fx::builtins::instantiate(MATCH_NAME).unwrap();
    for id in LOOK_ROWS {
        assert!(e.params.iter().any(|p| p.id == *id), "no row {id}");
    }
    let layer = crate::edits::base_layer(
        "Smoke".into(),
        LayerKind::Null,
        crate::time::Rational::new(1, 1).unwrap(),
        Default::default(),
    );
    let (mut c, doc) = (comp(), Document::new());
    c.layers = vec![layer.clone()];
    let name = |e: &EffectInstance, l: &Layer| definition(&doc, &c, l, e);
    let walk = name(&e, &layer);
    let set = |id: &str, v: f64| {
        let mut e = e.clone();
        e.params.iter_mut().find(|p| p.id == id).unwrap().value =
            EffectValue::Float(crate::anim::Property::fixed(v));
        e
    };
    assert_eq!(walk, name(&set("fire_brightness", 9.0), &layer));
    assert_ne!(walk, name(&set("buoyancy", 9.0), &layer));
    let mut moved = layer.clone();
    moved.transform.position_x = crate::anim::Property::fixed(400.0);
    assert_eq!(walk, name(&e, &moved));
    let mut scaled = layer.clone();
    scaled.transform.scale_x = crate::anim::Property::fixed(50.0);
    assert_ne!(walk, name(&e, &scaled), "a different shape of grid");
    let mut source = layer.clone();
    source.id = uuid::Uuid::now_v7();
    source.effects = vec![crate::fx::builtins::instantiate("particulate").unwrap()];
    let mut fed = e.clone();
    for (id, v) in [
        ("emit_from", EffectValue::Choice(1)),
        ("emit_layer", EffectValue::Layer(Some(source.id))),
    ] {
        fed.params.iter_mut().find(|p| p.id == id).unwrap().value = v;
    }
    c.layers.push(source);
    let lit = definition(&doc, &c, &layer, &fed);
    c.layers[1].effects[0].enabled = false;
    assert_ne!(lit, definition(&doc, &c, &layer, &fed), "a muted source");
}

#[test]
fn a_walk_is_renamed_by_what_its_expressions_read() {
    use crate::anim::{Animation, Property};
    let layer = |name: &str| {
        crate::edits::base_layer(
            name.into(),
            LayerKind::Null,
            crate::time::Rational::new(1, 1).unwrap(),
            Default::default(),
        )
    };
    let read = Property {
        animation: Animation::Expression("thisComp.layer(3).transform.rotation".into()),
        ..Property::fixed(0.0)
    };
    let (mut c, doc) = (comp(), Document::new());
    c.layers = vec![layer("Emitter"), layer("Wall"), layer("Control")];
    for effect in [MATCH_NAME, "particulate"] {
        let mut e = crate::fx::builtins::instantiate(effect).unwrap();
        let hits = match effect {
            MATCH_NAME => "collide_with",
            _ => "physical_collide_with",
        };
        let wall = EffectValue::Layer(Some(c.layers[1].id));
        e.params.iter_mut().find(|p| p.id == hits).unwrap().value = wall;
        let renamed = |c: &Composition| {
            let name = |c: &Composition| match effect {
                MATCH_NAME => definition(&doc, c, &c.layers[0], &e),
                _ => crate::fx::points::stepped::sim::definition(&doc, c, &c.layers[0], &e),
            };
            let mut turned = c.clone();
            turned.layers[2].transform.rotation = Property::fixed(30.0);
            name(c) != name(&turned)
        };
        assert!(!renamed(&c), "{effect}: nothing reads the control");
        let mut placed = c.clone();
        placed.layers[1].transform.position_x = read.clone();
        assert!(renamed(&placed), "{effect}: the wall follows it");
    }
    let mut e = crate::fx::builtins::instantiate(MATCH_NAME).unwrap();
    let row = e.params.iter_mut().find(|p| p.id == "buoyancy").unwrap();
    row.value = EffectValue::Float(read);
    let was = definition(&doc, &c, &c.layers[0], &e);
    c.layers[2].transform.rotation = Property::fixed(30.0);
    assert_ne!(
        was,
        definition(&doc, &c, &c.layers[0], &e),
        "a row reads it"
    );
}

#[test]
fn the_collision_rows_find_what_the_gas_goes_round() {
    let layer = |kind| {
        let start = crate::time::Rational::new(1, 1).unwrap();
        let mut l = crate::edits::base_layer("Layer".into(), kind, start, Default::default());
        l.switches.three_d = true;
        l
    };
    let mut c = comp();
    let wall = layer(LayerKind::Solid {
        def: uuid::Uuid::now_v7(),
    });
    c.layers = vec![layer(LayerKind::Null), wall.clone()];
    let owner = c.layers[0].id;
    let hit = |id: &str, v: EffectValue| {
        let mut e = crate::fx::builtins::instantiate(MATCH_NAME).unwrap();
        e.params.iter_mut().find(|p| p.id == id).unwrap().value = v;
        solid_layers(&c, &e, owner)
            .map(|l| l.id)
            .collect::<Vec<_>>()
    };
    assert!(hit("collide_all", EffectValue::Bool(false)).is_empty());
    assert_eq!(hit("collide_all", EffectValue::Bool(true)), [wall.id]);
    assert_eq!(
        hit("collide_with", EffectValue::Layer(Some(wall.id))),
        [wall.id]
    );
}

fn read(e: &EffectInstance, c: &Composition, doc: &Document) -> (Smoke, Grid) {
    let context = std::sync::Arc::new(crate::expression::ExpressionContext {
        document: std::sync::Arc::new(doc.clone()),
        comp: None,
        layer: None,
        comp_time: 0.0,
        current_depth: 0,
        inputs: None,
    });
    let stack = crate::fx::resolved::resolve_instance(
        e,
        &Default::default(),
        0.0,
        2000.0,
        1.0,
        &crate::fx::markers::MarkerContext::NONE,
        context,
    );
    let layer = crate::edits::base_layer(
        "Smoke".into(),
        LayerKind::Null,
        crate::time::Rational::new(1, 1).unwrap(),
        Default::default(),
    );
    let rows = Smoke::read(stack.get(0).unwrap().params);
    (rows, grid(doc, c, &layer, e))
}

#[test]
fn detail_lasts_as_long_as_the_gas_is_calm() {
    let (c, doc) = (comp(), Document::new());
    let physics = |name: &str| {
        let mut e = crate::fx::builtins::instantiate(MATCH_NAME).unwrap();
        let def = crate::fx::builtins::def(MATCH_NAME).unwrap();
        let preset = def.presets().iter().find(|p| p.name == name).unwrap();
        let zero = crate::time::Rational::new(0, 1).unwrap();
        crate::fx::presets::apply(&mut e, preset, zero, (1920.0, 1080.0));
        let (rows, g) = read(&e, &c, &doc);
        numbers::physics(&rows, &g)
    };
    let settled = |p: &numbers::Physics, fed| {
        (0..900).fold(0.0, |life, _| {
            numbers::detail_life(life, fed, p, 1.0 / 60.0)
        })
    };
    let (fire, fog) = (physics("Bonfire"), physics("Ground fog"));
    assert!(settled(&fire, true) < 0.6 * settled(&fog, true));
    assert!(settled(&fire, false) >= settled(&fog, true));
    let calm = settled(&fire, false);
    assert!(numbers::detail_life(calm, true, &fire, 1.0 / 60.0) < 0.5 * calm);
    assert_eq!(numbers::starts_again(0.98, 1.01), [true, false]);
    assert_eq!(numbers::starts_again(1.48, 1.51), [false, true]);
}

#[test]
fn every_preset_stays_in_range_and_gives_finite_numbers() {
    use crate::fx::presets::{apply, PresetValue};
    use crate::fx::schema::ParamKind;
    let def = crate::fx::builtins::def(MATCH_NAME).unwrap();
    let (c, doc) = (comp(), Document::new());
    for preset in def.presets() {
        for (id, value) in preset.values {
            let row = def.schema().params.iter().find(|p| p.id == *id).unwrap();
            let ParamKind::Slider { range, .. } = row.kind else {
                continue;
            };
            let inside = |v: f64| v >= range.0 && v <= range.1;
            match value {
                PresetValue::Float(v) => assert!(inside(*v), "{id}"),
                PresetValue::KeysOut(k) | PresetValue::Keys(k) => {
                    assert!(k.iter().all(|(_, v)| inside(*v)), "{id}");
                }
                _ => {}
            }
        }
        let mut e = crate::fx::builtins::instantiate(MATCH_NAME).unwrap();
        let zero = crate::time::Rational::new(0, 1).unwrap();
        apply(&mut e, preset, zero, (1920.0, 1080.0));
        let (rows, g) = read(&e, &c, &doc);
        let p = numbers::physics(&rows, &g);
        let (emitter, patch) = (2.0 * p.reach[0] / 96.0, 0.25 / p.more[2]);
        let split = p.more[1] < 0.75 || emitter > 2.5 * patch;
        assert!(split, "one gap can put {} out", preset.name);
        let l = numbers::look(&rows, 512.0, 1.0);
        let numbers = [
            p.wind, p.middle, p.reach, p.jet, p.motion, p.turb, p.burn, p.fade, p.more, p.seed,
        ];
        let numbers = numbers
            .as_flattened()
            .iter()
            .chain(&p.emit)
            .chain(&p.sparks);
        let looks = [
            l.thickness,
            l.fire_gain,
            l.fire_light,
            l.base_gain,
            l.ember_gain,
        ];
        assert!(
            numbers.chain(&looks).all(|n| n.is_finite()),
            "{}",
            preset.name
        );
    }
}

#[test]
fn embers_come_at_their_rate_however_the_frames_fall() {
    let steps = |dt: f64| -> u32 {
        let n = (4.0 / dt).round() as u32;
        (0..n)
            .map(|k| numbers::embers_born(70.0, f64::from(k) * dt, f64::from(k + 1) * dt))
            .sum()
    };
    assert_eq!([steps(0.04), steps(0.01), steps(0.5)], [280; 3]);
}

#[test]
fn a_grid_keeps_the_shape_of_its_box() {
    let e = crate::fx::builtins::instantiate(MATCH_NAME).unwrap();
    let layer = crate::edits::base_layer(
        "Smoke".into(),
        LayerKind::Null,
        crate::time::Rational::new(1, 1).unwrap(),
        Default::default(),
    );
    let g = grid(&Document::new(), &comp(), &layer, &e);
    assert_eq!(g.cells, [192, 108, 108]);
    assert_eq!(g.cell_px, 10.0);
    assert_eq!(numbers::air_cells(&g), [96, 54, 54]);
}
