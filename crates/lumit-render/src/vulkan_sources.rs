use crate::decode::{CompJob, CompLayerPixels, Cut};
use crate::vulkan_video::{media_device, sampled_texture};
use lumit_gpu::GpuContext;
use lumit_media::decode::backend;
use lumit_media::decode::vulkan::{
    colour::VulkanColour, renderer_device::MediaDevice, VulkanVideoDecoder,
};
use lumit_media::sequence::MediaSource;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use uuid::Uuid;

mod ahead;
mod mix;
mod open;
mod reverse;
mod temporal;

const MAX_IDLE_STREAMS: usize = 4;
const PARALLEL_OPENS: usize = 3;
type ReaderKey = (Uuid, usize, bool);

fn vulkan_enabled() -> bool {
    backend::preference().allows(backend::Decoder::Vulkan)
}

pub(crate) fn single_frame(job: &CompJob) -> Option<(&MediaSource, usize, Option<u32>)> {
    (job.blend.is_none() && job.cuts.is_empty() && job.temporal.is_empty()).then_some((
        &job.source,
        job.source_frame,
        job.target_width,
    ))
}

#[derive(Default)]
struct DecoderBudget {
    count: AtomicUsize,
    ledger: Arc<lumit_budget::Ledger>,
}

struct Decoder {
    video: VulkanVideoDecoder,
    budget: Arc<DecoderBudget>,
    _held: Option<lumit_budget::Reservation>,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.budget.count.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Stream {
    source: MediaSource,
    decoder: Option<reverse::Reader>,
    last: Option<(usize, Option<u32>, wgpu::Texture)>,
    backwards: Option<reverse::Span>,
    surface_bytes: u64,
}

#[derive(Default)]
pub(crate) struct VideoSources {
    device: Option<MediaDevice>,
    colour: VulkanColour,
    mix: Option<mix::Mix>,
    ahead: Option<ahead::Ahead>,
    forecast: reverse::Forecast,
    open: Arc<DecoderBudget>,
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
    pub(crate) fn decoder_count(&self) -> usize {
        self.open.count.load(Ordering::Relaxed)
    }

