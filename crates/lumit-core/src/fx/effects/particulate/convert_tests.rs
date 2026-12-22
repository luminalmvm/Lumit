use super::rows_classic_emitter::ClassicEmitter;
use super::rows_classic_motion::ClassicMotion;
use super::rows_classic_particle::ClassicParticle;
use super::rows_classic_render::ClassicRender;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::fx::builtins::{default_param_value, instantiate, migrate_in, schema};
use crate::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
use crate::model::{EffectInstance, EffectValue};
use crate::time::Rational;
use uuid::Uuid;

fn classic() -> EffectInstance {
    let mut e = instantiate("particulate").unwrap();
    e.effect.version = 1;
    e.params.retain(|p| p.id != "engine");
    e
}

fn set(e: &mut EffectInstance, id: &str, value: EffectValue) {
    e.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
}

fn keys(a: f64, b: f64) -> Property {
    let key = |s, value, interp_in, interp_out| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in,
        interp_out,
    };
    let ease = |speed| SideInterp::Bezier {
        speed,
        influence: 0.3,
    };
    Property {
        animation: Animation::Keyframed(vec![
            key(0, a, SideInterp::Linear, ease(10.0)),
            key(1, b, ease(-5.0), SideInterp::Linear),
        ]),
        extra: serde_json::Map::new(),
    }
}

fn float(e: &EffectInstance, id: &str) -> Property {
    match e.param(id) {
        Some(EffectValue::Float(p)) => p.clone(),
        other => panic!("{id} is {other:?}"),
    }
}

fn listed(e: &EffectInstance, list: &str) -> Vec<String> {
    serde_json::from_value(e.extra["classic"][list].clone()).unwrap_or_default()
}

fn open(effects: &mut [EffectInstance]) {
    migrate_in(effects, (1920.0, 1080.0), (1920.0, 1080.0), &|_, _| false);
}

#[test]
fn a_classic_particulate_converts_once_and_says_what_it_lost() {
    let mut streak = classic();
    set(&mut streak, "mode", EffectValue::Choice(2));
    set(
        &mut streak,
        "streak_length",
        EffectValue::Float(keys(0.05, 0.2)),
    );
    super::convert::to_physical_at(
        &mut streak,
        1080.0,
        Some(crate::time::FrameRate::new(60, 1).unwrap()),
    );
    let length = float(&streak, "ribbon_length");
    assert_eq!((length.value_at(0.0), length.value_at(1.0)), (4.0, 13.0));
    let mut e = classic();
    let rows = [
        &ClassicEmitter::ROWS[..],
        &ClassicParticle::ROWS[..],
        &ClassicMotion::ROWS[..],
        &ClassicRender::ROWS[..],
    ];
    let declared = schema("particulate").unwrap().params;
    let top = declared
        .iter()
        .filter(|p| ["simulate", "sub_steps"].contains(&p.id));
    for row in rows.iter().flat_map(|r| r.iter()).chain(top) {
        let off = match default_param_value(&row.kind).unwrap() {
            EffectValue::Float(p) => EffectValue::Float(Property::fixed(p.value_at(0.0) + 1.0)),
            EffectValue::Choice(c) => EffectValue::Choice(u32::from(c == 0)),
            EffectValue::Bool(b) => EffectValue::Bool(!b),
            EffectValue::Colour(_) => EffectValue::Colour([0.5; 4].map(Property::fixed)),
            EffectValue::Curve(_) => EffectValue::Curve(vec![[0.0, 0.5], [1.0, 0.25]]),
            EffectValue::Layer(_) => EffectValue::Layer(Some(Uuid::now_v7())),
            EffectValue::MaskPath(_) => EffectValue::MaskPath(Some(Uuid::now_v7())),
            other => other,
        };
        set(&mut e, row.id, off);
    }
    set(&mut e, "emit_rate", EffectValue::Float(keys(100.0, 300.0)));
    set(&mut e, "gravity", EffectValue::Float(keys(0.0, 600.0)));
    set(&mut e, "direction", EffectValue::Float(keys(-90.0, 0.0)));
    set(&mut e, "blend", EffectValue::Choice(3));
    let saved = e.params.clone();

    open(std::slice::from_mut(&mut e));
    assert_eq!(e.effect.version, 2);
    assert!(e.param("engine").is_none());
    assert_eq!(e.param("blend"), Some(&EffectValue::Choice(3)));
    assert_eq!(float(&e, "physical_rate"), keys(100.0, 300.0));
    let k = 100.0 / (9.81 * 600.0);
    let Animation::Keyframed(g) = float(&e, "motion_gravity").animation else {
        panic!("gravity keeps its keys");
    };
    assert!((g[1].value - 600.0 * k).abs() < 1e-9);
    assert!(
        matches!(g[0].interp_out, SideInterp::Bezier { speed, .. } if (speed - 10.0 * k).abs() < 1e-9)
    );
    let Animation::Keyframed(d) = float(&e, "emitter_direction").animation else {
        panic!("direction keeps its keys");
    };
    assert_eq!((d[0].value, d[1].value), (0.0, 90.0));
    assert!(matches!(d[0].interp_out, SideInterp::Bezier { speed, .. } if speed == 10.0));
    let kinds: Vec<_> = ["force_kind", "force_2_kind", "force_3_kind"]
        .iter()
        .map(|id| e.param(id).cloned())
        .collect();
    let choice = |c| Some(EffectValue::Choice(c));
    assert_eq!(kinds, [choice(1), choice(3), choice(2)]);
    let lost = listed(&e, "lost");
    assert!(lost.is_empty(), "{lost:?}");
    assert_eq!(float(&e, "event_life"), Property::fixed(1.5));
    assert_eq!(float(&e, "emitter_turn"), Property::fixed(1.0));
    let kept: Vec<crate::model::EffectParam> =
        serde_json::from_value(e.extra["classic"]["rows"].clone()).unwrap();
    assert!(saved.iter().all(|p| kept.contains(p)), "every row as saved");

    let once = e.clone();
    open(std::slice::from_mut(&mut e));
    assert_eq!(e, once, "a second open changes nothing");
}

