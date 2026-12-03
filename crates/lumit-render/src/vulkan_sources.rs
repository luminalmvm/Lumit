use crate::build::{ResidentFootage, ResidentLayers};
use crate::decode::CompJob;
use crate::vulkan_video::{media_device, sampled_texture};
use lumit_core::model::{Composition, LayerKind};
use lumit_core::sequence::{ClipSource, Shown};
use lumit_gpu::GpuContext;
use lumit_media::decode::vulkan::{renderer_device::MediaDevice, VulkanColour, VulkanVideoDecoder};
use lumit_media::sequence::MediaSource;
use std::collections::{HashMap, VecDeque};
use uuid::Uuid;

const MAX_IDLE_STREAMS: usize = 4;

struct Stream {
    source: MediaSource,
    decoder: Option<VulkanVideoDecoder>,
}

#[derive(Default)]
pub(crate) struct VideoSources {
    // A renderer can use Vulkan even on adapters without Vulkan Video.
    device: Option<MediaDevice>,
    colour: VulkanColour,
    active: HashMap<Uuid, Stream>,
    idle: VecDeque<(Uuid, Stream)>,
}

impl VideoSources {
    pub(crate) fn new(ctx: &GpuContext) -> Self {
        Self {
            device: media_device(ctx).ok(),
            ..Self::default()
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
        self.active
            .get(&job.layer)
            .is_some_and(|s| s.source == job.source && s.decoder.is_some())
            || self
                .idle
                .iter()
                .any(|(layer, s)| *layer == job.layer && s.source == job.source)
    }

    pub(crate) fn pictures<'a>(
        &mut self,
        ctx: &GpuContext,
        jobs: impl Iterator<Item = &'a CompJob> + Clone,
    ) -> Option<ResidentLayers> {
        self.device.as_ref()?;
        // Retire outgoing clips before opening incoming ones. A layer can
        // change sources at a cut, or after relinking a file in place.
        let idle_limit = if ctx.vram_pressure().should_trim() {
            0
        } else {
            MAX_IDLE_STREAMS
        };
        let mut decoder_retired = self.idle.len() > idle_limit;
        self.idle.truncate(idle_limit);
        let wanted: HashMap<_, _> = jobs.clone().map(|j| (j.layer, &j.source)).collect();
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
        let pictures: ResidentLayers = jobs
            .take_while(|_| !crate::cancel::requested())
            .filter_map(|job| {
                let texture = self.texture(ctx, job, &wanted)?;
                Some((
                    job.layer,
                    ResidentFootage {
                        natural: (job.natural_w as f32, job.natural_h as f32),
                        texture,
                    },
                ))
            })
            .collect();
        (!pictures.is_empty()).then_some(pictures)
    }

    fn texture(
        &mut self,
        ctx: &GpuContext,
        job: &CompJob,
        wanted: &HashMap<Uuid, &MediaSource>,
    ) -> Option<wgpu::Texture> {
        let device = self.device.as_ref()?;
        let stream = match self.active.entry(job.layer) {
            std::collections::hash_map::Entry::Occupied(slot) => slot.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let cached = self
                    .idle
                    .iter()
                    .position(|(id, s)| *id == job.layer && s.source == job.source)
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
                    }
                };
                slot.insert(stream)
            }
        };
        let decoder = stream.decoder.as_mut()?;
        let frame = match decoder.frame_until(job.source_frame, crate::cancel::requested) {
            Err(lumit_media::MediaError::Interrupted) => return None,
            result => result.ok(),
        };
        let picture = frame.and_then(|frame| {
            let rgba = self.colour.rgba_sized(frame, job.target_width).ok()?;
            sampled_texture(ctx, rgba).ok()
        });
        if picture.is_none() {
            stream.decoder = None;
        }
        picture
    }
}

// CPU paint, masks and temporal operations still consume decoded bytes.
// A graph, matte or scene can read another layer's pixels. Keep those
// compositions readable until their dependency edges can be supplied as GPU
// inputs. Per-layer operations such as masks and temporal sampling only need
// their own job to take the readable path.
pub(crate) fn eligible_jobs(
    comp: &Composition,
    t: f64,
    jobs: &[CompJob],
) -> std::collections::HashSet<Uuid> {
    let mut eligible = std::collections::HashSet::new();
    if jobs.is_empty() || !lumit_media::decode::hardware_decode_enabled() || comp.graph.is_some() {
        return eligible;
    }
    let mut sources = HashMap::new();
    for layer in comp.layers.iter().filter(|layer| !layer.audio_only) {
        if layer.matte.is_some()
            || layer.switches.three_d
            || !layer.graph.nodes.is_empty()
            || layer.effects.iter().any(|fx| {
                fx.enabled
                    && (fx.effect.namespace != lumit_core::model::EffectNamespace::Builtin
                        || !matches!(
                            fx.effect.match_name.as_str(),
                            "exposure" | "invert" | "gaussian_blur"
                        ))
            })
        {
            return Default::default();
        }
        let item = match &layer.kind {
            LayerKind::Footage { item } => Some(*item),
            LayerKind::Sequence { clips } => {
                let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
                match lumit_core::sequence::shown_at(clips, lt) {
                    Shown::One { clip, gain } if gain == 1.0 && clip.effects.is_empty() => {
                        if let ClipSource::Footage(id) = clip.source {
                            Some(id)
                        } else {
                            return Default::default();
                        }
                    }
                    _ if clips.iter().all(|clip| {
                        matches!(clip.source, ClipSource::Footage(_)) && clip.effects.is_empty()
                    }) =>
                    {
                        None
                    }
                    _ => return Default::default(),
                }
            }
            LayerKind::Solid { .. }
            | LayerKind::Text { .. }
            | LayerKind::Shape { .. }
            | LayerKind::Null => None,
            _ => return Default::default(),
        };
        if !layer.styles.is_empty()
            || !layer.masks.is_empty()
            || !layer.paint.is_empty()
            || layer.puppet.is_some()
            || crate::puppet::previewing(layer.id).is_some()
        {
            continue;
        }
        if let Some(item) = item {
            sources.insert(layer.id, item);
        }
    }
    let mut seen = std::collections::HashSet::new();
    for job in jobs {
        // A mailbox names one picture of a layer. Nested instances asking for
        // different times on that layer must retain their individual samples.
        if !seen.insert(job.layer) {
            eligible.remove(&job.layer);
            continue;
        }
        if sources.get(&job.layer) == Some(&job.item)
            && !job.slate
            && job.channels.is_none()
            && job.cuts.is_empty()
            && job.blend.is_none()
            && job.flow.is_none()
            && job.flow_neighbours.is_empty()
            && job.shutter.is_empty()
            && job.temporal.is_empty()
        {
            eligible.insert(job.layer);
        }
    }
    eligible
}
