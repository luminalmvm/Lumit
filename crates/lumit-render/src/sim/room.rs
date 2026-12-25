use std::sync::Arc;

use lumit_budget::Tier;
use lumit_gpu::GpuContext;
use web_time::{Duration, Instant};

use super::{clear_kept_on, phys, phys_air, with_store};

pub(super) const UNUSED: Duration = Duration::from_secs(10);

fn short(ctx: &GpuContext, wanted: u64) -> bool {
    let ledger = ctx.ledger();
    wanted <= ledger.budget(Tier::Vram) && wanted.saturating_mul(2) > ledger.free(Tier::Vram)
}

fn give_back_oldest(ctx: &GpuContext, unused: Duration, newest_air: bool) -> bool {
    let cold = with_store(ctx, |s| s.kept.evict_cold_half() | s.phys.evict_cold_half());
    if phys_air::evict_cold_half(ctx) | cold.unwrap_or(false) {
        let _ = with_store(ctx, |s| s.pool.clear());
        return true;
    }
    let idle = |back: &Instant| back.elapsed() >= unused;
    let walk = with_store(ctx, |s| s.phys.oldest()).flatten().filter(idle);
    let air = phys_air::oldest(ctx, newest_air).filter(idle);
    match (walk, air) {
        (Some(walk), air) if air.is_none_or(|air| walk <= air) => {
            with_store(ctx, |s| s.phys.drop_oldest()).unwrap_or(false)
        }
        (_, Some(_)) => phys_air::drop_oldest(ctx, newest_air),
        _ => unused.is_zero() && with_store(ctx, super::smoke::drop_oldest).unwrap_or(false),
    }
}

pub(super) fn made<T>(
    ctx: &GpuContext,
    wanted: u64,
    newest_air: bool,
    make: impl Fn() -> Option<T>,
) -> Option<T> {
    let mut made = ctx.made(&make);
    while made.is_none() && short(ctx, wanted) && give_back_oldest(ctx, Duration::ZERO, newest_air)
    {
        made = ctx.made(&make);
    }
    made.or_else(|| {
        clear_kept_on(ctx);
        ctx.made(&make)
    })
}

pub(crate) fn free_up(ctx: &GpuContext, need: u64) {
    let ledger = Arc::clone(ctx.ledger());
    if need > ledger.budget(Tier::Vram) {
        return;
    }
    while ledger.free(Tier::Vram) < need && give_back_oldest(ctx, UNUSED, true) {}
    if ledger.free(Tier::Vram) < need {
        phys::thin(ctx, false);
        phys_air::thin(ctx, false);
    }
}
