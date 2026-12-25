//! Reading a Photoshop document one layer at a time.
//!
//! # In plain terms
//!
//! A `.psd` holds two things: the flattened picture, and the stack of layers
//! it was flattened from. ffmpeg reads the first and has no way to reach the
//! second. This module reads the second. [`open`] lists the layers with their
//! names, opacity, blend mode and groups, and [`read_layer`] hands back one
//! layer's pixels as an ordinary RGBA frame the size of the document, so a
//! layer sits where it sat in Photoshop with no transform at all.
//!
//! A layer mask is baked into the alpha, and a clipping mask is too unless a
//! matte in the comp does its work. A vector mask is too when the file holds
//! a drawn copy of it, as Photoshop's own do, and is handed over as an outline
//! when it does not. A solid colour fill layer has no pixels in the file, so
//! its picture is made here from its colour.
//!
//! Read: 8 and 16 bit, RGB and greyscale, every compression Photoshop writes.
//! An 8 bit layer comes back as sRGB bytes and a 16 bit one as linear floats.
//! Refused, with an error that says so: PSB, 32 bit, CMYK, Lab and indexed.
//!
//! Every number in the file is checked against the file's own length and
//! against a [`Budget`] before anything is allocated from it.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use lumit_ingress::{checked_raster_bytes, checked_usize, Budget, Limits};

use crate::decode::{DecodedFrame, PixelFormat};
use crate::MediaError;
use outline::{vector_outline, Mask, VectorMask};
mod ids;
pub mod outline;
mod pixels;
pub mod room;
use pixels::layer_rgba;

/// What one read may spend. A picture's worth of bytes, and room for more
/// records than an image has, since a heavy document runs to thousands of
/// layers of four or five channels each.
const LIMITS: Limits = Limits {
    items: 1 << 17,
    ..Limits::IMAGE
};

/// Photoshop's own ceiling for a `.psd`, in pixels a side.
const MAX_SIDE: u32 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Layer,
    /// A group's header. It carries the group's name, and it sits above the
    /// group's members.
    Group,
    /// The marker below a group's last member.
    GroupEnd,
}

#[derive(Debug, Clone, Copy, Default)]
struct Rect {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
}

impl Rect {
    fn width(self) -> u64 {
        u64::try_from(i64::from(self.right) - i64::from(self.left)).unwrap_or(0)
    }

    fn height(self) -> u64 {
        u64::try_from(i64::from(self.bottom) - i64::from(self.top)).unwrap_or(0)
    }

    fn is_empty(self) -> bool {
        self.width() == 0 || self.height() == 0
    }
}

#[derive(Debug, Clone, Copy)]
struct Channel {
    id: i16,
    /// Where this channel's data starts in the file, compression word first.
    offset: u64,
    len: u64,
}

/// One value out of a Photoshop descriptor. A switch is a number, 0 or 1.
#[derive(Debug, Clone, PartialEq)]
enum Note {
    Number(f64),
    Code(String),
}

#[derive(Debug, Clone)]
pub struct PsdLayer {
    pub name: String,
    /// 0 to 255.
    pub opacity: u8,
    /// Photoshop's Fill, 0 to 255: an opacity for the layer's own picture
    /// that leaves its layer styles alone. 255 when the file does not say.
    pub fill_opacity: u8,
    pub visible: bool,
    /// Photoshop's four-letter blend key, such as `norm` or `mul `. A group
    /// with no blend of its own says `pass`.
    pub blend: [u8; 4],
    /// Clipped to the layer below it.
    pub clipped: bool,
    pub section: Section,
    rect: Rect,
    channels: Vec<Channel>,
    mask: Option<Mask>,
    vector_mask: bool,
    outline: Option<VectorMask>,
    adjustment: bool,
    /// What the record's fill, layer style and adjustment blocks hold, by
    /// path.
    notes: Vec<(String, Note)>,
}

impl PsdLayer {
    /// Whether there is a picture here to read. An adjustment layer, a
    /// gradient or pattern fill and an empty layer all answer no.
    #[must_use]
    pub fn has_pixels(&self) -> bool {
        self.section == Section::Layer && (!self.rect.is_empty() || self.fill().is_some())
    }

