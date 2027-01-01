use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use lumit_audio::bands::{BandSpectrogram, Listener, HOP};
use lumit_budget::{Ledger, Pressure, Tier};
use lumit_cache::{ByteLru, ByteSized};
use lumit_core::fx::drivers::frequency_band::track::{BandRange, BandTrack, BandWant};
use uuid::Uuid;

use super::{racked, DocumentAudio, CACHE_ONLY, TAP_RATE};
use crate::mix::jobs::AudioJob;
use crate::mix::render::MixRange;

const SOUND_BYTES: usize = 256 * 1024 * 1024;
const TRACK_BYTES: usize = 64 * 1024 * 1024;
const MOST_EARS: usize = 2;

type Name = u64;
type TrackName = (Name, [u64; 2]);

type Of = (Option<Uuid>, Option<Uuid>);

pub(super) struct Strip {
    of: Of,
    name: Name,
    jobs: Arc<Vec<AudioJob>>,
}

pub struct Heard {
    pub first: f64,
    pub grid: BandSpectrogram,
}

struct Sound(Option<Arc<Heard>>);

impl ByteSized for Sound {
    fn byte_size(&self) -> usize {
        std::mem::size_of::<Heard>() + self.0.as_ref().map_or(0, |heard| heard.grid.bytes())
    }
}

struct Track(Option<BandTrack>);

impl ByteSized for Track {
    fn byte_size(&self) -> usize {
        std::mem::size_of::<Self>() + self.0.as_ref().map_or(0, BandTrack::bytes)
    }
}

struct Ear {
    racked: bool,
    run: Option<MixRange>,
    first: i64,
    at: i64,
    last: i64,
    sounded: bool,
    listener: Listener,
}

type Slot = Arc<Mutex<Option<Ear>>>;

static SOUNDS: LazyLock<Mutex<ByteLru<Name, Sound>>> =
    LazyLock::new(|| Mutex::new(ByteLru::new(SOUND_BYTES)));
static TRACKS: LazyLock<Mutex<ByteLru<TrackName, Track>>> =
    LazyLock::new(|| Mutex::new(ByteLru::new(TRACK_BYTES)));
static EARS: Mutex<Vec<(Name, Slot)>> = Mutex::new(Vec::new());

pub(super) fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn account_against(ledger: &Arc<Ledger>) {
    lock(&SOUNDS).account_against(Arc::clone(ledger), Tier::Ram);
    lock(&TRACKS).account_against(Arc::clone(ledger), Tier::Ram);
}

fn slot_of(name: Name) -> Slot {
    let mut ears = lock(&EARS);
    if let Some((_, slot)) = ears.iter().find(|(n, _)| *n == name) {
        return Arc::clone(slot);
    }
    let idle = ears
        .iter()
        .position(|(_, slot)| Arc::strong_count(slot) == 1);
    if let Some(idle) = idle.filter(|_| ears.len() >= MOST_EARS) {
        ears.remove(idle);
    }
    let slot = Slot::default();
    ears.push((name, Arc::clone(&slot)));
    slot
}

