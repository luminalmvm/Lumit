use std::sync::Arc;

use lumit_flow::between::{Depth, Missed, Pair};
use lumit_media::decode::PixelFormat;

use super::flow_store::{FlowCache, Read};
use super::{CompJob, FramePixels};

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct PairKey {
    item: uuid::Uuid,
    frames: [(usize, Read); 2],
    size: (u32, u32),
    depth: Depth,
    settings: u64,
    hud: bool,
}

pub(super) struct HeldPair(Pair);

impl lumit_cache::ByteSized for HeldPair {
    fn byte_size(&self) -> usize {
        usize::try_from(self.0.bytes()).unwrap_or(usize::MAX)
    }
}

pub(super) fn painted(
    flow_engine: &mut super::flow_engine::Lazy,
    flow_cache: &mut FlowCache,
    gpu: Option<&lumit_gpu::GpuContext>,
    job: &CompJob,
    (a, b): (&FramePixels, &FramePixels),
    (phase, set, file): (f32, &lumit_flow::FlowSettings, bool),
) -> Result<Option<Arc<Vec<u8>>>, String> {
    let engine = flow_engine.get(gpu)?;
    if !engine.on_card() {
        return Ok(None);
    }
    let read = |frame: usize| (frame, (job.channels.clone(), job.source.frame_stamp(frame)));
    let depth = match a.format {
        PixelFormat::Srgb8 => Depth::Eight,
        PixelFormat::Srgb16 => Depth::Sixteen,
        PixelFormat::LinearF32 => Depth::Float,
    };
    let key = PairKey {
        item: job.item,
        frames: [read(a.frame), read(b.frame)],
        size: (a.width, a.height),
        depth,
        settings: super::flow_settings_key(set),
        hud: set.hud_guard,
    };
    let held = flow_cache.cards.remove(&key).filter(|_| file);
    let pair = match held {
        Some(HeldPair(pair)) => Ok(pair),
        None => engine.pair_of_frames(
            &a.rgba,
            &b.rgba,
            (a.width as usize, a.height as usize),
            depth,
            set,
        ),
    };
    let made = pair.and_then(|pair| {
        let made = engine.paint(&pair, phase, set);
        if file {
            flow_cache.keep_on_card(key, HeldPair(pair));
        }
        made
    });
    match made {
        Ok(px) => Ok(Some(Arc::new(px))),
        Err(Missed::NoRoom) => Ok(Some(Arc::clone(&a.rgba))),
        Err(Missed::NoCard) => Ok(None),
    }
}
