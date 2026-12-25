#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Property;
use lumit_core::fx::builtins::instantiate;
use lumit_core::model::{
    Composition, Document, EffectInstance, EffectValue, Layer, LayerKind, LinearColour,
    ProjectItem, SolidDef, Switches, TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const W: u32 = 480;
const H: u32 = 270;

fn set(e: &mut EffectInstance, id: &str, value: EffectValue) {
    e.params
        .iter_mut()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
        .value = value;
}

fn float(e: &mut EffectInstance, id: &str, v: f64) {
    set(e, id, EffectValue::Float(Property::fixed(v)));
}

fn moving(from: f64, to: f64, end: Rational) -> Property {
    let key = |time: Rational, value: f64| lumit_core::anim::Keyframe {
        time,
        value,
        interp_in: lumit_core::anim::SideInterp::Linear,
        interp_out: lumit_core::anim::SideInterp::Linear,
    };
    Property {
        animation: lumit_core::anim::Animation::Keyframed(vec![
            key(Rational::ZERO, from),
            key(end, to),
        ]),
        extra: serde_json::Map::new(),
    }
}

fn solid_layer(def: Uuid) -> Layer {
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "Solid".into(),
        kind: LayerKind::Solid { def },
        in_point: CompTime(Rational::ZERO),
        out_point: CompTime(Rational::new(30, 1).unwrap()),
        start_offset: CompTime(Rational::ZERO),
        transform: TransformGroup {
            anchor_x: Property::fixed(f64::from(W) * 0.5),
            anchor_y: Property::fixed(f64::from(H) * 0.5),
            position_x: Property::fixed(f64::from(W) * 0.5),
            position_y: Property::fixed(f64::from(H) * 0.5),
            ..TransformGroup::default()
        },
        matte: None,
        parent: None,
        label: 2,
        volume_db: Property::zero(),
        pan: Property::zero(),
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
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn project(rows: impl FnOnce(&mut EffectInstance)) -> (Arc<Document>, Uuid) {
    let def = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Solid".into(),
        colour: LinearColour([0.0, 0.0, 0.0, 1.0]),
        width: W,
        height: H,
        extra: serde_json::Map::new(),
    }));
    let mut e = instantiate("particulate").unwrap();
    e.effect.version = 1;
    set(&mut e, "simulate", EffectValue::Bool(true));
    set(&mut e, "seed", EffectValue::Seed(7));
    float(&mut e, "emit_rate", 3000.0);
    float(&mut e, "life", 3.0);
    float(&mut e, "gravity", 400.0);
    float(&mut e, "size", 3.0);
    float(&mut e, "position_x", 240.0);
    float(&mut e, "position_y", 30.0);
    float(&mut e, "turbulence_amount", 60.0);
    float(&mut e, "turbulence_scale", 80.0);
    rows(&mut e);
    lumit_core::fx::effects::particulate::convert::to_physical(&mut e, f64::from(H));
    let mut layer = solid_layer(def);
    layer.effects = vec![e];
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
        name: "Sim".into(),
        width: W,
        height: H,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(30, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![layer],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), id)
}

fn pixels(doc: &Arc<Document>, comp: Uuid, frame: u64) -> Option<Vec<u8>> {
    let mut renderer = HeadlessRenderer::shared().ok()?;
    renderer
        .render_rgba(doc, comp, frame, 1.0)
        .ok()
        .map(|f| f.0)
}

/// Walked from the in point on a renderer of its own, with nothing kept and no
/// picture cached.
fn walked_alone(doc: &Arc<Document>, comp: Uuid, frame: u64) -> Option<Vec<u8>> {
    let mut renderer = HeadlessRenderer::new().ok()?;
    renderer
        .render_rgba(doc, comp, frame, 1.0)
        .ok()
        .map(|f| f.0)
}

