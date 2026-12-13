use lumit_budget::{Ledger, Reservation, Tier};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

const MAGIC: [u8; 4] = *b"KFR1";
const RGBA8: u32 = 1;
const BGRA8: u32 = 2;
const SRGB: u32 = 1;
const HEADER: usize = 24;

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

fn bytes_for(width: u32, height: u32) -> Option<u32> {
    width.checked_mul(height)?.checked_mul(4).filter(|n| *n > 0)
}

fn compressed_bound(bytes: u32) -> Option<usize> {
    let n = bytes as usize;
    n.checked_mul(110)?;
    lz4_flex::block::get_maximum_output_size(n).checked_add(HEADER)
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

    pub(super) fn encode(
        &mut self,
        width: u32,
        height: u32,
        bgra: bool,
        bytes: &[u8],
    ) -> Option<&[u8]> {
        let size = bytes_for(width, height)?;
        if size as usize != bytes.len() {
            return None;
        }
        let storage = self.buffer(compressed_bound(size)?)?;
        let tag = if bgra { BGRA8 } else { RGBA8 };
        storage[..4].copy_from_slice(&MAGIC);
        for (dest, n) in storage[4..HEADER]
            .chunks_exact_mut(4)
            .zip([tag, SRGB, width, height, size])
        {
            dest.copy_from_slice(&n.to_le_bytes());
        }
        let length = lz4_flex::block::compress_into(bytes, &mut storage[HEADER..]).ok()?;
        storage.get(..HEADER + length)
    }

    pub fn read(&mut self, root: &Path, hash: u128, bgra: bool) -> Result<Pixels, Miss> {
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
        if header[..4] != MAGIC || word(8) != SRGB {
            return Err(Miss::Invalid);
        }
        let (width, height) = (word(12), word(16));
        let size = bytes_for(width, height).ok_or(Miss::Invalid)?;
        if size != word(20) {
            return Err(Miss::Invalid);
        }
        let total = usize::try_from(file.metadata().map_err(|_| Miss::Unavailable)?.len())
            .map_err(|_| Miss::Unavailable)?;
        let bound = compressed_bound(size).ok_or(Miss::Unavailable)?;
        if total <= HEADER || total > bound {
            return Err(Miss::Invalid);
        }
        let hold = self
            .ledger
            .reserve_raster(Tier::Ram, width.into(), height.into(), 4, 1)
            .map_err(|_| Miss::Unavailable)?;
        let input = self.buffer(total - HEADER).ok_or(Miss::Unavailable)?;
        file.read_exact(input).map_err(|_| Miss::Unavailable)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size as usize)
            .map_err(|_| Miss::Unavailable)?;
        bytes.resize(size as usize, 0);
        if lz4_flex::block::decompress_into(input, &mut bytes).ok() != Some(bytes.len()) {
            return Err(Miss::Invalid);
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
