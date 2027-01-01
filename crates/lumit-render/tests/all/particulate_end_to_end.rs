//! **Particulate on a solid, through the document** — the owner's own staging.
//!
//! # In plain terms
//!
//! The unit tests in `gpufx.rs` prove the passes work when a birth schedule is
//! handed to them. They build that schedule themselves. Nothing proved that the
//! *application* builds one — that adding Particulate to a solid layer the way
//! a user does draws a single pixel.
//!
//! This does. It builds the project the owner described — a 1920x1080 comp, a
//! comp-sized white solid, Add effect -> Particulate, nothing touched — and
//! pushes it through the same public entry the Viewer and the exporter use
//! (`HeadlessRenderer::render_rgba`, the one comp walk preview and export
//! share).

// A test binary: a failed setup step should stop this test, loudly, and the
// no-panic rule of docs/14 is about the engine's own paths.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::model::{
    Composition, Document, EffectValue, Layer, LayerKind, LinearColour, ProjectItem, SolidDef,
    Switches, TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

/// The comp the New composition dialog makes when nobody chooses
/// (`BridgeCompSettings::defaults`): 1920x1080, 60 fps, 30 seconds. Staged at
/// the real numbers because Particulate's default Position is 960, 540 — the
/// centre of exactly this comp — and a smaller test raster would move the
/// emitter off-frame and prove nothing about what the owner saw.
const W: u32 = 1920;
const H: u32 = 1080;
const FPS: u32 = 60;

fn solid_layer(def: Uuid) -> Layer {
    use lumit_core::anim::Property;
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "White solid 1".into(),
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
        tracking: Default::default(),
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

fn project(mut effects: Vec<lumit_core::model::EffectInstance>) -> (Arc<Document>, Uuid) {
    for e in effects
        .iter_mut()
        .filter(|e| e.effect.match_name == "particulate")
    {
        lumit_core::fx::effects::particulate::convert::to_physical(e, f64::from(H));
    }
    let def = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "White solid 1".into(),
        // Not white: the particles are white too, and a white field cannot
        // show a white mote. Mid grey is what the owner would have reached for
        // the moment the first render came back blank, and it is what makes
        // "the picture changed" a readable claim.
        colour: LinearColour([0.25, 0.25, 0.25, 1.0]),
        width: W,
        height: H,
        extra: serde_json::Map::new(),
    }));

    let mut layer = solid_layer(def);
    layer.effects = effects;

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
        name: "Comp 1".into(),
        width: W,
        height: H,
        frame_rate: FrameRate::new(FPS, 1).unwrap(),
        duration: Duration(Rational::new(30, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![layer],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), comp_id)
}

fn default_particulate() -> lumit_core::model::EffectInstance {
    let mut e =
        lumit_core::fx::builtins::instantiate("particulate").expect("particulate is a built-in");
    e.effect.version = 1;
    e
}

fn set(inst: &mut lumit_core::model::EffectInstance, id: &str, v: EffectValue) {
    for p in &mut inst.params {
        if p.id == id {
            p.value = v;
            return;
        }
    }
    panic!("particulate has no parameter {id}");
}

fn f(v: f64) -> EffectValue {
    EffectValue::Float(lumit_core::anim::Property::fixed(v))
}

fn diff(a: &[u8], b: &[u8]) -> (usize, u8) {
    let mut n = 0;
    let mut worst = 0u8;
    for (x, y) in a.iter().zip(b) {
        let d = x.abs_diff(*y);
        if d > 0 {
            n += 1;
            worst = worst.max(d);
        }
    }
    (n, worst)
}

