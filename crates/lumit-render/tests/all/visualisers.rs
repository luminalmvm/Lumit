#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;

use lumit_core::edits::{base_layer, new_comp_ops, CompSettings};
use lumit_core::fx::visualisers::visualisers;
use lumit_core::model::{
    Document, FootageItem, LayerKind, LinearColour, MediaRef, ProjectItem, SolidDef, TransformGroup,
};
use lumit_core::ops::apply;
use lumit_render::headless::HeadlessRenderer;
use uuid::Uuid;

const RATE: u32 = 48_000;
const KICKS: [f64; 3] = [0.5, 1.0, 1.5];

fn beat() -> PathBuf {
    let path = std::env::temp_dir().join(format!("lumit-visualiser-{}.wav", Uuid::now_v7()));
    let frames = RATE * 2;
    let data = frames * 2;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    let turn = std::f64::consts::TAU;
    for i in 0..frames {
        let t = f64::from(i) / f64::from(RATE);
        let mut v = 0.0;
        for k in 0..40 {
            let hz = 220.0 * 1.11f64.powi(k);
            let swell = 0.55 + 0.45 * (f64::from(k) * 1.7).sin();
            v += (turn * hz * t).sin() * 0.05 * swell * 0.95f64.powi(k);
        }
        for at in KICKS.iter().filter(|at| t >= **at) {
            v += (turn * 65.0 * (t - at)).sin() * 0.7 * (-(t - at) * 14.0).exp();
        }
        bytes.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32000.0) as i16).to_le_bytes());
    }
    std::fs::write(&path, bytes).unwrap();
    path
}

fn scene(text: &str, sound: Option<&PathBuf>, (w, h): (u32, u32)) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: w,
        height: h,
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let span = doc.comp(comp).unwrap().duration.0;
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Solid".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let place = TransformGroup::default();
    let mut solid = base_layer("Solid".into(), LayerKind::Solid { def }, span, place);
    let wiring = lumit_core::preset::from_json(text).unwrap().wiring.unwrap();
    let mut set = lumit_core::preset::group_instantiated(&wiring, [0.0, 0.0]);
    lumit_core::fx::particle_presets::fit(text, &mut set.effects, (w, h), [w, h].map(f64::from));
    solid.effects = set.effects;
    solid.graph.nodes = set.nodes;
    solid.graph.edges = set.edges;
    let mut layers = vec![solid];
    if let Some(path) = sound {
        let item = Uuid::now_v7();
        doc.items.push(ProjectItem::Footage(FootageItem {
            sequence: None,
            id: item,
            name: "Beat".into(),
            media: MediaRef {
                relative_path: "beat.wav".into(),
                absolute_path: path.to_string_lossy().into_owned(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
        let place = TransformGroup::default();
        let mut heard = base_layer("Beat".into(), LayerKind::Footage { item }, span, place);
        heard.audio_only = true;
        layers.push(heard);
    }
    doc.comp_mut(comp).unwrap().layers = layers;
    (Arc::new(doc), comp)
}

fn light(rgba: &[u8]) -> f64 {
    let sum: u64 = rgba
        .chunks_exact(4)
        .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
        .sum();
    sum as f64 / (rgba.len() as f64 / 4.0)
}

#[test]
fn every_visualiser_answers_the_kick() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let path = beat();
    let out = std::env::var_os("LUMIT_VISUALISER_OUT").map(PathBuf::from);
    for (name, text, _) in visualisers() {
        let (doc, comp) = scene(&text, Some(&path), (960, 540));
        let (quiet, silent) = scene(&text, None, (960, 540));
        let fps = doc.comp(comp).unwrap().frame_rate.fps();
        let at = |secs: f64| (secs * fps).round() as u64;
        let frame = |r: &mut HeadlessRenderer, doc: &Arc<Document>, comp, secs| {
            r.render_rgba(doc, comp, at(secs), 1.0).unwrap()
        };
        let (hit, w, h) = frame(&mut r, &doc, comp, 1.2);
        let (before, ..) = frame(&mut r, &doc, comp, 0.45);
        let (none, ..) = frame(&mut r, &quiet, silent, 1.2);
        println!(
            "{name}: hit {:.2} before {:.2} silent {:.2}",
            light(&hit),
            light(&before),
            light(&none)
        );
        if let Some(out) = &out {
            for (at, picture) in [("hit", &hit), ("before", &before), ("silent", &none)] {
                std::fs::write(out.join(format!("{name}.{at}.{w}x{h}.raw")), picture).unwrap();
            }
        }
        assert!(light(&hit) > light(&before) * 1.1, "{name}");
        assert!(light(&hit) > light(&none) * 1.2, "{name}");
    }
    let _ = std::fs::remove_file(path);
}
