use super::{CompJob, DecodePool};
use lumit_budget::{Reservation, Tier};
use lumit_gpu::yuv::{YuvEngine, YuvMatrix, YuvPlanes};
use lumit_gpu::{GpuContext, SRGB_FORMAT};
use lumit_media::decode::planes::YuvFrame;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Video {
    engine: Option<YuvEngine>,
    last: HashMap<(Uuid, usize, Option<u32>), Picture>,
    unpainted: HashSet<Uuid>,
    made: u128,
    #[cfg(test)]
    pub(super) bypass: bool,
    #[cfg(all(test, windows, feature = "vulkan-video"))]
    refuse: Option<usize>,
    #[cfg(test)]
    pub(super) conversions: [usize; 2],
}

struct Picture {
    natural: (u32, u32),
    texture: wgpu::Texture,
    held: Arc<Reservation>,
    name: u128,
}

impl DecodePool {
    pub(super) fn forget_video(&mut self) {
        self.decoders.target.yuv.last.clear();
    }

    pub(super) fn try_painting_again(&mut self) {
        self.decoders.target.yuv.unpainted.clear();
    }

    pub(crate) fn begin_video(&mut self, jobs: &[CompJob], raw: &HashSet<Uuid>) {
        self.await_coming(jobs);
        for job in jobs {
            self.settle_job(job);
        }
        let keep: HashSet<_> = jobs
            .iter()
            .filter(|j| raw.contains(&j.layer))
            .flat_map(|j| {
                std::iter::once(j.source_frame)
                    .chain(j.blend.map(|(next, _)| next))
                    .map(|frame| (j.item, frame, j.target_width))
            })
            .collect();
        self.decoders
            .target
            .yuv
            .last
            .retain(|key, _| keep.contains(key));
        self.decoders.next_frame();
        self.trim_under_pressure();
    }

    pub(crate) fn paints_video(&self, item: Uuid) -> bool {
        !self.decoders.target.yuv.unpainted.contains(&item)
    }

    pub(crate) fn video_source(
        &mut self,
        ctx: &GpuContext,
        job: &CompJob,
    ) -> Option<(wgpu::Texture, Arc<Reservation>)> {
        let end = match job.blend {
            None => job.source_frame,
            Some((_, phase)) if phase.is_nan() || phase <= 0.0 => job.source_frame,
            Some((next, phase)) if phase >= 1.0 => next,
            Some((next, phase)) => return self.video_between(ctx, job, next, phase),
        };
        if self.only_as_rgba(job, end) {
            return None;
        }
        let (texture, held, _) = self.video_frame(ctx, job, end)?;
        Some((texture, held))
    }

    fn video_between(
        &mut self,
        ctx: &GpuContext,
        job: &CompJob,
        next: usize,
        phase: f32,
    ) -> Option<(wgpu::Texture, Arc<Reservation>)> {
        let set = super::flow_settings(job.flow.as_ref()?);
        if self.only_as_rgba(job, job.source_frame) && self.only_as_rgba(job, next) {
            return None;
        }
        let (a, _a, first) = self.video_frame(ctx, job, job.source_frame)?;
        let (b, _b, second) = self.video_frame(ctx, job, next)?;
        let bytes = lumit_gpu::texture_bytes(a.format(), a.width(), a.height());
        let held = ctx.ledger().try_reserve(Tier::Vram, bytes)?;
        let engine = self.flow_engine.get(Some(ctx)).ok()?;
        let made = engine.between_video(ctx, [&a, &b], [first, second], phase, &set);
        if made.is_none() {
            self.decoders.target.yuv.unpainted.insert(job.item);
        }
        Some((made?, Arc::new(held)))
    }

    fn only_as_rgba(&mut self, job: &CompJob, frame: usize) -> bool {
        let key = (job.item, frame, job.target_width);
        let natural = (job.natural_w, job.natural_h);
        let last = &self.decoders.target.yuv.last;
        last.get(&key).is_none_or(|p| p.natural != natural)
            && !self.planes_of(job, frame)
            && self.holds(job.item, frame, job.target_width)
    }

