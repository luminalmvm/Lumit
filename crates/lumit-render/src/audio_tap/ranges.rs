use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use lumit_audio::bands::{BandSpectrogram, HOP};
use lumit_core::fx::drivers::frequency_band::track::{BandRange, BandTrack, BandWant};
use uuid::Uuid;

use super::{filtered, fingerprint, DocumentAudio, CACHE_ONLY, TAP_RATE};
use crate::mix::jobs::AudioJob;

pub(super) type Strip = ((Option<Uuid>, Option<Uuid>), u64);

const SOUND_BYTES: usize = 96 * 1024 * 1024;
const TRACK_BYTES: usize = 16 * 1024 * 1024;

pub struct Heard {
    pub first: f64,
    pub grid: BandSpectrogram,
}

type Name = (u64, bool);
type Slot = Arc<OnceLock<Option<Arc<Heard>>>>;
type TrackName = (Name, u64, u64);

struct Kept<K, V> {
    used: Vec<(K, V)>,
}

impl<K: PartialEq, V: Clone> Kept<K, V> {
    fn get(&mut self, key: &K) -> Option<V> {
        let at = self.used.iter().position(|(k, _)| k == key)?;
        let hit = self.used.remove(at);
        let value = hit.1.clone();
        self.used.push(hit);
        Some(value)
    }

    fn trim(&mut self, most: usize, bytes: impl Fn(&V) -> usize) {
        let mut held: usize = self.used.iter().map(|(_, v)| bytes(v)).sum();
        while held > most && self.used.len() > 1 {
            held -= bytes(&self.used.remove(0).1);
        }
    }
}

static SOUNDS: Mutex<Kept<Name, Slot>> = Mutex::new(Kept { used: Vec::new() });
static TRACKS: Mutex<Kept<TrackName, BandTrack>> = Mutex::new(Kept { used: Vec::new() });

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

fn heard_span(job: &AudioJob) -> (f64, f64) {
    job.carriers
        .iter()
        .find_map(|c| c.retime.as_ref())
        .map_or((job.in_s, job.out_s), |bus| bus.span)
}

impl DocumentAudio<'_> {
    fn name_of(&self, layer: Option<Uuid>, clip: Option<Uuid>, jobs: &[&AudioJob]) -> Name {
        let master = layer.is_none() && clip.is_none();
        let mut strips = lock(&self.strips);
        if let Some((_, name)) = strips.iter().find(|(k, _)| *k == (layer, clip)) {
            return (*name, master);
        }
        let name = fingerprint(self.doc, self.comp, jobs.iter().copied(), master);
        let name = if self.pre_duck { !name } else { name };
        strips.push(((layer, clip), name));
        (name, master)
    }

    #[must_use]
    pub fn heard(&self, layer: Option<Uuid>, clip: Option<Uuid>) -> Option<Arc<Heard>> {
        self.named(layer, clip).map(|(_, heard)| heard)
    }

    fn named(&self, layer: Option<Uuid>, clip: Option<Uuid>) -> Option<(Name, Arc<Heard>)> {
        let held = self.jobs_of(layer);
        let jobs = filtered(&held, layer, clip);
        if jobs.is_empty() {
            return None;
        }
        let name = self.name_of(layer, clip, &jobs);
        let slot = {
            let mut sounds = lock(&SOUNDS);
            match sounds.get(&name) {
                Some(slot) => slot,
                None if CACHE_ONLY.get() => return None,
                None => {
                    let slot = Slot::default();
                    sounds.used.push((name, Arc::clone(&slot)));
                    slot
                }
            }
        };
        if let Some(found) = slot.get() {
            return found.clone().map(|heard| (name, heard));
        }
        if CACHE_ONLY.get() {
            return None;
        }
        let found = slot
            .get_or_init(|| self.listen(&jobs, name.1).map(Arc::new))
            .clone();
        lock(&SOUNDS).trim(SOUND_BYTES, |slot| {
            slot.get()
                .and_then(Option::as_ref)
                .map_or(0, |heard| heard.grid.bytes())
        });
        found.map(|heard| (name, heard))
    }

    fn listen(&self, jobs: &[&AudioJob], master: bool) -> Option<Heard> {
        let rate = f64::from(TAP_RATE);
        let (from, to) = jobs
            .iter()
            .map(|job| heard_span(job))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), (from, to)| {
                (a.min(from), b.max(to))
            });
        let hop = HOP as i64;
        let first = (from.max(0.0) * rate).floor() as i64 / hop * hop;
        let last = (to.min(self.comp.duration.0.to_f64()) * rate).ceil() as i64;
        if last <= first {
            return None;
        }
        let block = (lumit_audio::stream::BLOCK_SECONDS * TAP_RATE as usize) as i64;
        let mut sounded = false;
        let mono = (first..last).step_by(block as usize).flat_map(|at| {
            let end = (at + block).min(last);
            match self.sum(jobs, master, at, end) {
                Some(samples) => {
                    sounded = true;
                    lumit_audio::mix::downmix_to_mono(&samples)
                }
                None => vec![0.0; (end - at) as usize],
            }
        });
        let grid = BandSpectrogram::analyse(mono, TAP_RATE);
        sounded.then_some(Heard {
            first: first as f64 / rate,
            grid,
        })
    }

    pub(super) fn ranged(&self, want: &BandWant<'_>) -> Option<BandTrack> {
        let (name, heard) = self.named(want.layer, want.clip)?;
        let step = heard.grid.step_seconds();
        match want.range {
            BandRange::Fixed(low, high) => {
                let key = (name, low.to_bits(), high.to_bits());
                let held = lock(&TRACKS).get(&key);
                Some(held.unwrap_or_else(|| {
                    let db: Arc<[f32]> = heard.grid.track_db(low, high).into();
                    let made = BandTrack::new(heard.first, step, db);
                    let mut tracks = lock(&TRACKS);
                    tracks.used.push((key, made.clone()));
                    tracks.trim(TRACK_BYTES, BandTrack::bytes);
                    made
                }))
            }
            BandRange::Moving { until, at } => {
                let steps = ((until - heard.first) / step).ceil().max(0.0) as usize + 2;
                let db = (0..steps.min(heard.grid.steps()))
                    .map(|i| {
                        let (low, high) = at(heard.first + i as f64 * step);
                        heard.grid.level_db(i, low, high)
                    })
                    .collect();
                Some(BandTrack::new(heard.first, step, db))
            }
        }
    }
}

#[cfg(test)]
mod tests;
