#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{base_layer, centred_transform, fresh_camera, new_comp_ops, CompSettings};
use lumit_core::model::{
    Document, EffectValue, Layer, LayerInputSource, LayerKind, LinearColour, MatteChannel,
    MatteRef, ProjectItem, SolidDef,
};
use lumit_core::ops::{apply, Op};
use lumit_core::time::Rational;
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const SIZE: u32 = 48;
const BOX: u32 = 8;
const MIDDLE: f64 = 24.0;
const TRAVEL: f64 = 300.0;

fn comp(doc: &mut Document) -> Uuid {
    let settings = CompSettings {
        width: SIZE,
        height: SIZE,
        background: [0.0; 4],
        ..CompSettings::default()
    };
    let (id, ops) = new_comp_ops(doc, settings, None);
    for op in &ops {
        apply(doc, op).unwrap();
    }
    id
}

fn push(doc: &mut Document, comp: Uuid, layer: Layer) {
    let index = doc.comp(comp).unwrap().layers.len();
    let layer = Box::new(layer);
    apply(doc, &Op::AddLayer { comp, index, layer }).unwrap();
}

fn keyed(from: f64, travel: f64) -> Property {
    let key = |time, value| Keyframe {
        time,
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![
            key(Rational::ZERO, from),
            key(Rational::new(1, 1).unwrap(), from + travel),
        ]),
        extra: serde_json::Map::new(),
    }
}

fn solid(doc: &mut Document, comp: Uuid, edit: impl Fn(&mut Layer)) {
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Solid".into(),
        colour: LinearColour([0.9, 0.5, 0.2, 1.0]),
        width: BOX,
        height: BOX,
        extra: serde_json::Map::new(),
    }));
    let mut layer = base_layer(
        "Solid".into(),
        LayerKind::Solid { def },
        doc.comp(comp).unwrap().duration.0,
        centred_transform(f64::from(BOX), f64::from(BOX), SIZE, SIZE),
    );
    layer.switches.motion_blur = true;
    edit(&mut layer);
    push(doc, comp, layer);
}

fn camera(doc: &mut Document, comp: Uuid, zooming: bool) {
    let mut camera = fresh_camera(doc.comp(comp).unwrap(), "Camera".into(), None);
    if zooming {
        camera.transform.position_z = Property::fixed(-100.0);
        if let LayerKind::Camera { zoom, .. } = &mut camera.kind {
            *zoom = keyed(20.0, 4800.0);
        }
    } else {
        camera.transform.position_x = keyed(MIDDLE, TRAVEL);
    }
    push(doc, comp, camera);
}

fn blurred(doc: &mut Document, on: bool) {
    for item in &mut doc.items {
        if let ProjectItem::Composition(c) = item {
            Arc::make_mut(c).motion_blur.enabled = on;
        }
    }
}

fn frame(r: &mut HeadlessRenderer, doc: &Document, comp: Uuid) -> Vec<f32> {
    r.render_preview_linear(&Arc::new(doc.clone()), comp, 1, Default::default())
        .unwrap()
        .0
}

#[test]
fn a_layer_in_a_collapsed_precomp_smears_as_it_does_loose() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    for movement in ["pan", "move", "zoom", "scale"] {
        let by_camera = matches!(movement, "pan" | "zoom");
        let transform = |layer: &mut Layer| match movement {
            "move" => layer.transform.position_x = keyed(MIDDLE, TRAVEL),
            "scale" => layer.transform.scale_x = keyed(-100.0, 6000.0),
            "zoom" => {
                layer.transform.scale_x = keyed(20.0, 4800.0);
                layer.transform.scale_y = keyed(20.0, 4800.0);
            }
            _ => {}
        };
        let mut loose = Document::new();
        let shot = comp(&mut loose);
        solid(&mut loose, shot, |l| {
            l.switches.three_d = movement == "pan";
            transform(l);
        });
        if movement == "pan" {
            camera(&mut loose, shot, false);
        }
        blurred(&mut loose, true);

        let mut nested = Document::new();
        let inner = comp(&mut nested);
        let parent = comp(&mut nested);
        solid(&mut nested, inner, |_| {});
        let mut placed = base_layer(
            "Inner".into(),
            LayerKind::Precomp { comp: inner },
            nested.comp(parent).unwrap().duration.0,
            centred_transform(f64::from(SIZE), f64::from(SIZE), SIZE, SIZE),
        );
        placed.switches.collapse = true;
        placed.switches.motion_blur = true;
        placed.switches.three_d = by_camera;
        if !by_camera {
            transform(&mut placed);
        }
        push(&mut nested, parent, placed);
        if by_camera {
            camera(&mut nested, parent, movement == "zoom");
        }
        blurred(&mut nested, true);

        nested.comp_mut(inner).unwrap().motion_blur.enabled = false;
        let smear = frame(&mut r, &loose, shot);
        let collapsed = frame(&mut r, &nested, parent);
        for (a, b) in smear.iter().zip(&collapsed) {
            assert!((a - b).abs() < 0.01, "{movement}: {b} against {a}");
        }
        blurred(&mut loose, false);
        let sharp = frame(&mut r, &loose, shot);
        nested.comp_mut(inner).unwrap().layers[0]
            .switches
            .motion_blur = false;
        let off = frame(&mut r, &nested, parent);
        for (a, b) in sharp.iter().zip(&off) {
            assert!((a - b).abs() < 0.01, "{movement} off: {b} against {a}");
        }
        let moved = smear
            .iter()
            .zip(&sharp)
            .filter(|(a, b)| (*a - *b).abs() > 0.05);
        assert!(moved.count() > 8, "{movement}: the loose layer smears");
    }
}