/// **The crash, as a test** — an Emit rate big enough to fill the candidate
/// window renders a frame instead of faulting the device.
///
/// Emit rate's slider stops at 1 000 but its hard maximum is open, so a typed
/// ten million is a document a user can make — and the way to make one is to
/// see nothing and reach for the biggest number on the row, which is what
/// happened. The candidate set is then trimmed to `MAX_CANDIDATES`, and the
/// evaluate pass dispatches one workgroup per 64 of them: at the old ceiling of
/// 8 000 000 that asked the device for 125 000 workgroups against a limit of
/// 65 535, which is a validation error that invalidates the encoder and takes
/// the draw down with it.
///
/// It has to check the *picture*, not just that a frame came back, because
/// `lumit-gpu`'s uncaptured-error handler reports and carries on rather than
/// panicking (docs/14) — the render returns `Ok` either way. What separates
/// the two is unmistakable once looked at: a working frame differs from the
/// bare solid in the few thousand bytes the particles cover, and a faulted one
/// differs in all 8 294 400, because the invalidated encoder never ran the
/// draw and what comes back is black.
#[test]
fn a_huge_emit_rate_renders_instead_of_faulting_the_device() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (bare_doc, bare_comp) = project(Vec::new());
    let (bare, ..) = r
        .render_rgba(&bare_doc, bare_comp, 60, 1.0)
        .expect("the bare solid renders");

    for (what, rate, cap) in [
        ("ten million a second", 10_000_000.0, None),
        ("and at the hard cap", 10_000_000.0, Some(1_000_000.0)),
        ("a hundred million a second", 100_000_000.0, None),
    ] {
        let mut inst = default_particulate();
        set(&mut inst, "emit_rate", f(rate));
        if let Some(c) = cap {
            set(&mut inst, "max_particles", f(c));
        }
        let (doc, comp) = project(vec![inst]);
        let (drawn, ..) = r
            .render_rgba(&doc, comp, 60, 1.0)
            .unwrap_or_else(|e| panic!("{what} failed to render: {e}"));
        // A drawn frame differs from the solid in the pixels the particles
        // cover and nowhere else — a few tens of thousands of bytes out of
        // eight million. A *faulted* frame differs in every one of them: the
        // invalidated encoder never ran the draw, and what comes back is black
        // rather than the picture that was copied in. So the gate is two-sided,
        // and it is the upper half that catches this bug.
        let (n, worst) = diff(&bare, &drawn);
        assert!(
            n > 0 && worst > 4,
            "{what} came back as the bare solid ({n} bytes differ, worst {worst}) — the \
             evaluate pass did not run"
        );
        assert!(
            n < drawn.len() / 2,
            "{what} changed {n} of {} bytes — that is not a particle field, it is a destroyed \
             frame, which is what an over-sized dispatch leaves behind",
            drawn.len()
        );
    }

    // And the device still works afterwards: a faulted encoder poisons what
    // follows it, so the plain render below is the real proof that nothing was
    // left broken.
    let (again, ..) = r
        .render_rgba(&bare_doc, bare_comp, 60, 1.0)
        .expect("the device still renders after the big frames");
    assert!(
        again == bare,
        "the bare solid changed after a huge-rate frame — the device was left in a bad state"
    );
}

/// **The generators go through the same door**: dropping Scatter on a
/// solid draws something, at the raster the comp asks for.
///
/// The unit tests build the point set themselves. What this one proves is the
/// *application* half — the draw builder threading a carriage to an effect with
/// no Emit rate to scan, and the GPU table finding the pass by name — which no
/// unit test can see.
#[test]
fn scatter_draws_on_a_solid_through_the_document() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (bare_doc, bare_comp) = project(Vec::new());
    let (bare, ..) = r
        .render_rgba(&bare_doc, bare_comp, 60, 1.0)
        .expect("the bare solid renders");

    let inst = lumit_core::fx::builtins::instantiate("scatter").expect("a built-in");
    let (doc, comp) = project(vec![inst]);
    let (drawn, ..) = r
        .render_rgba(&doc, comp, 60, 1.0)
        .expect("the solid with a generator renders");
    let (n, worst) = diff(&bare, &drawn);
    assert!(
        n > 0 && worst > 4,
        "Scatter on a solid changed {n} pixels by at most {worst}/255 — that is not a field \
         of points"
    );
    let (again, ..) = r
        .render_rgba(&doc, comp, 60, 1.0)
        .expect("the generator renders again");
    assert_eq!(drawn, again, "Scatter drew two different pictures");
    let (later, ..) = r
        .render_rgba(&doc, comp, 300, 1.0)
        .expect("the generator renders later");
    assert_eq!(drawn, later, "Scatter moved with the playhead");
}

