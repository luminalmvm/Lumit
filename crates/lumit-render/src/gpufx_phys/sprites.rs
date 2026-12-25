use lumit_budget::{Reservation, Tier};
use lumit_core::fx::effects::particulate::Particulate as P;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::phys_flake::SpriteMips;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::AuxSlot;
use crate::gpufx_particulate::{sprite_atlas, sprite_pictures, Particulate};

pub(crate) struct Sprite {
    pub(crate) tex: wgpu::Texture,
    pub(crate) cells: [u32; 4],
    pub(crate) fit: [f32; 4],
    pub(crate) aspect: f32,
    _held: Reservation,
}

pub(crate) fn prepare(
    fx: &FxEngine,
    ctx: &GpuContext,
    p: Params<'_>,
    aux: AuxSlot<'_>,
) -> Option<Option<Sprite>> {
    if !P::read(p).draws_sprites() {
        return Some(None);
    }
    let (preset, ready_made) = Particulate::preset_sprite(fx, ctx, p);
    let pictures = if ready_made {
        Vec::new()
    } else {
        sprite_pictures(aux)
    };
    let (atlas, frames) = sprite_atlas(fx, ctx, &pictures, p);
    let picture = if ready_made {
        preset.as_ref()
    } else {
        atlas.as_ref().or(pictures.first().copied())
    };
    let Some(picture) = picture else {
        return Some(None);
    };
    let (step, _, _, bytes) = SpriteMips::plan(picture.width(), picture.height());
    let mips = fx
        .take_kept::<SpriteMips>()
        .unwrap_or_else(|| Box::new(SpriteMips::new(ctx)));
    let made = crate::sim::phys::with_room(
        ctx,
        || mips.make(ctx, picture),
        || (bytes, ctx.ledger().free(Tier::Vram)),
    );
    fx.keep(mips);
    let cell = [
        picture.width() as f32 / (step * frames.cols()) as f32,
        picture.height() as f32 / (step * frames.rows()) as f32,
    ];
    if let Some(atlas) = atlas {
        ctx.recycle(atlas);
    }
    let (tex, held) = made?;
    Some(Some(Sprite {
        tex,
        cells: [1, frames.time, frames.count.max(1), frames.cols()],
        fit: [cell[0], cell[1], frames.rate, 0.0],
        aspect: cell[1] / cell[0].max(1e-6),
        _held: held,
    }))
}