    /// The colour of a solid colour fill layer, as sRGB from 0 to 255.
    ///
    /// `None` for a shape, which is a fill with pixels of its own in the file.
    #[must_use]
    pub fn fill(&self) -> Option<[f64; 3]> {
        if !self.rect.is_empty() || self.vector_mask {
            return None;
        }
        Some([
            self.number("SoCo/Clr /Rd  ")?,
            self.number("SoCo/Clr /Grn ")?,
            self.number("SoCo/Clr /Bl  ")?,
        ])
    }

    #[must_use]
    pub fn has_mask(&self) -> bool {
        self.mask
            .is_some_and(|m| !m.disabled && (m.default != 255 || !m.rect.is_empty()))
    }

    /// The layer's vector mask, when it is switched on and [`read_layer`] has
    /// not already baked it in. Photoshop writes a drawn copy of a vector mask
    /// as the layer mask, and a layer that has one is read with it applied.
    #[must_use]
    pub fn vector_mask(&self) -> Option<&VectorMask> {
        let outline = self.outline.as_ref();
        outline.filter(|_| !self.mask.is_some_and(|m| m.rendered && !m.disabled))
    }

    /// A number or a switch from the record's fill or layer styles, by
    /// Photoshop's own keys: `lfx2/DrSh/Opct` is the drop shadow's opacity.
    ///
    /// An adjustment layer's block is kept as its first 16 bit numbers by
    /// place, so `post/0` is Posterize's levels, and the block's own key
    /// answers when the block is there at all. Exposure keeps its stops, offset
    /// and gamma as `expA/0` to `expA/2`, and Curves count from after their first byte.
    #[must_use]
    pub fn number(&self, path: &str) -> Option<f64> {
        match self.note(path)? {
            Note::Number(n) => Some(*n),
            Note::Code(_) => None,
        }
    }

    /// The same for a choice, which Photoshop stores as a code such as `Mltp`.
    #[must_use]
    pub fn code(&self, path: &str) -> Option<&str> {
        match self.note(path)? {
            Note::Code(code) => Some(code),
            Note::Number(_) => None,
        }
    }

    fn note(&self, path: &str) -> Option<&Note> {
        let (_, note) = self.notes.iter().find(|(at, _)| at == path)?;
        Some(note)
    }
}

#[derive(Debug, Clone)]
pub struct PsdDocument {
    pub width: u32,
    pub height: u32,
    /// In the file's order, which is bottom to top. A layer's place in this
    /// list is the index [`read_layer`] takes.
    pub layers: Vec<PsdLayer>,
    /// The angle of the light that layer styles share, in degrees, when the
    /// file says what it is.
    pub global_angle: Option<f64>,
    depth: u16,
    grey: bool,
}

impl PsdDocument {
    fn sample(&self) -> usize {
        if self.depth == 16 {
            2
        } else {
            1
        }
    }
}

fn bad(what: &'static str) -> MediaError {
    MediaError::Psd(what)
}

#[must_use]
pub fn is_psd(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("psd"))
}

/// The document's size and layer list. No pixels are read.
pub fn open(path: &Path) -> Result<PsdDocument, MediaError> {
    let mut r = Reader::new(BufReader::new(lumit_ingress::files::open(path)?))?;
    parse(&mut r, &mut Budget::new(LIMITS))
}

/// One layer's pixels on a transparent frame the size of the document. `at` is a
/// place in [`PsdDocument::layers`], an id, and true when a matte does its clipping mask.
/// A record with no picture reads as an empty frame, and an adjustment as where it acts.
pub fn read_layer(
    path: &Path,
    at: (u32, Option<u32>, bool),
    target_width: Option<u32>,
) -> Result<DecodedFrame, MediaError> {
    let mut r = Reader::new(BufReader::new(lumit_ingress::files::open(path)?))?;
    read_layer_from(&mut r, at, target_width)
}

