use lumit_core::model::ProjectItem;
use lumit_core::retime::Interpolation;
use lumit_render::headless::HeadlessRenderer;
use lumit_render::plan::Quality;
use std::sync::Arc;
use std::time::Instant;

fn main() -> Result<(), String> {
    let media = std::env::temp_dir().join("lumit-bench-media");
    let a: Vec<String> = std::env::args().skip(1).collect();
    let half = a.first().is_some_and(|s| s == "half");
    let frames: u64 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(60);
    let opts: Vec<&str> = a.iter().skip(2).map(String::as_str).collect();
    let (mut doc, comp) = lumit_bench::comp::reference_comp(&media)?;
    for item in &mut doc.items {
        if let ProjectItem::Composition(c) = item {
            let c = Arc::make_mut(c);
            for o in &opts {
                if let Some(name) = o.strip_prefix('-') {
                    c.layers.retain(|l| l.name != name);
                }
                match *o {
                    "noflow" => {
                        for l in &mut c.layers {
                            l.interpolation = Interpolation::default();
                        }
                    }
                    "blur" | "mosh" => {
                        let name = if *o == "blur" {
                            "motion_blur"
                        } else {
                            "datamosh"
                        };
                        for l in &mut c.layers {
                            if l.name == "Hero" {
                                l.effects
                                    .extend(lumit_core::fx::builtins::instantiate(name));
                            }
                        }
                    }
                    "nomb" => c.motion_blur.enabled = false,
                    "nofx" => {
                        for l in &mut c.layers {
                            l.effects.clear();
                        }
                    }
                    "nomatte" => {
                        for l in &mut c.layers {
                            l.matte = None;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let doc = Arc::new(doc);
    let q = Quality {
        draft: false,
        auto_res: half,
        display_scale: if half { 0.5 } else { 1.0 },
        divisor: 1,
        shown_size: false,
    };
    let mut r = HeadlessRenderer::new()?;
    let _ = r.frame_key(&doc, comp, 0, q);
    if let Ok(dir) = std::env::var("DUMP") {
        for i in (3..frames).step_by(7) {
            let (px, _, _) = r.render_preview16(&doc, comp, i, q)?;
            let b: Vec<u8> = px.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(format!("{dir}/{i}.raw"), b).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let mut each = Vec::new();
    let t0 = Instant::now();
    for i in 0..frames {
        let t = Instant::now();
        r.render_prepared(&doc, comp, i, q, false, true)?;
        if opts.contains(&"settle") {
            r.settle_gpu();
        }
        each.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    r.settle_gpu();
    let total = t0.elapsed().as_secs_f64() * 1000.0;
    let first = each[0];
    let mut rest = each[1..].to_vec();
    rest.sort_by(f64::total_cmp);
    println!(
        "{a:?}: {:.1} ms/frame, first {first:.0}, median {:.1}, p95 {:.1}, max {:.1}",
        total / frames as f64,
        rest[rest.len() / 2],
        rest[rest.len() * 95 / 100],
        rest[rest.len() - 1]
    );
    Ok(())
}
