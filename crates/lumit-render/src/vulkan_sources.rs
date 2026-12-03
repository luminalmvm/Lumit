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

    pub(crate) fn pictures(
        &mut self,
        ctx: &GpuContext,
        jobs: &[CompJob],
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
        let wanted: HashMap<_, _> = jobs.iter().map(|j| (j.layer, &j.source)).collect();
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
            .iter()
            .filter_map(|job| {
                let texture = self.texture(ctx, job)?;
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

    fn texture(&mut self, ctx: &GpuContext, job: &CompJob) -> Option<wgpu::Texture> {
        let device = self.device.as_ref()?;
        let stream = match self.active.entry(job.layer) {
            std::collections::hash_map::Entry::Occupied(slot) => slot.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let cached = self
                    .idle
                    .iter()
                    .position(|(id, s)| *id == job.layer && s.source == job.source);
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
        let picture = stream.decoder.as_mut().and_then(|decoder| {
            let frame = decoder.frame(job.source_frame).ok()?;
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
// Only substitute a texture when every reader of this frame can sample it
// directly. Other jobs keep their full editing and colour semantics.
pub(crate) fn eligible(comp: &Composition, t: f64, jobs: &[CompJob]) -> bool {
    if !lumit_media::decode::hardware_decode_enabled()
        || comp.graph.is_some()
        || jobs.is_empty()
        || jobs.iter().any(|job| {
            job.slate
                || job.channels.is_some()
                || !job.cuts.is_empty()
                || job.blend.is_some()
                || job.flow.is_some()
                || !job.flow_neighbours.is_empty()
                || !job.shutter.is_empty()
                || !job.temporal.is_empty()
        })
    {
        return false;
    }
    let by_layer: HashMap<_, _> = jobs.iter().map(|job| (job.layer, job.item)).collect();
    let mut matched = 0;
    for layer in &comp.layers {
        if layer.audio_only {
            continue;
        }
        if layer.matte.is_some()
            || layer.switches.three_d
            || layer.effects.iter().any(|fx| {
                fx.enabled
                    && (fx.effect.namespace != lumit_core::model::EffectNamespace::Builtin
                        || !matches!(
                            fx.effect.match_name.as_str(),
                            "exposure" | "invert" | "gaussian_blur"
                        ))
            })
            || !layer.styles.is_empty()
            || !layer.masks.is_empty()
            || !layer.paint.is_empty()
            || !layer.graph.nodes.is_empty()
            || layer.puppet.is_some()
            || crate::puppet::previewing(layer.id).is_some()
        {
            return false;
        }
        match &layer.kind {
            LayerKind::Footage { item } => {
                if let Some(source) = by_layer.get(&layer.id) {
                    if source != item {
                        return false;
                    }
                    matched += 1;
                }
            }
            LayerKind::Sequence { clips } => {
                if let Some(item) = by_layer.get(&layer.id) {
                    let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
                    if !matches!(lumit_core::sequence::shown_at(clips, lt),
                        Shown::One { clip, gain } if gain == 1.0 && clip.effects.is_empty()
                        && matches!(clip.source, ClipSource::Footage(id) if id == *item))
                    {
                        return false;
                    }
                    matched += 1;
                } else if clips
                    .iter()
                    .any(|c| !matches!(c.source, ClipSource::Footage(_)) || !c.effects.is_empty())
                {
                    return false;
                }
            }
            LayerKind::Solid { .. }
            | LayerKind::Text { .. }
            | LayerKind::Shape { .. }
            | LayerKind::Null => {}
            _ => return false,
        }
    }
    matched == jobs.len()
}
