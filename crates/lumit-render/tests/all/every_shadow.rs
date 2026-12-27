#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{new_comp_ops, CompSettings};
use lumit_core::mesh_shape::MeshShape;
use lumit_core::model::{
    Document, Layer, LayerKind, LightDef, LightKind, LinearColour, ProjectItem, ShadowMode,
    SolidDef, TransformGroup,
};
use lumit_core::ops::{apply, Op};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const SIZE: u32 = 240;
const MIDDLE: f64 = SIZE as f64 / 2.0;
const ACROSS: usize = 6;
const CARDS: usize = ACROSS * 4;

struct Scene {
    doc: Document,
    comp: Uuid,
    grey: Uuid,
}

impl Scene {
    fn new() -> Self {
        Self::sized(SIZE, SIZE)
    }

    fn sized(width: u32, height: u32) -> Self {
        let mut doc = Document::new();
        let settings = CompSettings {
            width,
            height,
            frame_rate: FrameRate::FPS_25,
            duration: Duration(Rational::new(4, 1).unwrap()),
            ..CompSettings::default()
        };
        let (comp, ops) = new_comp_ops(&doc, settings, None);
        for op in &ops {
            apply(&mut doc, op).unwrap();
        }
        let grey = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: grey,
            name: "Grey".into(),
            colour: LinearColour([0.3, 0.3, 0.3, 1.0]),
            width: 100,
            height: 100,
            extra: serde_json::Map::new(),
        }));
        Self { doc, comp, grey }
    }

    fn add(&mut self, kind: LayerKind, at: (f64, f64, f64), scale: f64, casts: ShadowMode) {
        let anchor = match kind {
            LayerKind::Solid { .. } => 50.0,
            _ => 0.0,
        };
        let duration = self.doc.comp(self.comp).unwrap().duration.0;
        let place = TransformGroup {
            anchor_x: Property::fixed(anchor),
            anchor_y: Property::fixed(anchor),
            position_x: Property::fixed(at.0),
            position_y: Property::fixed(at.1),
            position_z: Property::fixed(at.2),
            scale_x: Property::fixed(scale),
            scale_y: Property::fixed(scale),
            scale_z: Property::fixed(scale),
            ..TransformGroup::default()
        };
        let mut layer: Layer = lumit_core::edits::base_layer("Layer".into(), kind, duration, place);
        layer.switches.three_d = true;
        layer.transform.material.casts_shadows = casts;
        layer.transform.material.accepts_shadows = ShadowMode::On;
        let op = Op::AddLayer {
            comp: self.comp,
            index: 0,
            layer: Box::new(layer),
        };
        apply(&mut self.doc, &op).unwrap();
    }

    fn card(&mut self, at: (f64, f64, f64), scale: f64, casts: ShadowMode) {
        self.add(LayerKind::Solid { def: self.grey }, at, scale, casts);
    }

    fn light(&mut self, kind: LightKind, z: f64, haze: f64) {
        let mut light = LightDef {
            kind,
            casts_shadows: true,
            shadow_diffusion: Property::fixed(0.0),
            ..LightDef::default()
        };
        light.haze.amount = Property::fixed(haze);
        light.haze.density = Property::fixed(100.0);
        let light = LayerKind::Light {
            light: Box::new(light),
        };
        let comp = self.doc.comp(self.comp).unwrap();
        let (x, y) = (f64::from(comp.width) / 2.0, f64::from(comp.height) / 2.0);
        self.add(light, (x, y, z), 100.0, ShadowMode::Off);
    }

    fn pixels(self, shared: &mut HeadlessRenderer) -> Vec<u8> {
        let doc = Arc::new(self.doc);
        shared.render_rgba(&doc, self.comp, 0, 1.0).unwrap().0
    }

    fn draw(self, shared: &mut HeadlessRenderer) -> impl Fn((f64, f64)) -> i32 {
        let rgba = self.pixels(shared);
        move |(x, y)| i32::from(rgba[(y as usize * SIZE as usize + x as usize) * 4])
    }
}

fn spot(i: usize) -> (f64, f64) {
    let step = f64::from(SIZE) / 7.0;
    let (x, y) = ((i % ACROSS) as f64, (i / ACROSS) as f64);
    ((x + 1.0) * step, (y + 1.5) * step)
}

#[test]
fn every_card_past_sixteen_shades_the_floor() {
    let Ok(mut shared) = HeadlessRenderer::shared() else {
        return lumit_gpu::no_adapter();
    };
    let mut scene = Scene::new();
    scene.card((MIDDLE, MIDDLE, 0.0), 400.0, ShadowMode::Off);
    for i in 0..CARDS {
        let (x, y) = spot(i);
        scene.card((x, y, -10.0 - i as f64 * 4.0), 16.0, ShadowMode::Only);
    }
    scene.light(LightKind::Parallel, -500.0, 0.0);
    let at = scene.draw(&mut shared);
    let open = at((2.0, 2.0));
    for i in 0..CARDS {
        let shaded = at(spot(i));
        assert!(shaded + 40 < open, "card {i}: {shaded} beside {open}");
    }
}

