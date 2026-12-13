use super::Source;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const EXTENSION: &str = "checks1";
const COUNT: usize = 40;
type Digest = [u8; 16];

fn digest(hash: blake3::Hash) -> Digest {
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash.as_bytes()[..16]);
    bytes
}

pub struct Builder {
    step: u64,
    hash: blake3::Hasher,
    next: u64,
}

impl Builder {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            step: (super::BLOCK_SECONDS * rate as usize / COUNT) as u64,
            hash: blake3::Hasher::new(),
            next: 0,
        }
    }

    pub fn observe(&mut self, start: u64, pcm: &[f32], eof: bool) -> Option<Checks> {
        if self.step == 0 || pcm.is_empty() {
            return None;
        }
        let end = start.checked_add(pcm.len() as u64 / 2)?;
        if start != self.next {
            self.hash.reset();
            self.next = start.checked_next_multiple_of(self.step)?;
        }
        let mut checks = Checks {
            first: self.next / self.step,
            hashes: Vec::new(),
        };
        while self.next < end {
            let from = (self.next - start) as usize;
            let block = self.next / self.step;
            self.next = (block + 1).saturating_mul(self.step).min(end);
            let to = (self.next - start) as usize;
            self.hash
                .update(bytemuck::cast_slice(&pcm[from * 2..to * 2]));
            if self.next.is_multiple_of(self.step) || eof {
                checks.hashes.push(digest(self.hash.finalize()));
                self.hash.reset();
            }
        }
        (!checks.hashes.is_empty()).then_some(checks)
    }
}

pub struct Checks {
    first: u64,
    hashes: Vec<Digest>,
}

impl Checks {
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let Some(at) = self.first.checked_mul(std::mem::size_of::<Digest>() as u64) else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)?;
        file.seek(SeekFrom::Start(at))?;
        file.write_all(self.hashes.as_flattened())
    }
}

pub(super) struct Proof([Digest; COUNT]);

impl Proof {
    fn open(path: &Path, block: usize) -> Option<Box<Self>> {
        let mut file = std::fs::File::open(path).ok()?;
        let at = block.checked_mul(std::mem::size_of::<Self>())?;
        file.seek(SeekFrom::Start(at as u64)).ok()?;
        let mut proof = Box::new(Self([[0; 16]; COUNT]));
        let mut dest = proof.0.as_flattened_mut();
        while !dest.is_empty() {
            let n = file.read(dest).ok()?;
            if n == 0 {
                break;
            }
            dest = &mut dest[n..];
        }
        proof
            .0
            .iter()
            .any(|entry| *entry != [0; 16])
            .then_some(proof)
    }

    fn accepts(&self, step: usize, range: std::ops::Range<usize>, pcm: &[f32]) -> bool {
        if range.end > pcm.len() / 2 {
            return false;
        }
        (range.start / step..range.end.div_ceil(step)).all(|i| {
            let start = i * 2 * step;
            let end = (start + 2 * step).min(pcm.len());
            self.0.get(i).is_some_and(|wanted| {
                *wanted != [0; 16]
                    && digest(blake3::hash(bytemuck::cast_slice(&pcm[start..end]))) == *wanted
            })
        })
    }
}

impl Source {
    pub fn use_sample_index(&self, path: impl FnOnce() -> Option<PathBuf>) {
        if let super::Kind::Paged(file, super::Feed::Media(_)) = &self.kind {
            if file.block_frames >= COUNT && file.block_frames.is_multiple_of(COUNT) {
                file.index.get_or_init(path);
            }
        }
    }

    pub(super) fn verified(
        self: &Arc<Self>,
        file: &super::Pages,
        block: usize,
        range: std::ops::Range<usize>,
        stamp: u64,
    ) -> Option<Arc<super::Block>> {
        let index = file.index.get()?.as_ref()?;
        let slot = file.slot_made(block)?;
        if slot.held.read().as_ref().is_some_and(|held| held.exact) {
            return None;
        }
        if slot.proof.get().is_none() {
            let _ = slot.proof.set(Proof::open(index, block)?);
        }
        let proof = slot.proof.get()?;
        let step = file.block_frames / COUNT;
        if proof.0[range.start / step..range.end.div_ceil(step)].contains(&[0; 16]) {
            return None;
        }
        let held = self.block(block, false, stamp)?;
        (held.exact || proof.accepts(step, range, &held.samples)).then_some(held)
    }
}