fn turn(slot: &Mutex<Option<Ear>>) -> Option<MutexGuard<'_, Option<Ear>>> {
    loop {
        match slot.try_lock() {
            Ok(ear) => return Some(ear),
            Err(TryLockError::Poisoned(ear)) => return Some(ear.into_inner()),
            Err(TryLockError::WouldBlock) if crate::cancel::requested() => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

impl Ear {
    fn again(&mut self) {
        (self.at, self.sounded, self.run) = (self.first, false, None);
        self.listener = Listener::new(TAP_RATE);
    }
}

fn heard_span(job: &AudioJob) -> (f64, f64) {
    job.carriers
        .iter()
        .find_map(|c| c.retime.as_ref())
        .map_or((job.in_s, job.out_s), |bus| bus.span)
}

impl DocumentAudio<'_> {
    pub(super) fn strip_of(
        &self,
        layer: Option<Uuid>,
        clip: Option<Uuid>,
    ) -> (Name, Arc<Vec<AudioJob>>) {
        let of = (layer, clip);
        if let Some(strip) = lock(&self.strips).iter().find(|s| s.of == of) {
            return (strip.name, Arc::clone(&strip.jobs));
        }
        let (mut jobs, _) = crate::headless::AudioJobsBuilder::heard(self.doc, self.comp, layer);
        jobs.retain(|job| clip.is_none_or(|id| job.clip == Some(id)));
        if self.pre_duck {
            jobs.iter_mut().for_each(racked::plain);
        }
        let jobs = Arc::new(jobs);
        let name = racked::fingerprint(self.doc, self.comp, layer, &jobs);
        let strip = Strip {
            of,
            name,
            jobs: Arc::clone(&jobs),
        };
        lock(&self.strips).push(strip);
        (name, jobs)
    }

    #[must_use]
    pub fn heard(&self, layer: Option<Uuid>, clip: Option<Uuid>) -> Option<Arc<Heard>> {
        let (name, jobs) = self.strip_of(layer, clip);
        self.listen((layer, clip), name, &jobs)?
    }

    fn listen(&self, of: Of, name: Name, jobs: &[AudioJob]) -> Option<Option<Arc<Heard>>> {
        let known = || lock(&SOUNDS).get(&name).map(|sound| sound.0.clone());
        if jobs.is_empty() {
            return Some(None);
        }
        if let Some(sound) = known() {
            return Some(sound);
        }
        if CACHE_ONLY.get() {
            return None;
        }
        let slot = slot_of(name);
        let mut ear = turn(&slot)?;
        if let Some(sound) = known() {
            return Some(sound);
        }
        let heard = match ear.take().or_else(|| self.ear(jobs)) {
            Some(mut open) => {
                if !self.hear(&mut open, of, jobs) {
                    *ear = Some(open);
                    return None;
                }
                open.sounded.then(|| {
                    Arc::new(Heard {
                        first: open.first as f64 / f64::from(TAP_RATE),
                        grid: open.listener.finish(),
                    })
                })
            }
            None => None,
        };
        let mut sounds = lock(&SOUNDS);
        if sounds.pressure().is_some_and(Pressure::should_trim) {
            sounds.evict_cold_half();
        }
        sounds.keep(name, Sound(heard.clone()));
        drop(sounds);
        lock(&EARS).retain(|(n, _)| *n != name);
        Some(heard)
    }

    fn ear(&self, jobs: &[AudioJob]) -> Option<Ear> {
        let rate = f64::from(TAP_RATE);
        let (from, to) = jobs
            .iter()
            .map(heard_span)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), (from, to)| {
                (a.min(from), b.max(to))
            });
        let racked = racked::racked(jobs);
        let end = self.comp.duration.0.to_f64();
        let to = if racked { end } else { to.min(end) };
        let hop = HOP as i64;
        let first = (from.max(0.0) * rate).floor() as i64 / hop * hop;
        let last = (to * rate).ceil() as i64;
        (last > first).then(|| Ear {
            racked,
            run: None,
            first,
            at: first,
            last,
            sounded: false,
            listener: Listener::new(TAP_RATE),
        })
    }

    fn hear(&self, ear: &mut Ear, of: Of, jobs: &[AudioJob]) -> bool {
        let listens = racked::listens(jobs);
        let placed: Vec<&AudioJob> = jobs.iter().collect();
        let block = (lumit_audio::stream::BLOCK_SECONDS * TAP_RATE as usize) as i64;
        while ear.at < ear.last {
            if crate::cancel::requested() {
                return false;
            }
            if ear.racked && ear.run.is_none() {
                let (first, frames) = (ear.first as usize, (ear.last - ear.first) as usize);
                ear.run = racked::run(self.doc, self.comp, of, first, frames);
                ear.racked = ear.run.is_some();
            }
            let end = (ear.at + block).min(ear.last);
            let through = (end - ear.first) as usize;
            let mixed = match &mut ear.run {
                Some(run) => Some(run.through(through)),
                None => self.sum(&placed, of == (None, None), ear.at, end),
            };
            if listens && crate::cancel::requested() {
                if ear.run.is_some() {
                    ear.again();
                }
                return false;
            }
            ear.sounded |= mixed.is_some();
            let mut mono = lumit_audio::mix::downmix_to_mono(&mixed.unwrap_or_default());
            mono.resize((end - ear.at) as usize, 0.0);
            ear.listener.hear(&mono);
            ear.at = end;
        }
        true
    }

    pub(super) fn ranged(&self, want: &BandWant<'_>) -> Option<BandTrack> {
        let (name, jobs) = self.strip_of(want.layer, want.clip);
        let key = match want.range {
            BandRange::Fixed(low, high) => Some([low, high].map(f64::to_bits)),
            BandRange::Moving { named, .. } => named.map(|rows| [rows, u64::MAX]),
        }
        .map(|range| (name, range));
        if let Some(key) = key {
            if let Some(track) = lock(&TRACKS).get(&key) {
                return track.0.clone();
            }
        }
        let of = (want.layer, want.clip);
        let track = self.listen(of, name, &jobs)?.map(|heard| {
            let (grid, first, step) = (&heard.grid, heard.first, heard.grid.step_seconds());
            let db = match want.range {
                BandRange::Fixed(low, high) => grid.track_db(low, high).into(),
                BandRange::Moving { until, at, .. } => {
                    let last = ((until - first) / step).ceil().max(0.0) as usize + 2;
                    let steps = key.map_or(last.min(grid.steps()), |_| grid.steps());
                    let level = |i| {
                        let (low, high) = at(first + i as f64 * step);
                        grid.level_db(i, low, high)
                    };
                    (0..steps).map(level).collect()
                }
            };
            BandTrack::new(first, step, db)
        });
        if let Some(key) = key {
            lock(&TRACKS).keep(key, Track(track.clone()));
        }
        track
    }
}

#[cfg(test)]
mod tests;
