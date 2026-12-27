use lumit_budget::{Ledger, Reservation, Tier};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use twox_hash::XxHash3_64;

const MAGIC: [u8; 4] = *b"KFR4";
const PACKED: [u8; 4] = *b"KFR3";
const RGBA8: u32 = 1;
const BGRA8: u32 = 2;
const SRGB: u32 = 1;
pub(super) const HEADER: usize = 24;
pub(super) const SUM: usize = 8;

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgra: bool,
    pub bytes: Vec<u8>,
    _ram: Reservation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Miss {
    Invalid,
    Unavailable,
}

pub struct Blocks {
    ledger: Arc<Ledger>,
    storage: Vec<u8>,
    ram: Option<Reservation>,
}

/// What a frame on disk ends with, so one only half written is never shown.
pub(super) fn sum(header: &[u8], body: &[u8]) -> [u8; SUM] {
    use std::hash::Hasher;
    let mut hash = XxHash3_64::new();
    hash.write(header);
    hash.write(body);
    hash.finish().to_le_bytes()
}

fn bytes_for(width: u32, height: u32) -> Option<u32> {
    width.checked_mul(height)?.checked_mul(4).filter(|n| *n > 0)
}

fn compressed_bound(bytes: u32) -> Option<usize> {
    let n = bytes as usize;
    n.checked_mul(110)?;
    lz4_flex::block::get_maximum_output_size(n).checked_add(HEADER + SUM)
}

fn whole(file: &mut File, header: &[u8], body: &[u8]) -> Result<(), Miss> {
    let mut held = [0; SUM];
    file.read_exact(&mut held).map_err(|_| Miss::Invalid)?;
    if held == sum(header, body) {
        Ok(())
    } else {
        Err(Miss::Invalid)
    }
}

impl Blocks {
    pub fn new(ledger: Arc<Ledger>) -> Self {
        Self {
            ledger,
            storage: Vec::new(),
            ram: None,
        }
    }

    pub(super) fn clear(&mut self) {
        self.storage = Vec::new();
        self.ram = None;
    }

    fn buffer(&mut self, size: usize) -> Option<&mut [u8]> {
        if self.storage.len() < size {
            self.clear();
            let hold = self.ledger.try_reserve(Tier::Ram, size as u64)?;
            self.storage.try_reserve_exact(size).ok()?;
            self.storage.resize(size, 0);
            self.ram = Some(hold);
        }
        self.storage.get_mut(..size)
    }

    fn repeated_payload(&mut self, data: &[u8]) -> bool {
        const SAMPLE: usize = 16384;
        let Some(sample) = data.get(data.len() / 2..).and_then(|b| b.get(..SAMPLE)) else {
            return false;
        };
        let Some(storage) = self.buffer(lz4_flex::block::get_maximum_output_size(SAMPLE)) else {
            return false;
        };
        lz4_flex::block::compress_into(sample, storage).is_ok_and(|n| n < SAMPLE * 7 / 8)
    }

