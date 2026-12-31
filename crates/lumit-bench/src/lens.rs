use std::sync::Arc;
use std::time::Instant;

use crate::comp::{id, layer, rat};
use crate::scenarios::{elapsed_ms, p95, Measurement};
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::fx::effects::dof_pro::DofPro;
use lumit_core::fx::lens_blur;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::{
    Composition, Document, EffectInstance, EffectValue, Layer, LayerKind, LinearColour,
    ProjectItem, SolidDef,
};
use lumit_core::time::{Duration, FrameRate};
use lumit_render::headless::HeadlessRenderer;
use lumit_render::plan::Quality;
use uuid::Uuid;

const RUNS: u64 = 30;
const SPAN_S: i64 = 10;
const FPS: u32 = 30;
const DOF_RADIUS_PX: f32 = 32.0;
const POINTS: u32 = 16;

const ROWS: [(Option<&str>, &str, &[&str], u32); 10] = [
    (Some("B48"), "Lens scatter", &["lens_scatter"], 0),
    (
        Some("B49"),
        "Lens scatter with a lens map",
        &["lens_scatter"],
        1,
    ),
    (Some("B50"), "Depth of field pro Half", &["dof_pro"], 1),
    (Some("B51"), "Depth of field pro Full", &["dof_pro"], 0),
    (Some("B52"), "Lens flare", &["lens_flare"], 0),
    (
        Some("B53"),
        "Lens distort, Chromatic aberration, Vignette, Lens aberrations",
        &[
            "lens_distort",
            "chromatic_aberration",
            "vignette",
            "lens_aberrations",
        ],
        0,
    ),
    (Some("B54"), "Camera sensor", &["camera_sensor"], 0),
    (Some("B55"), "Film", &["film"], 0),
    (None, "Lens dirt", &["lens_dirt"], 0),
    (None, "Lens aberrations", &["lens_aberrations"], 0),
];

pub(crate) const FULL: Quality = Quality {
    draft: false,
    auto_res: false,
    display_scale: 1.0,
    divisor: 1,
    shown_size: false,
};

pub fn budgets(progress: &mut dyn FnMut(Measurement)) -> Result<Vec<Measurement>, String> {
    let only = std::env::var("BENCH_LENS").ok().filter(|v| !v.is_empty());
    let rows: Vec<_> = ROWS
        .iter()
        .filter(|(row, name, ids, _)| {
            only.as_deref()
                .is_none_or(|o| *row == Some(o) || name.eq_ignore_ascii_case(o) || ids.contains(&o))
        })
        .collect();
    if rows.is_empty() {
        return Err(format!("BENCH_LENS names no lens row: {only:?}"));
    }
    let mut r = HeadlessRenderer::new()?;
    let card = lumit_gpu::adapter_summary().unwrap_or("an unnamed card");
    eprintln!("lumit-bench: lens rows on {card}");
    let runs = crate::scenarios::span_scaled(RUNS);
    let mut out = Vec::new();
    let sizes: &[(u32, u32)] = if crate::scenarios::span_fraction() == 100 {
        &[(1920, 1080), (3840, 2160)]
    } else {
        &[(1920, 1080)]
    };
    for &(w, h) in sizes {
        for (row, name, ids, quality) in &rows {
            let (on, off) = time(&mut r, w, h, ids, *quality, runs)?;
            let ms = (on - off).max(0.0);
            eprintln!(
                "lumit-bench: {} {name} {w}x{h} {ms:.2} ms (95th percentile, above {off:.2} ms)",
                row.unwrap_or("--")
            );
            if let (Some(budget), 1920) = (row, w) {
                let m = Measurement {
                    budget,
                    value_ms: ms,
                    frames: runs,
                };
                progress(m);
                out.push(m);
            }
        }
    }
    Ok(out)
}

fn time(
    r: &mut HeadlessRenderer,
    w: u32,
    h: u32,
    ids: &[&str],
    quality: u32,
    runs: u64,
) -> Result<(f64, f64), String> {
    let docs = [build(w, h, ids, quality)?, build(w, h, &[], 0)?];
    let last = u64::from(FPS) * SPAN_S as u64 - 1;
    for (doc, comp_id) in &docs {
        r.render_prepared(doc, *comp_id, last, FULL, false, false)?;
        r.settle_gpu();
    }
    let mut each = [Vec::new(), Vec::new()];
    for f in 0..runs {
        for ((doc, comp_id), times) in docs.iter().zip(each.iter_mut()) {
            let t = Instant::now();
            r.render_prepared(doc, *comp_id, f, FULL, false, false)?;
            r.settle_gpu();
            times.push(elapsed_ms(t));
        }
    }
    let [mut on, mut off] = each;
    Ok((p95(&mut on), p95(&mut off)))
}

