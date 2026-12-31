use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use super::lens_flare::tables::LensFlareOp;
use crate::GpuContext;

const KEPT: usize = 4;

type Kept = (u64, wgpu::Texture, lumit_budget::Reservation);

#[derive(Default)]
pub(super) struct KeptFlares(Mutex<Vec<Kept>>);

pub(super) fn traced_key(op: &LensFlareOp, w: u32, h: u32, ghosts: u32) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (
        w,
        h,
        ghosts,
        op.bake_key,
        op.grid,
        op.flare_div,
        op.blades,
        op.source,
    )
        .hash(&mut hasher);
    [
        op.coating,
        op.focus_m,
        op.fstop,
        op.aperture_rotation_deg,
        op.roundness,
        op.round_stops,
        op.aperture_softness,
        op.ghost_softness,
        op.frame[0],
        op.frame[1],
        op.sensor_w_mm,
        op.scale,
        op.anamorphic,
        op.barrel_traced,
    ]
    .map(f32::to_bits)
    .hash(&mut hasher);
    op.light_frac.map(f32::to_bits).hash(&mut hasher);
    op.light_tint.map(f32::to_bits).hash(&mut hasher);
    op.manual_lights.len().hash(&mut hasher);
    for light in &op.manual_lights {
        light.map(f32::to_bits).hash(&mut hasher);
    }
    for band in &op.bands {
        band.traced_nm.to_bits().hash(&mut hasher);
        band.sub_idx.hash(&mut hasher);
        for rgb in band.sub_rgb {
            rgb.map(f32::to_bits).hash(&mut hasher);
        }
    }
    hasher.finish()
}

impl KeptFlares {
    pub(super) fn get(&self, key: u64) -> Option<wgpu::Texture> {
        let kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        kept.iter().find(|k| k.0 == key).map(|k| k.1.clone())
    }

    pub(super) fn put(&self, ctx: &GpuContext, key: u64, tex: &wgpu::Texture) {
        let bytes = crate::texture_bytes(tex.format(), tex.width(), tex.height());
        let ledger = ctx.ledger();
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        kept.retain(|k| k.0 != key);
        while kept.len() >= KEPT
            || (!kept.is_empty() && ledger.spare(lumit_budget::Tier::Vram) < bytes)
        {
            kept.remove(0);
        }
        if ledger.spare(lumit_budget::Tier::Vram) < bytes {
            return;
        }
        let Some(held) = ledger.try_reserve(lumit_budget::Tier::Vram, bytes) else {
            return;
        };
        ctx.hand_off_vram(bytes);
        kept.push((key, tex.clone(), held));
    }

    pub(super) fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl super::FxEngine {
    pub fn drop_kept_flares(&self) {
        if let Some(lf) = self.lens_flare.ready() {
            lf.kept.clear();
        }
    }
}
