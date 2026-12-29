use crate::{texture_bytes, GpuContext, WORK_USAGE};
use lumit_budget::{Reservation, Tier};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use web_time::{Duration, Instant};

const KEEP: Duration = Duration::from_secs(2);
const KEEP_FRAMES: u64 = 4;

type Kept = (StoredTexture, Instant, u64);

#[derive(Default)]
pub(super) struct ScratchTextures {
    kept: Mutex<VecDeque<Kept>>,
    frames: AtomicU64,
}

pub(crate) struct StoredTexture {
    pub(crate) texture: wgpu::Texture,
    pub(crate) reservation: Reservation,
}

impl ScratchTextures {
    pub(super) fn available(&self) -> u64 {
        self.kept.lock().map_or(0, |kept| {
            kept.iter().map(|(t, ..)| t.reservation.bytes()).sum()
        })
    }

    pub(super) fn clear(&self) {
        let held = self
            .kept
            .lock()
            .ok()
            .map(|mut held| std::mem::take(&mut *held));
        drop(held);
    }

    pub(super) fn expire(&self, now: Instant) {
        self.keep_while(|(_, at, _)| now.duration_since(*at) < KEEP);
    }

    fn next_frame(&self) {
        let frame = self.frames.fetch_add(1, Ordering::Relaxed) + 1;
        self.keep_while(|(.., at)| frame.saturating_sub(*at) <= KEEP_FRAMES);
    }

    fn keep_while(&self, fresh: impl Fn(&Kept) -> bool) {
        let Ok(mut kept) = self.kept.lock() else {
            return;
        };
        let fresh = kept.partition_point(fresh);
        let expired = kept.split_off(fresh);
        drop(kept);
        drop(expired);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn contains(&self, matches: impl Fn(&wgpu::Texture) -> bool) -> bool {
        self.kept
            .lock()
            .is_ok_and(|kept| kept.iter().any(|(entry, ..)| matches(&entry.texture)))
    }

    pub(crate) fn take(&self, matches: impl Fn(&wgpu::Texture) -> bool) -> Option<StoredTexture> {
        let mut held = self.kept.lock().ok()?;
        let index = held
            .iter()
            .position(|(entry, ..)| matches(&entry.texture))?;
        held.remove(index).map(|(entry, ..)| entry)
    }

    pub(crate) fn store(&self, incoming: impl IntoIterator<Item = StoredTexture>, allowance: u64) {
        let Ok(mut kept) = self.kept.lock() else {
            return;
        };
        let (now, frame) = (Instant::now(), self.frames.load(Ordering::Relaxed));
        for entry in incoming {
            kept.push_front((entry, now, frame));
        }
        let mut used = kept
            .iter()
            .map(|(t, ..)| t.reservation.bytes())
            .sum::<u64>();
        let mut expired = Vec::new();
        while used > allowance {
            let Some(entry) = kept.pop_back() else { break };
            used -= entry.0.reservation.bytes();
            expired.push(entry);
        }
        drop(kept);
        drop(expired);
    }
}

pub(crate) fn work_texture_desc(
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::TextureDescriptor<'_> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: crate::WORK_USAGE,
        view_formats: &[],
    }
}

impl GpuContext {
    fn blank_before_use(&self, tex: &wgpu::Texture) {
        self.to_blank.borrow_mut().push(tex.clone());
        if self.frame_depth.get() == 0 {
            drop(self.encoder("blank"));
        }
    }

    pub(crate) fn fills(&self, tex: &wgpu::Texture, w: u32, h: u32, from: &[&wgpu::Texture]) {
        let covers = |w: u32, h: u32| tex.width() <= w && tex.height() <= h;
        if covers(w, h) && from.iter().all(|t| covers(t.width(), t.height())) {
            self.to_blank.borrow_mut().retain(|t| t != tex);
        }
    }