/// A frame reached from a kept state, after playing past it and coming back, is
/// the frame walked from the in point. Neither is a cached picture: this
/// renderer has never drawn it. What export reads is what the Viewer showed.
#[test]
fn a_frame_is_the_same_however_it_is_reached() {
    let (doc, id) = project(|_| {});
    let Some(walked) = walked_alone(&doc, id, 44) else {
        return;
    };
    assert!(walked.iter().step_by(4).any(|v| *v > 40), "particles drew");
    let _ = pixels(&doc, id, 57);
    assert!(pixels(&doc, id, 44).unwrap() == walked, "scrubbed back");
    assert!(pixels(&doc, id, 33).unwrap() != walked, "another frame");
    let (doc, id) = project(|e| {
        set(e, "ground", EffectValue::Bool(true));
        set(
            e,
            "ground_height",
            EffectValue::Float(moving(-60.0, 80.0, Rational::new(3, 2).unwrap())),
        );
    });
    let walked = walked_alone(&doc, id, 44).unwrap();
    let _ = pixels(&doc, id, 57);
    assert!(pixels(&doc, id, 44).unwrap() == walked, "moving floor");
    let (doc, id) = project(|e| {
        set(e, "ground", EffectValue::Bool(true));
        float(e, "ground_height", 0.0);
    });
    let _ = pixels(&doc, id, 50);
    let mut taller = Document::clone(&doc);
    taller.comp_mut(id).unwrap().height = H + 60;
    let taller = Arc::new(taller);
    assert!(
        pixels(&taller, id, 51).unwrap() == walked_alone(&taller, id, 51).unwrap(),
        "kept before the resize"
    );
}

/// Without Simulate, none of what it brought changes a pixel, so what was saved
/// before it looks as it did: not the floor, not All 3D layers, and not a
/// collider or sparks left set in the scene.
#[test]
fn conversion_ignores_simulation_rows_that_were_switched_off() {
    let off = |rows: &dyn Fn(&mut EffectInstance)| {
        project(|e| {
            set(e, "simulate", EffectValue::Bool(false));
            rows(e);
        })
    };
    let (plain, id) = off(&|_| {});
    let Some(before) = pixels(&plain, id, 40) else {
        return;
    };
    let (floor, id) = off(&|e| {
        set(e, "ground", EffectValue::Bool(true));
        set(e, "collide_all", EffectValue::Bool(true));
        set(e, "sparks_from", EffectValue::Choice(2));
        float(e, "attractor", 500.0);
    });
    assert!(pixels(&floor, id, 40).unwrap() == before, "rows left set");
    let in_scene = |e: &mut EffectInstance| set(e, "in_scene", EffectValue::Bool(true));
    let (scene, id) = off(&in_scene);
    let before = pixels(&scene, id, 40).unwrap();
    let (scene, id) = off(&|e| {
        in_scene(e);
        float(e, "sparks", 5.0);
        float(e, "separation", 50.0);
        set(e, "collide_with", EffectValue::Layer(Some(Uuid::now_v7())));
    });
    assert!(pixels(&scene, id, 40).unwrap() == before, "in the scene");
}

/// A change to how particles look draws again, and walks nothing. The picture
/// is what a walk from nothing with the new row makes.
#[test]
fn a_look_row_draws_again_without_walking() {
    use lumit_render::sim::walked_here;
    // Rows of its own, or another test's walk of the same name could be in hand.
    let (doc, id) = project(|e| float(e, "emit_rate", 2900.0));
    let Ok(mut renderer) = HeadlessRenderer::shared() else {
        return;
    };
    let before = renderer.render_rgba(&doc, id, 60, 1.0).unwrap().0;
    let mut bigger = Document::clone(&doc);
    let c = bigger.comp_mut(id).unwrap();
    float(&mut c.layers[0].effects[0], "particle_size", 9.0);
    let bigger = Arc::new(bigger);
    let walked = walked_here();
    let after = renderer.render_rgba(&bigger, id, 60, 1.0).unwrap().0;
    drop(renderer);
    assert_eq!(walked_here(), walked, "no frame was walked");
    assert!(after != before, "it drew with the new size");
    assert!(
        after == walked_alone(&bigger, id, 60).unwrap(),
        "as a walk would"
    );
}

