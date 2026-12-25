//! Reading OpenEXR by channel name (docs/impl/media-io.md §5b).
//!
//! # In plain terms
//!
//! A render leaves an EXR holding far more than a picture. Beside the red,
//! green and blue there may be a `Z` saying how far away each pixel is,
//! normals, an object id, a dozen light groups, a cryptomatte. ffmpeg hands
//! back the RGB and quietly drops the rest, and it has no way to even *say*
//! what the rest was — its decoder can be pointed at a named layer but cannot
//! list the names.
//!
//! So this module does two things ffmpeg cannot: it reads the channel list off
//! a file's header, and it reads four channels the caller names into an
//! ordinary RGBA frame. It also reads a render's passes, one at a time. A
//! plain RGBA EXR still goes through ffmpeg, which is where the ordinary
//! decode path already is.

use std::path::Path;

use lumit_ingress::{checked_raster_bytes, checked_usize, Budget, IngressError, Limits};

use crate::decode::{DecodedFrame, PixelFormat};
use crate::MediaError;

// ---------------------------------------------------------------------------
// What this reader will believe
// ---------------------------------------------------------------------------
//
// In plain terms: an EXR header is a list of numbers saying how big the picture
// is and how many channels it has, and the reader below allocates from those
// numbers. They are the file's numbers, not Lumit's, and a file is a thing
// somebody sends you. `65535 × 65535 × 32 channels` is a legal header and about
// 550 gigabytes of float; the header costs a few hundred bytes to write.
//
// So the header is read on its own first, checked against the ceilings below,
// and only then is the file opened for its pixels. The alternative — checking
// afterwards — is checking after the machine has already swapped itself to
// death.

/// The largest sample any EXR channel stores: `f32` and `u32` are four bytes,
/// `f16` is two. Used for the pre-read estimate, where guessing high is the
/// safe direction.
const MAX_SAMPLE_BYTES: u64 = 4;

/// What a header may claim before this reader stops believing it.
///
/// A struct rather than three constants so the tests can lower them and watch a
/// real file be refused. A ceiling nothing ever reaches is a ceiling nobody
/// knows works.
#[derive(Debug, Clone, Copy)]
struct Ceilings {
    /// The widest or tallest picture this reader will open.
    ///
    /// 16K footage is 15360 across. A render at 65536 on a side is not a frame
    /// anybody is compositing; it is a number somebody typed.
    dimension: u64,
    /// The most channels this reader will open across every part of a file.
    ///
    /// A heavy render — beauty, depth, normals, a dozen light groups, a
    /// three-layer cryptomatte — lands around a hundred. A thousand is room for
    /// something unusual; beyond that the file is not a render.
    channels: u64,
    /// What the whole file may occupy once decoded, across every part.
    ///
    /// [`Limits::IMAGE`]'s byte ceiling, sized for the reader's peak: a 16K
    /// RGBA float frame counted twice, the decoder's copy and the result.
    decoded_bytes: u64,
}

impl Ceilings {
    const DEFAULT: Ceilings = Ceilings {
        dimension: 65_536,
        channels: 1_024,
        decoded_bytes: Limits::IMAGE.bytes,
    };
}

/// Check an EXR's header before its pixels are read, and say what the read will
/// cost.
///
/// **This is the load-bearing function of this module.** `read_all_flat_layers`
/// below reads *every* channel of *every* part — that is how the crate's typed
/// selection works, and it is fine for the forty-AOV renders it was written
/// for — which means the allocation the file asks for is the whole file, and
/// the only place to refuse it is before the read starts.
fn weigh_header(path: &Path) -> Result<u64, MediaError> {
    weigh_header_within(path, Ceilings::DEFAULT)
}