fn read_layer_from<R: Read + Seek>(
    r: &mut Reader<R>,
    (place, id, matted): (u32, Option<u32>, bool),
    target_width: Option<u32>,
) -> Result<DecodedFrame, MediaError> {
    let mut budget = Budget::new(LIMITS);
    let doc = parse(r, &mut budget)?;
    let index = doc.place_of((place, id));
    let bakes_clip = !matted && doc.layers.get(index).is_some_and(PsdLayer::bakes_clip);
    let base = bakes_clip.then(|| clip_base(&doc, index)).flatten();
    let _room = room::Room::for_read(&doc, index, base)?;
    let mut rgba = layer_rgba(&doc, r, &mut budget, index)?;

    let sample = doc.sample();
    if let Some(base) = base {
        let base = layer_rgba(&doc, r, &mut budget, base)?;
        let pairs = rgba
            .chunks_exact_mut(4 * sample)
            .zip(base.chunks_exact(4 * sample));
        for (px, base_px) in pairs {
            fade(&mut px[3 * sample..], &base_px[3 * sample..]);
        }
    }
    let (rgba, format) = if sample == 2 {
        (linear_f32(&rgba, &mut budget)?, PixelFormat::LinearF32)
    } else {
        (rgba, PixelFormat::Srgb8)
    };
    Ok(downsample(
        DecodedFrame {
            width: doc.width,
            height: doc.height,
            rgba,
            format,
        },
        target_width,
    ))
}

