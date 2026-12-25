//! Images: the pixels that cross the boundary, and which way up they lie.
//!
//! # In plain terms
//!
//! Lumit keeps its working frames in **half floats** — sixteen bits a channel,
//! four channels, premultiplied, scene-linear. OFX plugins are told this host
//! offers **float RGBA and nothing else** (docs/12 §2.1), because that is what
//! every major plugin accepts and because claiming several depths and lying
//! about one is the classic host bug. So a frame is widened to thirty-two bits
//! on the way in and narrowed on the way out, and this module is the only
//! place either happens. The narrowing is lossless in the direction that
//! matters: every half float is exactly a float, so a plugin that hands the
//! picture back untouched hands back the picture.
//!
//! The other half of the module is the part that surprises people.
//!
//! **Which way up.** OFX counts rows from the bottom: y increases upwards, and
//! the data pointer names the pixel at the bottom-left of the image. Lumit's
//! frames, like most things with a GPU underneath, are stored the other way —
//! row nought is the top. Rather than flip every frame twice, OFX lets the host
//! say so, by giving a **negative row bytes**: the pointer names the row that
//! happens to sit last in memory, and stepping "up" a row steps *backwards*
//! through the block. It is legal, it is common, and a host that assumes row
//! bytes is positive will read one picture and write another upside-down.
//!
//! This module can hand out either layout, and the tests render the same frame
//! through both and demand the same picture back.
//!
//! **Whose memory.** The block behind an image comes from the host's own image
//! arena ([`crate::suites::memory`]), never from a plugin's allocator and never
//! from a plain `Vec` handed across the boundary. The arena knows every block
//! it gave out, frees them when the [`Image`] is dropped at the end of the
//! render, and does not accept them back through `memoryFree` — so a plugin
//! that keeps the pointer after `clipReleaseImage` is reading freed memory it
//! could not have freed itself, and a leak is a number a test can read.

use half::f16;
use half::slice::HalfFloatSliceExt;
use serde::{Deserialize, Serialize};

use crate::status::Status;
use crate::suites::memory::Block;

pub const CHANNELS: usize = 4;

/// A rectangle in pixels, OFX's way round: `y` increases **upwards**, `x2`/`y2`
/// are exclusive.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct RectI {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

impl RectI {
    #[must_use]
    pub const fn sized(width: i32, height: i32) -> Self {
        Self {
            x1: 0,
            y1: 0,
            x2: width,
            y2: height,
        }
    }

    /// Width in pixels, never negative.
    #[must_use]
    pub fn width(self) -> usize {
        usize::try_from(self.x2.saturating_sub(self.x1)).unwrap_or(0)
    }

    /// Height in pixels, never negative.
    #[must_use]
    pub fn height(self) -> usize {
        usize::try_from(self.y2.saturating_sub(self.y1)).unwrap_or(0)
    }

    #[must_use]
    pub const fn as_array(self) -> [i32; 4] {
        [self.x1, self.y1, self.x2, self.y2]
    }
}

/// Which way the rows run through the block — which is the same thing as the
/// **sign of `kOfxImagePropRowBytes`**, and is why the sign exists.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub enum RowOrder {
    /// The first row in memory is the **bottom** row of the picture, which is
    /// OFX's own order, so row bytes is positive and the data pointer is the
    /// start of the block.
    BottomUp,
    /// The first row in memory is the **top** row, which is Lumit's order, so
    /// row bytes is **negative** and the data pointer names the row that sits
    /// last in memory.
    TopDown,
}

/// A frame in Lumit's working format: fp16 RGBA, premultiplied, scene-linear,
/// with row nought at the **top**.
///
/// It is owned and plain — nothing about it crosses the C boundary. The thing
/// that crosses is an [`Image`], built from one of these.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame16 {
    width: usize,
    height: usize,
    pixels: std::sync::Arc<Vec<f16>>,
}

impl Frame16 {
    /// A transparent black frame.
    ///
    /// # Errors
    ///
    /// [`Status::ErrValue`] for a frame with no pixels in it, and
    /// [`Status::ErrMemory`] for one whose size does not fit in a `usize`.
    pub fn black(width: usize, height: usize) -> Result<Self, Status> {
        let count = pixel_count(width, height)?;
        Ok(Self {
            width,
            height,
            pixels: vec![f16::ZERO; count].into(),
        })
    }

