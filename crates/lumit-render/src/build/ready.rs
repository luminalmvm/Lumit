use super::kept_raster::PLANNED_BYTES;
use crate::draw::{Bytes, CompLayerDraw, DrawSource};

fn collect(draws: &[CompLayerDraw], into: &mut Vec<(u128, u64, Bytes)>) {
    for draw in draws {
        match &draw.source {
            DrawSource::Pixels {
                rgba,
                tex_w,
                tex_h,
                format,
                ..
            } if rgba.made().is_none() => {
                let bytes = u64::from(*tex_w) * u64::from(*tex_h) * format.bytes_per_px() as u64;
                into.extend(rgba.raster_name().map(|name| (name, bytes, rgba.clone())));
            }
            DrawSource::Nested {
                draws, key: None, ..
            } => collect(draws, into),
            _ => {}
        }
    }
}

pub(crate) fn draw_waiting(draws: &[CompLayerDraw], mut kept: impl FnMut(u128) -> bool) {
    use rayon::prelude::*;
    let mut waiting = Vec::new();
    collect(draws, &mut waiting);
    waiting.sort_by_key(|(name, ..)| *name);
    waiting.dedup_by_key(|(name, ..)| *name);
    let mut left = PLANNED_BYTES;
    waiting.retain(|(name, bytes, _)| {
        let room = !kept(*name) && *bytes <= left;
        left -= if room { *bytes } else { 0 };
        room
    });
    if waiting.len() < 2 {
        return;
    }
    waiting.par_iter().for_each(|(_, _, bytes)| {
        bytes.made_now();
    });
    for (name, _, bytes) in &waiting {
        if let Some(rgba) = bytes.made() {
            super::kept_raster::remember(*name, rgba);
        }
    }
}