#[test]
fn a_3d_solid_hides_the_particles_in_the_scene_behind_it() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut fx = default_particulate();
    for (id, v) in [
        ("position_x", f(1360.0)),
        ("depth", f(1600.0)),
        ("emit_rate", f(1000.0)),
        ("initial_speed", f(0.0)),
        ("turbulence_amount", f(0.0)),
        ("life", f(10.0)),
        ("size", f(12.0)),
        ("in_scene", EffectValue::Bool(true)),
        ("seed", EffectValue::Seed(7)),
    ] {
        set(&mut fx, id, v);
    }
    let (doc, comp) = project(vec![fx]);
    let mut doc = Arc::unwrap_or_clone(doc);
    let Some(ProjectItem::Composition(c)) = doc.items.last_mut() else {
        panic!("the comp is the last item");
    };
    let c = Arc::make_mut(c);
    // In the scene is only for a 3D layer.
    c.layers[0].switches.three_d = true;
    let mut solid = c.layers[0].clone();
    solid.id = Uuid::now_v7();
    solid.effects.clear();
    solid.switches.three_d = true;
    c.layers.push(solid);
    let (px, w, _) = r
        .render_rgba(&Arc::new(doc), comp, 60, 1.0)
        .expect("the scene renders");
    // The row runs towards the middle of the frame as it goes away, and
    // crosses the solid's plane at x 1360. The solid is a dark grey, so a
    // pixel well above it is a particle.
    let bright = |x0: u32, x1: u32| {
        (0..H)
            .flat_map(|y| (x0..x1).map(move |x| ((y * w + x) * 4) as usize))
            .filter(|&i| px[i] > 160)
            .count()
    };
    let (front, behind) = (bright(1380, W), bright(W / 2, 1340));
    assert!(
        front > 500,
        "the particles in front of the solid show ({front} px)"
    );
    assert!(
        behind * 50 < front,
        "the particles behind the solid are hidden ({behind} px against {front})"
    );
    let mut fx = lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
        .expect("particulate is a built-in");
    set(&mut fx, "in_scene", EffectValue::Bool(true));
    set(&mut fx, "seed", EffectValue::Seed(7));
    let (doc, comp) = project(vec![fx]);
    let mut doc = Arc::unwrap_or_clone(doc);
    let c = doc.comp_mut(comp).expect("the comp");
    c.layers[0].switches.three_d = true;
    let mut card = c.layers[0].clone();
    card.id = Uuid::now_v7();
    card.effects.clear();
    card.transform.position_x = lumit_core::anim::Property::fixed(f64::from(W));
    card.transform.position_z = lumit_core::anim::Property::fixed(-300.0);
    c.layers.push(card);
    let (px, w, _) = r
        .render_rgba(&Arc::new(doc), comp, 60, 1.0)
        .expect("the scene renders");
    let bright = |x0: u32, x1: u32| {
        (0..H)
            .flat_map(|y| (x0..x1).map(move |x| ((y * w + x) * 4) as usize))
            .filter(|&i| px[i] > 160)
            .count()
    };
    let (open, covered) = (bright(0, W / 2 - 20), bright(W / 2 + 20, W));
    assert!(open > 100, "Physical particles show ({open} px)");
    assert!(
        covered * 50 < open,
        "a 3D layer in front hides them with no camera ({covered} px against {open})"
    );
}