#[test]
fn walls_stop_what_falls() {
    let row =
        |pixels: &[u8], y: usize| (200..280usize).any(|x| pixels[(y * W as usize + x) * 4] > 40);
    let wall = Uuid::now_v7();
    let (doc, id) = project(|e| {
        float(e, "turbulence_amount", 0.0);
        set(e, "collide_with", EffectValue::Layer(Some(wall)));
    });
    let mut walled = Document::clone(&doc);
    let def = Uuid::now_v7();
    walled.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Wall".into(),
        colour: LinearColour([0.0, 0.0, 0.0, 0.0]),
        width: 400,
        height: 20,
        extra: serde_json::Map::new(),
    }));
    let mut layer = solid_layer(def);
    layer.id = wall;
    layer.transform.anchor_x = Property::fixed(200.0);
    layer.transform.anchor_y = Property::fixed(10.0);
    layer.transform.position_y = Property::fixed(180.0);
    walled.comp_mut(id).unwrap().layers.push(layer);
    let walled = Arc::new(walled);
    let Some(landed) = pixels(&walled, id, 45) else {
        return;
    };
    assert!(!row(&landed, 250), "the wall at 170 holds them");
    assert!(row(&landed, 160), "and they land on it");
    let mut rising = Document::clone(&walled);
    let c = rising.comp_mut(id).unwrap();
    c.layers.last_mut().unwrap().transform.position_y =
        moving(260.0, 100.0, Rational::new(3, 2).unwrap());
    let lifted = pixels(&Arc::new(rising), id, 45).unwrap();
    assert!(!row(&lifted, 150), "nothing is left under it");
    assert!(row(&lifted, 80), "they are riding on it");
}

#[test]
fn the_ground_stops_what_falls() {
    let row =
        |pixels: &[u8], y: usize| (0..W as usize).any(|x| pixels[(y * W as usize + x) * 4] > 40);
    let (free, id) = project(|e| float(e, "turbulence_amount", 0.0));
    let Some(falling) = pixels(&free, id, 45) else {
        return;
    };
    assert!(row(&falling, 250), "with no floor they fall past it");
    let (floored, id) = project(|e| {
        set(e, "ground", EffectValue::Bool(true));
        float(e, "ground_height", -60.0);
        float(e, "turbulence_amount", 0.0);
    });
    let landed = pixels(&floored, id, 45).unwrap();
    assert!(!row(&landed, 250), "the floor at 195 holds them");
    assert!(row(&landed, 190), "and they land on it");
}

#[test]
fn a_3d_card_stops_what_falls() {
    let row = |pixels: &[u8], y: usize, from: usize, to: usize| {
        (from..to).any(|x| pixels[(y * W as usize + x) * 4] > 40)
    };
    let carded = |card: bool| {
        project(|e| {
            float(e, "turbulence_amount", 0.0);
            float(e, "life", 2.0);
            let id = Uuid::now_v7();
            set(e, "collide_with", EffectValue::Layer(card.then_some(id)));
            CARD.with(|c| c.set(id));
        })
    };
    let with_card = |(doc, comp): (Arc<Document>, Uuid)| {
        let mut doc = Document::clone(&doc);
        let def = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Card".into(),
            colour: LinearColour([0.0, 0.0, 0.0, 0.0]),
            width: 400,
            height: 100,
            extra: serde_json::Map::new(),
        }));
        let mut card = solid_layer(def);
        card.id = CARD.with(std::cell::Cell::get);
        card.switches.three_d = true;
        card.transform.anchor_x = Property::fixed(200.0);
        card.transform.anchor_y = Property::fixed(50.0);
        card.transform.position_y = Property::fixed(180.0);
        card.transform.rotation_x = Property::fixed(90.0);
        let c = doc.comp_mut(comp).unwrap();
        c.layers[0].switches.three_d = true;
        c.layers.push(card);
        (Arc::new(doc), comp)
    };
    let (open, id) = with_card(carded(false));
    let Some(falling) = pixels(&open, id, 45) else {
        return;
    };
    assert!(
        row(&falling, 250, 200, 280),
        "with no card they fall past it"
    );
    let (shut, id) = with_card(carded(true));
    let landed = pixels(&shut, id, 45).unwrap();
    assert!(!row(&landed, 250, 200, 280), "the card at 180 holds them");
    assert!(row(&landed, 170, 200, 280), "and they land on it");
    let (rising, id) = with_card(carded(true));
    let mut rising = Document::clone(&rising);
    let c = rising.comp_mut(id).unwrap();
    let card = c.layers.last_mut().unwrap();
    card.transform.position_y = moving(260.0, 100.0, Rational::new(3, 2).unwrap());
    let rising = Arc::new(rising);
    let lifted = pixels(&rising, id, 45).unwrap();
    assert!(
        !row(&lifted, 150, 200, 280),
        "nothing is left under the card"
    );
    assert!(row(&lifted, 90, 200, 280), "they are riding on it");
}