    /// A frame from half floats already in RGBA order, row nought at the top.
    ///
    /// # Errors
    ///
    /// [`Status::ErrValue`] if the count does not match the size.
    pub fn from_pixels(width: usize, height: usize, pixels: Vec<f16>) -> Result<Self, Status> {
        if pixels.len() != pixel_count(width, height)? {
            return Err(Status::ErrValue);
        }
        Ok(Self {
            width,
            height,
            pixels: pixels.into(),
        })
    }

    pub fn into_pixels(self) -> Vec<f16> {
        std::sync::Arc::unwrap_or_clone(self.pixels)
    }

    pub fn from_f32(width: usize, height: usize, pixels: &[f32]) -> Result<Self, Status> {
        // The whole plane in one call. `half` narrows eight values an
        // instruction where the CPU has F16C, and rounds to nearest even
        // either way, so the bits are the ones the per-value loop gave. At 8K
        // the loop was 269 ms.
        let mut narrowed = vec![f16::ZERO; pixels.len()];
        narrowed.convert_from_f32_slice(pixels);
        Self::from_pixels(width, height, narrowed)
    }

    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    /// The half floats, row nought at the top, RGBA.
    #[must_use]
    pub fn pixels(&self) -> &[f16] {
        &self.pixels
    }

    /// One pixel, as floats, or transparent black if it is off the frame.
    #[must_use]
    pub fn pixel(&self, x: usize, y: usize) -> [f32; CHANNELS] {
        let mut out = [0.0; CHANNELS];
        let Some(base) = y.checked_mul(self.width).and_then(|row| row.checked_add(x)) else {
            return out;
        };
        let Some(base) = base.checked_mul(CHANNELS) else {
            return out;
        };
        for (channel, slot) in out.iter_mut().enumerate() {
            if let Some(value) = self.pixels.get(base + channel) {
                *slot = value.to_f32();
            }
        }
        out
    }
}

fn pixel_count(width: usize, height: usize) -> Result<usize, Status> {
    if width == 0 || height == 0 {
        return Err(Status::ErrValue);
    }
    width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(CHANNELS))
        .ok_or(Status::ErrMemory)
}

pub struct Image {
    bounds: RectI,
    order: RowOrder,
    /// Bytes from one row to the next, unsigned. The **signed** answer a plugin
    /// is given is [`Image::row_bytes`].
    stride: usize,
    block: Block,
    /// The same picture's address on the graphics card, for the begin, render
    /// and end of a GPU render ([`crate::gpu`]). The plugin is given this as
    /// the data pointer while it is set.
    pub(crate) external: Option<usize>,
    device: Option<usize>,
}

impl Image {
    /// A transparent black image of `bounds`, in the given row order.
    ///
    /// # Errors
    ///
    /// [`Status::ErrValue`] for an empty rectangle, [`Status::ErrMemory`] if
    /// the arena cannot give the block.
    pub fn black(bounds: RectI, order: RowOrder) -> Result<Self, Status> {
        let (width, height) = (bounds.width(), bounds.height());
        if width == 0 || height == 0 {
            return Err(Status::ErrValue);
        }
        let stride = width
            .checked_mul(CHANNELS)
            .and_then(|floats| floats.checked_mul(size_of::<f32>()))
            .ok_or(Status::ErrMemory)?;
        let bytes = stride.checked_mul(height).ok_or(Status::ErrMemory)?;
        Ok(Self {
            bounds,
            order,
            stride,
            block: Block::zeroed(bytes)?,
            external: None,
            device: None,
        })
    }

