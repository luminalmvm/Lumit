use super::{AtomicBool, Ordering, PathBuf, RATE};
use crate::timeline_cache::{Generation, SPEECH};
use lumit_media::audio::{SoundReader, SoundSource};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

const PAGE: usize = super::BLOCK * 8;
const BYTES: usize = PAGE * 2;
const DIGEST: usize = 32;

struct Pages {
    folder: PathBuf,
    key: blake3::Hasher,
    epoch: Generation,
}

impl Pages {
    fn new(path: &Path, stream: u32) -> Option<Self> {
        let epoch = Generation::now();
        let folder = lumit_project::media_index_dir()?.join(SPEECH);
        let fingerprint = lumit_project::fingerprint_path(path).ok()?;
        let modified = fs::metadata(path)
            .ok()?
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        let mut key = blake3::Hasher::new();
        key.update(SoundReader::TIMING_VERSION.as_bytes());
        key.update(fingerprint.head_tail_hash.as_bytes());
        key.update(&modified.as_nanos().to_le_bytes());
        key.update(&stream.to_le_bytes());
        key.update(&RATE.to_le_bytes());
        key.update(&(PAGE as u64).to_le_bytes());
        Some(Self { folder, key, epoch })
    }

    fn key(&self, at: u64) -> blake3::Hash {
        self.key.clone().update(&at.to_le_bytes()).finalize()
    }

    fn read(&self, at: u64) -> Option<Vec<f32>> {
        if !self.epoch.valid() {
            return None;
        }
        let key = self.key(at);
        let path = self.folder.join(format!("{key}.pcm"));
        let mut file = fs::File::open(path).ok()?;
        let len = file.metadata().ok()?.len().checked_sub(DIGEST as u64)?;
        if len == 0 || len > BYTES as u64 || len % 2 != 0 {
            return None;
        }
        let mut bytes = vec![0; len as usize];
        let mut digest = [0; DIGEST];
        file.read_exact(&mut bytes).ok()?;
        file.read_exact(&mut digest).ok()?;
        if blake3::keyed_hash(key.as_bytes(), &bytes).as_bytes() != &digest {
            return None;
        }
        Some(decode(&bytes))
    }

    fn store(&self, at: u64, bytes: &[u8]) -> bool {
        if bytes.is_empty()
            || !self.epoch.valid()
            || crate::framecache::disk::room(&self.folder, 0) < bytes.len() as u64 + DIGEST as u64
        {
            return false;
        }
        let key = self.key(at);
        let digest = blake3::keyed_hash(key.as_bytes(), bytes);
        self.epoch
            .write(|| -> io::Result<()> {
                fs::create_dir_all(&self.folder)?;
                let temp = self
                    .folder
                    .join(format!("{}.part", super::Uuid::now_v7().simple()));
                let mut file = fs::File::create_new(&temp)?;
                let result = file
                    .write_all(bytes)
                    .and_then(|()| file.write_all(digest.as_bytes()));
                drop(file);
                let result =
                    result.and_then(|()| fs::rename(&temp, self.folder.join(format!("{key}.pcm"))));
                if result.is_err() {
                    let _ = fs::remove_file(temp);
                }
                result
            })
            .is_some_and(|result| result.is_ok())
    }
}

fn decode(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(2)
        .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.)
        .collect()
}

fn encode(bytes: &mut Vec<u8>, mono: &[f32]) {
    bytes.extend(
        mono.iter()
            .flat_map(|x| ((x * 32768.).round() as i16).to_le_bytes()),
    );
}

pub(super) struct Capture {
    pages: Pages,
    at: u64,
    bytes: Vec<u8>,
}

impl Capture {
    pub(super) fn new(path: &Path, stream: u32, start: u64) -> Option<Self> {
        let at = start.checked_next_multiple_of(PAGE as u64)?;
        Some(Self {
            pages: Pages::new(path, stream)?,
            at,
            bytes: Vec::with_capacity(BYTES),
        })
    }

    pub(super) fn push(&mut self, start: u64, input: &[f32]) -> bool {
        let skip = self.at.saturating_sub(start) as usize;
        let mut remaining = input.get(skip..).unwrap_or_default();
        while !remaining.is_empty() {
            let count = remaining.len().min((BYTES - self.bytes.len()) / 2);
            encode(&mut self.bytes, &remaining[..count]);
            remaining = &remaining[count..];
            if self.bytes.len() == BYTES {
                if !self.pages.store(self.at, &self.bytes) {
                    return false;
                }
                self.at += PAGE as u64;
                self.bytes.clear();
            }
        }
        true
    }

    pub(super) fn finish(self) {
        if !self.bytes.is_empty() {
            self.pages.store(self.at, &self.bytes);
        }
    }
}

pub(super) struct Source {
    pub(super) item: super::Uuid,
    path: PathBuf,
    stream: u32,
    pages: Option<Pages>,
    reader: Option<SoundReader>,
    held: Option<(u64, Vec<f32>)>,
}

impl Source {
    pub(super) fn new(item: super::Uuid, path: PathBuf, stream: u32) -> Self {
        Self {
            item,
            pages: Pages::new(&path, stream),
            path,
            stream,
            reader: None,
            held: None,
        }
    }

    fn page(&mut self, at: u64, cancel: &AtomicBool) -> Option<&[f32]> {
        if self.held.as_ref().is_none_or(|(index, _)| *index != at) {
            let mono = if let Some(data) = self.pages.as_ref().and_then(|p| p.read(at)) {
                data
            } else {
                if self.reader.is_none() {
                    let sound = SoundSource::streams_of(&self.path, &[self.stream]);
                    self.reader = Some(SoundReader::open(&sound, RATE).ok()?);
                }
                let (stereo, _) = self
                    .reader
                    .as_mut()?
                    .read_until(at, PAGE, false, cancel)
                    .ok()?;
                let mut mono = lumit_audio::mix::downmix_to_mono(&stereo);
                if let Some(pages) = &self.pages {
                    let mut bytes = Vec::with_capacity(mono.len() * 2);
                    encode(&mut bytes, &mono);
                    pages.store(at, &bytes);
                    mono = decode(&bytes);
                }
                mono
            };
            self.held = Some((at, mono));
        }
        Some(&self.held.as_ref()?.1)
    }

    pub(super) fn read(
        &mut self,
        mut start: u64,
        end: u64,
        cancel: &AtomicBool,
    ) -> Option<Vec<f32>> {
        let mut audio = Vec::with_capacity(usize::try_from(end.checked_sub(start)?).ok()?);
        while start < end {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let at = start - start % PAGE as u64;
            let block = self.page(at, cancel)?;
            let first = (start - at) as usize;
            let last = block.len().min((end - at) as usize);
            if first >= last {
                break;
            }
            audio.extend_from_slice(&block[first..last]);
            start = at + last as u64;
        }
        Some(audio)
    }
}