    fn trim_idle(&mut self, limit: usize, background: bool) {
        while self.idle.len() > limit {
            let Some((_, stream)) = self.idle.pop_back() else {
                break;
            };
            if background {
                if let (Some(worker), Some(reader)) =
                    (&self.ahead, stream.decoder.and_then(reverse::Reader::idle))
                {
                    worker.retire(reader);
                }
            }
        }
    }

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
            open: Arc::new(DecoderBudget {
                count: AtomicUsize::new(0),
                ledger: ctx.ledger().clone(),
            }),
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
        self.forecast = reverse::Forecast::default();
        self.active.retain(|_, stream| {
            stream.last = None;
            let was_open = stream.decoder.is_some();
            stream.rest();
            !was_open || stream.decoder.is_some()
        });
        for (_, stream) in &mut self.idle {
            stream.last = None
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
        at: u64,
        imminent: bool,
    ) -> bool {
        if self.device.is_none() || !vulkan_enabled() {
            return false;
        }
        let reader = (job.layer, instance, outgoing);
        let first = temporal::frames(job).min().unwrap_or(job.source_frame);
        let current = self.active.get(&reader).filter(|s| s.source == job.source);
        if current.is_some_and(|s| s.decoder.is_none()) {
            return false;
        }
        if imminent {
            self.forecast.expect_frame(reader, job, at);
            if current.is_some() || !self.active.contains_key(&reader) {
                return true;
            }
        }
        if previous.is_some_and(|n| first == n || n.checked_add(1) == Some(first)) {
            return true;
        }
        let Some(device) = &self.device else {
            return false;
        };
        if self.ahead.is_none() {
            self.ahead = ahead::Ahead::start(device.clone(), self.open.clone());
        }
        let Some(ahead) = &mut self.ahead else {
            return false;
        };
        let queued = ahead.queue(reader, &job.source, first, at, imminent);
        ahead.dispatch(&mut self.idle);
        queued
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
        frame: u64,
        jobs: impl Iterator<Item = &'a CompJob>,
    ) -> Vec<CompLayerPixels> {
        if self.device.is_none() {
            return Vec::new();
        }
        let idle_limit = if !vulkan_enabled() || ctx.vram_pressure().should_trim() {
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
        if let Some(ahead) = &mut self.ahead {
            ahead.advance(frame);
        }
        let mut decoder_retired = self.idle.len() > idle_limit;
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
        let mut handing_off = false;
        for (layer, mut stream) in retired {
            let handoff = idle_limit > 0
                && stream.decoder.as_ref().is_some_and(|decoder| {
                    matches!(decoder, reverse::Reader::Pending(_))
                        && jobs.iter().any(|(job, _)| {
                            job.source == stream.source
                                && decoder.waiting_for(job.source_frame).is_some()
                        })
                });
            if handoff {
                handing_off = true;
                stream.backwards = None;
            } else {
                stream.rest();
            }
            if stream.decoder.is_some() {
                self.idle.push_front((layer, stream));
                decoder_retired = true;
            }
        }
        if decoder_retired {
            self.trim_idle(idle_limit, idle_limit > 0);
            self.active.retain(|_, stream| stream.decoder.is_some());
        }
        if idle_limit > 0 && jobs.len() > 1 {
            self.open_together(&jobs);
        }
        let multiple = jobs.len() > 1;
        let mut inputs = HashMap::<_, wgpu::Texture>::new();
        let rendered = jobs
            .into_iter()
            .take_while(|_| !crate::cancel::requested())
            .filter_map(|(job, instance)| {
                let reader = (job.layer, instance, false);
                if temporal::reads_window(job) {
                    return self.timed_picture(ctx, job, reader, &wanted);
                }
                let texture = if let Some(key) = single_frame(job).filter(|_| multiple) {
                    match inputs.entry(key) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let texture = self.picture(ctx, job, reader, &wanted)?;
                            entry.insert(texture.clone());
                            texture
                        }
                    }
                } else {
                    self.picture(ctx, job, reader, &wanted)?
                };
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
            .collect();
        if handing_off {
            self.idle.retain_mut(|(_, stream)| {
                stream.rest();
                stream.decoder.is_some()
            });
        }
        if let Some(ahead) = &mut self.ahead {
            ahead.dispatch(&mut self.idle);
            let available = idle_limit.saturating_sub(ahead.reserved());
            self.trim_idle(available.max(self.idle.len().saturating_sub(1)), true);
        }
        rendered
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
        if let Some(decoder) = self.ahead.as_mut().and_then(|ahead| {
            ahead.take(
                reader,
                &job.source,
                source_frame,
                self.active.contains_key(&reader),
            )
        }) {
            crate::profile::viewer::mark("reader_used", source_frame as u64, 0, 0);
            let existing = self.active.insert(
                reader,
                Stream {
                    source: job.source.clone(),
                    decoder: Some(reverse::Reader::Ready(decoder)),
                    last: None,
                    backwards: None,
                    surface_bytes: 0,
                },
            );
            if let Some(mut stream) =
                existing.filter(|s| s.decoder.is_some() && !ctx.vram_pressure().should_trim())
            {
                stream.rest();
                if stream.decoder.is_some() {
                    self.idle.push_front((reader, stream));
                }
                self.trim_idle(MAX_IDLE_STREAMS, true);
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
                    crate::profile::viewer::mark("reader_open", source_frame as u64, 0, 0);
                    let index = crate::media_index::load_until(
                        &job.source,
                        crate::media_index::cache_dir().as_deref(),
                        crate::cancel::requested,
                    )
                    .ok()?;
                    Stream::open(self.device.as_ref()?, &self.open, &job.source, index)
                };
                slot.insert(stream)
            }
        };
        stream.decoder.as_ref()?;
        let forecast = self.forecast.frames.get(&reader).copied();
        if let Some((n, width, texture)) = &stream.last {
            if *n == source_frame && *width == job.target_width {
                let texture = texture.clone();
                if let Some(plan) = forecast {
                    stream.start_return(ctx, self.ahead.as_ref(), source_frame, plan);
                }
                return Some(texture);
            }
        }
        crate::profile::viewer::mark(
            "decode_gpu",
            source_frame as u64,
            u64::from(job.target_width.unwrap_or_default()),
            reader.1 as u64,
        );
        let frame = match stream.frame(ctx, self.ahead.as_ref(), source_frame, forecast) {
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
            let (rgba, bytes) = self
                .colour
                .rgba_and_input_bytes(frame, job.target_width)
                .ok()?;
            if bytes > stream.surface_bytes {
                stream.surface_bytes = bytes;
                crate::profile::viewer::mark(
                    "surface_bytes",
                    bytes,
                    job.natural_w as u64,
                    job.natural_h as u64,
                );
            }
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
    if jobs.is_empty() || !vulkan_enabled() || crate::build::outlines_only() {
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
    } else if job.shutter_flow.is_some()
        || job
            .shutter
            .iter()
            .any(|sample| sample.blend.is_some() || !sample.offset.is_finite())
    {
        Some("host_shutter")
    } else {
        None
    }
}
