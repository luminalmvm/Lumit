//! The frames either side a temporal effect reads, shared with the
//! decoded-frame cache rather than copied out of it.
//!
//! Playing forward, all but one of a frame's neighbours were neighbours a
//! frame ago, so they are already decoded and filed. Handing over the filed
//! frame itself costs nothing, and the render can tell it has had this very
//! frame before and keep the picture it made of it.

use std::sync::Arc;

use lumit_core::fx::effects::film_strip::reel::whole;

use super::{decode, CachedFrame, CompJob, FrameCacheKey, OpenDecoders, Request};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cells {
    pub width: u32,
    pub past: f64,
}

impl CompJob {
    pub fn neighbour_width(&self) -> Option<u32> {
        self.cells.map(|c| c.width).or(self.target_width)
    }
}

/// The neighbour frames `job`'s temporal effects read, by offset (none for a
/// plain layer). A neighbour that fails to decode is simply dropped: a
/// missing echo tap degrades the effect, never the frame. Missing footage has
/// none: it is drawn as bars, and the frames either side of bars are not the
/// file's either.
pub(super) fn of_job(
    decoders: &mut OpenDecoders,
    cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    job: &CompJob,
) -> Vec<(i32, Arc<Vec<u8>>, u32, u32)> {
    if job.slate {
        return Vec::new();
    }
    job.temporal
        .iter()
        .filter_map(|&(offset, frame)| {
            let nreq = Request {
                generation: 0,
                item: job.item,
                source: job.source.clone(),
                frame,
                target_width: job.neighbour_width(),
                slate: None,
                // A neighbour frame is the same picture at another moment, so
                // it is read through the same channels: an echo of an
                // extracted depth pass is an echo of the depth pass.
                channels: job.channels.clone(),
            };
            shared(decoders, cache, &nreq).map(|(p, w, h)| (offset, p, w, h))
        })
        .collect()
}

pub(super) fn cells_at(
    job: &CompJob,
    temporal: &[(i32, Arc<Vec<u8>>, u32, u32)],
    moment: f64,
) -> Vec<(i32, Arc<Vec<u8>>, u32, u32)> {
    let Some(strip) = job.cells else {
        return Vec::new();
    };
    let on = whole(strip.past + moment) as i32;
    let cells = temporal.iter();
    cells
        .map(|(o, rgba, w, h)| (o - on, Arc::clone(rgba), *w, *h))
        .collect()
}

/// The frame `req` names, as the cache holds it, decoding it first if it is
/// not there. `None` when it will not decode: a missing neighbour degrades the
/// effect, never the frame.
pub(super) fn shared(
    decoders: &mut OpenDecoders,
    cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    req: &Request,
) -> Option<(Arc<Vec<u8>>, u32, u32)> {
    let key = FrameCacheKey::from(req);
    let stamp = req.source.frame_stamp(req.frame);
    let filed = |cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>| {
        cache
            .get(&key)
            .filter(|hit| hit.stamp == stamp)
            .map(|hit| (Arc::clone(&hit.rgba), hit.width, hit.height))
    };
    if let Some(hit) = filed(cache) {
        return Some(hit);
    }
    // Not filed, or filed from a file saved over since: the decode deals with
    // both, and files what it read unless it is a stand-in.
    let px = decode(decoders, cache, req, false).ok()?;
    filed(cache).or(Some((px.rgba, px.width, px.height)))
}
