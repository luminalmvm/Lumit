use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use lumit_budget::{Ledger, Pressure, Reservation, Tier};
use lumit_media::decode::VideoDecoder;
use lumit_media::index::FrameIndex;
use lumit_media::sequence::MediaSource;
use uuid::Uuid;
use web_time::Instant;

const SOFTWARE_FOR_MS: u64 = 30_000;

static SHORT_AT: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX - 1) + 1
}

pub(crate) fn card_short() {
    SHORT_AT.store(now_ms(), Ordering::Relaxed);
}

fn short() -> bool {
    let at = SHORT_AT.load(Ordering::Relaxed);
    at != 0 && now_ms().saturating_sub(at) < SOFTWARE_FOR_MS
}

#[derive(Default)]
pub(super) struct Target {
    pub(super) ledger: Option<Arc<Ledger>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) yuv: super::video::Video,
    #[cfg(all(windows, feature = "vulkan-video"))]
    video: Option<Arc<lumit_gpu::video::VideoDevice>>,
}

impl super::DecodePool {
    pub(super) fn use_card(&mut self, ctx: &lumit_gpu::GpuContext) {
        self.account_against(Arc::clone(ctx.ledger()));
        #[cfg(all(windows, feature = "vulkan-video"))]
        {
            self.decoders.target.video = ctx.video_device();
        }
    }
}

impl Target {
    fn open_decoder(
        &self,
        source: &MediaSource,
        index: FrameIndex,
    ) -> Result<VideoDecoder, lumit_media::MediaError> {
        #[cfg(all(windows, feature = "shared-texture"))]
        {
            let adapter = || lumit_gpu::adapter_ids().and_then(lumit_gpu::shared::decoder_adapter);
            #[cfg(feature = "vulkan-video")]
            if let Some(device) = &self.video {
                return VideoDecoder::open_on_video(source, index, adapter, Arc::clone(device));
            }
            if lumit_gpu::adapter_ids().is_some() {
                return VideoDecoder::open_on_adapter(source, index, adapter);
            }
        }
        VideoDecoder::open(source, index)
    }
}

pub struct Opened {
    decoder: VideoDecoder,
    held: Option<Reservation>,
    fallback: Option<u64>,
}

impl std::ops::Deref for Opened {
    type Target = VideoDecoder;

    fn deref(&self) -> &VideoDecoder {
        &self.decoder
    }
}

impl std::ops::DerefMut for Opened {
    fn deref_mut(&mut self) -> &mut VideoDecoder {
        &mut self.decoder
    }
}

pub(super) fn before_open(decoders: &mut super::OpenDecoders, item: Uuid) {
    refresh(decoders);
    if !decoders.open.contains_key(&item) {
        decoders.make_room(1);
    }
}

pub(super) fn refresh(decoders: &mut super::OpenDecoders) {
    if let Some(card) = decoders.target.ledger.as_ref() {
        let short = short();
        let mut free = card.free(Tier::Vram);
        decoders.open.retain(|_, (_, opened)| {
            let on_card = opened.held.as_ref().is_some_and(|h| h.tier() == Tier::Vram);
            match opened.fallback {
                _ if on_card => !short,
                Some(bytes) if !short && bytes <= free => {
                    free -= bytes;
                    false
                }
                _ => true,
            }
        });
        for (_, opened) in decoders.open.values_mut() {
            let on_card = opened.held.as_ref().is_some_and(|h| h.tier() == Tier::Vram);
            if on_card && opened.card_bytes() == 0 {
                opened.held = card.try_reserve(Tier::Ram, opened.host_bytes());
            }
        }
    }
}

pub(super) fn open(
    target: &Target,
    source: &MediaSource,
    index: FrameIndex,
) -> Result<Opened, lumit_media::MediaError> {
    let Some(card) = target.ledger.as_ref().filter(|card| !card.exports()) else {
        let decoder = target.open_decoder(source, index)?;
        return Ok(Opened {
            decoder,
            held: None,
            fallback: None,
        });
    };
    let mut wanted = 0;
    if !short() {
        let decoder = target.open_decoder(source, index.clone())?;
        let bytes = decoder.card_bytes();
        if bytes == 0 {
            return Ok(on_host(card, decoder));
        }
        if let Some(held) = card.try_reserve(Tier::Vram, bytes) {
            return Ok(Opened {
                decoder,
                held: Some(held),
                fallback: None,
            });
        }
        wanted = bytes;
    }
    let in_flight = if card.pressure(Tier::Ram) >= Pressure::Tight {
        0
    } else {
        64 << 20
    };
    let decoder = VideoDecoder::open_lean(source, index, in_flight)?;
    Ok(Opened {
        fallback: Some(wanted),
        ..on_host(card, decoder)
    })
}

fn on_host(card: &Arc<Ledger>, decoder: VideoDecoder) -> Opened {
    let held = card.try_reserve(Tier::Ram, decoder.host_bytes());
    Opened {
        decoder,
        held,
        fallback: None,
    }
}

impl super::OpenDecoders {
    pub(crate) fn on_card(card: Option<Arc<Ledger>>) -> Self {
        let mut decoders = Self::default();
        decoders.target.ledger = card;
        decoders
    }
}
