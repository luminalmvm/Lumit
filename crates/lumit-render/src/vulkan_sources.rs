use crate::decode::{CompJob, CompLayerPixels, Cut};
use crate::vulkan_video::{media_device, sampled_texture};
use lumit_gpu::GpuContext;
use lumit_media::decode::vulkan::{renderer_device::MediaDevice, VulkanColour, VulkanVideoDecoder};
use lumit_media::sequence::MediaSource;
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

mod ahead;
mod mix;
mod temporal;

const MAX_IDLE_STREAMS: usize = 4;
type ReaderKey = (Uuid, usize, bool);

struct Stream {
    source: MediaSource,
    decoder: Option<VulkanVideoDecoder>,
    last: Option<(usize, Option<u32>, wgpu::Texture)>,
}

#[derive(Default)]
pub(crate) struct VideoSources {
    device: Option<MediaDevice>,
    colour: VulkanColour,
    mix: Option<mix::Mix>,
    ahead: Option<ahead::Ahead>,
    temporal_frames: Option<lumit_cache::ByteLru<temporal::Key, temporal::Cached>>,
    active: HashMap<ReaderKey, Stream>,
    idle: VecDeque<(ReaderKey, Stream)>,
}

pub(crate) struct VideoDevice {
    device: Option<MediaDevice>,
    mix: Option<mix::Mix>,
}

impl VideoDevice {
    pub(crate) fn open(ctx: &GpuContext) -> Self {
        let device = media_device(ctx).ok();
        Self {
            mix: device.as_ref().map(|_| mix::Mix::new(ctx)),
            device,
        }
    }
}

impl VideoSources {
    pub(crate) fn park(self) -> VideoDevice {
        VideoDevice {
            device: self.device,
            mix: self.mix,
        }
    }

    pub(crate) fn media_device(&self) -> Option<MediaDevice> {
        self.device.clone()
    }

    pub(crate) fn start(ctx: &GpuContext, video: VideoDevice) -> Self {
        let VideoDevice { device, mix } = video;
        let temporal_frames = device.as_ref().map(|_| {
            let budget = ctx.ledger().budget(lumit_budget::Tier::Vram) as usize / 16;
            let mut cache = lumit_cache::ByteLru::new(budget.min(temporal::CACHE_BYTES));
            cache.account_against(ctx.ledger().clone(), lumit_budget::Tier::Vram);
            cache
        });
        Self {
            mix,
            device,
            temporal_frames,
            ..Self::default()
        }
    }