#[test]
fn saved_flight_sparks_feather_and_density_keep_their_animation_and_placement() {
    let mut flight = classic();
    set(&mut flight, "simulate", EffectValue::Bool(true));
    set(
        &mut flight,
        "sparks",
        EffectValue::Float(Property::fixed(4.0)),
    );
    set(&mut flight, "sparks_from", EffectValue::Choice(2));
    set(
        &mut flight,
        "spark_life",
        EffectValue::Float(keys(0.5, 2.0)),
    );
    set(&mut flight, "feather", EffectValue::Float(keys(20.0, 85.0)));
    let mut density = classic();
    set(
        &mut density,
        "density_layer",
        EffectValue::Layer(Some(Uuid::now_v7())),
    );
    set(
        &mut density,
        "density_layer_placement",
        EffectValue::Choice(2),
    );
    let mut saved = [flight, density];
    open(&mut saved);
    assert_eq!(float(&saved[0], "trail_grain_life"), keys(0.5, 2.0));
    assert_eq!(float(&saved[0], "particle_feather"), keys(20.0, 85.0));
    assert_eq!(
        saved[0].param("particle_edge"),
        Some(&EffectValue::Choice(2))
    );
    assert_eq!(
        saved[1].param("density_placement"),
        Some(&EffectValue::Choice(2))
    );
    assert_eq!(
        saved[1].param("emitter_density"),
        Some(&EffectValue::Bool(true))
    );
    let mut previous = saved[1].clone();
    previous.effect.version = 2;
    previous.params.push(crate::model::EffectParam::new(
        "engine",
        EffectValue::Choice(0),
    ));
    open(std::slice::from_mut(&mut previous));
    assert!(previous.param("engine").is_none());
    assert_eq!(
        previous.param("density_placement"),
        Some(&EffectValue::Choice(2))
    );
}

#[test]
fn a_wired_trigger_still_drives_after_open() {
    let mut driver = instantiate("math").unwrap();
    set(&mut driver, "a", EffectValue::Float(Property::fixed(600.0)));
    let mut effects = vec![classic()];
    let id = effects[0].id;
    let node = driver.id;
    let wire = |port: &str| Edge {
        from: OutputRef::Driver {
            node,
            port: "value".into(),
        },
        to: InputRef::Param {
            node: NodeRef::Effect(id),
            port: port.into(),
        },
    };
    let mut graph = LayerGraph {
        edges: vec![
            wire("trigger"),
            wire("gravity"),
            wire("direction"),
            wire("wind_x"),
        ],
        nodes: vec![driver],
        ..LayerGraph::default()
    };

    open(&mut effects);
    super::converted::prune(&mut graph, &mut effects);
    assert!(graph.edges.contains(&wire("emit_trigger")));
    let values = crate::fx::drivers::resolve_drivers(
        &graph,
        0.0,
        std::sync::Arc::new(crate::expression::ExpressionContext::detached()),
        None,
    );
    let at = |id: &str| {
        values
            .param(
                NodeRef::Effect(effects[0].id),
                crate::fx::params::ParamId::new(id),
            )
            .unwrap()
            .as_f32()
    };
    assert!((at("motion_gravity") - 100.0 / 9.81).abs() < 0.001);
    assert_eq!(at("emitter_direction"), 690.0);
    assert_eq!(listed(&effects[0], "wires"), ["wind_x"]);
    let again = graph.clone();
    super::converted::prune(&mut graph, &mut effects);
    assert_eq!(graph, again);
}

