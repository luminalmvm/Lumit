pub const TILE: u32 = 64;
pub const VERSION: u8 = 1;

pub fn maximum_size(pixels: u32) -> Option<u64> {
    let count = u64::from(pixels.div_ceil(TILE));
    (pixels != 0).then_some((1 + count * (3 + u64::from(TILE))) * 4)
}

pub struct GpuLayout {
    pub stride: u32,
    pub raster_bytes: u64,
    pub stream_bytes: u64,
}

impl GpuLayout {
    pub fn new(width: u32, height: u32, buffer_limit: u64) -> Option<Self> {
        let stream_bytes = maximum_size(width.checked_mul(height)?)?;
        let stride = width.checked_next_multiple_of(64)?;
        let raster_bytes = u64::from(stride)
            .checked_mul(u64::from(height))?
            .checked_mul(4)?;
        (stream_bytes.max(raster_bytes) <= buffer_limit).then_some(Self {
            stride,
            raster_bytes,
            stream_bytes,
        })
    }
}

fn word(bytes: &[u8], index: usize) -> Option<u32> {
    let start = index.checked_mul(4)?;
    Some(u32::from_le_bytes(
        bytes.get(start..start.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub fn stream(bytes: &[u8]) -> Option<&[u8]> {
    let (&version, body) = bytes.split_last()?;
    (version == VERSION && body.len() % 4 == 0).then_some(body)
}

#[derive(Clone, Copy)]
pub struct Picture<'a> {
    body: &'a [u8],
    pixels: usize,
    blocks: usize,
}

impl<'a> Picture<'a> {
    pub fn from_bytes(bytes: &'a [u8], width: u32, height: u32) -> Option<Self> {
        let pixels = width.checked_mul(height)?;
        let raw = usize::try_from(pixels).ok()?.checked_mul(4)?;
        if bytes.len() == raw {
            return Some(Self {
                body: bytes,
                pixels: pixels as usize,
                blocks: 0,
            });
        }
        let body = stream(bytes)?;
        let blocks = pixels.div_ceil(TILE) as usize;
        let words = word(body, 0)? as usize;
        if body.len() as u64 > maximum_size(pixels)? || body.len() / 4 != 1 + blocks + words {
            return None;
        }
        Some(Self {
            body,
            pixels: pixels as usize,
            blocks,
        })
    }

    pub fn valid_stream(&self) -> bool {
        self.blocks > 0 && (0..self.blocks).all(|block| self.block(block).is_some())
    }

    fn block(&self, index: usize) -> Option<Block<'a>> {
        let at = word(self.body, index + 1)? as usize;
        if at <= self.blocks || at >= self.body.len() / 4 {
            return None;
        }
        let base = word(self.body, at)?.to_le_bytes();
        let bits = word(self.body, at + 1)?.to_le_bytes();
        if bits.iter().any(|&v| v > 8) {
            return None;
        }
        let size = bits.iter().map(|&x| x as usize).sum::<usize>();
        let start = (at + 2) * 4;
        let data = self.body.get(start..start + size * 8)?;
        Some(Block {
            base,
            bits,
            size,
            data,
        })
    }

    pub fn pixel(&self, index: usize) -> Option<[u8; 4]> {
        if index >= self.pixels {
            return None;
        }
        if self.blocks == 0 {
            return Some(word(self.body, index)?.to_le_bytes());
        }
        let tile = TILE as usize;
        self.block(index / tile)?.pixel(index % tile)
    }

    pub fn unpack(&self) -> Option<Vec<u8>> {
        if self.blocks == 0 {
            return Some(self.body.to_vec());
        }
        let mut output = Vec::new();
        output.try_reserve_exact(self.pixels * 4).ok()?;
        for i in 0..self.blocks {
            let block = self.block(i)?;
            for lane in 0..(self.pixels - i * TILE as usize).min(TILE as usize) {
                output.extend_from_slice(&block.pixel(lane)?);
            }
        }
        Some(output)
    }
}

struct Block<'a> {
    base: [u8; 4],
    bits: [u8; 4],
    size: usize,
    data: &'a [u8],
}

impl Block<'_> {
    fn pixel(&self, lane: usize) -> Option<[u8; 4]> {
        let bit = lane * self.size;
        let shift = bit % 32;
        let mut code = if self.size == 0 {
            0
        } else {
            word(self.data, bit / 32)? >> shift
        };
        if shift + self.size > 32 {
            code |= word(self.data, bit / 32 + 1)? << (32 - shift);
        }
        let mut pixel = self.base;
        for (c, bits) in pixel.iter_mut().zip(self.bits) {
            *c = c.wrapping_add((code & ((1u32 << bits) - 1)) as u8);
            code >>= bits;
        }
        let green = pixel[1].wrapping_sub(128);
        pixel[0] = pixel[0].wrapping_add(green);
        pixel[2] = pixel[2].wrapping_add(green);
        Some(pixel)
    }
}
