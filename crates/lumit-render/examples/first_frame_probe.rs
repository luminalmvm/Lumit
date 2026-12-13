#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::model::{Composition, Document, LinearColour, ProjectItem};
use lumit_core::time::{Duration, FrameRate, Rational};
use lumit_render::{headless::HeadlessRenderer, plan::Quality};
use std::time::Instant;
use uuid::Uuid;

const W: u32 = 1920;
const H: u32 = 1080;

fn empty_doc() -> (std::sync::Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let comp_id = Uuid::now_v7();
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
        id: comp_id,
        name: "Probe".into(),
        width: W,
        height: H,
        frame_rate: FrameRate::new(60, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (std::sync::Arc::new(doc), comp_id)
}

fn ms(at: Instant) -> f64 {
    at.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let t = Instant::now();
    let gpu = lumit_gpu::GpuContext::headless().expect("gpu");
    println!("{:44} {:8.1} ms", "GpuContext::headless", ms(t));

    let t = Instant::now();
    let _colour = lumit_gpu::ColourEngine::new(&gpu);
    println!("{:44} {:8.1} ms", "ColourEngine::new", ms(t));

    let t = Instant::now();
    let _compositor = lumit_gpu::composite::Compositor::new(&gpu);
    println!("{:44} {:8.1} ms", "Compositor::new", ms(t));

    let t = Instant::now();
    let _fx = lumit_gpu::fx::FxEngine::new(&gpu);
    println!(
        "{:44} {:8.1} ms",
        "FxEngine::new (every WGSL kernel)",
        ms(t)
    );

    let t = Instant::now();
    let _scope = lumit_gpu::scope::ScopeEngine::new(&gpu);
    println!("{:44} {:8.1} ms", "ScopeEngine::new", ms(t));

    let t = Instant::now();
    let mut r = HeadlessRenderer::new().expect("gpu");
    println!(
        "{:44} {:8.1} ms",
        "HeadlessRenderer::new (worker start)",
        ms(t)
    );

    let (doc, comp) = empty_doc();
    let q = Quality {
        draft: false,
        auto_res: false,
        display_scale: 1.0,
        divisor: 1,
        shown_size: false,
    };

    let t = Instant::now();
    let first = r
        .render_prepared(&doc, comp, 0, q, true, false)
        .expect("render");
    println!("{:44} {:8.1} ms", "empty comp, FIRST frame", ms(t));

    #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
    {
        let t = Instant::now();
        r.present_prepared(&first, 0).expect("publish");
        println!("{:44} {:8.1} ms", "empty comp, FIRST publish", ms(t));
    }
    drop(first);

    for f in 1..4 {
        let t = Instant::now();
        let p = r
            .render_prepared(&doc, comp, f, q, true, false)
            .expect("render");
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        r.present_prepared(&p, 0).expect("publish");
        drop(p);
        println!("{:44} {:8.1} ms", format!("empty comp, frame {f}"), ms(t));
    }
}