fn weigh_header_within(path: &Path, ceilings: Ceilings) -> Result<u64, MediaError> {
    let meta = exr::meta::MetaData::read_from_file(path, false)
        .map_err(|e| MediaError::Ffmpeg(format!("could not read the EXR header: {e}")))?;

    let mut channels: u64 = 0;
    let mut decoded: u64 = 0;
    for header in &meta.headers {
        let size = header.layer_size;
        let (width, height) = (size.width() as u64, size.height() as u64);
        if width > ceilings.dimension || height > ceilings.dimension {
            return Err(MediaError::TooLarge(IngressError::Dimension {
                needed: width.max(height),
                limit: ceilings.dimension,
            }));
        }
        let here = u64::try_from(header.channels.list.len()).unwrap_or(u64::MAX);
        channels = channels.saturating_add(here);
        if channels > ceilings.channels {
            return Err(MediaError::TooLarge(IngressError::Items {
                needed: channels,
                limit: ceilings.channels,
            }));
        }
        // Checked, not saturating: a header whose numbers do not multiply is a
        // header to refuse, and saturating would quietly turn it into "very
        // large" and let the comparison below decide — which is the same answer
        // today and the wrong one the first time a ceiling is raised.
        let part = checked_raster_bytes(width, height, here, MAX_SAMPLE_BYTES)?;
        decoded = decoded.checked_add(part).ok_or(IngressError::Overflow)?;
        if decoded > ceilings.decoded_bytes {
            return Err(MediaError::TooLarge(IngressError::Bytes {
                needed: decoded,
                limit: ceilings.decoded_bytes,
            }));
        }
    }
    Ok(decoded)
}

/// Whether this path names an OpenEXR file, by extension.
///
/// Case-insensitive, because a render farm's naming is nobody's to predict.
#[must_use]
pub fn is_exr(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exr"))
}

struct Window {
    width: usize,
    height: usize,
    left: i64,
    top: i64,
}

impl Window {
    fn of(
        shared: &exr::meta::header::ImageAttributes,
        own: &exr::meta::header::LayerAttributes,
        data: exr::math::Vec2<usize>,
    ) -> Result<Self, MediaError> {
        let display = shared.display_window;
        let (width, height) = (display.size.width(), display.size.height());
        if width == 0 || height == 0 {
            return Ok(Self {
                width: data.width(),
                height: data.height(),
                left: 0,
                top: 0,
            });
        }
        let limit = Ceilings::DEFAULT.dimension;
        let needed = width.max(height) as u64;
        if needed > limit {
            return Err(MediaError::TooLarge(IngressError::Dimension {
                needed,
                limit,
            }));
        }
        let from = |data: i32, display: i32| i64::from(data) - i64::from(display);
        Ok(Self {
            width,
            height,
            left: from(own.layer_position.x(), display.position.x()),
            top: from(own.layer_position.y(), display.position.y()),
        })
    }
}