#[test]
fn an_expression_fades_a_collapsed_precomp() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut doc = Document::new();
    let inner = comp(&mut doc);
    let parent = comp(&mut doc);
    solid(&mut doc, inner, |_| {});
    let whole = f64::from(SIZE);
    let mut placed = base_layer(
        "Inner".into(),
        LayerKind::Precomp { comp: inner },
        doc.comp(parent).unwrap().duration.0,
        centred_transform(whole, whole, SIZE, SIZE),
    );
    placed.switches.collapse = true;
    let faded = Animation::Expression("thisComp.width".into());
    let opacity = &mut placed.transform.opacity;
    opacity.set_animation(faded);
    opacity.set_expression_language(lumit_core::expression::script::Language::JavaScript);
    push(&mut doc, parent, placed);
    let alpha = frame(&mut r, &doc, parent)[(24 * SIZE as usize + 24) * 4 + 3];
    assert!((alpha - 0.48).abs() < 0.01, "{alpha}");
}

#[test]
fn a_precomps_mask_is_cut_before_its_effects() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let whole = f64::from(SIZE);
    for used in ["drawn", "moving", "matte", "input"] {
        let build = |apart: bool| {
            let mut doc = Document::new();
            let [inner, between, parent] = [0; 3].map(|_| comp(&mut doc));
            let grown = |l: &mut Layer| {
                l.transform.scale_x = Property::fixed(600.0);
                l.transform.scale_y = Property::fixed(600.0);
            };
            solid(&mut doc, inner, grown);
            let placed = |comp| {
                base_layer(
                    "Inner".into(),
                    LayerKind::Precomp { comp },
                    Rational::new(1, 1).unwrap(),
                    centred_transform(whole, whole, SIZE, SIZE),
                )
            };
            let mut cut = placed(inner);
            cut.masks
                .push(lumit_core::mask::Mask::rectangle(12.0, 12.0, 24.0, 24.0));
            let mut dressed = if apart {
                push(&mut doc, between, cut);
                placed(between)
            } else {
                cut
            };
            let mut blur = lumit_core::fx::builtins::instantiate("blur").unwrap();
            let radius = blur.params.iter_mut().find(|p| p.id == "radius").unwrap();
            radius.value = EffectValue::Float(Property::fixed(6.0));
            dressed.effects.push(blur);
            dressed.switches.visible = matches!(used, "drawn" | "moving");
            if used == "moving" {
                dressed.switches.motion_blur = true;
                dressed.transform.position_x = keyed(MIDDLE, TRAVEL);
            }
            let gate = dressed.id;
            push(&mut doc, parent, dressed);
            blurred(&mut doc, used == "moving");
            if matches!(used, "matte" | "input") {
                solid(&mut doc, parent, |l| {
                    grown(l);
                    if used == "matte" {
                        l.matte = Some(MatteRef {
                            layer: gate,
                            channel: MatteChannel::Alpha,
                            inverted: false,
                            source: LayerInputSource::EffectsAndMasks,
                        });
                    } else {
                        let mut set = lumit_core::fx::builtins::instantiate("set_matte").unwrap();
                        for p in &mut set.params {
                            match (p.id.as_str(), &mut p.value) {
                                ("matte", v) => *v = EffectValue::Layer(Some(gate)),
                                ("channel", v) => *v = EffectValue::Choice(0),
                                _ => {}
                            }
                        }
                        l.effects.push(set);
                    }
                });
            }
            (doc, parent)
        };
        let (doc, parent) = build(false);
        let together = frame(&mut r, &doc, parent);
        let (doc, parent) = build(true);
        let apart = frame(&mut r, &doc, parent);
        let soft = apart.chunks(4).filter(|p| p[3] > 0.05 && p[3] < 0.95);
        assert!(soft.count() > 100, "{used}: the edge is blurred");
        for (a, b) in apart.iter().zip(&together) {
            assert!((a - b).abs() < 0.01, "{used}: {b} against {a}");
        }
    }
}

