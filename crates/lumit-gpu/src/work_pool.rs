use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use lumit_budget::{BudgetError, Ledger, Pressure, Reservation, Tier};

use crate::GpuContext;

const KEEP: std::time::Duration = std::time::Duration::from_secs(2);
const KEEP_FRAMES: u64 = 4;

type Kept = (wgpu::Texture, u64, web_time::Instant);

#[derive(Default)]
struct Spare {
    textures: Vec<Kept>,
    held: Option<Reservation>,
    closed: u64,
    pins: Vec<Kept>,
}

impl Spare {
    fn match_charge(&mut self) {
        let bytes: u64 = self.textures.iter().map(|(t, ..)| bytes_of(t)).sum();
        if let Some(held) = self.held.as_mut() {
            held.shrink_to(bytes);
        }
    }

    fn expire(&mut self, now: web_time::Instant) -> Vec<Kept> {
        let closed = self.closed;
        let fresh = |(_, at, used): &Kept| {
            closed.saturating_sub(*at) <= KEEP_FRAMES && now.duration_since(*used) < KEEP
        };
        let (kept, mut gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.textures)
            .into_iter()
            .partition(fresh);
        self.textures = kept;
        self.match_charge();
        let (pins, old): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.pins).into_iter().partition(fresh);
        self.pins = pins;
        gone.extend(old);
        gone
    }
}

#[derive(Default)]
pub(crate) struct WorkPool {
    frame: RefCell<Vec<wgpu::Texture>>,
    spare: Arc<Mutex<Spare>>,
}

fn pin_texture(ctx: &GpuContext) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("work-pool-pin"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: ctx.working(),
        usage: crate::WORK_USAGE,
        view_formats: &[],
    })
}

fn bytes_of(tex: &wgpu::Texture) -> u64 {
    crate::texture_bytes(tex.format(), tex.width(), tex.height())
}

impl WorkPool {
    pub(crate) fn handle(&self) -> Self {
        Self {
            frame: RefCell::default(),
            spare: Arc::clone(&self.spare),
        }
    }

    pub(crate) fn put(&self, tex: wgpu::Texture) {
        self.frame.borrow_mut().push(tex);
    }

    pub(crate) fn take(
        &self,
        ctx: &GpuContext,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
    ) -> Option<wgpu::Texture> {
        let fits = |t: &wgpu::Texture| t.width() == w && t.height() == h && t.format() == format;
        let mut frame = self.frame.borrow_mut();
        if let Some(i) = frame.iter().position(fits) {
            return Some(frame.swap_remove(i));
        }
        drop(frame);
        let tex = {
            let mut spare = self.spare.lock().ok()?;
            let i = spare.textures.iter().position(|(t, ..)| fits(t))?;
            let (tex, ..) = spare.textures.swap_remove(i);
            spare.match_charge();
            tex
        };
        ctx.charge_vram(bytes_of(&tex));
        Some(tex)
    }

    pub(crate) fn close_frame(&self, charge: Option<Reservation>, ctx: &GpuContext) {
        let ledger = &ctx.ledger;
        let now = web_time::Instant::now();
        let pin = pin_texture(ctx);
        let kept = std::mem::take(&mut *self.frame.borrow_mut());
        let bytes: u64 = kept.iter().map(bytes_of).sum();
        let Ok(mut spare) = self.spare.lock() else {
            return;
        };
        spare.closed += 1;
        let closed = spare.closed;
        match charge.filter(|c| c.bytes() >= bytes) {
            Some(mut charge) => {
                charge.shrink_to(bytes);
                let refused = match spare.held.as_mut() {
                    Some(held) => held.absorb(charge).err(),
                    None => spare.held.replace(charge),
                };
                if refused.is_none() {
                    spare
                        .textures
                        .extend(kept.into_iter().map(|t| (t, closed, now)));
                }
            }
            None => drop(kept),
        }
        spare.pins.push((pin, closed, now));
        let gone = if ledger.pressure(Tier::Vram) == Pressure::Easy {
            spare.expire(now)
        } else {
            spare.held = None;
            spare.pins.clear();
            std::mem::take(&mut spare.textures)
        };
        drop(spare);
        drop(gone);
    }

    pub(crate) fn expire_idle(&self) {
        let gone = self
            .spare
            .lock()
            .map(|mut spare| spare.expire(web_time::Instant::now()));
        drop(gone);
    }

    pub(crate) fn reserve_frame(
        &self,
        ledger: &Arc<Ledger>,
        estimate: u64,
    ) -> Result<Reservation, BudgetError> {
        if ledger.free(Tier::Vram) < estimate {
            self.let_go();
        }
        ledger.reserve(Tier::Vram, estimate)
    }

    pub(crate) fn reserve(
        &self,
        ledger: &Arc<Ledger>,
        bytes: u64,
    ) -> Result<Reservation, BudgetError> {
        ledger.reserve(Tier::Vram, bytes).or_else(|_| {
            self.let_go_of_spare();
            ledger.reserve(Tier::Vram, bytes)
        })
    }

    pub(crate) fn let_go(&self) {
        self.frame.borrow_mut().clear();
        self.let_go_of_spare();
    }

    fn let_go_of_spare(&self) {
        let gone = self
            .spare
            .lock()
            .map(|mut spare| std::mem::take(&mut *spare));
        drop(gone);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use lumit_budget::Tier;

    #[test]
    fn a_kept_work_texture_stays_charged_until_the_card_is_short() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let before = ctx.ledger().used(Tier::Vram);
        let one = crate::texture_bytes(ctx.working(), 64, 36);
        ctx.begin_frame();
        ctx.charge_vram(one);
        let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("kept"),
            size: wgpu::Extent3d {
                width: 64,
                height: 36,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ctx.working(),
            usage: crate::WORK_USAGE,
            view_formats: &[],
        });
        ctx.recycle(tex);
        ctx.end_frame();
        assert_eq!(ctx.ledger().used(Tier::Vram), before + one);

        ctx.begin_frame();
        let again = ctx.pool.take(&ctx, 64, 36, ctx.working());
        assert!(again.is_some());
        assert_eq!(ctx.ledger().used(Tier::Vram), before + one);
        ctx.recycle(again.expect("kept from the last frame"));
        ctx.end_frame();

        let was = ctx.ledger().budget(Tier::Vram);
        ctx.ledger()
            .set_budget(Tier::Vram, ctx.ledger().used(Tier::Vram));
        ctx.begin_frame();
        ctx.end_frame();
        assert_eq!(ctx.ledger().used(Tier::Vram), before);
        ctx.ledger().set_budget(Tier::Vram, was);
    }
}