/// Every channel this file holds, in the order the file lists them.
///
/// Names are the file's own, layer prefix and all — `R`, `Z`, `N.X`,
/// `diffuse.R`, `crypto_object00.a`. They are what the Extract channels effect
/// offers in its dropdowns, so they are passed through exactly as written
/// rather than tidied: a name the user recognises from their render settings is
/// worth more than a name that sorts nicely.
///
/// A file with more than one part contributes every part's channels. A file
/// that will not open, or is not an EXR at all, is an error rather than an
/// empty list — "this file has no channels" and "this file could not be read"
/// are different answers and the caller shows them differently.
pub fn channels(path: &Path) -> Result<Vec<String>, MediaError> {
    let meta = exr::meta::MetaData::read_from_file(path, false)
        .map_err(|e| MediaError::Ffmpeg(format!("could not read the EXR header: {e}")))?;
    let mut out: Vec<String> = Vec::new();
    let mut seen: u64 = 0;
    for header in &meta.headers {
        for channel in &header.channels.list {
            // Counted across every part, not per part: a file with a thousand
            // parts of one channel each fills a dropdown just as effectively as
            // one part with a thousand channels.
            seen = seen.saturating_add(1);
            if seen > Ceilings::DEFAULT.channels {
                return Err(MediaError::TooLarge(IngressError::Items {
                    needed: seen,
                    limit: Ceilings::DEFAULT.channels,
                }));
            }
            let name = channel.name.to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    Ok(out)
}

/// Read four named channels into one RGBA frame, scene-linear float.
///
/// `wanted` is red, green, blue and alpha in that order; `None` in a slot
/// leaves it at zero, except alpha, which is left fully opaque — a depth pass
/// routed into red has no alpha of its own and an invisible layer is not what
/// anybody meant by that. A name the file does not hold is treated as `None`
/// rather than as a fault, so a project whose EXRs changed shape still opens
/// and shows which slot went quiet.
///
/// **This reads the whole file.** The crate's typed channel selection is
/// compile-time shaped, and the names here are chosen at runtime, so the way to
/// pick by name is to read the flat layers and index them. An EXR with forty
/// AOVs costs forty AOVs of memory for the moment it takes to pull four of
/// them, which is the same order as what opening the file costs anyway.
pub fn read_channels(
    path: &Path,
    wanted: &[Option<String>; 4],
) -> Result<DecodedFrame, MediaError> {
    // The header, on its own, before a single pixel is allocated. What it says
    // the file will cost is charged against this read's budget, so the four
    // planes and the interleaved frame below are spending what is left of a
    // ceiling the file has already been measured against rather than starting
    // again from nothing.
    let mut budget = Budget::new(Limits::IMAGE);
    budget.take_bytes(weigh_header(path)?)?;

    let image = exr::prelude::read_all_flat_layers_from_file(path)
        .map_err(|e| MediaError::Ffmpeg(format!("could not read the EXR: {e}")))?;
    let layer = image
        .layer_data
        .first()
        .ok_or_else(|| MediaError::Ffmpeg("the EXR holds no layers".into()))?;
    let window = Window::of(&image.attributes, &layer.attributes, layer.size)?;

    // Each slot's samples, by reference into the decoded layer: a channel named
    // twice is read once per slot, a slot naming nothing costs nothing, and
    // nothing is copied until it lands in the interleaved frame below. There
    // used to be a `Vec<f32>` per slot in between, which was a third whole
    // raster held at once — the decoder's, the planes, the result — and the
    // budget charged for it, so the 16K frame the IMAGE ceiling exists to admit
    // was decoded in full and then refused.
    let planes: [Option<&exr::prelude::FlatSamples>; 4] = std::array::from_fn(|slot| {
        let name = wanted[slot].as_ref()?;
        image
            .layer_data
            .iter()
            .filter(|part| {
                part.size == layer.size
                    && part.attributes.layer_position == layer.attributes.layer_position
            })
            .flat_map(|part| &part.channel_data.list)
            .find(|c| c.name.to_string() == *name)
            .map(|c| &c.sample_data)
    });

    let interleaved = checked_usize(checked_raster_bytes(
        window.width as u64,
        window.height as u64,
        4,
        4,
    )?)?;
    let mut rgba = budget.vec_with_capacity::<u8>(interleaved)?;
    let inside = |at: usize, start: i64, size: usize| {
        usize::try_from(at as i64 - start)
            .ok()
            .filter(|v| *v < size)
    };
    for y in 0..window.height {
        let row = inside(y, window.top, layer.size.height());
        for x in 0..window.width {
            let at = row.zip(inside(x, window.left, layer.size.width()));
            for (slot, plane) in planes.iter().enumerate() {
                let v = match (plane, at) {
                    (Some(samples), Some((y, x))) => sample_at(samples, y * layer.size.width() + x),
                    (None, _) if slot == 3 => 1.0,
                    _ => 0.0,
                };
                rgba.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    Ok(DecodedFrame {
        width: u32::try_from(window.width).unwrap_or(0),
        height: u32::try_from(window.height).unwrap_or(0),
        rgba,
        format: PixelFormat::LinearF32,
    })
}

// ---------------------------------------------------------------------------
// Render passes
// ---------------------------------------------------------------------------
//
// A render keeps each pass under a name: `ViewLayer.Depth.Z` in one part, or a
// part called `Depth` holding `Z`. A pass is everything before the last dot,
// in whichever part it sits. ffmpeg can't open most of these files at all, and
// shows a lone channel as black, so they are read here.

const PLAIN: &str = "RGBA";

/// One pass: the part it is in, and its channels by their place in that
/// part's list, each with the last piece of its name.
struct Pass {
    name: String,
    part: usize,
    channels: Vec<(usize, String)>,
}

fn header_of(path: &Path) -> Result<exr::meta::MetaData, MediaError> {
    exr::meta::MetaData::read_from_file(path, false)
        .map_err(|e| MediaError::Ffmpeg(format!("could not read the EXR header: {e}")))
}

fn passes_in(meta: &exr::meta::MetaData) -> Vec<Pass> {
    let mut out: Vec<Pass> = Vec::new();
    for (part, header) in meta.headers.iter().enumerate() {
        let layer = header
            .own_attributes
            .layer_name
            .as_ref()
            .map(|t| t.to_string());
        for (place, channel) in header.channels.list.iter().enumerate() {
            let own = channel.name.to_string();
            let full = match &layer {
                Some(layer) if !own.starts_with(&format!("{layer}.")) => format!("{layer}.{own}"),
                _ => own,
            };
            let (name, last) = match full.rsplit_once('.') {
                Some((name, last)) => (name.to_string(), last.to_string()),
                None if matches!(full.as_str(), "R" | "G" | "B" | "A") => (PLAIN.to_string(), full),
                None => (full.clone(), full),
            };
            // Cryptomatte ids are numbers, not a picture.
            let last_piece = name.rsplit('.').next().unwrap_or_default();
            if last_piece.to_ascii_lowercase().starts_with("crypto") {
                continue;
            }
            match out.iter_mut().find(|p| p.name == name && p.part == part) {
                Some(pass) => pass.channels.push((place, last)),
                None => out.push(Pass {
                    name,
                    part,
                    channels: vec![(place, last)],
                }),
            }
        }
    }
    out
}

/// The pass called `wanted`, or the beauty pass when it is `None` or the file
/// has no such pass any more: the plain RGBA, else one called Combined,
/// beauty or RGBA, else the first.
fn pick<'a>(passes: &'a [Pass], wanted: Option<&str>) -> Option<&'a Pass> {
    let named = |n: &str| passes.iter().find(|p| p.name == n);
    let beauty = || {
        passes.iter().find(|p| {
            let last = p.name.rsplit('.').next().unwrap_or_default();
            ["combined", "beauty", "rgba"].contains(&last.to_ascii_lowercase().as_str())
        })
    };
    wanted
        .and_then(named)
        .or_else(|| named(PLAIN))
        .or_else(beauty)
        .or(passes.first())
}

/// Whether this source's picture is read here rather than by ffmpeg: an EXR
/// whose picture isn't just a plain RGBA, so one with several passes, a
/// lone channel or layer names ffmpeg can't place, or one packed with PIZ,
/// which ffmpeg can't always unpack.
#[must_use]
pub fn reads_pass(src: &crate::sequence::MediaSource) -> bool {
    let path = src.on_disk();
    if !is_exr(path) {
        return false;
    }
    let Ok(meta) = header_of(path) else {
        return false;
    };
    let passes = passes_in(&meta);
    let piz = |h: &exr::meta::header::Header| h.compression == exr::compression::Compression::PIZ;
    !passes.is_empty()
        && (src.render_pass.is_some()
            || !(passes.len() == 1 && passes[0].name == PLAIN)
            || meta.headers.iter().any(piz))
}

/// Every render pass in an EXR, in the file's order, and the one Auto reads.
/// Cryptomatte ids are left out.
pub fn passes(path: &Path) -> Result<(Vec<String>, Option<String>), MediaError> {
    let meta = header_of(path)?;
    let passes = passes_in(&meta);
    let auto = pick(&passes, None).map(|p| p.name.clone());
    let mut names: Vec<String> = Vec::new();
    for pass in passes {
        if !names.contains(&pass.name) {
            names.push(pass.name);
        }
    }
    Ok((names, auto))
}

/// The size of the pass a source reads, for the probe: ffmpeg says nought for
/// the files it can't open.
#[must_use]
pub fn pass_size(src: &crate::sequence::MediaSource) -> Option<(u32, u32)> {
    let meta = header_of(src.on_disk()).ok()?;
    let passes = passes_in(&meta);
    let pass = pick(&passes, src.render_pass.as_deref())?;
    let header = meta.headers.get(pass.part)?;
    let window = Window::of(
        &header.shared_attributes,
        &header.own_attributes,
        header.layer_size,
    )
    .ok()?;
    Some((
        u32::try_from(window.width).ok()?,
        u32::try_from(window.height).ok()?,
    ))
}

/// Read one pass into an RGBA frame, scene-linear float, values as the file
/// holds them.
///
/// A pass of one channel, whatever it is called, is shown in grey: the channel
/// in red, green and blue. Otherwise channels land by their last letter (R, X
/// or U in red and so on), and alpha is opaque where the pass has none.
///
/// Only the pass's own part is decompressed, and only the frame is kept, so a
/// render with forty passes costs one part and one frame.
pub fn read_pass(path: &Path, wanted: Option<&str>) -> Result<DecodedFrame, MediaError> {
    use exr::block::reader::ChunksReader;
    let fail = |e: exr::error::Error| MediaError::Ffmpeg(format!("could not read the EXR: {e}"));

    let reader = exr::block::read(
        std::io::BufReader::new(lumit_ingress::files::open(path)?),
        false,
    )
    .map_err(fail)?;
    let passes = passes_in(reader.meta_data());
    let pass = pick(&passes, wanted)
        .ok_or_else(|| MediaError::Ffmpeg("the EXR holds no picture".into()))?;
    let header = reader
        .headers()
        .get(pass.part)
        .ok_or_else(|| MediaError::Ffmpeg("the EXR holds no layers".into()))?;
    let (w, h) = (header.layer_size.width(), header.layer_size.height());
    let ceiling = Ceilings::DEFAULT.dimension;
    if w as u64 > ceiling || h as u64 > ceiling {
        return Err(MediaError::TooLarge(IngressError::Dimension {
            needed: (w as u64).max(h as u64),
            limit: ceiling,
        }));
    }

    let window = Window::of(
        &header.shared_attributes,
        &header.own_attributes,
        header.layer_size,
    )?;
    let (w, h) = (window.width, window.height);

    let mut slots: [Option<usize>; 4] = [None; 4];
    if let [(only, _)] = pass.channels.as_slice() {
        slots = [Some(*only), Some(*only), Some(*only), None];
    } else {
        for (place, last) in &pass.channels {
            let slot = match last.to_ascii_lowercase().as_str() {
                "r" | "x" | "u" => 0,
                "g" | "y" | "v" => 1,
                "b" | "z" | "w" => 2,
                "a" => 3,
                _ => continue,
            };
            slots[slot].get_or_insert(*place);
        }
        if slots[..3].iter().all(Option::is_none) {
            for (slot, (place, _)) in slots.iter_mut().zip(&pass.channels).take(3) {
                *slot = Some(*place);
            }
        }
    }

    let mut budget = Budget::new(Limits::IMAGE);
    let bytes = checked_usize(checked_raster_bytes(w as u64, h as u64, 4, 4)?)?;
    let mut rgba = budget.vec_with_capacity::<u8>(bytes)?;
    rgba.resize(bytes, 0);
    if slots[3].is_none() {
        for px in rgba.chunks_exact_mut(16) {
            px[12..].copy_from_slice(&1.0f32.to_le_bytes());
        }
    }

    use exr::meta::attribute::SampleType;
    let part = pass.part;
    let channels = header.channels.clone();
    let (mut half, mut float, mut uint) = (Vec::new(), Vec::new(), Vec::new());
    reader
        .filter_chunks(false, |_, tile, block| {
            block.layer == part && tile.level_index == exr::math::Vec2(0, 0)
        })
        .map_err(fail)?
        .decompress_parallel(false, |_, block| {
            for line in block.lines(&channels) {
                let at = line.location;
                if !slots.contains(&Some(at.channel)) {
                    continue;
                }
                let n = at.sample_count;
                match channels.list.get(at.channel).map(|c| c.sample_type) {
                    Some(SampleType::F16) => {
                        half.resize(n, exr::prelude::f16::ZERO);
                        line.read_samples_into_slice(&mut half)?;
                        float.clear();
                        float.extend(half.iter().map(|v| v.to_f32()));
                    }
                    Some(SampleType::F32) => {
                        float.resize(n, 0.0);
                        line.read_samples_into_slice(&mut float)?;
                    }
                    Some(SampleType::U32) => {
                        uint.resize(n, 0u32);
                        line.read_samples_into_slice(&mut uint)?;
                        float.clear();
                        float.extend(uint.iter().map(|v| *v as f32));
                    }
                    None => continue,
                }
                let left = window.left + at.position.0 as i64;
                let (Ok(y), Ok(x), Ok(cut)) = (
                    usize::try_from(window.top + at.position.1 as i64),
                    usize::try_from(left.max(0)),
                    usize::try_from((-left).max(0)),
                ) else {
                    continue;
                };
                let shown = n.saturating_sub(cut).min(w.saturating_sub(x));
                let from = (y * w + x) * 16;
                let Some(row) = rgba.get_mut(from..from + shown * 16) else {
                    continue;
                };
                for (slot, _) in slots
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| **c == Some(at.channel))
                {
                    for (px, v) in row.chunks_exact_mut(16).zip(float.iter().skip(cut)) {
                        let v = crate::decode::depth::finite(*v);
                        px[slot * 4..slot * 4 + 4].copy_from_slice(&v.to_le_bytes());
                    }
                }
            }
            Ok(())
        })
        .map_err(fail)?;

    Ok(DecodedFrame {
        width: u32::try_from(w).unwrap_or(0),
        height: u32::try_from(h).unwrap_or(0),
        rgba,
        format: PixelFormat::LinearF32,
    })
}

/// The file frame `n` of this source is, when that file is an OpenEXR — a run
/// of stills resolves to its own numbered file, a plain source to itself.
///
/// `None` for anything that is not an EXR, which is how the caller decides
/// between this reader and the ordinary ffmpeg decode.
#[must_use]
pub fn file_for(source: &crate::sequence::MediaSource, frame: usize) -> Option<std::path::PathBuf> {
    let path = match source.run() {
        Some((run, _)) => run.file_at(frame),
        None => source.path.clone(),
    };
    is_exr(&path).then_some(path)
}

/// Box-average a float RGBA frame down to `target_width`, keeping its aspect.
///
/// The same reason the ordinary decode scales: a preview at a third of the size
/// has no use for a 4K texture, and the upload and the video memory are what it
/// costs. Averaging rather than dropping samples, so a fine pattern reads as
/// grey instead of as moiré — and so a depth pass reads as the distance across
/// the pixel rather than as whichever corner was sampled.
///
/// A target at or above the frame's own width hands the frame back untouched.
#[must_use]
pub fn downsample(frame: DecodedFrame, target_width: Option<u32>) -> DecodedFrame {
    let Some(dst_w) = target_width.filter(|w| *w < frame.width && *w >= 1) else {
        return frame;
    };
    let (sw, sh) = (frame.width as usize, frame.height as usize);
    let dw = dst_w as usize;
    let dh = ((sh * dw) / sw.max(1)).max(1);
    let mut out = Vec::with_capacity(dw * dh * 16);
    for y in 0..dh {
        let (y0, y1) = ((y * sh) / dh, (((y + 1) * sh) / dh).max((y * sh) / dh + 1));
        for x in 0..dw {
            let (x0, x1) = ((x * sw) / dw, (((x + 1) * sw) / dw).max((x * sw) / dw + 1));
            let count = ((y1 - y0) * (x1 - x0)) as f32;
            let mut sum = [0.0f32; 4];
            for sy in y0..y1.min(sh) {
                for sx in x0..x1.min(sw) {
                    let base = (sy * sw + sx) * 16;
                    for (c, slot) in sum.iter_mut().enumerate() {
                        let at = base + c * 4;
                        *slot += frame
                            .rgba
                            .get(at..at + 4)
                            .and_then(|b| <[u8; 4]>::try_from(b).ok())
                            .map_or(0.0, f32::from_le_bytes);
                    }
                }
            }
            for v in sum {
                out.extend_from_slice(&(v / count.max(1.0)).to_le_bytes());
            }
        }
    }
    DecodedFrame {
        width: dw as u32,
        height: dh as u32,
        rgba: out,
        format: PixelFormat::LinearF32,
    }
}

/// One sample as a float, whichever of the three ways EXR stored it.
///
/// EXR channels are half, float or unsigned int, and a file mixes them freely —
/// colour in half, `Z` in float, an object id in uint. The compositor works in
/// float, so all three arrive as one, and a uint id keeps its exact value up to
/// the point floats stop counting integers, which is well past any id a
/// renderer writes.
fn sample_at(samples: &exr::prelude::FlatSamples, i: usize) -> f32 {
    crate::decode::depth::finite(match samples {
        exr::prelude::FlatSamples::F16(v) => v.get(i).map_or(0.0, |s| s.to_f32()),
        exr::prelude::FlatSamples::F32(v) => v.get(i).copied().unwrap_or(0.0),
        exr::prelude::FlatSamples::U32(v) => v.get(i).map_or(0.0, |s| *s as f32),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn every_channel_of_a_render_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let file = crate::index::tests_support::multichannel_exr(dir.path());
        let mut found = channels(&file).unwrap();
        found.sort();
        assert_eq!(found, ["A", "B", "G", "N.X", "R", "Z"]);
    }

    /// The other thing ffmpeg cannot do: hand back a channel that is not part
    /// of the picture. A depth pass routed into red arrives at its own values,
    /// which run to 1600 here — past what a half float counts in whole numbers,
    /// which is the whole reason the carrier is a full float.
    #[test]
    fn a_named_depth_channel_arrives_at_its_own_values() {
        let dir = tempfile::tempdir().unwrap();
        let file = crate::index::tests_support::multichannel_exr(dir.path());
        let frame =
            read_channels(&file, &[Some("Z".into()), None, None, Some("A".into())]).unwrap();

        assert_eq!(frame.format, PixelFormat::LinearF32);
        assert_eq!((frame.width, frame.height), (4, 4));
        for i in [0usize, 7, 15] {
            let want = crate::index::tests_support::multichannel_depth_at(i);
            let got =
                f32::from_le_bytes(<[u8; 4]>::try_from(&frame.rgba[i * 16..i * 16 + 4]).unwrap());
            assert_eq!(got, want, "pixel {i} read as {got}, wanted {want}");
        }
    }

    #[test]
    fn a_plate_and_its_depth_can_come_from_separate_parts() {
        use exr::prelude::*;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("plate.exr");
        let part = |name: &str, channel: &str, value| {
            let data = AnyChannel::new(channel, FlatSamples::F32(vec![value; 4]));
            Layer::new(
                (2, 2),
                LayerAttributes::named(name),
                Encoding::FAST_LOSSLESS,
                AnyChannels::sort(vec![data].into_iter().collect()),
            )
        };
        let parts = vec![part("Picture", "R", 0.25), part("Depth", "Depth.Z", 12.5)];
        Image::from_layers(ImageAttributes::with_size((2, 2)), parts)
            .write()
            .to_file(&file)
            .unwrap();
        let frame = read_channels(
            &file,
            &[Some("Depth.Z".into()), Some("R".into()), None, None],
        )
        .unwrap();
        let pixel = [12.5_f32, 0.25, 0.0, 1.0].map(f32::to_le_bytes).concat();
        assert_eq!(frame.rgba, pixel.repeat(4));
    }

    #[test]
    fn a_cropped_or_overscanned_render_sits_where_ffmpeg_puts_it() {
        use exr::prelude::*;

        let dir = tempfile::tempdir().unwrap();
        for (place, size, frame) in [
            (Vec2(4, 3), (3, 2), (8, 6)),
            (Vec2(-2, -1), (8, 6), (4, 3)),
            (Vec2(-1, 2), (3, 9), (6, 5)),
            (Vec2(0, 0), (4, 3), (4, 3)),
        ] {
            let file = dir.path().join("render.exr");
            let samples: Vec<f32> = (0..size.0 * size.1).map(|i| i as f32 + 1.0).collect();
            let of = |name: &str| AnyChannel::new(name, FlatSamples::F32(samples.clone()));
            let part = Layer::new(
                size,
                LayerAttributes::default().with_position(place),
                Encoding::FAST_LOSSLESS,
                AnyChannels::sort(["A", "B", "G", "R"].map(of).into_iter().collect()),
            );
            Image::new(ImageAttributes::with_size(frame), part)
                .write()
                .to_file(&file)
                .unwrap();

            let src = crate::sequence::MediaSource::file(&file);
            assert!(!reads_pass(&src));
            let index = crate::index::build_frame_index(&src).unwrap();
            let mut decoder = crate::decode::VideoDecoder::open(&src, index).unwrap();
            let theirs = decoder.frame_rgba(0, None).unwrap();
            let shown = ["R", "G", "B", "A"].map(|c| Some(c.to_string()));
            for ours in [
                read_pass(&file, None).unwrap(),
                read_channels(&file, &shown).unwrap(),
            ] {
                assert_eq!((ours.width, ours.height), (theirs.width, theirs.height));
                assert!(ours.rgba == theirs.rgba, "{place:?} {size:?} in {frame:?}");
            }
            let named = Some((frame.0 as u32, frame.1 as u32));
            assert_eq!(pass_size(&src), named);
        }
    }

    #[test]
    fn a_lone_depth_channel_opens_as_grey() {
        use exr::prelude::*;

        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("depth.exr");
        let z: Vec<f32> = (0..16).map(|i| i as f32 * 0.5).collect();
        let channel = AnyChannel::new("Z", FlatSamples::F32(z.clone()));
        let layer = Layer::new(
            (4, 4),
            LayerAttributes::default(),
            Encoding::FAST_LOSSLESS,
            AnyChannels::sort(vec![channel].into_iter().collect()),
        );
        Image::from_layer(layer).write().to_file(&out).unwrap();

        let src = crate::sequence::MediaSource::file(&out);
        let video = crate::probe::probe(&src).unwrap().video.unwrap();
        assert_eq!((video.width, video.height), (4, 4));
        let frame = crate::read_own(&src, 0, None).unwrap().unwrap();
        assert_eq!(frame.format, PixelFormat::LinearF32);
        for (i, want) in z.iter().enumerate() {
            let px: Vec<f32> = frame.rgba[i * 16..i * 16 + 16]
                .chunks(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            assert_eq!(px, [*want, *want, *want, 1.0], "pixel {i}");
        }
    }

    #[test]
    fn a_value_that_is_no_number_reads_as_nothing_however_it_is_read() {
        use exr::prelude::*;

        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, channels: &[&str]| {
            let file = dir.path().join(name);
            let values = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e9];
            let channel = |name: &&str| AnyChannel::new(*name, FlatSamples::F32(values.clone()));
            let layer = Layer::new(
                (4, 1),
                LayerAttributes::default(),
                Encoding::FAST_LOSSLESS,
                AnyChannels::sort(channels.iter().map(channel).collect()),
            );
            Image::from_layer(layer).write().to_file(&file).unwrap();
            crate::sequence::MediaSource::file(&file)
        };
        let reds = |frame: DecodedFrame| {
            let red = |px: &[u8]| f32::from_le_bytes(px[..4].try_into().unwrap());
            frame.rgba.chunks(16).map(red).collect::<Vec<_>>()
        };
        let shown = [0.0, 65504.0, -65504.0, 1e9];

        let plate = write("plate.exr", &["B", "G", "R"]);
        let index = crate::index::build_frame_index(&plate).unwrap();
        let mut decoder = crate::decode::VideoDecoder::open(&plate, index).unwrap();
        assert_eq!(reds(decoder.frame_rgba(0, None).unwrap()), shown);
        let named = [Some("R".into()), None, None, None];
        assert_eq!(reds(read_channels(&plate.path, &named).unwrap()), shown);
        let depth = write("depth.exr", &["Z"]);
        assert_eq!(
            reds(crate::read_own(&depth, 0, None).unwrap().unwrap()),
            shown
        );
    }

    /// The header is the whole attack surface: it is a few hundred bytes that
    /// say how many gigabytes to allocate, and it is read before any of them
    /// are. A file whose parts add up past the ceiling is refused there, with
    /// no pixels read.
    #[test]
    fn every_part_of_a_file_counts_towards_the_ceilings() {
        use exr::prelude::*;

        // The shape that matters: many parts, each ordinary. A reader that
        // measured only the first part would see a 4×4 picture and allocate the
        // whole file. Written small and checked against ceilings lowered to
        // match, because a fixture that actually reached four gigabytes would
        // be a test that needs four gigabytes.
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("many.exr");
        let px = 16usize;
        let layer = |name: &str| {
            Layer::new(
                (4, 4),
                LayerAttributes::named(name),
                Encoding::FAST_LOSSLESS,
                AnyChannels::sort(
                    ["R", "G", "B", "A"]
                        .into_iter()
                        .map(|c| AnyChannel::new(c, FlatSamples::F32(vec![0.5; px])))
                        .collect::<Vec<_>>()
                        .into_iter()
                        .collect(),
                ),
            )
        };
        let layers: Vec<_> = (0..8).map(|i| layer(&format!("part{i}"))).collect();
        Image::from_layers(ImageAttributes::with_size((4, 4)), layers)
            .write()
            .to_file(&out)
            .unwrap();

        assert_eq!(weigh_header(&out).unwrap(), 2_048);

        let tight = weigh_header_within(
            &out,
            Ceilings {
                decoded_bytes: 1_024,
                ..Ceilings::DEFAULT
            },
        );
        assert!(
            matches!(
                tight,
                Err(MediaError::TooLarge(IngressError::Bytes {
                    limit: 1_024,
                    ..
                }))
            ),
            "a file past the byte ceiling must be refused: {tight:?}"
        );

        let tight = weigh_header_within(
            &out,
            Ceilings {
                channels: 16,
                ..Ceilings::DEFAULT
            },
        );
        assert!(
            matches!(
                tight,
                Err(MediaError::TooLarge(IngressError::Items { limit: 16, .. }))
            ),
            "channels must be counted across parts: {tight:?}"
        );

        // And a dimension no picture has is refused before anything is
        // multiplied by it — as a *dimension*, so the sentence the user sees
        // is about pixels on a side and not about bytes of memory.
        let tight = weigh_header_within(
            &out,
            Ceilings {
                dimension: 3,
                ..Ceilings::DEFAULT
            },
        );
        assert!(
            matches!(
                tight,
                Err(MediaError::TooLarge(IngressError::Dimension {
                    needed: 4,
                    limit: 3
                }))
            ),
            "an oversized picture must be refused: {tight:?}"
        );

        let listed = channels(&out).unwrap();
        assert_eq!(listed.len(), 4, "the names repeat across parts: {listed:?}");
    }
}
