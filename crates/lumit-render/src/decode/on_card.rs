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

fn same_card() -> bool {
    #[cfg(all(windows, feature = "shared-texture"))]
    {
        static DEFAULT: OnceLock<Option<(u32, u32)>> = OnceLock::new();
        let default = *DEFAULT.get_or_init(lumit_gpu::shared::default_adapter_ids);
        default.is_none_or(|ids| lumit_gpu::adapter_ids().is_none_or(|ours| ours == ids))
    }
    #[cfg(not(all(windows, feature = "shared-texture")))]
    {
        true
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
    if let Some(card) = decoders.card.as_ref() {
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
    if !decoders.open.contains_key(&item) {
        decoders.make_room();
    }
}

pub(super) fn open(
    card: Option<&Arc<Ledger>>,
    source: &MediaSource,
    index: FrameIndex,
) -> Result<Opened, lumit_media::MediaError> {
    let Some(card) = card.filter(|card| !card.exports()) else {
        let decoder = VideoDecoder::open(source, index)?;
        return Ok(Opened {
            decoder,
            held: None,
            fallback: None,
        });
    };
    let mut wanted = 0;
    if !short() {
        let decoder = VideoDecoder::open(source, index.clone())?;
        let bytes = decoder.card_bytes();
        if bytes == 0 {
            return Ok(on_host(card, decoder));
        }
        if !same_card() {
            return Ok(Opened {
                decoder,
                held: None,
                fallback: None,
            });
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
        Self {
            card,
            ..Self::default()
        }
    }
}