    /// An image carrying `frame`, widened to fp32 and laid out `order`'s way
    /// round. The frame's row nought is the top, and comes out as the image's
    /// top row whichever layout is asked for — that is the whole point of the
    /// row-order choice being the host's to make.
    ///
    /// # Errors
    ///
    /// As [`Image::black`].
    pub fn from_frame(frame: &Frame16, order: RowOrder) -> Result<Self, Status> {
        let bounds = RectI::sized(
            i32::try_from(frame.width()).map_err(|_| Status::ErrValue)?,
            i32::try_from(frame.height()).map_err(|_| Status::ErrValue)?,
        );
        let mut image = Self::black(bounds, order)?;
        for y in 0..frame.height() {
            // Frame row nought is the top; the top of an OFX image is `y2 - 1`.
            let ofx_y = frame.height() - 1 - y;
            let source_start = y * frame.width() * CHANNELS;
            let row = image.row_mut(ofx_y).ok_or(Status::ErrFatal)?;
            // A row at a time, the same widening eight values an instruction.
            // A frame always holds exactly its own pixels, so a short row is a
            // broken invariant rather than an edge to pad.
            frame
                .pixels()
                .get(source_start..source_start + row.len())
                .ok_or(Status::ErrFatal)?
                .convert_to_f32_slice(row);
        }
        Ok(image)
    }

    pub(crate) fn multiply_by_alpha(&mut self) {
        for pixel in self.floats_mut().chunks_exact_mut(CHANNELS) {
            if let [r, g, b, a] = pixel {
                *r *= *a;
                *g *= *a;
                *b *= *a;
            }
        }
    }

    /// The picture, narrowed back to Lumit's working format with row nought at
    /// the top.
    ///
    /// # Errors
    ///
    /// [`Status::ErrValue`] if the image is empty.
    pub fn to_frame(&self) -> Result<Frame16, Status> {
        let (width, height) = (self.bounds.width(), self.bounds.height());
        let mut pixels = vec![f16::ZERO; pixel_count(width, height)?];
        for y in 0..height {
            let ofx_y = height - 1 - y;
            let row = self.row(ofx_y).ok_or(Status::ErrFatal)?;
            let start = y * width * CHANNELS;
            pixels
                .get_mut(start..start + row.len())
                .ok_or(Status::ErrFatal)?
                .convert_from_f32_slice(row);
        }
        Frame16::from_pixels(width, height, pixels)
    }

    #[must_use]
    pub const fn bounds(&self) -> RectI {
        self.bounds
    }

    #[must_use]
    pub const fn order(&self) -> RowOrder {
        self.order
    }

    /// `kOfxImagePropRowBytes` — **signed**, and negative for a top-down
    /// image. A host that hands this out must mean it, and a plugin that reads
    /// it must honour it.
    #[must_use]
    pub fn row_bytes(&self) -> i32 {
        let stride = i32::try_from(self.stride).unwrap_or(i32::MAX);
        match self.order {
            RowOrder::BottomUp => stride,
            RowOrder::TopDown => -stride,
        }
    }

    /// `kOfxImagePropData` — the address of the pixel at the bottom-left of the
    /// image, which for a top-down layout is inside the block rather than at
    /// its start.
    #[must_use]
    pub fn data_pointer(&self) -> *mut u8 {
        let base = self.block.as_mut_ptr();
        match self.order {
            RowOrder::BottomUp => base,
            // SAFETY: the block is `stride * height` bytes, so the start of its
            // last row is in bounds. The offset is computed, not dereferenced.
            RowOrder::TopDown => unsafe {
                base.add(self.stride * self.bounds.height().saturating_sub(1))
            },
        }
    }

    #[must_use]
    pub const fn device(&self) -> Option<usize> {
        self.device
    }

    pub(crate) fn set_device(&mut self, device: Option<usize>) {
        self.device = device;
    }