#[test]
fn a_layer_in_the_scene_keeps_its_own_picture_under_the_particles() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut centre = |composite: bool| {
        let mut fx = default_particulate();
        for (id, v) in [
            ("position_x", f(40.0)),
            ("position_y", f(40.0)),
            ("emit_rate", f(20.0)),
            ("initial_speed", f(0.0)),
            ("turbulence_amount", f(0.0)),
            ("in_scene", EffectValue::Bool(true)),
            ("composite_on_original", EffectValue::Bool(composite)),
        ] {
            set(&mut fx, id, v);
        }
        let (doc, comp) = project(vec![fx]);
        let mut doc = Arc::unwrap_or_clone(doc);
        for item in &mut doc.items {
            if let ProjectItem::Solid(s) = item {
                (s.width, s.height) = (600, 400);
            }
        }
        let c = doc.comp_mut(comp).expect("the comp");
        c.layers[0].switches.three_d = true;
        c.layers[0].transform.anchor_x = lumit_core::anim::Property::fixed(300.0);
        c.layers[0].transform.anchor_y = lumit_core::anim::Property::fixed(200.0);
        let (px, w, _) = r
            .render_rgba(&Arc::new(doc), comp, 60, 1.0)
            .expect("the scene renders");
        px[((H / 2 * w + W / 2) * 4) as usize]
    };
    let (kept, cleared) = (centre(true), centre(false));
    assert!(kept > 60, "the solid shows where the layer is ({kept})");
    assert!(
        cleared < 20,
        "with Composite on original off only the particles draw ({cleared})"
    );

    let mut fx = lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
        .expect("particulate is a built-in");
    for (id, v) in [
        ("in_scene", EffectValue::Bool(true)),
        ("composite_on_original", EffectValue::Bool(true)),
        ("emitter_position_z", f(400.0)),
        ("particle_speed", f(0.0)),
        ("particle_size", f(12.0)),
        ("seed", EffectValue::Seed(7)),
    ] {
        set(&mut fx, id, v);
    }
    let (mut doc, comp) = project(vec![fx]);
    let c = Arc::make_mut(&mut doc).comp_mut(comp).expect("the comp");
    c.layers[0].switches.three_d = true;
    let (px, w, _) = r
        .render_rgba(&doc, comp, 30, 1.0)
        .expect("the scene renders");
    let middle = ((H / 2 * w + W / 2) * 4) as usize;
    assert!(
        px[middle] > 200,
        "the layer's own solid hid particles beyond its plane"
    );
}

#[test]
fn a_mesh_in_the_scene_draws_its_shape_and_its_particles() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut shot = |on: bool| {
        let (doc, comp) = project(Vec::new());
        let mut doc = Arc::unwrap_or_clone(doc);
        let c = doc.comp_mut(comp).expect("the comp");
        let mut mesh = lumit_core::mesh_shape::mesh_layer(c, 0).expect("a sphere");
        let mut fx = lumit_core::fx::builtins::instantiate_for_raster(
            "particulate",
            f64::from(W),
            f64::from(H),
        )
        .expect("particulate");
        set(&mut fx, "in_scene", EffectValue::Bool(true));
        fx.enabled = on;
        mesh.effects = vec![fx];
        c.layers.insert(0, mesh);
        let (px, w, _) = r
            .render_rgba(&Arc::new(doc), comp, 60, 0.5)
            .expect("the scene renders");
        (px, w)
    };
    let ((on, w), (off, _)) = (shot(true), shot(false));
    let centre = ((H / 4 * w + W / 4) * 4) as usize;
    assert!(on[centre] > 120, "the mesh shows ({})", on[centre]);
    let ground = off[0];
    let particles = (on.chunks_exact(4).zip(off.chunks_exact(4)))
        .filter(|(a, b)| b[0].abs_diff(ground) < 4 && a[0] > ground.saturating_add(40))
        .count();
    assert!(particles > 50, "particles draw round it ({particles})");
}

#[test]
fn a_collapsed_precomp_carries_its_particles_in_the_scene() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut fx = default_particulate();
    for (id, v) in [
        ("emit_rate", f(1000.0)),
        ("initial_speed", f(0.0)),
        ("turbulence_amount", f(0.0)),
        ("life", f(10.0)),
        ("size", f(12.0)),
        ("in_scene", EffectValue::Bool(true)),
    ] {
        set(&mut fx, id, v);
    }
    let mut middle = |by: f64| {
        let (doc, inner) = project(vec![fx.clone()]);
        let mut doc = Arc::unwrap_or_clone(doc);
        let mut outer = doc.comp(inner).expect("the comp").clone();
        let c = doc.comp_mut(inner).expect("the comp");
        c.layers[0].switches.three_d = true;
        c.background = LinearColour([0.0, 0.0, 0.0, 0.0]);
        outer.id = Uuid::now_v7();
        let mut layer = solid_layer(Uuid::now_v7());
        layer.kind = LayerKind::Precomp { comp: inner };
        layer.transform.position_x = lumit_core::anim::Property::fixed(f64::from(W) * 0.5 + by);
        layer.switches.three_d = true;
        layer.switches.collapse = true;
        outer.layers = vec![layer];
        let id = outer.id;
        doc.items.push(ProjectItem::Composition(outer.into()));
        let (px, w, _) = r
            .render_rgba(&Arc::new(doc), id, 60, 1.0)
            .expect("the comp renders");
        let (mut sum, mut n) = (0_u64, 0_u64);
        for y in 0..H {
            for x in 0..W {
                if px[((y * w + x) * 4) as usize] > 200 {
                    sum += u64::from(x);
                    n += 1;
                }
            }
        }
        assert!(n > 100, "the particles draw ({n} px)");
        sum as f64 / n as f64
    };
    let moved = middle(100.0) - middle(0.0);
    assert!((moved - 100.0).abs() < 5.0, "they moved {moved} px of 100");
}