#[test]
fn every_card_past_sixteen_cuts_a_shaft_in_the_haze() {
    let Ok(mut shared) = HeadlessRenderer::shared() else {
        return lumit_gpu::no_adapter();
    };
    let mut draw = |without: Option<usize>| {
        let mut scene = Scene::new();
        for i in (0..CARDS).filter(|i| without != Some(*i)) {
            let (x, y) = spot(i);
            scene.card((x, y, 0.0), 20.0, ShadowMode::Only);
        }
        scene.light(LightKind::Point, 200.0, 100.0);
        scene.pixels(&mut shared)
    };
    let all = draw(None);
    for i in [0, CARDS - 1] {
        let open = draw(Some(i));
        let cut = all
            .iter()
            .zip(&open)
            .filter(|(a, b)| a.abs_diff(**b) > 1 && a < b)
            .count();
        assert!(cut > 300, "card {i} darkens only {cut} values");
    }
}

#[test]
fn a_card_past_sixteen_shades_a_model() {
    let Ok(mut shared) = HeadlessRenderer::shared() else {
        return lumit_gpu::no_adapter();
    };
    let mut draw = |blocked: bool| {
        let mut scene = Scene::new();
        let ball = LayerKind::Mesh {
            shape: MeshShape::Sphere,
        };
        scene.add(ball, (MIDDLE, MIDDLE, 0.0), 60.0, ShadowMode::Off);
        for i in 0..CARDS {
            let y = 20.0 + i as f64 * 8.0;
            scene.card((20.0, y, -70.0), 6.0, ShadowMode::Only);
        }
        if blocked {
            scene.card((MIDDLE, MIDDLE, -400.0), 200.0, ShadowMode::Only);
        }
        scene.light(LightKind::Parallel, -500.0, 0.0);
        scene.draw(&mut shared)((MIDDLE, MIDDLE))
    };
    let (shaded, open) = (draw(true), draw(false));
    assert!(shaded + 40 < open, "{shaded} and {open} without the card");
}

#[test]
fn an_export_from_the_middle_of_a_shot_matches_the_preview() {
    let Ok(mut shared) = HeadlessRenderer::shared() else {
        return lumit_gpu::no_adapter();
    };
    let mut scene = Scene::sized(1024, 64);
    let large = Uuid::now_v7();
    scene.doc.items.push(ProjectItem::Solid(SolidDef {
        id: large,
        name: "Large".into(),
        colour: LinearColour([0.3, 0.3, 0.3, 1.0]),
        width: 1024,
        height: 1024,
        extra: serde_json::Map::new(),
    }));
    scene.card((512.0, 32.0, 0.0), 1100.0, ShadowMode::Off);
    scene.light(LightKind::Parallel, -500.0, 0.0);
    let secs = |s: i64| CompTime(Rational::new(s, 1).unwrap());
    for (cards, from, to) in [(20, 0, 1), (299, 1, 4)] {
        let already = scene.doc.comp(scene.comp).unwrap().layers.len();
        for i in 0..cards {
            let (x, y) = (f64::from(i % 60), f64::from(i / 60));
            let at = (x * 17.0 + 10.3, y * 12.0 + 8.2, -20.0 - x);
            scene.card(at, 7.0, ShadowMode::Only);
        }
        let kind = LayerKind::Solid { def: large };
        scene.add(kind, (0.0, 30.0, -90.0), 4.0, ShadowMode::Only);
        let comp = scene.doc.comp_mut(scene.comp).unwrap();
        let key = |second, value| Keyframe {
            time: Rational::new(second, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let slide = Animation::Keyframed(vec![key(0, 100.0), key(4, 900.0)]);
        comp.layers[0].transform.position_x.animation = slide;
        let added = comp.layers.len() - already;
        for layer in &mut comp.layers[..added] {
            (layer.in_point, layer.out_point) = (secs(from), secs(to));
        }
    }
    let comp = scene.doc.comp(scene.comp).unwrap();
    let side = |t| lumit_core::shadow_size::sides(&scene.doc, comp, t).unwrap()[0];
    assert_eq!([side(0.5), side(2.5)], [1024, 512]);

    let doc = Arc::new(scene.doc);
    let mut preview = |frame: usize| {
        let (rgba, w, h) = shared
            .render_rgba(&doc, scene.comp, frame as u64, 1.0)
            .unwrap();
        let rgb = rgba.chunks_exact(4).map(|p| [p[0], p[1], p[2]]);
        ((w, h), rgb.collect::<Vec<_>>())
    };
    let first_shot = preview(12);
    let played: Vec<_> = (62..65).map(&mut preview).collect();
    assert!(played[0] != first_shot && played[0] != played[1] && played[1] != played[2]);
    let export = super::group_effects::exported(doc.clone(), scene.comp, 62..65);
    for (n, (seen, written)) in played.iter().zip(&export).enumerate() {
        assert_eq!(seen.0, written.0);
        let apart = seen.1.iter().zip(&written.1).filter(|(a, b)| a != b);
        assert_eq!(apart.count(), 0, "frame {}", 62 + n);
    }
    assert_eq!(export.len(), played.len());
}
