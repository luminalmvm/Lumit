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
    credit: RefCell<Option<Arc<Mutex<Reservation>>>>,
    pub(crate) nested: bool,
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
        .saturating_mul(u64::from(tex.sample_count()))
}

impl WorkPool {
    pub(crate) fn handle(&self) -> Self {
        Self {
            frame: RefCell::default(),
            spare: Arc::clone(&self.spare),
            credit: RefCell::default(),
            nested: false,
        }
    }

    pub(crate) fn inherit(&mut self, parent: &Self) {
        self.nested = true;
        self.credit.replace(parent.credit.borrow().clone());
    }

    pub(crate) fn claim(&self, bytes: u64) -> Option<Reservation> {
        let credit = self.credit.borrow();
        let mut held = credit.as_ref()?.lock().ok()?;
        (held.bytes() != 0).then(|| held.split(bytes))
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
        if ctx.recording() {
            return None;
        }
        let tex = self.take_as(ctx, w, h, format, 1, crate::WORK_USAGE)?;
        ctx.blank_before_use(&tex);
        Some(tex)
    }

    pub(crate) fn depth_attachment(
        &self,
        ctx: &GpuContext,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
        samples: u32,
        label: &str,
    ) -> wgpu::Texture {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if ctx.in_frame() {
            if let Some(t) = self.take_as(ctx, w, h, format, samples, usage) {
                return t;
            }
        }
        ctx.charge_vram(crate::texture_bytes(format, w, h).saturating_mul(u64::from(samples)));
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    }

    fn take_as(
        &self,
        ctx: &GpuContext,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
        samples: u32,
        usage: wgpu::TextureUsages,
    ) -> Option<wgpu::Texture> {
        let fits = |t: &wgpu::Texture| {
            t.width() == w
                && t.height() == h
                && t.format() == format
                && t.sample_count() == samples
                && t.usage() == usage
        };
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
        if !self.nested {
            self.credit.take();
        }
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

    pub(crate) fn expire_idle(&self) -> bool {
        let Ok(mut spare) = self.spare.lock() else {
            return false;
        };
        let gone = spare.expire(web_time::Instant::now());
        let idle = spare.pins.is_empty();
        drop(spare);
        drop(gone);
        idle
    }

    pub(crate) fn reserve_frame(
        &self,
        ledger: &Arc<Ledger>,
        estimate: u64,
    ) -> Result<(), BudgetError> {
        if ledger.free(Tier::Vram) < estimate {
            self.let_go();
        }
        let held = ledger.reserve(Tier::Vram, estimate)?;
        self.credit.replace(Some(Arc::new(Mutex::new(held))));
        Ok(())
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
        self.let_go_of_frame();
        self.let_go_of_spare();
    }

    pub(crate) fn let_go_of_frame(&self) {
        self.frame.borrow_mut().clear();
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
        ctx.try_begin_frame(one * 3).expect("the frame fits");
        ctx.charge_vram(one);
        {
            let child = ctx.nested_handle();
            child.try_begin_frame(one * 2).expect("already reserved");
            child.charge_vram(one);
            assert_eq!(ctx.ledger().used(Tier::Vram), before + one * 3);
            child.charge_vram(one * 2);
            assert_eq!(ctx.ledger().used(Tier::Vram), before + one * 4);
            child.end_frame();
        }
        assert_eq!(ctx.ledger().used(Tier::Vram), before + one);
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

    fn new_texture(ctx: &crate::GpuContext, side: u32) -> wgpu::Texture {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reused"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: crate::WORKING_FORMAT,
            usage: crate::WORK_USAGE,
            view_formats: &[],
        })
    }

    fn white_texture(ctx: &crate::GpuContext, side: u32) -> wgpu::Texture {
        let tex = new_texture(ctx, side);
        let view = tex.create_view(&Default::default());
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        }));
        ctx.submit([enc.finish()]);
        tex
    }

    fn blank(ctx: &crate::GpuContext, tex: &wgpu::Texture) -> bool {
        let colour = crate::ColourEngine::new(ctx);
        let held = colour.readback_linear_f32(ctx, tex).unwrap();
        held.iter().all(|v| *v == 0.0)
    }

    #[test]
    fn a_new_texture_never_shows_what_its_memory_held() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        drop(white_texture(&ctx, 97));
        ctx.device.poll(wgpu::Maintain::Wait);
        assert!(blank(&ctx, &new_texture(&ctx, 97)));
    }

    #[test]
    fn a_reused_texture_is_blank_unless_the_next_pass_fills_it() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let small = white_texture(&ctx, 8);
        let given = [16, 16, 16].map(|side| white_texture(&ctx, side));
        ctx.begin_frame();
        given.into_iter().for_each(|t| ctx.recycle(t));
        let take = || ctx.pool.take(&ctx, 16, 16, ctx.working()).unwrap();
        let (untouched, part_filled, filled) = (take(), take(), take());
        ctx.fills(&part_filled, 16, 16, &[&small]);
        ctx.fills(&filled, 16, 16, &[&untouched]);
        ctx.end_frame();
        assert!(blank(&ctx, &untouched));
        assert!(blank(&ctx, &part_filled));
        assert!(!blank(&ctx, &filled));
    }

    #[test]
    fn a_long_frame_loses_no_upload() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let colour = crate::ColourEngine::new(&ctx);
        ctx.begin_frame();
        let pictures: Vec<_> = (0..80u16)
            .map(|n| {
                let level = f32::from(n) / 128.0;
                let data = [level; 8 * 8 * 4].map(f32::to_le_bytes).concat();
                (level, colour.upload_float_frame(&ctx, &data, 8, 8))
            })
            .collect();
        ctx.end_frame();
        for (level, picture) in pictures {
            let read = colour.readback_linear_f32(&ctx, &picture).unwrap();
            assert!(read.iter().all(|v| *v == level), "{level} was lost");
        }
    }
}