#[test]
fn a_mask_or_a_stroke_added_to_a_precomp_shows_under_its_effects() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    r.keep_effect_outputs(true);
    let mut doc = Document::new();
    let [inner, parent] = [0; 2].map(|_| comp(&mut doc));
    solid(&mut doc, inner, |l| {
        l.transform.scale_x = Property::fixed(600.0);
        l.transform.scale_y = Property::fixed(600.0);
    });
    let whole = f64::from(SIZE);
    let mut layer = base_layer(
        "Inner".into(),
        LayerKind::Precomp { comp: inner },
        Rational::new(1, 1).unwrap(),
        centred_transform(whole, whole, SIZE, SIZE),
    );
    layer
        .effects
        .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
    push(&mut doc, parent, layer);
    let mut before = frame(&mut r, &doc, parent);
    for added in ["mask", "stroke"] {
        let comp = doc.comp_mut(parent).unwrap();
        let layer = &mut comp.layers[0];
        if added == "mask" {
            let mask = lumit_core::mask::Mask::rectangle(12.0, 12.0, 24.0, 24.0);
            layer.masks.push(mask);
        } else {
            let line = vec![(14.0, 24.0), (34.0, 24.0)];
            let mut stroke = lumit_core::paint::PaintStroke::new("Brush", line);
            stroke.width = 8.0;
            layer.paint.push(stroke);
        }
        let shown = frame(&mut r, &doc, parent);
        assert!(shown != before, "the {added} does not show");
        r.clear_frame_textures();
        assert!(
            shown == frame(&mut r, &doc, parent),
            "the {added} is not whole"
        );
        before = shown;
    }
}

#[test]
fn a_moving_precomp_takes_its_mask_with_it() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut loose = Document::new();
    let shot = comp(&mut loose);
    solid(&mut loose, shot, |l| {
        l.transform.position_x = keyed(MIDDLE, TRAVEL);
    });
    let mut nested = Document::new();
    let inner = comp(&mut nested);
    let parent = comp(&mut nested);
    solid(&mut nested, inner, |l| {
        l.transform.scale_x = Property::fixed(600.0);
        l.transform.scale_y = Property::fixed(600.0);
    });
    let whole = f64::from(SIZE);
    let mut placed = base_layer(
        "Inner".into(),
        LayerKind::Precomp { comp: inner },
        nested.comp(parent).unwrap().duration.0,
        centred_transform(whole, whole, SIZE, SIZE),
    );
    placed.switches.motion_blur = true;
    placed.transform.position_x = keyed(MIDDLE, TRAVEL);
    let (corner, side) = (MIDDLE - f64::from(BOX / 2), f64::from(BOX));
    placed.masks.push(lumit_core::mask::Mask::rectangle(
        corner, corner, side, side,
    ));
    push(&mut nested, parent, placed);
    for on in [false, true] {
        blurred(&mut loose, on);
        blurred(&mut nested, on);
        let expected = frame(&mut r, &loose, shot);
        let masked = frame(&mut r, &nested, parent);
        for (a, b) in expected.iter().zip(&masked) {
            assert!((a - b).abs() < 0.02, "blur {on}: {b} against {a}");
        }
    }
}