#[test]
fn sprite_time_picks_the_frame_each_particle_shows() {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let held = |red: f64, blue: f64| {
        let key = |at: i64, value: f64| Keyframe {
            time: Rational::new(at, 4).unwrap(),
            value,
            interp_in: SideInterp::Hold,
            interp_out: SideInterp::Hold,
        };
        Property {
            animation: Animation::Keyframed(vec![key(0, red), key(1, blue)]),
            extra: Default::default(),
        }
    };
    let mut fill = lumit_core::fx::builtins::instantiate("fill").unwrap();
    set(
        &mut fill,
        "colour",
        EffectValue::Colour([
            held(1.0, 0.0),
            held(0.0, 0.0),
            held(0.0, 1.0),
            held(1.0, 1.0),
        ]),
    );
    let mut render = |time: u32, frame: f64| {
        let mut fx = default_particulate();
        for (id, v) in [
            ("mode", EffectValue::Choice(1)),
            ("seed", EffectValue::Seed(7)),
            ("rotation_jitter", f(0.0)),
            ("sprite_time", EffectValue::Choice(time)),
            ("sprite_frame", f(frame)),
            ("composite_on_original", EffectValue::Bool(false)),
            ("direction", f(0.0)),
            ("spread", f(0.0)),
            ("initial_speed", f(400.0)),
            ("speed_jitter", f(0.0)),
            ("turbulence_amount", f(0.0)),
            ("drag", f(0.0)),
            ("emit_rate", f(60.0)),
            ("life", f(0.5)),
            ("life_jitter", f(0.0)),
            ("size", f(16.0)),
            ("size_jitter", f(0.0)),
        ] {
            set(&mut fx, id, v);
        }
        let (doc, comp) = project(vec![fx]);
        let mut doc = Arc::unwrap_or_clone(doc);
        let c = doc.comp_mut(comp).unwrap();
        let mut sprite = c.layers[0].clone();
        sprite.id = Uuid::now_v7();
        sprite.effects = vec![fill.clone()];
        sprite.switches.visible = false;
        let particles = &mut c.layers[0].effects[0];
        set(
            particles,
            "sprite_layer",
            EffectValue::Layer(Some(sprite.id)),
        );
        let mut source = particles.params[0].clone();
        source.id = "sprite_layer_source".into();
        source.value = EffectValue::Choice(2);
        particles.params.push(source);
        c.layers.push(sprite);
        let (px, w, _) = r.render_rgba(&Arc::new(doc), comp, 60, 1.0).unwrap();
        let colours = |start: u32| {
            let mut red = 0;
            let mut blue = 0;
            for x in start..start + 40 {
                let i = ((540 * w + x) * 4) as usize;
                let (r, b) = (px[i], px[i + 2]);
                red += usize::from(r > b.saturating_add(20));
                blue += usize::from(b > r.saturating_add(20));
            }
            (red, blue)
        };
        let (young, old) = (colours(980), colours(1100));
        assert!(
            young.0 + young.1 > 10 && old.0 + old.1 > 10,
            "time {time}, young {young:?}, old {old:?}"
        );
        (young.0 > 0, young.1 > 0, old.0 > 0, old.1 > 0)
    };
    assert_eq!(render(0, 0.0), (false, true, false, true), "Current time");
    assert_eq!(render(1, 0.0), (true, false, false, true), "Play once");
    assert_eq!(render(6, 0.0), (true, false, true, false), "Freeze frame");
}

