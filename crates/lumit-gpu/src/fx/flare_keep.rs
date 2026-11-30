use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use super::lens_flare::LensFlareOp;
use crate::GpuContext;

const KEPT: usize = 4;

type Kept = (u64, wgpu::Texture, lumit_budget::Reservation);

#[derive(Default)]
pub(super) struct KeptFlares(Mutex<Vec<Kept>>);

pub(super) fn traced_key(op: &LensFlareOp, w: u32, h: u32, ghosts: u32) -> u64 {
    let traced = LensFlareOp {
        intensity: 0.0,
        starburst_intensity: 0.0,
        mix: 0.0,
        blend: 0,
        ..op.clone()
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{traced:?}").hash(&mut hasher);
    (w, h, ghosts).hash(&mut hasher);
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