fn build(w: u32, h: u32, ids: &[&str], quality: u32) -> Result<(Arc<Document>, Uuid), String> {
    let mut doc = Document::new();
    let span = rat(SPAN_S, 1);
    let (fw, fh) = (f64::from(w), f64::from(h));
    let (plate, dot) = (id(&format!("Plate {w}")), id("Point 12"));
    solid(&mut doc, plate, "Plate", w, h, [0.18, 0.18, 0.18, 1.0]);
    solid(&mut doc, dot, "Point", 12, 12, [6.0, 5.0, 4.0, 1.0]);

    let mut depth = layer("Depth", LayerKind::Solid { def: plate }, span);
    depth.transform = lumit_core::edits::centred_transform(fw, fh, w, h);
    let mut ramp = effect("gradient", fw, fh)?;
    set(&mut ramp, "start_x", fw * 0.5);
    set(&mut ramp, "end_x", fw * 0.5);
    set(&mut ramp, "end_y", fh);
    depth.effects = vec![ramp];

    let mut noise = layer("Noise", LayerKind::Solid { def: plate }, span);
    noise.transform = lumit_core::edits::centred_transform(fw, fh, w, h);
    let mut fractal = effect("fractal_noise", fw, fh)?;
    if let Some(p) = fractal.params.iter_mut().find(|p| p.id == "evolution") {
        let key = |t: i64, v: f64| Keyframe {
            time: rat(t, 1),
            value: v,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        p.value = EffectValue::Float(Property {
            animation: Animation::Keyframed(vec![key(0, 0.0), key(SPAN_S, 3600.0)]),
            extra: serde_json::Map::new(),
        });
    }
    set(&mut fractal, "complexity", 1.0);
    noise.effects = vec![fractal];

    let mut lens = layer("Lens", LayerKind::Adjustment, span);
    for &name in ids {
        let mut e = effect(name, fw, fh)?;
        if name == "lens_scatter" {
            set(&mut e, "filter", 0.3);
            if let Some(p) = e.params.iter_mut().find(|p| p.id == "map" && quality == 1) {
                p.value = EffectValue::Choice(2);
            }
        }
        if name == "dof_pro" {
            set(&mut e, "near_m", 1.0);
            set(&mut e, "focus_m", 1.0);
            set(&mut e, "far_m", 30.0);
            set(&mut e, "size", f64::from(dof_size(w, h, 1.0, 30.0)));
            if let Some(p) = e.params.iter_mut().find(|p| p.id == "depth") {
                p.value = EffectValue::Layer(Some(depth.id));
            }
            if let Some(p) = e.params.iter_mut().find(|p| p.id == "quality") {
                p.value = EffectValue::Choice(quality);
            }
        }
        lens.effects.push(e);
    }

    let mut layers: Vec<Layer> = vec![lens];
    for i in 0..POINTS {
        let mut l = layer(&format!("Point {i}"), LayerKind::Solid { def: dot }, span);
        let (x, y) = ((i * 7 + 3) % 17, (i * 5 + 2) % 11);
        l.transform = lumit_core::edits::centred_transform(12.0, 12.0, w, h);
        l.transform.position_x = Property::fixed(fw * (f64::from(x) + 0.5) / 17.0);
        l.transform.position_y = Property::fixed(fh * (f64::from(y) + 0.5) / 11.0);
        layers.push(l);
    }
    layers.push(noise);
    layers.push(depth);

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
        id: id(&format!("Lens {w} {quality} {}", ids.join(" "))),
        name: "Lens".into(),
        width: w,
        height: h,
        frame_rate: FrameRate::new(FPS, 1).map_err(|e| e.to_string())?,
        duration: Duration(span),
        background: LinearColour::BLACK,
        work_area: None,
        layers,
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;
    doc.items.push(ProjectItem::Composition(Arc::new(comp)));
    Ok((Arc::new(doc), comp_id))
}

fn dof_size(w: u32, h: u32, focus_m: f32, far_m: f32) -> f32 {
    let optics = DofPro::read(Params::EMPTY).bake_inputs(w, h);
    let Some(b) = lens_blur::bake(&optics, None) else {
        return 1.0;
    };
    let image = |m: f32| {
        let d = (m * 1000.0).max(b.focal_mm * 1.001);
        b.focal_mm * d / (d - b.focal_mm)
    };
    let dz = image(focus_m) - image(far_m);
    let bin = lens_blur::dz_bin(dz, b.dz_max_mm);
    let scale = dz.abs() / lens_blur::dz_centre(bin, b.dz_max_mm).abs().max(1e-6);
    let span_mm = b
        .span_mm
        .get(bin * lens_blur::AZIMUTH_BINS)
        .copied()
        .unwrap_or(0.0);
    let span_px = span_mm * scale * w as f32 / optics.sensor_w_mm.max(1.0);
    let target = DOF_RADIUS_PX * w as f32 / 1920.0;
    if span_px > 0.0 {
        (target / span_px).clamp(0.0, 16.0)
    } else {
        1.0
    }
}

pub(crate) fn solid(doc: &mut Document, def: Uuid, name: &str, w: u32, h: u32, colour: [f32; 4]) {
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: name.into(),
        colour: LinearColour(colour),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
}

fn effect(name: &str, w: f64, h: f64) -> Result<EffectInstance, String> {
    lumit_core::fx::builtins::instantiate_for_raster(name, w, h)
        .ok_or_else(|| format!("{name} is not in the catalogue"))
}

fn set(e: &mut EffectInstance, param: &str, v: f64) {
    if let Some(p) = e.params.iter_mut().find(|p| p.id == param) {
        p.value = EffectValue::Float(Property::fixed(v));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    #[ignore = "a timing run: BENCH_LENS=B50 cargo test --release -p lumit-bench -- --ignored lens"]
    fn lens_budgets() {
        super::budgets(&mut |m| eprintln!("{m:?}")).unwrap();
    }
}
