use std::sync::Arc;

use lumit_cache::ByteLru;
use lumit_media::decode::PixelFormat;
use uuid::Uuid;

use super::{CachedFrame, FramePixels, Request};

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum FrameCacheKey {
    Footage(Uuid, usize, Option<u32>, Option<[Option<String>; 4]>),
    Slate(u32, u32),
}

impl From<&Request> for FrameCacheKey {
    fn from(req: &Request) -> Self {
        Self::Footage(req.item, req.frame, req.target_width, req.channels.clone())
    }
}

pub(super) fn slate(
    cache: &mut ByteLru<FrameCacheKey, CachedFrame>,
    req: &Request,
    w: u32,
    h: u32,
) -> FramePixels {
    let (width, height) = (w.max(1), h.max(1));
    let key = FrameCacheKey::Slate(width, height);
    let rgba = match cache.get(&key) {
        Some(held) => Arc::clone(&held.rgba),
        None => {
            let rgba = Arc::new(lumit_media::slate::colour_bars(width, height));
            cache.insert(
                key,
                CachedFrame {
                    width,
                    height,
                    rgba: rgba.clone(),
                    format: PixelFormat::Srgb8,
                    once: false,
                    stamp: None,
                },
            );
            rgba
        }
    };
    FramePixels {
        width,
        height,
        rgba,
        format: PixelFormat::Srgb8,
        frame: req.frame,
        item: req.item,
    }
}
