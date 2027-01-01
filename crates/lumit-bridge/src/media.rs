#[cfg(feature = "media")]
use std::collections::HashMap;
#[cfg(feature = "media")]
use uuid::Uuid;

/// The decoded thumbnails, one downscaled RGBA per `(item, max_edge)`.
///
/// Held per project and cleared when the document changes identity, because a
/// relinked item's picture is a different picture.
#[derive(Default)]
pub(crate) struct MediaCache {
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    pub(crate) readers: std::sync::Arc<crate::wave_tiles::Readers>,
    #[cfg(feature = "media")]
    /// Keyed by item, size **and source frame**: a Sequence layer's clips
    /// each want the frame they start on, not the file's first.
    thumbs: HashMap<ThumbKey, Thumb>,
}

/// What a cached thumbnail is of: the item, the size asked for, which frame
/// of it, how the file was being read, render pass included, and the file's
/// stamp, so one saved over in place is decoded again.
#[cfg(feature = "media")]
type ThumbKey = (
    Uuid,
    u32,
    i64,
    lumit_media::interpret::Interpretation,
    Option<String>,
    Option<(u64, std::time::SystemTime)>,
);

/// A decoded thumbnail: width, height, and tightly packed RGBA8.
#[cfg(feature = "media")]
type Thumb = (u32, u32, Vec<u8>);

/// How much RGBA the thumbnail cache may hold before it starts letting go.
///
/// Poster frames alone would never reach it — a project of a thousand clips is
/// a few tens of megabytes. Hover-scrubbing does: every column of the preview
/// card is another frame of another file, and a session spent looking through a
/// folder would otherwise keep all of them for ever.
#[cfg(feature = "media")]
const THUMB_BUDGET_BYTES: usize = 64 * 1024 * 1024;