    /// The whole block, in memory order, for a copy to or from the card.
    pub(crate) fn bytes(&self) -> &[u8] {
        let len = self.floats_len() * size_of::<f32>();
        // SAFETY: as `floats`, read as the bytes they are.
        unsafe { std::slice::from_raw_parts(self.block.as_mut_ptr(), len) }
    }

    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        let len = self.floats_len() * size_of::<f32>();
        // SAFETY: as `floats_mut`.
        unsafe { std::slice::from_raw_parts_mut(self.block.as_mut_ptr(), len) }
    }

    /// The floats of one OFX row, `y` counted the OFX way (up from `y1`).
    #[must_use]
    pub fn row(&self, y: usize) -> Option<&[f32]> {
        let start = self.row_start(y)?;
        self.floats()
            .get(start..start + self.bounds.width() * CHANNELS)
    }

    pub fn row_mut(&mut self, y: usize) -> Option<&mut [f32]> {
        let start = self.row_start(y)?;
        let end = start + self.bounds.width() * CHANNELS;
        self.floats_mut().get_mut(start..end)
    }

    fn row_start(&self, y: usize) -> Option<usize> {
        let height = self.bounds.height();
        if y >= height {
            return None;
        }
        // The memory row for an OFX row: the same one for a bottom-up image,
        // the mirror for a top-down one. This is the sign of `row_bytes`,
        // spelled as an index instead of as a pointer step.
        let memory_row = match self.order {
            RowOrder::BottomUp => y,
            RowOrder::TopDown => height - 1 - y,
        };
        Some(memory_row * self.bounds.width() * CHANNELS)
    }

    fn floats(&self) -> &[f32] {
        // SAFETY: the block was allocated as `stride * height` bytes with
        // sixteen-byte alignment, which is enough for `f32`, and zeroed — so
        // every float in it is initialised. Nothing else aliases it: the block
        // is owned by this `Image`, and the pointer a plugin holds is only
        // valid while this `Image` is, which the render driver enforces by
        // outliving every image it hands out.
        unsafe {
            std::slice::from_raw_parts(self.block.as_mut_ptr().cast::<f32>(), self.floats_len())
        }
    }

    fn floats_mut(&mut self) -> &mut [f32] {
        let len = self.floats_len();
        // SAFETY: as `floats`, plus the unique borrow of `self`.
        unsafe { std::slice::from_raw_parts_mut(self.block.as_mut_ptr().cast::<f32>(), len) }
    }

    #[cfg(windows)]
    pub(crate) fn external(bounds: RectI, address: usize) -> Result<Self, Status> {
        let mut image = Self::black(RectI::sized(1, 1), RowOrder::BottomUp)?;
        image.bounds = bounds;
        image.stride = bounds.width().checked_mul(16).ok_or(Status::ErrMemory)?;
        image.external = Some(address);
        Ok(image)
    }

    fn floats_len(&self) -> usize {
        if self.external.is_some() {
            return 0;
        }
        self.bounds.width() * self.bounds.height() * CHANNELS
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn a_frame() -> Frame16 {
        let (width, height) = (4, 3);
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.push(f16::from_f32(x as f32));
                pixels.push(f16::from_f32(y as f32));
                pixels.push(f16::from_f32(0.5));
                pixels.push(f16::ONE);
            }
        }
        Frame16::from_pixels(width, height, pixels).unwrap()
    }

    #[test]
    fn ofx_row_nought_is_the_bottom_of_the_picture() {
        let frame = a_frame();
        for order in [RowOrder::BottomUp, RowOrder::TopDown] {
            let image = Image::from_frame(&frame, order).unwrap();
            let bottom = image.row(0).unwrap();
            assert_eq!(bottom[1], 2.0, "{order:?}");
            let top = image.row(2).unwrap();
            assert_eq!(top[1], 0.0, "{order:?}");
        }
    }

    #[test]
    fn narrowing_a_plane_matches_the_per_value_answer() {
        let (width, height) = (64, 17);
        let awkward = [
            65504.0f32,
            -65504.0,
            0.0,
            -0.0,
            1e-8,
            -1e-8,
            6.1e-5,
            1.0 / 3.0,
        ];
        let floats: Vec<f32> = (0..width * height * CHANNELS)
            .map(|i| {
                if i % 3 == 0 {
                    awkward[i % awkward.len()]
                } else {
                    (i as f32).mul_add(0.001, -2.0)
                }
            })
            .collect();
        let frame = Frame16::from_f32(width, height, &floats).unwrap();
        let scalar: Vec<f16> = floats.iter().copied().map(f16::from_f32).collect();
        assert_eq!(frame.pixels().len(), scalar.len());
        for (i, (got, want)) in frame.pixels().iter().zip(&scalar).enumerate() {
            assert_eq!(got.to_bits(), want.to_bits(), "value {i}: {}", floats[i]);
        }
    }
}