#[test]
fn a_copied_layer_keeps_its_systems_together() {
    use super::systems::{part_of, set_part_of};
    use crate::edits::{new_comp_ops, null_layer, CompSettings};
    use crate::model::Document;
    use crate::ops::{apply, Op};

    let mut doc = Document::new();
    let (comp, ops) = new_comp_ops(&doc, CompSettings::default(), None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let mut copy = null_layer(doc.comp(comp).unwrap());
    let head = instantiate("particulate").unwrap();
    let mut member = instantiate("particulate").unwrap();
    set_part_of(&mut member, Some(head.id));
    copy.effects = vec![head, member];
    for e in &mut copy.effects {
        e.id = Uuid::now_v7();
    }
    let add = Op::AddLayer {
        comp,
        index: 0,
        layer: Box::new(copy),
    };
    apply(&mut doc, &add).unwrap();
    let effects = &doc.comp(comp).unwrap().layers[0].effects;
    assert_eq!(part_of(&effects[1]), Some(effects[0].id));
}

#[test]
fn an_expression_converts_with_its_row_or_is_listed() {
    let expr = |s: &str| Property {
        animation: Animation::Expression(s.to_owned()),
        extra: serde_json::Map::new(),
    };
    let mut e = classic();
    set(&mut e, "direction", EffectValue::Float(expr("time * 10")));
    set(&mut e, "drag", EffectValue::Float(expr("time")));
    open(std::slice::from_mut(&mut e));
    assert_eq!(float(&e, "emitter_direction"), expr("(time * 10) + 90"));
    assert_eq!(listed(&e, "expressions"), ["drag"]);
    assert!(super::converted::badge(&e).0.is_some());
}

#[test]
fn a_grid_saved_by_the_older_particulate_opens_as_the_same_grid() {
    use crate::fx::registry::EffectMetadata;
    use crate::model::Document;

    let old = [
        &ClassicEmitter::ROWS[..],
        &ClassicParticle::ROWS[..],
        &ClassicMotion::ROWS[..],
        &ClassicRender::ROWS[..],
    ]
    .iter()
    .flat_map(|rows| rows.iter())
    .map(|row| row.id)
    .collect::<Vec<_>>();
    let mut e = classic();
    e.params
        .retain(|p| old.contains(&p.id.as_str()) || p.id.starts_with("grid_"));
    e.params.retain(|p| p.id != "grid_full");
    let still = |v: f64| EffectValue::Float(Property::fixed(v));
    set(&mut e, "shape", EffectValue::Choice(10));
    set(&mut e, "grid_columns", still(7.0));
    set(&mut e, "grid_rows", still(5.0));
    set(&mut e, "grid_planes", still(3.0));
    set(&mut e, "grid_spacing_x", still(90.0));
    set(
        &mut e,
        "grid_spacing_y",
        EffectValue::Float(keys(20.0, 80.0)),
    );
    set(&mut e, "grid_spacing_z", still(40.0));
    set(&mut e, "position_x", still(700.0));
    set(&mut e, "emitter_angle", still(30.0));
    set(&mut e, "burst", EffectValue::Choice(1));
    set(&mut e, "burst_count", still(50.0));

    let mut doc = Document::new();
    let (comp, ops) = crate::edits::new_comp_ops(&doc, crate::edits::CompSettings::default(), None);
    for op in &ops {
        crate::ops::apply(&mut doc, op).unwrap();
    }
    let mut layer = crate::edits::null_layer(doc.comp(comp).unwrap());
    layer.effects = vec![e];
    let add = crate::ops::Op::AddLayer {
        comp,
        index: 0,
        layer: Box::new(layer),
    };
    crate::ops::apply(&mut doc, &add).unwrap();
    let saved = serde_json::to_string(&doc).unwrap();
    let mut doc: Document = serde_json::from_str(&saved).unwrap();
    crate::fx::builtins::migrate_document(&mut doc);

    let e = &doc.comp(comp).unwrap().layers[0].effects[0];
    assert_eq!(e.param("emitter_shape"), Some(&EffectValue::Choice(9)));
    assert_eq!(float(e, "grid_spacing_y"), keys(20.0, 80.0));
    assert_eq!(float(e, "emit_burst_count"), Property::fixed(50.0));
    let mut native = instantiate("particulate").unwrap();
    for (id, v) in [
        ("grid_columns", 7.0),
        ("grid_rows", 5.0),
        ("grid_planes", 3.0),
        ("grid_spacing_x", 90.0),
        ("grid_spacing_y", 20.0),
        ("grid_spacing_z", 40.0),
        ("emitter_position_x", 700.0),
        ("emitter_turn", 30.0),
    ] {
        set(&mut native, id, still(v));
    }
    let grid = crate::fx::phys::emit_plan::GRID;
    set(&mut native, "emitter_shape", EffectValue::Choice(grid));
    let read = |e: &EffectInstance| {
        let bag = crate::fx::tests::resolve_bag(
            std::slice::from_ref(e),
            0.0,
            1080.0,
            1.0,
            &crate::fx::markers::MarkerContext::NONE,
        );
        super::Particulate::read(crate::fx::params::Params::new(&bag))
    };
    assert_eq!(read(e).physical_emitter.burst_size(), 50.0);
    let (got, want) = (
        read(e).physical_settings(1.0),
        read(&native).physical_settings(1.0),
    );
    assert_eq!((got.shape, got.grid_points), (grid, [7, 5, 3]));
    assert_eq!(got.box_extent, want.box_extent);
    assert_eq!(got.shape_turn, want.shape_turn);
    assert_eq!(got.origin, want.origin);
}