#[test]
fn another_colour_depth_draws_the_scene_as_a_fresh_renderer_does() {
    let Ok(mut r) = HeadlessRenderer::new() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut fx = lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
        .expect("particulate is a built-in");
    set(&mut fx, "particle_size", f(30.0));
    set(&mut fx, "in_scene", EffectValue::Bool(true));
    let (doc, comp) = project(vec![fx]);
    let mut doc = Arc::unwrap_or_clone(doc);
    let c = doc.comp_mut(comp).expect("the comp");
    c.motion_blur.enabled = true;
    c.layers[0].switches.motion_blur = true;
    c.layers[0].switches.three_d = true;
    let at = |depth| {
        let mut doc = doc.clone();
        doc.colour_depth = depth;
        Arc::new(doc)
    };
    let eight = at(lumit_core::model::ColourDepth::Eight);
    r.render_rgba(&at(lumit_core::model::ColourDepth::Sixteen), comp, 45, 0.5)
        .expect("the scene renders at sixteen bits");
    let (switched, ..) = r
        .render_rgba(&eight, comp, 45, 0.5)
        .expect("the scene renders at eight bits");
    let (fresh, ..) = HeadlessRenderer::new()
        .expect("a second renderer")
        .render_rgba(&eight, comp, 45, 0.5)
        .expect("the scene renders on a fresh renderer");
    let (n, worst) = diff(&switched, &fresh);
    assert!(
        n == 0,
        "after a change of depth {n} values differ by up to {worst}/255"
    );
}

#[test]
fn glow_leaves_the_layers_behind_it_cutting_through_each_other() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut drawn = |glow: f64| {
        let mut fx =
            lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
                .expect("particulate is a built-in");
        for (id, v) in [
            ("seed", EffectValue::Seed(7)),
            ("in_scene", EffectValue::Bool(true)),
            ("brightness", f(2.0)),
            ("glow_size", f(100.0)),
            ("glow", f(glow)),
        ] {
            set(&mut fx, id, v);
        }
        for id in [
            "birth_colour",
            "second_colour",
            "third_colour",
            "death_colour",
        ] {
            let white = [1.0; 4].map(lumit_core::anim::Property::fixed);
            set(&mut fx, id, EffectValue::Colour(white));
        }
        let (doc, comp) = project(vec![fx]);
        let mut doc = Arc::unwrap_or_clone(doc);
        let other = Uuid::now_v7();
        doc.items.insert(
            0,
            ProjectItem::Solid(SolidDef {
                id: other,
                name: "Blue solid".into(),
                colour: LinearColour([0.0, 0.0, 0.4, 1.0]),
                width: W,
                height: H,
                extra: serde_json::Map::new(),
            }),
        );
        let c = doc.comp_mut(comp).expect("the comp");
        c.layers[0].switches.three_d = true;
        c.layers[0].transform.position_z = lumit_core::anim::Property::fixed(-600.0);
        set(
            &mut c.layers[0].effects[0],
            "composite_on_original",
            EffectValue::Bool(false),
        );
        for (def, turn) in [(None, 0.0), (Some(other), 40.0)] {
            let mut card = c.layers[0].clone();
            card.id = Uuid::now_v7();
            card.effects.clear();
            card.transform.position_z = lumit_core::anim::Property::fixed(400.0);
            card.transform.rotation_y = lumit_core::anim::Property::fixed(turn);
            if let Some(def) = def {
                card.kind = LayerKind::Solid { def };
            }
            c.layers.push(card);
        }
        r.render_rgba(&Arc::new(doc), comp, 60, 1.0)
            .expect("the scene renders")
            .0
    };
    let (plain, glowing) = (drawn(0.0), drawn(300.0));
    let lit = plain.iter().zip(&glowing).filter(|(a, b)| b > a).count();
    let lost = plain
        .iter()
        .zip(&glowing)
        .filter(|(a, b)| a.saturating_sub(**b) > 2)
        .count();
    assert!(lit > 100_000, "the glow shows ({lit})");
    assert!(lost * 1000 < lit, "the glow only adds light ({lost} lost)");
}