impl MediaCache {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
/// Decode one footage frame to tightly-packed RGBA8 (`media` feature only).
/// `None` on any failure (missing file, unreadable, frame index empty). Rebuilds
/// nothing it can load: the frame index comes from the engine's one sidecar-cache
/// helper ([`lumit_render::media_index`]), the same one the probe and the Viewer's
/// decode use, then a decoder is opened for this one call.
///
/// `target_width` is handed to the decoder, which scales on the way out and
/// keeps the aspect; it never upscales, so a width larger than the file's own
/// decodes at the file's own size. `None` asks for the native width.
#[cfg(feature = "media")]
pub(crate) fn decode_frame(
    src: &lumit_media::sequence::MediaSource,
    frame: u64,
    target_width: Option<u32>,
) -> Option<lumit_media::decode::DecodedFrame> {
    // A 3D model has no frame to decode.
    if !lumit_media::is_file(src.on_disk()) || lumit_scene::is_model(&src.path) {
        return None;
    }
    if let Some(frame) = lumit_media::read_own(src, frame as usize, target_width) {
        return frame.ok();
    }
    let index = lumit_render::media_index::load_or_build_index(src).ok()?;
    let mut decoder = lumit_media::decode::VideoDecoder::open(src, index).ok()?;
    let count = decoder.frame_count();
    if count == 0 {
        return None;
    }
    let n = (frame as usize).min(count - 1);
    decoder.frame_rgba(n, target_width).ok()
}

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
static STILLS: crate::workers::Turns = crate::workers::Turns::new(4);

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
pub(crate) fn small_frame(
    src: &lumit_media::sequence::MediaSource,
    frame: u64,
    width: u32,
) -> Option<lumit_media::decode::DecodedFrame> {
    if !lumit_media::is_file(src.on_disk()) || lumit_scene::is_model(&src.path) {
        return None;
    }
    if lumit_media::reads_own(src) {
        let _turn = STILLS.take();
        return decode_frame(src, frame, Some(width));
    }
    lumit_render::stills::frame(src, frame, Some(width))
}

#[cfg(all(feature = "media", target_arch = "wasm32"))]
pub(crate) fn small_frame(
    src: &lumit_media::sequence::MediaSource,
    frame: u64,
    width: u32,
) -> Option<lumit_media::decode::DecodedFrame> {
    decode_frame(src, frame, Some(width))
}

/// A thumbnail already decoded, if there is one. Read-only, so a caller can
/// check under a read lock and let it go before decoding anything.
#[cfg(feature = "media")]
pub(crate) fn thumb_cached(
    cache: &MediaCache,
    id: Uuid,
    src: &lumit_media::sequence::MediaSource,
    max_edge: u32,
    frame: i64,
) -> Option<Thumb> {
    let key = thumb_key(id, src, max_edge, frame);
    cache.thumbs.get(&key).cloned()
}

/// Decode and downscale one frame, touching no cache and holding no lock.
///
/// Decoding a video frame takes long enough to matter: doing it with the
/// project locked stalls every reader, and the render worker is one of them
/// ([14-ENGINEERING-RULES.md] §1 — no locks held across expensive work). Every
/// caller checks [`thumb_cached`], lets the lock go, decodes here, and takes
/// the lock again only to [`thumb_store`].
///
/// `max_edge` is clamped to 1..=4096: a request for a zero-pixel or absurd
/// thumbnail is a caller bug, not something to allocate for.
#[cfg(feature = "media")]
pub(crate) fn thumb_decode(
    src: &lumit_media::sequence::MediaSource,
    max_edge: u32,
    frame: i64,
) -> Option<Thumb> {
    let max_edge = max_edge.clamp(1, 4096);
    // Ask the decoder for the small picture rather than the whole one: an 8K
    // frame never lands in memory at full size. Portrait media comes back
    // taller than `max_edge`, which the box filter below still trims.
    let decoded = small_frame(src, frame.max(0).unsigned_abs(), max_edge)?;
    let (width, height) = (decoded.width, decoded.height);
    let mut rgba = srgb8(decoded);
    for px in rgba.chunks_exact_mut(4) {
        if let [r, g, b, a] = px {
            for c in [r, g, b] {
                *c = ((u32::from(*c) * u32::from(*a) + 127) / 255) as u8;
            }
        }
    }
    Some(downscale_to_max_edge(width, height, &rgba, max_edge))
}

#[cfg(feature = "media")]
pub(crate) fn picture(src: &lumit_media::sequence::MediaSource, max_edge: u32) -> Option<Vec<u8>> {
    small_frame(src, 0, max_edge).map(srgb8)
}

#[cfg(feature = "media")]
pub(crate) fn srgb8(decoded: lumit_media::decode::DecodedFrame) -> Vec<u8> {
    match decoded.format {
        lumit_media::decode::PixelFormat::Srgb8 => decoded.rgba,
        lumit_media::decode::PixelFormat::Srgb16 => {
            lumit_media::decode::depth::srgb8_of(&decoded.rgba)
        }
        lumit_media::decode::PixelFormat::LinearF32 => (0..decoded.rgba.len() / 16)
            .flat_map(|n| {
                let px = lumit_core::pixels::f32_px(&decoded.rgba, n);
                lumit_core::pixels::solid_rgba(lumit_core::model::LinearColour(px))
            })
            .collect(),
    }
}

#[cfg(feature = "media")]
pub(crate) fn thumb_store(
    cache: &mut MediaCache,
    id: Uuid,
    src: &lumit_media::sequence::MediaSource,
    max_edge: u32,
    frame: i64,
    thumb: &Thumb,
) {
    let key = thumb_key(id, src, max_edge, frame);
    let thumbs = &mut cache.thumbs;
    thumbs.insert(key, thumb.clone());
    let bytes: usize = thumbs.values().map(|(_, _, rgba)| rgba.len()).sum();
    if bytes > THUMB_BUDGET_BYTES {
        thumbs.retain(|(_, _, frame, _, _, _), _| *frame == 0);
    }
}

#[cfg(feature = "media")]
fn thumb_key(
    id: Uuid,
    src: &lumit_media::sequence::MediaSource,
    max_edge: u32,
    frame: i64,
) -> ThumbKey {
    let pass = src.render_pass.clone();
    (
        id,
        max_edge.clamp(1, 4096),
        frame.max(0),
        src.interpret,
        pass,
        src.clone().stamped().stamp,
    )
}

/// Downscale tightly-packed RGBA8 `src` (`sw`×`sh`) so its longer edge is at
/// most `max_edge`, preserving aspect. A box (area-average) filter — cheap and
/// clean enough for a panel thumbnail. Returns the source unchanged when it
/// already fits (never upscales) or when a degenerate size would result.
pub(crate) fn downscale_to_max_edge(
    sw: u32,
    sh: u32,
    src: &[u8],
    max_edge: u32,
) -> (u32, u32, Vec<u8>) {
    if sw == 0 || sh == 0 || src.len() < (sw as usize * sh as usize * 4) {
        return (sw, sh, src.to_vec());
    }
    let longer = sw.max(sh);
    if longer <= max_edge {
        return (sw, sh, src.to_vec());
    }
    let scale = f64::from(max_edge) / f64::from(longer);
    let dw = ((f64::from(sw) * scale).round() as u32).max(1);
    let dh = ((f64::from(sh) * scale).round() as u32).max(1);
    let mut out = vec![0u8; dw as usize * dh as usize * 4];
    let (sw_u, sh_u, dw_u, dh_u) = (sw as usize, sh as usize, dw as usize, dh as usize);
    for dy in 0..dh_u {
        let y0 = dy * sh_u / dh_u;
        let y1 = (((dy + 1) * sh_u).div_ceil(dh_u)).min(sh_u).max(y0 + 1);
        for dx in 0..dw_u {
            let x0 = dx * sw_u / dw_u;
            let x1 = (((dx + 1) * sw_u).div_ceil(dw_u)).min(sw_u).max(x0 + 1);
            let (mut r, mut g, mut b, mut a, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in y0..y1 {
                let row = sy * sw_u * 4;
                for sx in x0..x1 {
                    let i = row + sx * 4;
                    r += u32::from(src[i]);
                    g += u32::from(src[i + 1]);
                    b += u32::from(src[i + 2]);
                    a += u32::from(src[i + 3]);
                    n += 1;
                }
            }
            let n = n.max(1);
            let o = (dy * dw_u + dx) * 4;
            out[o] = (r / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (b / n) as u8;
            out[o + 3] = (a / n) as u8;
        }
    }
    (dw, dh, out)
}

#[cfg(all(test, feature = "media"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A thumbnail is decoded at thumbnail size, not decoded whole and shrunk
    /// afterwards, and it still comes back the size it always was. Needs an
    /// ffmpeg on PATH to make the fixture; skips itself without one.
    #[test]
    fn a_thumbnail_is_decoded_small() {
        let dir = tempfile::tempdir().expect("temp dir");
        let Some(clip) = lumit_media::index::tests_support::fixture(dir.path()) else {
            return;
        };
        let src = lumit_media::sequence::MediaSource::file(clip);

        let decoded = decode_frame(&src, 0, Some(64)).expect("the fixture decodes");
        assert_eq!(
            (decoded.width, decoded.height),
            (64, 48),
            "the decoder shrinks on the way out, so no full-size frame is made"
        );

        let (w, h, rgba) = thumb_decode(&src, 64, 0).expect("a thumbnail");
        assert_eq!((w, h), (64, 48), "the thumbnail is the size it always was");
        assert_eq!(rgba.len(), 64 * 48 * 4);
    }

    #[test]
    fn only_so_many_large_stills_are_read_at_once() {
        use flutter_rust_bridge::for_generated::BaseThreadPool;
        use lumit_media::encode::{BitDepth, ColourTags, ImageFormat, ImageSequenceEncoder};
        let wait = std::time::Duration::from_secs(120);
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("large.exr");
        let mut out = ImageSequenceEncoder::open(
            &file,
            ImageFormat::Exr,
            2048,
            2048,
            30,
            1,
            BitDepth::Float,
            ColourTags::Srgb,
        )
        .expect("a picture");
        out.write_rgba(&vec![0; 2048 * 2048 * 16])
            .expect("a picture");
        out.finish().expect("a picture");
        let file = lumit_media::encode::sequence_frame_path(&file, 1);
        let mut src = lumit_media::sequence::MediaSource::file(file);
        src.render_pass = Some("RGBA".into());
        assert!(lumit_media::reads_own(&src));

        let workers = crate::workers::Workers::new(8);
        let (say, said) = std::sync::mpsc::channel();
        let held: Vec<_> = (0..4).map(|_| STILLS.take()).collect();
        for _ in 0..24 {
            let (say, src) = (say.clone(), src.clone());
            workers.execute(move || {
                let size = thumb_decode(&src, 64, 0).map(|(w, h, _)| (w, h));
                say.send(size).expect("still asked for");
            });
        }
        let early = said.recv_timeout(std::time::Duration::from_millis(300));
        assert!(early.is_err(), "none is read before there is room");

        drop(held);
        let (mut most, mut read) = (0, 0);
        let until = std::time::Instant::now() + wait;
        while read < 24 && std::time::Instant::now() < until {
            most = most.max(*STILLS.out());
            if let Ok(size) = said.recv_timeout(std::time::Duration::from_millis(1)) {
                assert_eq!(size, Some((64, 64)));
                read += 1;
            }
        }
        assert_eq!((most, read), (4, 24));
    }

    #[test]
    fn a_see_through_thumbnail_is_premultiplied() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("glow.png");
        image::RgbaImage::from_fn(16, 16, |x, _| {
            image::Rgba([255, 200, 100, if x < 8 { 0 } else { 128 }])
        })
        .save(&file)
        .expect("a picture");
        let src = lumit_media::sequence::MediaSource::file(file);
        let (_, _, rgba) = thumb_decode(&src, 16, 0).expect("a thumbnail");
        assert_eq!(&rgba[..4], &[0, 0, 0, 0]);
        assert_eq!(&rgba[60..64], &[128, 100, 50, 128]);
    }
}