/// A 16 bit frame as the linear floats the compositor works in. A document's
/// colour is sRGB encoded and its alpha is not.
fn linear_f32(deep: &[u8], budget: &mut Budget) -> Result<Vec<u8>, MediaError> {
    // The decode is a power for each sample, so it is worked out once for
    // each value a sample can take.
    let decode: Vec<f32> = (0..=u16::MAX)
        .map(|v| {
            let encoded = f32::from(v) / 65535.0;
            if encoded <= 0.040_45 {
                encoded / 12.92
            } else {
                ((encoded + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect();
    let mut out = budget.vec_with_capacity::<u8>(deep.len() * 2)?;
    for (i, pair) in deep.chunks_exact(2).enumerate() {
        let v = u16::from_be_bytes([pair[0], pair[1]]);
        let value = match decode.get(usize::from(v)) {
            Some(linear) if i % 4 != 3 => *linear,
            _ => f32::from(v) / 65535.0,
        };
        out.extend_from_slice(&value.to_le_bytes());
    }
    Ok(out)
}

/// Box-average a frame down to `target_width`, keeping its aspect.
///
/// Colour is weighted by alpha, since a layer is mostly empty and an empty
/// pixel's colour would otherwise darken every edge.
#[must_use]
pub fn downsample(frame: DecodedFrame, target_width: Option<u32>) -> DecodedFrame {
    let Some(dst_w) = target_width.filter(|w| *w < frame.width && *w >= 1) else {
        return frame;
    };
    let float = frame.format == PixelFormat::LinearF32;
    let size = frame.format.bytes_per_px();
    let read = |px: &[u8], c: usize| {
        if float {
            let bytes = px.get(c * 4..c * 4 + 4).and_then(|b| b.try_into().ok());
            bytes.map_or(0.0, |b| f64::from(f32::from_le_bytes(b)))
        } else {
            px.get(c).map_or(0.0, |v| f64::from(*v))
        }
    };
    let (sw, sh) = (frame.width as usize, frame.height as usize);
    let dw = dst_w as usize;
    let dh = ((sh * dw) / sw.max(1)).max(1);
    let mut out = Vec::with_capacity(dw * dh * size);
    for y in 0..dh {
        let (y0, y1) = ((y * sh) / dh, (((y + 1) * sh) / dh).max((y * sh) / dh + 1));
        for x in 0..dw {
            let (x0, x1) = ((x * sw) / dw, (((x + 1) * sw) / dw).max((x * sw) / dw + 1));
            let mut colour = [0f64; 3];
            let (mut alpha, mut count) = (0f64, 0f64);
            for sy in y0..y1.min(sh) {
                for sx in x0..x1.min(sw) {
                    let at = (sy * sw + sx) * size;
                    let Some(px) = frame.rgba.get(at..at + size) else {
                        continue;
                    };
                    let a = read(px, 3);
                    for (c, sum) in colour.iter_mut().enumerate() {
                        *sum += read(px, c) * a;
                    }
                    alpha += a;
                    count += 1.0;
                }
            }
            let [r, g, b] = colour.map(|sum| if alpha > 0.0 { sum / alpha } else { 0.0 });
            for v in [r, g, b, alpha / count.max(1.0)] {
                if float {
                    out.extend_from_slice(&(v as f32).to_le_bytes());
                } else {
                    out.push(v as u8);
                }
            }
        }
    }
    DecodedFrame {
        width: dst_w,
        height: dh as u32,
        rgba: out,
        format: frame.format,
    }
}

fn mul255(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b) + 127) / 255) as u8
}

fn fade(alpha: &mut [u8], by: &[u8]) {
    match (alpha, by) {
        ([a], [b]) => *a = mul255(*a, *b),
        ([a0, a1], [b0, b1]) => {
            let product = u32::from(u16::from_be_bytes([*a0, *a1]))
                * u32::from(u16::from_be_bytes([*b0, *b1]));
            [*a0, *a1] = (((product + 32767) / 65535) as u16).to_be_bytes();
        }
        _ => {}
    }
}

/// The layer a clipped layer is clipped to: the nearest one below it that is
/// not clipped itself. `None` when a group boundary comes first.
fn clip_base(doc: &PsdDocument, index: usize) -> Option<usize> {
    for i in (0..index).rev() {
        let below = doc.layers.get(i)?;
        if below.section != Section::Layer {
            return None;
        }
        if !below.clipped {
            return Some(i);
        }
    }
    None
}

/// A file, its length, and big-endian reads that refuse to run off the end.
struct Reader<R> {
    inner: R,
    len: u64,
}

impl<R: Read + Seek> Reader<R> {
    fn new(mut inner: R) -> Result<Self, MediaError> {
        let len = inner.seek(SeekFrom::End(0))?;
        inner.seek(SeekFrom::Start(0))?;
        Ok(Self { inner, len })
    }

    fn pos(&mut self) -> Result<u64, MediaError> {
        Ok(self.inner.stream_position()?)
    }

    fn seek(&mut self, to: u64) -> Result<(), MediaError> {
        if to > self.len {
            return Err(bad("the file ends early"));
        }
        self.inner.seek(SeekFrom::Start(to))?;
        Ok(())
    }

    /// Where a block of `len` bytes starting here ends, refused when the file
    /// is not that long.
    fn block(&mut self, len: u64) -> Result<u64, MediaError> {
        let end = self.pos()?.checked_add(len).filter(|end| *end <= self.len);
        end.ok_or_else(|| bad("the file ends early"))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], MediaError> {
        let mut bytes = [0u8; N];
        self.inner.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<u8, MediaError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, MediaError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn i16(&mut self) -> Result<i16, MediaError> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, MediaError> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, MediaError> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    fn rect(&mut self) -> Result<Rect, MediaError> {
        Ok(Rect {
            top: self.i32()?,
            left: self.i32()?,
            bottom: self.i32()?,
            right: self.i32()?,
        })
    }

    fn skip(&mut self, len: u64) -> Result<(), MediaError> {
        let end = self.block(len)?;
        self.seek(end)
    }

    fn bytes(&mut self, n: usize, budget: &mut Budget) -> Result<Vec<u8>, MediaError> {
        self.block(n as u64)?;
        let mut out = budget.vec_with_capacity::<u8>(n)?;
        out.resize(n, 0);
        self.inner.read_exact(&mut out)?;
        Ok(out)
    }
}

fn parse<R: Read + Seek>(
    r: &mut Reader<R>,
    budget: &mut Budget,
) -> Result<PsdDocument, MediaError> {
    r.seek(0)?;
    if &r.array::<4>()? != b"8BPS" {
        return Err(bad("not a PSD file"));
    }
    if r.u16()? != 1 {
        return Err(bad("the large document format (PSB) is not read"));
    }
    r.array::<6>()?;
    let _channels = r.u16()?;
    let height = r.u32()?;
    let width = r.u32()?;
    let depth = r.u16()?;
    let mode = r.u16()?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(bad("the document size is out of range"));
    }
    if depth != 8 && depth != 16 {
        return Err(bad("only 8 and 16 bit documents are read"));
    }
    let grey = match mode {
        1 => true,
        3 => false,
        _ => return Err(bad("only RGB and greyscale documents are read")),
    };

    // Colour mode data: nothing in it is needed.
    let len = r.u32()?;
    r.skip(u64::from(len))?;
    // The image resources hold the light that layer styles can share. A list
    // that will not read costs that angle and nothing else.
    let len = r.u32()?;
    let resources_end = r.block(u64::from(len))?;
    let global_angle = global_angle(r, resources_end).ok().flatten();
    r.seek(resources_end)?;

    let mut layers = Vec::new();
    let section_len = r.u32()?;
    let section_end = r.block(u64::from(section_len))?;
    if section_len >= 4 {
        let info_len = r.u32()?;
        let info_end = r.block(u64::from(info_len))?.min(section_end);
        if info_len > 0 {
            layers = layer_info(r, budget, info_end)?;
        }
        r.seek(info_end)?;

        // A 16 bit document leaves the list above empty and keeps its layers
        // in a tagged block after the global mask.
        if layers.is_empty() && r.pos()? + 4 <= section_end {
            let mask_len = r.u32()?;
            let mut at = r.block(u64::from(mask_len))?;
            while at + 12 <= section_end {
                r.seek(at)?;
                let signature = r.array::<4>()?;
                if &signature != b"8BIM" && &signature != b"8B64" {
                    break;
                }
                let key = r.array::<4>()?;
                let len = u64::from(r.u32()?);
                let end = r.block(len)?.min(section_end);
                if &key == b"Lr16" {
                    layers = layer_info(r, budget, end)?;
                    break;
                }
                // These blocks are padded to four bytes.
                at = end + ((4 - len % 4) % 4);
            }
        }
    }

    Ok(PsdDocument {
        width,
        height,
        layers,
        global_angle,
        depth,
        grey,
    })
}

/// Image resource 1037, the global light angle, from a list ending at `end`.
fn global_angle<R: Read + Seek>(r: &mut Reader<R>, end: u64) -> Result<Option<f64>, MediaError> {
    while r.pos()? + 12 <= end {
        r.array::<4>()?;
        let id = r.u16()?;
        // A name, padded with its length byte to an even count.
        let name = r.u8()?;
        r.skip(u64::from(name | 1))?;
        let len = u64::from(r.u32()?);
        if id == 1037 && len >= 4 {
            return Ok(Some(f64::from(r.i32()?)));
        }
        r.skip(len + (len & 1))?;
    }
    Ok(None)
}

/// The layer records, then where each one's channel data sits. `end` is the
/// end of the block the list lives in.
fn layer_info<R: Read + Seek>(
    r: &mut Reader<R>,
    budget: &mut Budget,
    end: u64,
) -> Result<Vec<PsdLayer>, MediaError> {
    // Negative means the merged picture's first alpha is its transparency,
    // which changes nothing about the layers.
    let count = usize::from(r.i16()?.unsigned_abs());
    budget.take_items(count as u64)?;
    let mut layers = Vec::with_capacity(count);
    for _ in 0..count {
        layers.push(layer_record(r, budget)?);
    }

    // The channel data follows the last record, layer by layer, in the order
    // each record listed its channels.
    let mut at = r.pos()?;
    for layer in &mut layers {
        for channel in &mut layer.channels {
            channel.offset = at;
            at = at
                .checked_add(channel.len)
                .filter(|next| *next <= end)
                .ok_or_else(|| bad("a channel runs past the layer data"))?;
        }
    }
    Ok(layers)
}

fn layer_record<R: Read + Seek>(
    r: &mut Reader<R>,
    budget: &mut Budget,
) -> Result<PsdLayer, MediaError> {
    let rect = r.rect()?;
    let channel_count = usize::from(r.u16()?);
    budget.take_items(channel_count as u64)?;
    let mut channels = Vec::with_capacity(channel_count);
    for _ in 0..channel_count {
        channels.push(Channel {
            id: r.i16()?,
            offset: 0,
            len: u64::from(r.u32()?),
        });
    }
    if &r.array::<4>()? != b"8BIM" {
        return Err(bad("a layer record is malformed"));
    }
    let mut blend = r.array::<4>()?;
    let opacity = r.u8()?;
    let clipped = r.u8()? != 0;
    let flags = r.u8()?;
    r.u8()?;
    let extra_len = r.u32()?;
    let extra_end = r.block(u64::from(extra_len))?;

    let mask_len = r.u32()?;
    let mask_end = r.block(u64::from(mask_len))?;
    let mut mask = if mask_len >= 18 {
        Some(Mask::read(r, mask_end)?)
    } else {
        None
    };
    r.seek(mask_end)?;

    let ranges_len = r.u32()?;
    let ranges_end = r.block(u64::from(ranges_len))?;
    r.seek(ranges_end)?;

    // The short name: a length byte and that many bytes, padded to four. It is
    // in the document's own code page, so the Unicode name below replaces it
    // whenever there is one.
    let name_start = r.pos()?;
    let name_len = r.u8()?;
    let short = r.bytes(usize::from(name_len), budget)?;
    let mut name: String = short.iter().map(|b| char::from(*b)).collect();
    let mut at = name_start + ((u64::from(name_len) + 4) & !3);

    let mut section = Section::Layer;
    let mut vector_mask = false;
    let mut outline = None;
    let mut fill_opacity = 255;
    let mut adjustment = false;
    let mut notes = Vec::new();
    while at + 12 <= extra_end {
        r.seek(at)?;
        let signature = r.array::<4>()?;
        if &signature != b"8BIM" && &signature != b"8B64" {
            break;
        }
        let key = r.array::<4>()?;
        let len = u64::from(r.u32()?);
        let end = r.block(len)?;
        if end > extra_end {
            break;
        }
        let from = notes.len();
        match &key {
            b"luni" if len >= 4 => {
                let units = u64::from(r.u32()?).min((len - 4) / 2);
                let raw = r.bytes(checked_usize(units * 2)?, budget)?;
                let utf16: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                    .collect();
                name = String::from_utf16_lossy(&utf16)
                    .trim_end_matches('\0')
                    .to_owned();
            }
            b"lsct" | b"lsdk" if len >= 4 => {
                section = match r.u32()? {
                    1 | 2 => Section::Group,
                    3 => Section::GroupEnd,
                    _ => Section::Layer,
                };
                // A group's own blend key follows, after a signature.
                if len >= 12 {
                    r.array::<4>()?;
                    blend = r.array()?;
                }
            }
            b"iOpa" if len >= 1 => fill_opacity = r.u8()?,
            b"vmsk" | b"vsms" => {
                vector_mask = true;
                // A mask that will not read is left off, never the document.
                if let Ok((shape, disabled)) = vector_outline(r, end, mask.map(|m| m.vector)) {
                    let knots: usize = shape.paths.iter().map(|path| path.knots.len()).sum();
                    budget.take_bytes((knots * std::mem::size_of::<[(f64, f64); 3]>()) as u64)?;
                    // A drawn copy of a mask that is switched off is off too.
                    let drawn = |m: &&mut Mask| (disabled || shape.is_soft()) && m.rendered;
                    if let Some(mask) = mask.as_mut().filter(drawn) {
                        mask.undraw(channels.iter().any(|c| c.id == -3));
                    }
                    outline = (!disabled).then_some(shape);
                }
            }
            b"SoCo" | b"lfx2" | b"lfxs" | b"lmfx" | b"CgEd" | b"blwh" | b"vibA" => {
                // A block that will not read costs the layer its fill, its
                // styles or its adjustment, never the document.
                let key = if matches!(&key, b"lfxs" | b"lmfx") {
                    *b"lfx2"
                } else {
                    key
                };
                adjustment |= !matches!(&key, b"SoCo" | b"lfx2");
                if describe(r, key, end, &mut notes).is_err() {
                    notes.truncate(from);
                }
            }
            b"nvrt" | b"post" | b"thrs" | b"brit" | b"hue2" | b"levl" | b"expA" | b"curv"
            | b"blnc" | b"phfl" => {
                // An adjustment layer's settings. Each kind lays its own out
                // differently, so what is kept is the block's first numbers.
                adjustment = true;
                let name: String = key.iter().map(|b| char::from(*b)).collect();
                if &key == b"expA" {
                    // A version, then the stops, the offset and the gamma.
                    if len >= 6 {
                        r.u16()?;
                        for i in 0..((len - 2) / 4).min(3) {
                            let n = f64::from(f32::from_be_bytes(r.array()?));
                            notes.push((format!("{name}/{i}"), Note::Number(n)));
                        }
                    }
                } else {
                    // Curves open with a byte that is set when they are drawn
                    // tables and not points. Those are not kept.
                    let words = match &key {
                        b"curv" if len == 0 || r.u8()? != 0 => 0,
                        b"curv" => (len - 1) / 2,
                        _ => len / 2,
                    };
                    for i in 0..words.min(WORDS) {
                        let word = f64::from(r.i16()?);
                        notes.push((format!("{name}/{i}"), Note::Number(word)));
                    }
                }
                notes.push((name, Note::Number(1.0)));
            }
            _ => ids::note(r, &key, len, &mut notes)?,
        }
        // Each is charged for the path it is kept under as well, which is
        // most of what a deep one costs.
        let kept: usize = notes
            .get(from..)
            .unwrap_or_default()
            .iter()
            .map(|(path, _)| path.len() + NOTE_BYTES)
            .sum();
        budget.take_bytes(kept as u64)?;
        // Photoshop writes even lengths here. Other writers pad an odd one.
        at = end + (len & 1);
    }
    r.seek(extra_end)?;

    Ok(PsdLayer {
        name,
        opacity,
        fill_opacity,
        visible: flags & 0x02 == 0,
        blend,
        clipped,
        section,
        rect,
        channels,
        mask,
        vector_mask,
        outline,
        adjustment,
        notes,
    })
}

/// Roughly what one kept descriptor value costs in memory.
const NOTE_BYTES: usize = 128;

/// How many numbers of an adjustment block are kept: room for four curves of
/// nineteen points, which is the longest kind.
const WORDS: u64 = 160;

/// Read the descriptor in a `SoCo` or `lfx2` block ending at `end` into
/// `notes`, each value under its path from the block's key down.
fn describe<R: Read + Seek>(
    r: &mut Reader<R>,
    key: [u8; 4],
    end: u64,
    notes: &mut Vec<(String, Note)>,
) -> Result<(), MediaError> {
    // A version first, and layer styles carry two.
    r.skip(if &key == b"lfx2" { 8 } else { 4 })?;
    // A budget of its own, so a document full of styles cannot use up the
    // records the layer list needs.
    let mut budget = Budget::new(Limits {
        items: 1 << 12,
        depth: 16,
        ..LIMITS
    });
    let path: String = key.iter().map(|b| char::from(*b)).collect();
    descriptor(r, &mut budget, &path, notes)?;
    if r.pos()? > end {
        return Err(bad("a descriptor runs past its block"));
    }
    Ok(())
}

/// A descriptor key or class: a length and that many bytes, or four bytes
/// when the length is zero.
fn ident<R: Read + Seek>(r: &mut Reader<R>, budget: &mut Budget) -> Result<String, MediaError> {
    let len = match r.u32()? {
        0 => 4,
        len @ 1..=64 => len as usize,
        _ => return Err(bad("a descriptor is malformed")),
    };
    Ok(r.bytes(len, budget)?
        .iter()
        .map(|b| char::from(*b))
        .collect())
}

fn descriptor<R: Read + Seek>(
    r: &mut Reader<R>,
    budget: &mut Budget,
    path: &str,
    notes: &mut Vec<(String, Note)>,
) -> Result<(), MediaError> {
    // A name in UTF-16 and a class, neither of which is needed.
    let name = r.u32()?;
    r.skip(u64::from(name) * 2)?;
    ident(r, budget)?;
    for _ in 0..r.u32()? {
        let key = ident(r, budget)?;
        budget.nested(|budget| value(r, budget, &format!("{path}/{key}"), notes))?;
    }
    Ok(())
}

/// One descriptor value. Numbers, switches and codes are kept, objects and
/// lists are walked, text and raw data are stepped over.
fn value<R: Read + Seek>(
    r: &mut Reader<R>,
    budget: &mut Budget,
    path: &str,
    notes: &mut Vec<(String, Note)>,
) -> Result<(), MediaError> {
    let note = match &r.array::<4>()? {
        b"Objc" | b"GlbO" => return descriptor(r, budget, path, notes),
        b"VlLs" => {
            for i in 0..r.u32()? {
                budget.nested(|budget| value(r, budget, &format!("{path}/{i}"), notes))?;
            }
            return Ok(());
        }
        b"doub" => Note::Number(f64::from_be_bytes(r.array()?)),
        b"UntF" => {
            r.array::<4>()?;
            Note::Number(f64::from_be_bytes(r.array()?))
        }
        b"long" => Note::Number(f64::from(r.i32()?)),
        b"bool" => Note::Number(f64::from(r.u8()?)),
        b"enum" => {
            ident(r, budget)?;
            Note::Code(ident(r, budget)?)
        }
        b"TEXT" => {
            let units = r.u32()?;
            return r.skip(u64::from(units) * 2);
        }
        b"tdta" | b"alis" => {
            let len = r.u32()?;
            return r.skip(u64::from(len));
        }
        _ => return Err(bad("a descriptor holds a kind that is not read")),
    };
    notes.push((path.to_owned(), note));
    Ok(())
}

#[cfg(any(test, feature = "test-fixtures"))]
pub mod fixture;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
