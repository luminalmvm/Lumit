use crate::decode::{CompJob, CompLayerPixels, Cut};
use crate::vulkan_video::{media_device, sampled_texture};
use lumit_gpu::GpuContext;
use lumit_media::decode::vulkan::{renderer_device::MediaDevice, VulkanColour, VulkanVideoDecoder};
use lumit_media::sequence::MediaSource;
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

mod mix;

const MAX_IDLE_STREAMS: usize = 4;
type ReaderKey = (Uuid, usize, bool);

struct Stream {
    source: MediaSource,
    decoder: Option<VulkanVideoDecoder>,
    last: Option<(usize, Option<u32>, wgpu::Texture)>,
}

#[derive(Default)]
pub(crate) struct VideoSources {
    // A renderer can use Vulkan even on adapters without Vulkan Video.
    device: Option<MediaDevice>,
    colour: VulkanColour,
    mix: Option<mix::Mix>,
    active: HashMap<ReaderKey, Stream>,
    idle: VecDeque<(ReaderKey, Stream)>,
}

impl VideoSources {
    pub(crate) fn new(ctx: &GpuContext) -> Self {
        let device = media_device(ctx).ok();
        Self {
            mix: device.as_ref().map(|_| mix::Mix::new(ctx)),
            device,
            ..Self::default()
        }
    }

    pub(crate) fn clear_textures(&mut self) {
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

    pub(crate) fn serving(&self, job: &CompJob) -> bool {
        self.has_reader(job.layer, false, &job.source)
            && crate::overlap::under(job)
                .is_none_or(|under| self.has_reader(job.layer, true, &under.source))
    }

    fn has_reader(&self, layer: Uuid, outgoing: bool, source: &MediaSource) -> bool {
        let matches = |(key, stream): (&ReaderKey, &Stream)| {
            key.0 == layer
                && key.2 == outgoing
                && stream.source == *source
                && stream.decoder.is_some()
        };
        self.active
            .get_key_value(&(layer, 0, outgoing))
            .is_some_and(matches)
            || self.active.iter().any(matches)
            || self.idle.iter().any(|(key, stream)| matches((key, stream)))
    }

    pub(crate) fn pictures<'a>(
        &mut self,
        ctx: &GpuContext,
        jobs: impl Iterator<Item = &'a CompJob>,
    ) -> Vec<CompLayerPixels> {
        if self.device.is_none() {
            return Vec::new();
        }
        // Retire outgoing clips before opening incoming ones. A layer can
        // change sources at a cut, or after relinking a file in place.
        let idle_limit = if ctx.vram_pressure().should_trim() {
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
            // A previously exhausted decoder may now have room to open.
            self.active.retain(|_, stream| stream.decoder.is_some());
        }
        jobs.into_iter()
            .take_while(|_| !crate::cancel::requested())
            .filter_map(|(job, instance)| {
                let texture = self.picture(ctx, job, (job.layer, instance, false), &wanted)?;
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
            if under.size() != texture.size() {
                return None;
            }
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
        if texture.size() != next.size() {
            return None;
        }
        Some(
            self.mix
                .as_ref()?
                .frame(ctx, &texture, &next, weight, mix::Mode::Blend),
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
        let device = self.device.as_ref()?;
        let stream = match self.active.entry(reader) {
            std::collections::hash_map::Entry::Occupied(slot) => slot.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let cached = self
                    .idle
                    .iter()
                    .position(|(id, s)| *id == reader && s.source == job.source)
                    .or_else(|| {
                        // A cut on a different row can use the same open demuxer,
                        // frame index and decoder. Reserve other visible rows' readers
                        // so simultaneous placements can still seek independently.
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
        let frame = match decoder.frame_until(source_frame, crate::cancel::requested) {
            Err(lumit_media::MediaError::Interrupted) => return None,
            result => result.ok(),
        };
        let picture = frame.and_then(|frame| {
            let rgba = self.colour.rgba_sized(frame, job.target_width).ok()?;
            sampled_texture(ctx, rgba).ok()
        });
        match picture.as_ref() {
            Some(tex) => stream.last = Some((source_frame, job.target_width, tex.clone())),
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
        let below = |under: &CompJob| simple_picture(under) && under.cuts.is_empty();
        let supported_cut = match job.cuts.as_slice() {
            [] | [Cut::Under(_, None)] => true,
            [Cut::Under(_, Some(under))] => {
                below(under)
                    && (under.natural_w, under.natural_h, under.target_width)
                        == (job.natural_w, job.natural_h, job.target_width)
            }
            _ => crate::overlap::separate_picture(job).is_some_and(|(_, under)| below(under)),
        };
        if simple_picture(job) && supported_cut {
            eligible.insert((job.layer, job.at.to_bits()));
        }
    }
    eligible
}

fn simple_picture(job: &CompJob) -> bool {
    !job.needs_host
        && !job.slate
        && job.channels.is_none()
        && job.flow.is_none()
        && job.flow_neighbours.is_empty()
        && job.shutter.is_empty()
        && job.temporal.is_empty()
}
