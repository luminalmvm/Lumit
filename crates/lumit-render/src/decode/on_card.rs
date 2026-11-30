use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use lumit_budget::{Ledger, Reservation, Tier};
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

pub struct Opened {
    decoder: VideoDecoder,
    held: Option<Reservation>,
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
    if decoders.card.is_some() && short() {
        decoders.open.retain(|_, (_, opened)| opened.held.is_none());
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
        });
    };
    if !short() {
        let decoder = VideoDecoder::open(source, index.clone())?;
        let bytes = decoder.card_bytes();
        let held = card.try_reserve(Tier::Vram, bytes);
        if bytes == 0 || held.is_some() {
            return Ok(Opened { decoder, held });
        }
    }
    Ok(Opened {
        decoder: VideoDecoder::open_lean(source, index)?,
        held: None,
    })
}

impl super::OpenDecoders {
    pub(crate) fn on_card(card: Option<Arc<Ledger>>) -> Self {
        Self {
            card,
            ..Self::default()
        }
    }
}