    pub(crate) fn clear_textures(&mut self) {
        if let Some(cache) = &mut self.temporal_frames {
            cache.clear();
        }
        if let Some(ahead) = &mut self.ahead {
            ahead.clear();
        }
        for stream in self
            .active
            .values_mut()
            .chain(self.idle.iter_mut().map(|(_, s)| s))
        {
            stream.last = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn unavailable() -> Self {
        Self {
            device: None,
            ..Self::default()
        }
    }

    pub(crate) fn prepare_ahead(
        &mut self,
        job: &CompJob,
        instance: usize,
        outgoing: bool,
        previous: Option<usize>,
    ) -> bool {
        let reader = (job.layer, instance, outgoing);
        let first = temporal::frames(job).min().unwrap_or(job.source_frame);
        let mut seek = false;
        if let Some(stream) = self.active.get(&reader).filter(|s| s.source == job.source) {
            let Some(decoder) = &stream.decoder else {
                return false;
            };
            seek = previous.is_some_and(|frame| decoder.needs_seek_after(frame, first));
            if !seek {
                return true;
            }
        }
        if !seek
            && self
                .idle
                .iter()
                .any(|(key, s)| *key == reader && s.source == job.source)
        {
            return true;
        }
        let Some(device) = &self.device else {
            return false;
        };
        if self.ahead.is_none() {
            self.ahead = ahead::Ahead::start(device.clone());
        }
        let queued = self
            .ahead
            .as_mut()
            .is_some_and(|ahead| ahead.queue(reader, &job.source, first, seek));
        seek || queued
    }

    #[cfg(test)]
    pub(crate) fn serving(&self, job: &CompJob) -> bool {
        self.active
            .iter()
            .chain(self.idle.iter().map(|(key, stream)| (key, stream)))
            .any(|(key, stream)| {
                key.0 == job.layer && stream.source == job.source && stream.decoder.is_some()
            })
    }

    pub(crate) fn pictures<'a>(
        &mut self,
        ctx: &GpuContext,
        jobs: impl Iterator<Item = &'a CompJob>,
    ) -> Vec<CompLayerPixels> {
        if self.device.is_none() {
            return Vec::new();
        }
        let idle_limit = if ctx.vram_pressure().should_trim() {
            if let Some(cache) = &mut self.temporal_frames {
                cache.clear();
            }
            if let Some(ahead) = &mut self.ahead {
                ahead.clear();
            }
            0
        } else {
            MAX_IDLE_STREAMS
        };
        let mut decoder_retired = self.idle.len() > idle_limit;
        self.idle.truncate(idle_limit);
        let mut instances = HashMap::<Uuid, usize>::new();
        let jobs: Vec<_> = jobs
            .map(|job| {
                let count = instances.entry(job.layer).or_default();
                let instance = *count;
                *count += 1;
                (job, instance)
            })
            .collect();
        let wanted: HashMap<_, _> = jobs
            .iter()
            .flat_map(|&(job, instance)| {
                let incoming = ((job.layer, instance, false), &job.source);
                let outgoing = crate::overlap::under(job)
                    .map(|under| ((job.layer, instance, true), &under.source));
                std::iter::once(incoming).chain(outgoing)
            })
            .collect();
        let retired = self
            .active
            .extract_if(|id, stream| wanted.get(id).copied() != Some(&stream.source));
        for (layer, stream) in retired {
            if stream.decoder.is_some() {
                self.idle.push_front((layer, stream));
                self.idle.truncate(idle_limit);
                decoder_retired = true;
            }
        }
        if decoder_retired {
            self.active.retain(|_, stream| stream.decoder.is_some());
        }
        jobs.into_iter()
            .take_while(|_| !crate::cancel::requested())
            .filter_map(|(job, instance)| {
                let reader = (job.layer, instance, false);
                if temporal::reads_window(job) {
                    return self.timed_picture(ctx, job, reader, &wanted);
                }
                let texture = self.picture(ctx, job, reader, &wanted)?;
                let mut picture = CompLayerPixels::resident(job, texture);
                if let Some((at, under)) = crate::overlap::separate_picture(job) {
                    let texture = self.blended(ctx, under, (job.layer, instance, true), &wanted)?;
                    picture.shutter.push((
                        at,
                        Some(Box::new(CompLayerPixels::resident(under, texture))),
                    ));
                }
                Some(picture)
            })
            .collect()
    }

    fn picture(
        &mut self,
        ctx: &GpuContext,
        job: &CompJob,
        reader: ReaderKey,
        wanted: &HashMap<ReaderKey, &MediaSource>,
    ) -> Option<wgpu::Texture> {
        let texture = self.blended(ctx, job, reader, wanted)?;
        let [Cut::Under(gain, under)] = job.cuts.as_slice() else {
            return Some(texture);
        };
        let weight = *gain as f32;
        if let Some(under) = under {
            let under = self.blended(ctx, under, (reader.0, reader.1, true), wanted)?;
            Some(
                self.mix
                    .as_ref()?
                    .frame(ctx, &under, &texture, weight, mix::Mode::Dissolve),
            )
        } else {
            Some(
                self.mix
                    .as_ref()?
                    .frame(ctx, &texture, &texture, weight, mix::Mode::Fade),
            )
        }
    }

    fn blended(
        &mut self,
        ctx: &GpuContext,
        job: &CompJob,
        reader: ReaderKey,
        wanted: &HashMap<ReaderKey, &MediaSource>,
    ) -> Option<wgpu::Texture> {
        let texture = self.texture(ctx, job, reader, job.source_frame, wanted)?;
        let Some((next, weight)) = job.blend else {
            return Some(texture);
        };
        let next = self.texture(ctx, job, reader, next, wanted)?;
        self.blend_frames(ctx, &texture, &next, weight)
    }

    fn blend_frames(
        &self,
        ctx: &GpuContext,
        texture: &wgpu::Texture,
        next: &wgpu::Texture,
        weight: f32,
    ) -> Option<wgpu::Texture> {
        if texture.size() != next.size() {
            return None;
        }
        Some(
            self.mix
                .as_ref()?
                .frame(ctx, texture, next, weight, mix::Mode::Blend),
        )
    }

    fn texture(
        &mut self,
        ctx: &GpuContext,
        job: &CompJob,
        reader: ReaderKey,
        source_frame: usize,
        wanted: &HashMap<ReaderKey, &MediaSource>,
    ) -> Option<wgpu::Texture> {
        let key = temporal::reads_window(job)
            .then(|| (job.source.clone(), source_frame, job.target_width));
        if let (Some(key), Some(cache)) = (&key, &mut self.temporal_frames) {
            if let Some(cached) = cache.get(key) {
                return Some(cached.0.clone());
            }
        }
        let device = self.device.as_ref()?;
        if let Some(decoder) = self.ahead.as_mut().and_then(|ahead| {
            ahead.take(
                reader,
                &job.source,
                source_frame,
                self.active.contains_key(&reader),
            )
        }) {
            let existing = self.active.insert(
                reader,
                Stream {
                    source: job.source.clone(),
                    decoder: Some(decoder),
                    last: None,
                },
            );
            if let Some(stream) =
                existing.filter(|s| s.decoder.is_some() && !ctx.vram_pressure().should_trim())
            {
                self.idle.push_front((reader, stream));
                self.idle.truncate(MAX_IDLE_STREAMS);
            }
        }
        let stream = match self.active.entry(reader) {
            std::collections::hash_map::Entry::Occupied(slot) => slot.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let cached = self
                    .idle
                    .iter()
                    .position(|(id, s)| *id == reader && s.source == job.source)
                    .or_else(|| {
                        self.idle.iter().position(|(id, s)| {
                            s.source == job.source && wanted.get(id).copied() != Some(&s.source)
                        })
                    });
                let stream = if let Some(i) = cached {
                    self.idle.remove(i)?.1
                } else {
                    let index = crate::media_index::load_or_build_index(&job.source).ok()?;
                    let decoder =
                        VulkanVideoDecoder::open(&job.source, index, &device.reference()).ok();
                    Stream {
                        source: job.source.clone(),
                        decoder,
                        last: None,
                    }
                };
                slot.insert(stream)
            }
        };
        let decoder = stream.decoder.as_mut()?;
        if let Some((n, width, texture)) = &stream.last {
            if *n == source_frame && *width == job.target_width {
                return Some(texture.clone());
            }
        }
        crate::profile::viewer::mark("decode_gpu", source_frame as u64, 0, 0);
        let frame = match decoder.frame_until(source_frame, crate::cancel::requested) {
            Err(lumit_media::MediaError::Interrupted) => return None,
            result => result.ok(),
        };
        crate::profile::viewer::mark(
            "decoded_gpu",
            source_frame as u64,
            u64::from(frame.is_some()),
            0,
        );
        let picture = frame.and_then(|frame| {
            let rgba = self.colour.rgba_sized(frame, job.target_width).ok()?;
            sampled_texture(ctx, rgba).ok()
        });
        match picture.as_ref() {
            Some(tex) => {
                if let (Some(key), Some(cache)) = (key, &mut self.temporal_frames) {
                    if !ctx.vram_pressure().should_trim() {
                        cache.insert(key, temporal::Cached(tex.clone()));
                    }
                }
                stream.last = Some((source_frame, job.target_width, tex.clone()));
            }
            None => {
                stream.last = None;
                stream.decoder = None;
            }
        }
        picture
    }
}