#[test]
fn footage_under_a_glow_stays_behind_a_nearer_layer() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut fx = lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
        .expect("particulate is a built-in");
    for (id, v) in [
        ("seed", EffectValue::Seed(7)),
        ("in_scene", EffectValue::Bool(true)),
        ("brightness", f(2.0)),
        ("white_hot", f(0.0)),
        ("glow_size", f(100.0)),
        ("glow", f(300.0)),
    ] {
        set(&mut fx, id, v);
    }
    for id in [
        "birth_colour",
        "second_colour",
        "third_colour",
        "death_colour",
    ] {
        let blue = [0.0, 0.0, 1.0, 1.0].map(lumit_core::anim::Property::fixed);
        set(&mut fx, id, EffectValue::Colour(blue));
    }
    let (doc, comp) = project(vec![fx]);
    let mut doc = Arc::unwrap_or_clone(doc);
    let defs = [[0.6, 0.0, 0.0, 1.0], [0.0, 0.3, 0.0, 1.0]].map(|colour| {
        let id = Uuid::now_v7();
        doc.items.insert(
            0,
            ProjectItem::Solid(SolidDef {
                id,
                name: "Solid".into(),
                colour: LinearColour(colour),
                width: W,
                height: H,
                extra: serde_json::Map::new(),
            }),
        );
        id
    });
    let c = doc.comp_mut(comp).expect("the comp");
    c.layers[0].kind = LayerKind::Solid { def: defs[0] };
    c.layers[0].switches.three_d = true;
    c.layers[0].transform.position_z = lumit_core::anim::Property::fixed(300.0);
    let mut card = c.layers[0].clone();
    card.id = Uuid::now_v7();
    card.effects.clear();
    card.kind = LayerKind::Solid { def: defs[1] };
    card.transform.position_z = lumit_core::anim::Property::fixed(0.0);
    c.layers.push(card);
    let picture = r
        .render_rgba(&Arc::new(doc), comp, 60, 1.0)
        .expect("the scene renders")
        .0;
    let red = picture.chunks_exact(4).filter(|p| p[0] > 8).count();
    assert_eq!(red, 0, "the red footage shows through the nearer card");
}

#[test]
fn a_flake_gets_no_brighter_as_it_leaves_the_frame() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut brightest = |y: f64| {
        let mut fx =
            lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
                .expect("particulate is a built-in");
        for (id, v) in [
            ("seed", EffectValue::Seed(7)),
            ("in_scene", EffectValue::Bool(true)),
            ("emitter_position_y", f(y)),
            ("emitter_size", f(0.0)),
            ("particle_speed", f(0.0)),
            ("turbulence", f(0.0)),
            ("weight", f(0.0)),
            ("glow", f(0.0)),
            ("particle_shape", EffectValue::Choice(1)),
            ("flake", EffectValue::Choice(1)),
            ("particle_size", f(120.0)),
            ("composite_on_original", EffectValue::Bool(false)),
        ] {
            set(&mut fx, id, v);
        }
        let (doc, comp) = project(vec![fx]);
        let (px, _, _) = r
            .render_preview_linear(&doc, comp, 30, Default::default())
            .expect("the flakes render");
        px.chunks_exact(4).map(|p| p[1]).fold(0.0, f32::max)
    };
    let inside = brightest(540.0);
    assert!(inside > 0.0, "the flakes show");
    for y in [1060.0, 1080.0, 1100.0, 1120.0] {
        let leaving = brightest(y);
        assert!(
            leaving < 1.3 * inside,
            "{leaving} at {y} against {inside} inside"
        );
    }
}

