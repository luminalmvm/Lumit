use lumit_core::model::{Composition, Document, LayerKind, ProjectItem};
use lumit_render::cache::work_area_frames;
use lumit_render::headless::HeadlessRenderer;
use lumit_render::plan::Quality;
use std::sync::Arc;
use std::time::Instant;
type E = Box<dyn std::error::Error>;
fn comps(doc: &Document) -> impl Iterator<Item = &Composition> {
    doc.items.iter().filter_map(|item| match item {
        ProjectItem::Composition(c) => Some(&**c),
        _ => None,
    })
}

fn outermost(doc: &Document) -> Option<&Composition> {
    let nested: std::collections::HashSet<_> = comps(doc)
        .flat_map(|c| &c.layers)
        .filter_map(|l| match &l.kind {
            LayerKind::Precomp { comp, .. } => Some(*comp),
            _ => None,
        })
        .collect();
    comps(doc)
        .filter(|c| !nested.contains(&c.id))
        .max_by_key(|c| c.layers.len())
}

fn walk(doc: &Arc<Document>, id: uuid::Uuid, frames: usize) -> Result<f64, E> {
    let comp = comps(doc).find(|c| c.id == id).unwrap();
    let quality = Quality {
        divisor: 1,
        ..Quality::default()
    };
    let (start, end) = work_area_frames(comp);
    let span = end.saturating_sub(start).max(1);
    let mut r = HeadlessRenderer::new()?;
    let (card, memory) = lumit_budget::budgets_for(10 << 30, 16 << 30, r.unified_memory());
    r.set_memory_budgets(card, memory);
    r.set_effect_cache_budget((card / 16) as usize);
    r.set_decode_budget((memory / 8) as usize);
    r.keep_effect_outputs(false);
    r.file_repeated_effect_outputs(true);
    let mut total = 0.0;
    for run in 0..3 {
        let from = start + (span - frames) * run / 2;
        r.render_prepared(doc, id, from as u64, quality, true, false)?;
        r.settle_gpu();
        let t = Instant::now();
        for f in from + 1..from + frames {
            r.render_prepared(doc, id, f as u64, quality, true, false)?;
        }
        r.settle_gpu();
        total += t.elapsed().as_secs_f64() * 1e3;
    }
    Ok(total / (3 * (frames - 1)) as f64)
}
fn main() -> Result<(), E> {
    for effect in lumit_extensions::builtin::effects() {
        lumit_render::gpufx::lfx::register(effect).map_err(|e| e.to_string())?;
    }
    let path = std::env::args().nth(1).unwrap();
    let frames = std::env::args()
        .nth(2)
        .and_then(|n| n.parse().ok())
        .unwrap_or(8);
    let (doc, _) = lumit_project::open(std::path::Path::new(&path)).map_err(|e| e.to_string())?;
    let id = outermost(&doc).unwrap().id;
    let doc = Arc::new(doc);
    let whole = walk(&doc, id, frames)?;
    println!("whole {whole:.2}");
    let names: Vec<_> = comps(&doc)
        .find(|c| c.id == id)
        .unwrap()
        .layers
        .iter()
        .map(|l| (l.id, l.name.clone(), l.effects.len()))
        .collect();
    let mut rows = Vec::new();
    for (layer, name, fx) in names {
        for part in 0..if fx > 0 { 2 } else { 1 } {
            let mut d = (*doc).clone();
            for item in &mut d.items {
                if let ProjectItem::Composition(c) = item {
                    let c = Arc::make_mut(c);
                    for l in &mut c.layers {
                        if l.id == layer {
                            if part == 0 {
                                l.switches.visible = false
                            } else {
                                l.effects.clear()
                            }
                        }
                    }
                }
            }
            let without = walk(&Arc::new(d), id, frames)?;
            rows.push((
                whole - without,
                format!("{name}{}", if part == 1 { " (effects)" } else { "" }),
            ));
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (ms, name) in rows.iter().take(14) {
        println!("{ms:8.2}  {name}");
    }
    Ok(())
}