    pub(super) fn blank_waiting(&self, enc: &mut wgpu::CommandEncoder) {
        for tex in self.to_blank.take() {
            let view = tex.create_view(&Default::default());
            drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("work-texture-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            }));
        }
    }

    pub(super) fn held(&self) -> Option<wgpu::CommandEncoder> {
        let mut held = self.frame.borrow_mut().take();
        if !self.to_blank.borrow().is_empty() {
            self.blank_waiting(held.get_or_insert_with(|| self.new_encoder("blank")));
        }
        held
    }

    #[cfg(target_os = "macos")]
    pub(super) fn unwritten_texture(
        &self,
        desc: &wgpu::TextureDescriptor,
    ) -> Option<wgpu::Texture> {
        let tex = crate::unwritten::texture(&self.device, desc)?;
        self.work_made.set(self.work_made.get().saturating_add(1));
        self.charge_vram(texture_bytes(desc.format, tex.width(), tex.height()));
        Some(tex)
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn unwritten_texture(&self, _: &wgpu::TextureDescriptor) -> Option<wgpu::Texture> {
        None
    }

    pub(crate) fn scratch_allowance(&self) -> u64 {
        let budget = self.ledger().budget(Tier::Vram);
        budget / 8 + budget / 32
    }

    pub fn recycle(&self, tex: wgpu::Texture) {
        if self.frame_depth.get() == 0
            || tex.usage() != WORK_USAGE
            || tex.dimension() != wgpu::TextureDimension::D2
            || tex.sample_count() != 1
            || tex.mip_level_count() != 1
            || tex.depth_or_array_layers() != 1
        {
            return;
        }
        self.pool.borrow_mut().push(tex);
    }

    pub(super) fn cleared_work_texture(&self, w: u32, h: u32) -> Option<wgpu::Texture> {
        if self.recording() {
            return None;
        }
        let tex = self.recycled_texture(w, h).or_else(|| {
            let desc = work_texture_desc(w, h, self.working(), "work");
            self.in_frame().then(|| self.unwritten_texture(&desc))?
        })?;
        self.blank_before_use(&tex);
        Some(tex)
    }

    pub(super) fn recycled_texture(&self, w: u32, h: u32) -> Option<wgpu::Texture> {
        let format = self.working();
        let mut pool = self.pool.borrow_mut();
        let found = pool
            .iter()
            .position(|t| t.width() == w && t.height() == h && t.format() == format)
            .map(|index| pool.swap_remove(index));
        drop(pool);
        if found.is_some() || self.frame_depth.get() == 0 {
            return found;
        }
        let StoredTexture {
            texture,
            reservation,
        } = self.scratch.take(|t| {
            t.usage() == WORK_USAGE && t.width() == w && t.height() == h && t.format() == format
        })?;
        self.hold_vram(reservation);
        Some(texture)
    }

    pub(super) fn keep_work_textures(&self) {
        if !self.subcomposite {
            self.scratch.next_frame();
        }
        if self.pool.borrow().is_empty() || self.vram_overdrawn() != 0 {
            return;
        }
        let mut charge = self.frame_charge.borrow_mut();
        let Some(charge) = charge.as_mut() else {
            return;
        };
        let allowance = self.scratch_allowance();
        let pool = self.pool.take();
        let mut incoming = Vec::new();
        let mut used = 0;
        for texture in pool.into_iter().rev() {
            let bytes = texture_bytes(texture.format(), texture.width(), texture.height());
            if bytes > allowance - used {
                continue;
            }
            let Some(reservation) = charge.split_off(bytes) else {
                break;
            };
            incoming.push(StoredTexture {
                texture,
                reservation,
            });
            used += bytes;
        }
        self.scratch.store(incoming.into_iter().rev(), allowance);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{work_texture_desc, Instant, KEEP};
    use lumit_budget::Tier;

    fn new_texture(ctx: &crate::GpuContext, w: u32, h: u32) -> wgpu::Texture {
        ctx.device
            .create_texture(&work_texture_desc(w, h, ctx.working(), "reused"))
    }

    fn white_texture(ctx: &crate::GpuContext, side: u32) -> wgpu::Texture {
        let tex = new_texture(ctx, side, side);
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
    fn a_kept_work_texture_stays_charged_until_the_card_is_short() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        ctx.scratch.clear();
        let used = || ctx.ledger().used(Tier::Vram);
        let before = used();
        let one = crate::texture_bytes(ctx.working(), 64, 36);
        ctx.begin_frame();
        ctx.charge_vram(one);
        ctx.settle();
        assert_eq!(used(), before + one);
        ctx.recycle(new_texture(&ctx, 64, 36));
        ctx.end_frame();
        assert_eq!(used(), before + one);

        ctx.charge_vram(one);
        assert_eq!(used(), before + 2 * one);
        ctx.settle();
        assert_eq!(used(), before + one);

        ctx.begin_frame();
        let again = ctx.recycled_texture(64, 36).expect("kept from last frame");
        assert_eq!(used(), before + one);
        ctx.recycle(again);
        ctx.end_frame();
        assert_eq!(used(), before + one);

        let was = ctx.ledger().budget(Tier::Vram);
        ctx.ledger().set_budget(Tier::Vram, used());
        let room = ctx.reserve_fresh(one);
        ctx.ledger().set_budget(Tier::Vram, was);
        drop(room.expect("the kept texture made way"));
        assert_eq!(used(), before);
    }

    #[test]
    fn a_kept_work_texture_goes_once_nothing_asks_for_it() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        ctx.scratch.clear();
        let before = ctx.ledger().used(Tier::Vram);
        ctx.begin_frame();
        ctx.charge_vram(crate::texture_bytes(ctx.working(), 64, 36));
        ctx.recycle(new_texture(&ctx, 64, 36));
        ctx.end_frame();
        ctx.scratch.expire(Instant::now());
        assert!(ctx.ledger().used(Tier::Vram) > before);
        ctx.scratch.expire(Instant::now() + KEEP);
        assert_eq!(ctx.ledger().used(Tier::Vram), before);

        ctx.begin_frame();
        ctx.charge_vram(crate::texture_bytes(ctx.working(), 64, 36));
        ctx.recycle(new_texture(&ctx, 64, 36));
        ctx.end_frame();
        for _ in 0..super::KEEP_FRAMES {
            assert!(ctx.ledger().used(Tier::Vram) > before);
            ctx.begin_frame();
            ctx.end_frame();
        }
        ctx.begin_frame();
        ctx.end_frame();
        assert_eq!(ctx.ledger().used(Tier::Vram), before);
    }

    #[test]
    fn a_new_texture_never_shows_what_its_memory_held() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        drop(white_texture(&ctx, 97));
        ctx.device.poll(wgpu::Maintain::Wait);
        assert!(blank(&ctx, &new_texture(&ctx, 97, 97)));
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
        let take = || ctx.cleared_work_texture(16, 16).unwrap();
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