#[test]
fn particles_in_a_collapsed_precomp_smear_as_they_do_loose() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let size = f64::from(SIZE);
    for movement in ["pan", "move"] {
        let particles = |doc: &mut Document, comp: Uuid| {
            solid(doc, comp, |l| {
                let mut fx =
                    lumit_core::fx::builtins::instantiate_for_raster("particulate", size, size)
                        .unwrap();
                let number = |v| EffectValue::Float(Property::fixed(v));
                for (id, v) in [
                    ("physical_rate", number(9000.0)),
                    ("particle_speed", number(60.0)),
                    ("particle_size", number(2.0)),
                    ("turbulence", number(0.0)),
                    ("glow", number(0.0)),
                    ("in_scene", EffectValue::Bool(true)),
                    ("seed", EffectValue::Seed(7)),
                ] {
                    fx.params.iter_mut().find(|p| p.id == id).unwrap().value = v;
                }
                l.effects = vec![fx];
                l.switches.three_d = true;
                if movement == "move" {
                    l.transform.position_x = keyed(MIDDLE, TRAVEL);
                }
            });
        };
        let shot_camera = |doc: &mut Document, comp: Uuid| {
            let mut camera = fresh_camera(doc.comp(comp).unwrap(), "Camera".into(), None);
            camera.transform.position_x = match movement {
                "pan" => keyed(MIDDLE, TRAVEL),
                _ => Property::fixed(MIDDLE + 6.0),
            };
            push(doc, comp, camera);
        };
        let mut loose = Document::new();
        let shot = comp(&mut loose);
        particles(&mut loose, shot);
        shot_camera(&mut loose, shot);
        blurred(&mut loose, true);

        let mut nested = Document::new();
        let inner = comp(&mut nested);
        let parent = comp(&mut nested);
        particles(&mut nested, inner);
        let mut placed = base_layer(
            "Inner".into(),
            LayerKind::Precomp { comp: inner },
            nested.comp(parent).unwrap().duration.0,
            centred_transform(size, size, SIZE, SIZE),
        );
        placed.switches.collapse = true;
        placed.switches.motion_blur = true;
        placed.switches.three_d = true;
        push(&mut nested, parent, placed);
        shot_camera(&mut nested, parent);
        blurred(&mut nested, true);

        let smear = frame(&mut r, &loose, shot);
        let collapsed = frame(&mut r, &nested, parent);
        for (a, b) in smear.iter().zip(&collapsed) {
            let near = 0.02 * a.abs().max(1.0);
            assert!((a - b).abs() < near, "{movement}: {b} against {a}");
        }
        blurred(&mut loose, false);
        let sharp = frame(&mut r, &loose, shot);
        let moved = smear
            .iter()
            .zip(&sharp)
            .filter(|(a, b)| (*a - *b).abs() > 0.05);
        assert!(moved.count() > 8, "{movement}: the loose particles smear");
    }
}

#[test]
fn a_time_effect_works_inside_a_collapsed_precomp() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut doc = Document::new();
    let [art, inner, outer] = [(); 3].map(|()| comp(&mut doc));
    solid(&mut doc, art, |l| {
        l.transform.position_x = keyed(4.0, 200.0);
    });
    let mut place = |comp: Uuid, into: Uuid, edit: &dyn Fn(&mut Layer)| {
        let (duration, size) = (doc.comp(into).unwrap().duration.0, f64::from(SIZE));
        let centred = centred_transform(size, size, SIZE, SIZE);
        let mut layer = base_layer(
            "Placed".into(),
            LayerKind::Precomp { comp },
            duration,
            centred,
        );
        edit(&mut layer);
        push(&mut doc, into, layer);
    };
    place(art, inner, &|_| {});
    place(inner, outer, &|l| l.switches.collapse = true);
    let mut shown = |doc: &Document, comp: Uuid, frame: u64| {
        let doc = Arc::new(doc.clone());
        r.render_rgba(&doc, comp, frame, 1.0).unwrap().0
    };
    let opening = shown(&doc, inner, 0);
    let plain = shown(&doc, outer, 7);
    for (name, start) in [
        ("echo", 0),
        ("echo", 6),
        ("posterize_time", 0),
        ("timewarp", 0),
        ("datamosh", 0),
        ("motion_blur", 0),
    ] {
        let mut effect = lumit_core::fx::builtins::instantiate(name).unwrap();
        if name == "motion_blur" {
            let shutter = effect.params.iter_mut().find(|p| p.id == "shutter_angle");
            shutter.unwrap().value = EffectValue::Float(Property::fixed(720.0));
        }
        let mut doc = doc.clone();
        let inside = doc.comp_mut(inner).unwrap();
        inside.layers[0].in_point = inside.frame_rate.time_of_frame(start).unwrap();
        inside.layers[0].effects = vec![effect];
        let direct = shown(&doc, inner, 7);
        assert_ne!(direct, plain, "{name} does nothing here");
        let collapsed = shown(&doc, outer, 7);
        let worst = direct.iter().zip(&collapsed).map(|(a, b)| a.abs_diff(*b));
        assert!(worst.max().unwrap() <= 1, "{name} from frame {start}");
        if name == "datamosh" {
            let first = shown(&doc, inner, 0);
            assert!(first == opening, "nothing comes before the first frame");
        }
    }
}
