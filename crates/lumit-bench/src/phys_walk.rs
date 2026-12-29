use crate::comp::{layer, rat};
use crate::scenarios::Measurement;
use lumit_core::anim::Property;
use lumit_core::model::{Composition, Document, EffectValue, LayerKind, LinearColour, ProjectItem};
use lumit_core::time::{Duration, FrameRate};
use lumit_gpu::fx::phys_sim::PhysWork;
use std::sync::Arc;
use uuid::Uuid;

const WARM: i64 = 105;
const RUNS: i64 = 30;

pub fn budgets(progress: &mut dyn FnMut(Measurement)) -> Result<Vec<Measurement>, String> {
    let step = walked(
        "B42",
        &[
            ("physical_rate", 700_000.0),
            ("physical_max_particles", 2_000_000.0),
            ("turbulence", 200.0),
        ],
        &[],
    )?;
    if let Some(step) = step {
        progress(step);
    }
    let air = walked(
        "B44",
        &[
            ("physical_rate", 350_000.0),
            ("physical_max_particles", 1_100_000.0),
            ("atmosphere_cells", 128.0),
        ],
        &[
            ("atmosphere_model", EffectValue::Choice(1)),
            ("atmosphere_detail", EffectValue::Choice(4)),
            ("atmosphere_fit", EffectValue::Bool(false)),
        ],
    )?;
    if let Some(air) = air {
        progress(air);
    }
    Ok(step.into_iter().chain(air).collect())
}

fn walked(
    budget: &'static str,
    floats: &[(&str, f64)],
    others: &[(&str, EffectValue)],
) -> Result<Option<Measurement>, String> {
    let ctx = lumit_gpu::GpuContext::headless().map_err(|_| "no graphics adapter".to_string())?;
    let most = floats
        .iter()
        .find(|(id, _)| *id == "physical_max_particles");
    let (needs, has) = PhysWork::refusal(&ctx, most.map_or(0, |(_, n)| *n as u32), 0);
    if needs > has {
        eprintln!(
            "lumit-bench: {budget} skipped, it needs {needs} bytes and this card gives {has}"
        );
        return Ok(None);
    }
    let span = rat(30, 1);
    let mut host = layer("Particles", LayerKind::Null, span);
    let mut e = lumit_core::fx::builtins::instantiate("particulate")
        .ok_or_else(|| "particulate is not in the catalogue".to_string())?;
    for p in &mut e.params {
        if let Some((_, v)) = floats.iter().find(|(id, _)| *id == p.id) {
            p.value = EffectValue::Float(Property::fixed(*v));
        }
        if let Some((_, v)) = others.iter().find(|(id, _)| *id == p.id) {
            p.value = v.clone();
        }
    }
    let effect = e.id;
    let host_id = host.id;
    host.effects = vec![e];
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
        name: budget.into(),
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(30, 1).map_err(|e| e.to_string())?,
        duration: Duration(span),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![host],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    let doc = Arc::new(doc);
    let walk = |frame: i64| -> Result<f64, String> {
        let t = std::time::Instant::now();
        lumit_render::sim::phys::walk_to(&ctx, &doc, comp_id, host_id, effect, frame)
            .ok_or_else(|| format!("{budget}: the walk stopped"))?;
        ctx.device.poll(wgpu::Maintain::Wait);
        Ok(t.elapsed().as_secs_f64() * 1000.0)
    };
    let warm = crate::scenarios::span_scaled(WARM as u64) as i64;
    let runs = crate::scenarios::span_scaled(RUNS as u64) as i64;
    walk(warm)?;
    let mut times = (warm + 1..=warm + runs)
        .map(walk)
        .collect::<Result<Vec<_>, _>>()?;
    times.sort_by(f64::total_cmp);
    let at = (times.len() * 95 / 100).min(times.len().saturating_sub(1));
    let value_ms = times.get(at).copied().unwrap_or(0.0);
    eprintln!("lumit-bench: {budget} {value_ms:.2} ms a frame");
    Ok(Some(Measurement {
        budget,
        value_ms,
        frames: runs as u64,
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    #[ignore = "a timing run: cargo test --release -p lumit-bench -- --ignored phys_walk"]
    fn phys_walk_budget() {
        super::budgets(&mut |m| eprintln!("{m:?}")).unwrap();
    }
}