#[test]
fn a_view_of_particles_in_the_scene_covers_the_frame_at_every_preview_size() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut shot = |view: u32, scale: f32, size: (u32, u32), at: f64| {
        let mut fx =
            lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
                .expect("particulate is a built-in");
        for (id, v) in [
            ("in_scene", EffectValue::Bool(true)),
            ("display", EffectValue::Choice(view)),
            ("seed", EffectValue::Seed(7)),
        ] {
            set(&mut fx, id, v);
        }
        let (mut doc, comp) = project(vec![fx]);
        let c = Arc::make_mut(&mut doc).comp_mut(comp).expect("the comp");
        c.layers[0].switches.three_d = true;
        c.layers[0].transform.position_x = lumit_core::anim::Property::fixed(at);
        (c.width, c.height) = size;
        r.render_rgba(&doc, comp, 10, scale)
            .expect("the scene renders")
    };
    for view in [1, 2] {
        for scale in [1.0, 0.5] {
            let (px, w, h) = shot(view, scale, (1920, 1080), 300.0);
            for (x, y) in [(2, 2), (w - 3, 2), (2, h - 3), (w - 3, h - 3)] {
                let at = ((y * w + x) * 4) as usize;
                assert_eq!(px[at + 3], 255, "view {view} at {scale}, {x} {y}");
                if view == 1 {
                    assert_eq!(px[at], 255, "depth at {scale}, {x} {y}");
                }
            }
        }
    }
    let near = [1.0, 0.5].map(|scale| {
        let (px, w, h) = shot(1, scale, (640, 720), 320.0);
        let sum: u64 = px.chunks_exact(4).map(|p| u64::from(255 - p[0])).sum();
        sum as f64 / f64::from(w * h)
    });
    assert!(
        near[0] > 0.0 && (near[1] / near[0] - 1.0).abs() < 0.2,
        "the particles are {near:?} nearer than white, whole and at half size"
    );
}

#[test]
fn a_kill_field_takes_particles_with_and_without_converge() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    for converge in [false, true] {
        let mut light = |kind| {
            let mut fx =
                lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
                    .expect("particulate is a built-in");
            for (id, v) in [
                ("seed", EffectValue::Seed(7)),
                ("particle_life", f(5.0)),
                ("converge_on", EffectValue::Bool(converge)),
                ("force_kind", EffectValue::Choice(kind)),
                ("force_radius", f(4000.0)),
                ("composite_on_original", EffectValue::Bool(false)),
            ] {
                set(&mut fx, id, v);
            }
            let (doc, comp) = project(vec![fx]);
            let drawn = r.render_preview_linear(&doc, comp, 60, Default::default());
            let (pixels, ..) = drawn.expect("the particles render");
            pixels
                .chunks_exact(4)
                .map(|p| f64::from(p[0] + p[1] + p[2]))
                .sum::<f64>()
        };
        let (free, killed) = (light(0), light(7));
        assert!(free > 0.0, "converge {converge}: nothing drawn");
        assert!(
            killed < free * 0.1,
            "converge {converge}: {killed} of {free} is left"
        );
    }
}

#[test]
fn large_fast_sprites_and_flakes_draw_the_same_in_short_jobs() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    for (shape, size, lens) in [(2, 400.0, 0), (2, 60.0, 1), (1, 30.0, 0), (1, 60.0, 1)] {
        let mut fx =
            lumit_core::fx::builtins::instantiate_for_raster("particulate", 1920.0, 1080.0)
                .expect("particulate is a built-in");
        for (id, v) in [
            ("seed", EffectValue::Seed(7)),
            ("emitter_position_y", f(540.0)),
            ("turbulence", f(0.0)),
            ("weight", f(100.0)),
            ("particle_speed", f(2000.0)),
            ("particle_shape", EffectValue::Choice(shape)),
            ("particle_size", f(size)),
            ("physical_rate", f(40.0)),
            ("depth_of_field", EffectValue::Choice(lens)),
            ("sprite_shape", EffectValue::Choice(1)),
            ("lens_f_stop", f(1.0)),
            ("composite_on_original", EffectValue::Bool(false)),
        ] {
            set(&mut fx, id, v);
        }
        let (doc, comp) = project(vec![fx]);
        let mut doc = Arc::unwrap_or_clone(doc);
        let c = doc.comp_mut(comp).unwrap();
        c.motion_blur.enabled = true;
        c.layers[0].switches.motion_blur = true;
        let doc = Arc::new(doc);
        let mut draw = |cut| {
            lumit_gpu::test_support::cut_draws_at(cut);
            let drawn = r.render_preview_linear(&doc, comp, 60, Default::default());
            lumit_gpu::test_support::cut_draws_at(None);
            drawn.expect("the particles render").0
        };
        let whole = draw(None);
        assert!(whole.iter().any(|v| *v > 0.0), "shape {shape} shows");
        assert!(whole == draw(Some(2_000_000.0)), "shape {shape} at {size}");
    }
}