pub(crate) fn eligible_jobs(jobs: &[CompJob]) -> HashSet<(Uuid, u64)> {
    let mut eligible = HashSet::new();
    if jobs.is_empty()
        || !lumit_media::decode::hardware_decode_enabled()
        || crate::build::outlines_only()
    {
        return eligible;
    }
    for job in jobs {
        let below = |under: &CompJob| {
            host_reason(under).is_none() && under.cuts.is_empty() && under.temporal.is_empty()
        };
        let supported_cut = match job.cuts.as_slice() {
            [] | [Cut::Under(_, None)] => true,
            [Cut::Under(_, Some(under))] => below(under),
            _ => {
                crate::overlap::separate_picture(job).is_some_and(|(_, under)| below(under))
                    || temporal::within_source(job)
            }
        };
        let reason = host_reason(job)
            .or_else(|| (!supported_cut).then_some("host_overlap"))
            .or_else(|| {
                (temporal::reads_window(job) && !temporal::within_source(job))
                    .then_some("host_temporal")
            });
        if let Some(reason) = reason {
            crate::profile::viewer::mark(
                reason,
                u64::from(job.target_width.unwrap_or_default()),
                0,
                0,
            );
        } else {
            eligible.insert((job.layer, job.at.to_bits()));
        }
    }
    eligible
}

fn host_reason(job: &CompJob) -> Option<&'static str> {
    if job.needs_host {
        Some("host_pixels")
    } else if job.slate {
        Some("host_slate")
    } else if job.source.sequence_fps.is_some()
        || job.source.source_layer.is_some()
        || lumit_media::sequence::is_still(&job.source.path)
    {
        Some("host_image")
    } else if !job.source.interpret.is_plain() || job.channels.is_some() {
        Some("host_interpretation")
    } else if job.flow.is_some()
        || job
            .flow_neighbours
            .iter()
            .any(|(_, want)| *want == lumit_core::fx::temporal::FlowWant::Measured)
    {
        Some("host_flow")
    } else if !job.shutter.is_empty() {
        Some("host_shutter")
    } else {
        None
    }
}