    pub(super) fn encode<'a>(
        &'a mut self,
        width: u32,
        height: u32,
        bgra: bool,
        bytes: &'a [u8],
    ) -> Option<([u8; HEADER], &'a [u8])> {
        let size = u32::try_from(bytes.len()).ok()?;
        let packed = bytes_for(width, height)? != size;
        let mut header = [0; HEADER];
        if packed {
            crate::preview::Picture::from_bytes(bytes, width, height)?;
            header[..4].copy_from_slice(&PACKED);
        } else {
            header[..4].copy_from_slice(&MAGIC);
        }
        let body = if packed && !self.repeated_payload(bytes) {
            bytes
        } else {
            let storage = self.buffer(compressed_bound(size)?)?;
            let n = lz4_flex::block::compress_into(bytes, storage).ok()?;
            if packed && n >= bytes.len() {
                bytes
            } else {
                storage.get(..n)?
            }
        };
        let tag = if bgra { BGRA8 } else { RGBA8 };
        for (dest, n) in header[4..]
            .chunks_exact_mut(4)
            .zip([tag, SRGB, width, height, size])
        {
            dest.copy_from_slice(&n.to_le_bytes());
        }
        Some((header, body))
    }

    pub fn read(&mut self, root: &Path, hash: u128, bgra: bool) -> Result<Pixels, Miss> {
        self.read_preview(root, hash, bgra, 0)
    }

    pub fn read_preview(
        &mut self,
        root: &Path,
        hash: u128,
        bgra: bool,
        preview_buffer_limit: u64,
    ) -> Result<Pixels, Miss> {
        let mut file = File::open(super::path_for(root, hash)).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Miss::Invalid,
            _ => Miss::Unavailable,
        })?;
        let mut header = [0u8; HEADER];
        file.read_exact(&mut header).map_err(|e| match e.kind() {
            std::io::ErrorKind::UnexpectedEof => Miss::Invalid,
            _ => Miss::Unavailable,
        })?;
        let word = |i| {
            let mut bytes = [0u8; 4];
            bytes.copy_from_slice(&header[i..i + 4]);
            u32::from_le_bytes(bytes)
        };
        let stored_bgra = match word(4) {
            RGBA8 => false,
            BGRA8 => true,
            _ => return Err(Miss::Invalid),
        };
        let packed = header[..4] == PACKED;
        if (!packed && header[..4] != MAGIC) || word(8) != SRGB {
            return Err(Miss::Invalid);
        }
        let (width, height) = (word(12), word(16));
        let raw_size = bytes_for(width, height).ok_or(Miss::Invalid)?;
        let size = word(20);
        if packed {
            let limit = crate::preview::maximum_size(raw_size / 4).ok_or(Miss::Invalid)?;
            if u64::from(size) > limit + 1 || size % 4 != 1 {
                return Err(Miss::Invalid);
            }
        } else if raw_size != size {
            return Err(Miss::Invalid);
        }
        let total = usize::try_from(file.metadata().map_err(|_| Miss::Unavailable)?.len())
            .map_err(|_| Miss::Unavailable)?;
        let len = total.checked_sub(HEADER + SUM).ok_or(Miss::Invalid)?;
        if len == 0
            || (packed && len > size as usize)
            || total > compressed_bound(size).ok_or(Miss::Unavailable)?
        {
            return Err(Miss::Invalid);
        }
        let reserve = |n| {
            self.ledger
                .try_reserve(Tier::Ram, u64::from(n))
                .ok_or(Miss::Unavailable)
        };
        let mut hold = reserve(size)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size as usize)
            .map_err(|_| Miss::Unavailable)?;
        bytes.resize(size as usize, 0);
        if packed && len == size as usize {
            file.read_exact(&mut bytes).map_err(|_| Miss::Invalid)?;
            whole(&mut file, &header, &bytes)?;
        } else {
            let input = self.buffer(len).ok_or(Miss::Unavailable)?;
            file.read_exact(input).map_err(|_| Miss::Unavailable)?;
            whole(&mut file, &header, input)?;
            if lz4_flex::block::decompress_into(input, &mut bytes).ok() != Some(bytes.len()) {
                return Err(Miss::Invalid);
            }
        }
        if packed {
            let picture =
                crate::preview::Picture::from_bytes(&bytes, width, height).ok_or(Miss::Invalid)?;
            if !picture.valid_stream() {
                return Err(Miss::Invalid);
            }
            if stored_bgra != bgra
                || crate::preview::GpuLayout::new(width, height, preview_buffer_limit).is_none()
            {
                let raster = self
                    .ledger
                    .try_reserve(Tier::Ram, u64::from(raw_size))
                    .ok_or(Miss::Unavailable)?;
                bytes = picture.unpack().ok_or(Miss::Invalid)?;
                hold = raster;
            }
        }
        if stored_bgra != bgra {
            for pixel in bytes.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
        Ok(Pixels {
            width,
            height,
            bgra,
            bytes,
            _ram: hold,
        })
    }
}