#[test]
fn a_baked_frame_is_the_walked_frame() {
    let _alone = super::smoke_end_to_end::BAKES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    use lumit_render::track::{progress, Progress};
    let (doc, id) = project(|_| {});
    let mut shorter = Document::clone(&doc);
    let layer = &mut shorter.comp_mut(id).unwrap().layers[0];
    layer.out_point = CompTime(Rational::new(2, 1).unwrap());
    let (layer, effect) = (layer.id, layer.effects[0].id);
    let doc = Arc::new(shorter);
    if HeadlessRenderer::shared().is_err() {
        return;
    }
    let _alone = crate::BAKE_FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    let folder = tempfile::tempdir().unwrap();
    lumit_render::sim::bake::set_root(Some(folder.path().to_path_buf()));
    let asked = lumit_render::sim::bake::press(Arc::clone(&doc), id, layer, effect);
    assert!(matches!(asked, lumit_render::track::Requested::Started));
    loop {
        match progress(effect) {
            Some(Progress::Done) => break,
            Some(Progress::Failed(why)) => panic!("the bake failed: {why:?}"),
            _ => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
    assert_eq!(
        lumit_render::sim::bake::status(&doc, id, layer, effect),
        Some((60, 60))
    );
    use std::sync::atomic::Ordering;
    let reads = lumit_render::sim::bake::READS.load(Ordering::Relaxed);
    let baked = walked_alone(&doc, id, 44).unwrap();
    assert!(
        lumit_render::sim::bake::READS.load(Ordering::Relaxed) > reads,
        "the frame came off the bake"
    );
    assert!(baked.iter().step_by(4).any(|v| *v > 40), "particles drew");
    std::fs::remove_dir_all(folder.path().join("sim")).unwrap();
    assert!(lumit_render::sim::bake::status(&doc, id, layer, effect).is_none());
    assert!(walked_alone(&doc, id, 44).unwrap() == baked, "walked again");
    let mut late = Document::clone(&doc);
    let shown = &mut late.comp_mut(id).unwrap().layers[0];
    shown.in_point = CompTime(Rational::new(4, 1).unwrap());
    shown.out_point = CompTime(Rational::new(6, 1).unwrap());
    let late = Arc::new(late);
    let asked = lumit_render::sim::bake::press(Arc::clone(&late), id, layer, effect);
    assert!(matches!(asked, lumit_render::track::Requested::Started));
    loop {
        match progress(effect) {
            Some(Progress::Done) => break,
            Some(Progress::Failed(why)) => panic!("the bake failed: {why:?}"),
            _ => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
    assert_eq!(
        lumit_render::sim::bake::status(&late, id, layer, effect),
        Some((60, 60))
    );
    let files = |dir: &std::path::Path| walkdir_frames(dir);
    let frames = files(&folder.path().join("sim"));
    assert!(frames.iter().all(|f| *f >= 112 && *f <= 180), "{frames:?}");
    lumit_render::sim::bake::set_root(None);
}

fn walkdir_frames(dir: &std::path::Path) -> Vec<i64> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        if entry.path().is_dir() {
            out.extend(walkdir_frames(&entry.path()));
        } else if let Some(f) = entry.file_name().to_string_lossy().strip_suffix(".sim") {
            out.push(f.parse().unwrap());
        }
    }
    out
}

#[test]
fn sparks_fly_from_where_particles_hit() {
    let sides = |pixels: &[u8]| {
        (150..195).any(|y: usize| {
            (0..W as usize)
                .filter(|x| x.abs_diff(240) > 60)
                .any(|x| pixels[(y * W as usize + x) * 4] > 30)
        })
    };
    let run = |from: Option<(u32, u32)>| {
        project(|e| {
            set(e, "ground", EffectValue::Bool(true));
            float(e, "ground_height", -60.0);
            float(e, "turbulence_amount", 0.0);
            float(e, "initial_speed", 0.0);
            if let Some((from, contact)) = from {
                float(e, "sparks", 4.0);
                set(e, "sparks_from", EffectValue::Choice(from));
                set(e, "on_contact", EffectValue::Choice(contact));
                float(e, "spark_speed", 300.0);
                float(e, "spark_size", 100.0);
            }
        })
    };
    let (none, id) = run(None);
    let Some(plain) = pixels(&none, id, 45) else {
        return;
    };
    assert!(!sides(&plain), "nothing out there without sparks");
    for (from, contact) in [(0, 3), (1, 0)] {
        let (doc, id) = run(Some((from, contact)));
        assert!(sides(&pixels(&doc, id, 45).unwrap()), "from {from}");
    }
}

#[test]
fn a_flock_steers_and_stays_the_same() {
    let flock = |cohesion: f64| {
        project(|e| {
            float(e, "gravity", 0.0);
            float(e, "turbulence_amount", 0.0);
            float(e, "position_y", 135.0);
            float(e, "initial_speed", 80.0);
            float(e, "cohesion", cohesion);
            float(e, "flock_radius", 80.0);
        })
    };
    let (still, id) = flock(0.0);
    let Some(apart) = pixels(&still, id, 30) else {
        return;
    };
    let (doc, id) = flock(100.0);
    let drawn = walked_alone(&doc, id, 30).unwrap();
    assert!(drawn != apart, "the flock moved them");
    assert!(pixels(&doc, id, 30).unwrap() == drawn, "the same each walk");
}

#[test]
fn a_stop_reaches_a_long_walk() {
    use lumit_render::cancel::{drawn_short, Scope};
    use std::{cell::Cell, rc::Rc};
    let long = |seed| {
        project(|e| {
            float(e, "max_particles", 200_000.0);
            set(e, "seed", EffectValue::Seed(seed));
        })
    };
    let draw = |(doc, id): &(Arc<Document>, Uuid), frame: u64, stop_at: usize| {
        let asked = Rc::new(Cell::new(0));
        let count = asked.clone();
        let scope = Scope::when(Box::new(move || {
            count.set(count.get() + 1);
            count.get() >= stop_at
        }));
        let _ = drawn_short();
        let got = pixels(doc, *id, frame);
        drop(scope);
        (got.filter(|_| !drawn_short()), asked.get())
    };
    let (first, few) = draw(&long(11), 1, usize::MAX);
    if first.is_none() {
        return;
    }
    let (whole, many) = draw(&long(12), 890, usize::MAX);
    assert!(whole.is_some(), "nothing asked it to stop");
    assert!(many > few + 1, "the walk asks as it goes");
    let made = long(13);
    let (stopped, asked) = draw(&made, 890, (few + many) / 2);
    assert!(stopped.is_none(), "the walk heard the stop");
    assert!(asked < many, "the walk ended early");
    let whole = draw(&made, 890, usize::MAX).0.unwrap();
    assert!(whole.iter().step_by(4).any(|v| *v > 40), "particles drew");
}

thread_local! {
    static CARD: std::cell::Cell<Uuid> = const { std::cell::Cell::new(Uuid::nil()) };
}

#[test]
fn physical_hands_out_its_particles() {
    use lumit_core::graph::{Edge, InputRef, NodeRef, OutputRef};
    let (plain, comp) = project(|e| {
        *e = lumit_core::fx::builtins::instantiate_for_raster("particulate", 480.0, 270.0).unwrap();
        set(e, "in_scene", EffectValue::Bool(true));
        float(e, "emitter_position_x", 240.0);
        float(e, "emitter_position_y", 200.0);
    });
    let mut doc = Document::clone(&plain);
    let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
    let connect = instantiate("connect_points").unwrap();
    let watched = connect.id;
    layer.graph.edges.push(Edge {
        from: OutputRef::EffectData {
            effect: layer.effects[0].id,
            port: "points".into(),
        },
        to: InputRef::Param {
            node: NodeRef::Effect(watched),
            port: "points".into(),
        },
    });
    layer.effects.push(connect);
    let doc = Arc::new(doc);
    let handed = || {
        lumit_render::fxops::watch_points(Some(watched));
        let drawn = walked_alone(&doc, comp, 20);
        let seen = lumit_render::fxops::take_watched_points();
        lumit_render::fxops::watch_points(None);
        drawn.zip(seen)
    };
    let Some((lines, first)) = handed() else {
        return;
    };
    assert!(first.position.len() > 10, "the particles came out");
    assert!(first.id.windows(2).all(|w| w[0] < w[1]), "in birth order");
    assert!(first.size.iter().all(|s| *s > 0.0) && first.age.iter().all(|a| *a >= 0.0));
    assert!(handed().unwrap().1 == first, "the same points each walk");
    let bare = walked_alone(&plain, comp, 20).unwrap();
    let lit = |px: &[u8]| {
        px.chunks_exact(4)
            .filter(|p| p[..3].iter().any(|v| *v > 40))
            .count()
    };
    assert!(lit(&lines) > lit(&bare), "lines join them");
}

#[test]
fn a_group_of_two_draws_as_their_stack_and_reopens() {
    use lumit_core::fx::effects::particulate::systems::part_of;
    let (doc, comp) = project(|_| {});
    let mut stack = Document::clone(&doc);
    let layer = &mut stack.comp_mut(comp).unwrap().layers[0];
    let mut head =
        lumit_core::fx::builtins::instantiate_for_raster("particulate", 480.0, 270.0).unwrap();
    set(&mut head, "in_scene", EffectValue::Bool(true));
    set(&mut head, "atmosphere_model", EffectValue::Choice(1));
    let mut other = head.clone();
    other.id = Uuid::now_v7();
    set(&mut other, "seed", EffectValue::Seed(8));
    set(&mut other, "atmosphere_shared", EffectValue::Bool(true));
    float(&mut other, "emitter_position_x", 120.0);
    let (head_id, layer_id) = (head.id, layer.id);
    layer.effects = vec![head, other.clone()];
    let stack = Arc::new(stack);
    let Some(alone) = walked_alone(&stack, comp, 24) else {
        return;
    };
    assert!(alone.iter().step_by(4).any(|v| *v > 40), "particles drew");
    let mut grouped = Document::clone(&stack);
    other
        .extra
        .insert("part_of".into(), head_id.to_string().into());
    let mut effects = grouped.comp(comp).unwrap().layers[0].effects.clone();
    effects[1] = other;
    let op = lumit_core::ops::Op::SetLayerEffects {
        comp,
        layer: layer_id,
        effects,
    };
    lumit_core::ops::apply(&mut grouped, &op).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("systems.lum");
    lumit_project::save(&grouped, &path).unwrap();
    let (opened, _) = lumit_project::open(&path).unwrap();
    let kept = &opened.comp(comp).unwrap().layers[0].effects;
    assert_eq!(part_of(&kept[1]), Some(head_id));
    assert!(walked_alone(&Arc::new(opened), comp, 24).unwrap() == alone);
}
