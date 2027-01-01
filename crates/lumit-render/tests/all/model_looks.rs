#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::edits::{new_comp_ops, CompSettings};
use lumit_core::model::{Document, FootageItem, LayerKind, MediaRef, ProjectItem};
use lumit_core::ops::{apply, Op};
use lumit_gpu::mesh::display::{ModelDisplay, Shading};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

fn triangle(dir: &std::path::Path) -> std::path::PathBuf {
    let floats: [f32; 9] = [-1.0, -1.0, 0.0, 1.0, -1.0, 0.0, 0.0, 1.0, 0.0];
    let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    std::fs::write(dir.join("triangle.bin"), bytes).unwrap();
    let json = r#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3",
            "min":[-1,-1,0],"max":[1,1,0]}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "buffers":[{"byteLength":36,"uri":"triangle.bin"}]}"#;
    let path = dir.join("triangle.gltf");
    std::fs::write(&path, json).unwrap();
    path
}

fn project(path: &std::path::Path) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: 64,
        height: 64,
        ..CompSettings::default()
    };
    let (inner, ops) = new_comp_ops(&doc, settings.clone(), None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let item = FootageItem {
        id: Uuid::now_v7(),
        name: "triangle.gltf".into(),
        media: MediaRef {
            relative_path: String::new(),
            absolute_path: path.to_string_lossy().into_owned(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        colour_space: None,
        sequence: None,
        extra: serde_json::Map::new(),
        source_layer: None,
        interpretation: Default::default(),
    };
    let model = lumit_core::model_layer::model_layer(doc.comp(inner).unwrap(), &item);
    doc.items.push(ProjectItem::Footage(item));
    let add = |doc: &mut Document, comp, layer| {
        apply(
            doc,
            &Op::AddLayer {
                comp,
                index: 0,
                layer: Box::new(layer),
            },
        )
        .unwrap();
    };
    add(&mut doc, inner, model);
    let (parent, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let duration = doc.comp(inner).unwrap().duration.0;
    let placed = lumit_core::edits::base_layer(
        "placed".into(),
        LayerKind::Precomp { comp: inner },
        duration,
        lumit_core::edits::centred_transform(64.0, 64.0, 64, 64),
    );
    add(&mut doc, parent, placed);
    (Arc::new(doc), parent)
}

#[test]
fn a_shaded_precomp_never_reaches_a_final_frame() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (doc, parent) = project(&triangle(dir.path()));
    let mut shown = |shading| {
        lumit_render::model::show_models(ModelDisplay {
            shading,
            faces: false,
        });
        r.render_rgba(&doc, parent, 0, 1.0).expect("the render").0
    };
    let clean = shown(Shading::Final);
    let shaded = shown(Shading::Shaded);
    let after = shown(Shading::Final);
    lumit_render::model::show_models(ModelDisplay::default());
    assert!(clean.iter().any(|&v| v > 8), "the triangle draws");
    assert!(shaded != clean, "a Shaded view draws its own picture");
    assert!(after == clean, "Final after Shaded is a clean Final");
}

#[test]
fn a_collapsed_model_takes_its_parents_light() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (doc, parent) = project(&triangle(dir.path()));
    let mut doc = (*doc).clone();
    let LayerKind::Precomp { comp } = doc.comp(parent).unwrap().layers[0].kind else {
        panic!("project() places a precomp first");
    };
    let inner = doc.comp(comp).unwrap().clone();
    let mut tf = lumit_core::edits::centred_transform(64.0, 64.0, 64, 64);
    tf.position_z = lumit_core::anim::Property::fixed(-40.0);
    let light = lumit_core::edits::base_layer(
        "light".into(),
        LayerKind::Light {
            light: Box::new(lumit_core::model::LightDef::default()),
        },
        inner.duration.0,
        tf,
    );
    let place = doc.comp_mut(parent).unwrap();
    place.layers[0].switches.three_d = true;
    place.layers[0].switches.collapse = true;
    place.layers.insert(0, light);
    let collapsed = r
        .render_rgba(&Arc::new(doc.clone()), parent, 0, 1.0)
        .unwrap()
        .0;
    let place = doc.comp_mut(parent).unwrap();
    place.layers[1] = inner.layers[0].clone();
    let direct = r.render_rgba(&Arc::new(doc), parent, 0, 1.0).unwrap().0;
    assert!(direct.iter().any(|&v| v > 8), "the light reaches the model");
    assert!(collapsed == direct);
}

#[test]
fn a_texture_comp_shows_without_its_guides_and_keeps_its_soft_colour() {
    use lumit_core::anim::Property;
    use lumit_core::model::{EffectValue, LinearColour, SolidDef};
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (doc, parent) = project(&triangle(dir.path()));
    let mut doc = (*doc).clone();
    let LayerKind::Precomp { comp: inner } = doc.comp(parent).unwrap().layers[0].kind else {
        panic!("project() places a precomp first");
    };
    let settings = CompSettings {
        width: 64,
        height: 64,
        ..CompSettings::default()
    };
    let (texture, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let duration = doc.comp(inner).unwrap().duration.0;
    let middle = lumit_core::edits::centred_transform(64.0, 64.0, 64, 64);
    for colour in [[1.0, 1.0, 1.0, 1.0], [1.0, 0.0, 0.0, 1.0]] {
        let def = SolidDef {
            id: Uuid::now_v7(),
            name: "plain".into(),
            colour: LinearColour(colour),
            width: 64,
            height: 64,
            extra: serde_json::Map::new(),
        };
        let kind = LayerKind::Solid { def: def.id };
        doc.items.push(ProjectItem::Solid(def));
        let layer = lumit_core::edits::base_layer("plain".into(), kind, duration, middle.clone());
        doc.comp_mut(texture).unwrap().layers.insert(0, layer);
    }
    let kind = LayerKind::Precomp { comp: texture };
    let mut source = lumit_core::edits::base_layer("texture".into(), kind, duration, middle);
    source.switches.visible = false;
    let mut rows =
        lumit_core::fx::builtins::instantiate(lumit_core::model_material::MATCH_NAME).unwrap();
    for p in &mut rows.params {
        match p.id.as_str() {
            "base_colour" => p.value = EffectValue::Colour([1.0; 4].map(Property::fixed)),
            "base_colour_layer" => p.value = EffectValue::Layer(Some(source.id)),
            _ => {}
        }
    }
    let place = doc.comp_mut(inner).unwrap();
    if let LayerKind::Model { settings, .. } = &mut place.layers[0].kind {
        settings.materials = vec![Some(rows)];
    }
    place.layers.push(source);

    let mut shown = |doc: &Document| {
        let doc = Arc::new(doc.clone());
        r.render_rgba(&doc, parent, 0, 1.0).expect("the render").0
    };
    let top = |doc: &mut Document, change: &dyn Fn(&mut lumit_core::model::Switches)| {
        change(&mut doc.comp_mut(texture).unwrap().layers[0].switches);
    };
    let red = shown(&doc);
    top(&mut doc, &|s| s.guide = true);
    let guided = shown(&doc);
    top(&mut doc, &|s| s.solo = true);
    let soloed = shown(&doc);
    top(&mut doc, &|s| (s.visible, s.solo) = (false, false));
    let clean = shown(&doc);
    assert!(clean.iter().any(|&v| v > 200), "the triangle is white");
    assert!(red != clean, "the red solid covers it");
    assert!(guided == clean && soloed == clean, "a guide stays off it");

    let mut half = |doc: &mut Document, picture: f64, material: f64| {
        let solid = &mut doc.comp_mut(texture).unwrap().layers[1];
        solid.transform.opacity = Property::fixed(picture);
        let model = &mut doc.comp_mut(inner).unwrap().layers[0];
        if let LayerKind::Model { settings, .. } = &mut model.kind {
            let rows = settings.materials[0].as_mut().unwrap();
            let row = rows.params.iter_mut().find(|p| p.id == "opacity").unwrap();
            row.value = EffectValue::Float(Property::fixed(material));
        }
        shown(doc)
    };
    let by_picture = half(&mut doc, 50.0, 99.9);
    let by_material = half(&mut doc, 100.0, 50.0);
    let off = by_picture.iter().zip(&by_material);
    assert!(off.map(|(a, b)| a.abs_diff(*b)).max() <= Some(2));
}

#[test]
fn a_pixelated_material_shows_its_picture_with_hard_edges() {
    use lumit_core::model::EffectValue;
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let bmp = |colours: [[u8; 3]; 2]| {
        let mut file = b"BM\x3e\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
        file.extend([2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0]);
        file.extend([0; 24]);
        file.extend(colours.concat());
        file.extend([0; 2]);
        file
    };
    let picture = bmp([[0, 0, 0], [255, 255, 255]]);
    std::fs::write(dir.path().join("two.bmp"), picture).unwrap();
    let mtl = "newmtl two\nKd 1 1 1\nmap_Kd two.bmp\n";
    std::fs::write(dir.path().join("card.mtl"), mtl).unwrap();
    let card = dir.path().join("card.obj");
    let text = "mtllib card.mtl\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\n\
        vt 0.25 0\nvt 0.75 0\nvt 0.75 1\nvt 0.25 1\nusemtl two\nf 1/1 2/2 3/3 4/4\n";
    std::fs::write(&card, text).unwrap();
    let (doc, comp) = project(&card);
    let mut greys = |on: bool| {
        let mut doc = Document::clone(&doc);
        let mut rows =
            lumit_core::fx::builtins::instantiate(lumit_core::model_material::MATCH_NAME).unwrap();
        for p in &mut rows.params {
            if p.id == "pixelated" {
                p.value = EffectValue::Bool(on);
            }
        }
        for item in &doc.items.clone() {
            let ProjectItem::Composition(c) = item else {
                continue;
            };
            for layer in &mut doc.comp_mut(c.id).unwrap().layers {
                if let LayerKind::Model { settings, .. } = &mut layer.kind {
                    settings.materials = vec![Some(rows.clone())];
                }
            }
        }
        let shown = r.render_rgba(&Arc::new(doc), comp, 0, 1.0).unwrap().0;
        let row = &shown[64 * 32 * 4..][..64 * 4];
        let mut seen: Vec<u8> = row.chunks_exact(4).map(|p| p[1]).collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    };
    let (smooth, hard) = (greys(false), greys(true));
    assert!(smooth > 12 && hard < 9, "{smooth} shades, then {hard}");
}
