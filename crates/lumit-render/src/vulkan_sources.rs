use crate::decode::CompJob;
use crate::vulkan_video::{media_device, sampled_texture};
use lumit_core::model::{Composition, LayerKind};
use lumit_core::sequence::{ClipSource, Shown};
use lumit_gpu::GpuContext;
use lumit_media::decode::vulkan::{renderer_device::MediaDevice, VulkanColour, VulkanVideoDecoder};
use lumit_media::sequence::MediaSource;
use std::collections::{HashMap, VecDeque};
use uuid::Uuid;

const WARM_STREAMS: usize = 4;

struct Stream {
    layer: Uuid,
    source: MediaSource,
    decoder: Option<VulkanVideoDecoder>,
}

#[derive(Default)]
pub(crate) struct VideoSources {
    // A renderer can use Vulkan even on adapters without Vulkan Video.
    device: Option<MediaDevice>,
    colour: VulkanColour,
    streams: VecDeque<Stream>,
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
        self.streams
            .iter()
            .any(|s| s.layer == job.layer && s.source == job.source && s.decoder.is_some())
    }

    pub(crate) fn texture(&mut self, ctx: &GpuContext, job: &CompJob) -> Option<wgpu::Texture> {
        let device = self.device.as_ref()?;
        let mut stream = match self
            .streams
            .iter()
            .position(|s| s.layer == job.layer && s.source == job.source)
        {
            Some(i) => self.streams.remove(i)?,
            None => {
                let index = crate::media_index::load_or_build_index(&job.source).ok()?;
                let decoder =
                    VulkanVideoDecoder::open(&job.source, index, &device.reference()).ok();
                Stream {
                    layer: job.layer,
                    source: job.source.clone(),
                    decoder,
                }
            }
        };
        let picture = stream.decoder.as_mut().and_then(|decoder| {
            let frame = decoder.frame(job.source_frame).ok()?;
            let rgba = self.colour.rgba(frame).ok()?;
            sampled_texture(ctx, rgba).ok()
        });
        if picture.is_none() {
            stream.decoder = None;
        }
        // Keep adjacent cut sources warm. A relink or file modification
        // changes MediaSource's identity and opens a fresh decoder.
        self.streams.push_front(stream);
        self.streams.truncate(WARM_STREAMS);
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
        || jobs.len() > WARM_STREAMS
        || jobs.iter().any(|job| {
            job.slate
                || job.channels.is_some()
                || !job.cuts.is_empty()
                || job.blend.is_some()
                || job.flow.is_some()
                || !job.flow_neighbours.is_empty()
                || !job.shutter.is_empty()
                || !job.temporal.is_empty()
                || job.target_width.is_some_and(|w| w < job.natural_w)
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
            || layer.adjustment
            || layer.switches.three_d
            || !layer.effects.is_empty()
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
            _ => return false,
        }
    }
    matched == jobs.len()
}