    fn video_frame(
        &mut self,
        ctx: &GpuContext,
        job: &CompJob,
        frame: usize,
    ) -> Option<(wgpu::Texture, Arc<Reservation>, u128)> {
        let key = (job.item, frame, job.target_width);
        let natural = (job.natural_w, job.natural_h);
        if let Some(last) = self
            .decoders
            .target
            .yuv
            .last
            .get(&key)
            .filter(|p| p.natural == natural)
        {
            return Some((last.texture.clone(), Arc::clone(&last.held), last.name));
        }
        let ahead = self.planes_of(job, frame);
        let read;
        let data = if let Some(planes) = self.planes.peek(&key).filter(|_| ahead) {
            &planes.0
        } else {
            let _decoding = crate::prefetch::Decoding::begin();
            let dec = self.decoders.open(job.item, &job.source).ok()?;
            if dec.frame_count() <= 1 || frame >= dec.frame_count() {
                return None;
            }
            read = dec.frame_yuv(frame, job.target_width).ok()??;
            if read.natural != natural || crate::cancel::requested() {
                return None;
            }
            &read
        };
        let video = &mut self.decoders.target.yuv;
        let format = if data.wide {
            wgpu::TextureFormat::Rgba16Float
        } else {
            SRGB_FORMAT
        };
        let bytes = lumit_gpu::texture_bytes(format, data.width, data.height);
        let held = ctx.ledger().try_reserve(Tier::Vram, bytes)?;
        let _ram = if ahead {
            None
        } else {
            let host = data.planes.iter().map(|p| p.len() as u64).sum::<u64>();
            Some(ctx.ledger().try_reserve(Tier::Ram, host)?)
        };
        let texture = video.convert(ctx, data, format)?;
        if !ahead {
            self.comp_decodes += 1;
        }
        let held = Arc::new(held);
        video.made += 1;
        let name = video.made;
        video.last.insert(
            key,
            Picture {
                natural,
                texture: texture.clone(),
                held: Arc::clone(&held),
                name,
            },
        );
        Some((texture, held, name))
    }

    #[cfg(test)]
    pub(crate) fn skip_video(&self) -> bool {
        self.decoders.target.yuv.bypass
    }

    #[cfg(test)]
    pub(crate) fn probe_video(&mut self, bypass: bool) -> [usize; 2] {
        let video = &mut self.decoders.target.yuv;
        video.bypass = bypass;
        video.conversions
    }

    #[cfg(all(test, windows, feature = "vulkan-video"))]
    pub(crate) fn refuse_copy_after(&mut self, refuse: Option<usize>) -> Option<usize> {
        std::mem::replace(&mut self.decoders.target.yuv.refuse, refuse)
    }
}

impl Video {
    fn convert(
        &mut self,
        ctx: &GpuContext,
        data: &YuvFrame,
        format: wgpu::TextureFormat,
    ) -> Option<wgpu::Texture> {
        let [grey, ky, oy, rv, gu, gv, bu] = data.matrix;
        let planes = YuvPlanes {
            width: data.width,
            height: data.height,
            across: data.across,
            down: data.down,
            wide: data.wide,
            planes: data.planes.each_ref().map(Vec::as_slice),
            matrix: YuvMatrix {
                grey,
                ky,
                oy,
                rv,
                gu,
                gv,
                bu,
            },
        };
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("video-source"),
            size: wgpu::Extent3d {
                width: data.width,
                height: data.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: if data.wide {
                &[]
            } else {
                &[wgpu::TextureFormat::Rgba8Unorm]
            },
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: (!data.wide).then_some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        let engine = self.engine.get_or_insert_with(|| YuvEngine::new(ctx));
        #[cfg(all(windows, feature = "vulkan-video"))]
        if let Some(frame) = &data.video {
            #[cfg(test)]
            let planes = if self.refuse == Some(0) {
                self.refuse = None;
                YuvPlanes {
                    across: 0,
                    ..planes
                }
            } else {
                self.refuse = self.refuse.map(|n| n.saturating_sub(1));
                planes
            };
            if !engine.convert_video(ctx, &planes, &view, frame) {
                return None;
            }
            #[cfg(test)]
            {
                self.conversions[1] += 1;
            }
            return Some(texture);
        }
        if data.planes[0].is_empty() || data.planes[1].is_empty() {
            return None;
        }
        engine.convert(ctx, &planes, &view);
        #[cfg(test)]
        {
            self.conversions[0] += 1;
        }
        Some(texture)
    }
}
