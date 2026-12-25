use crate::block::{MixWork, RingSource};
use crate::meter::MeterAccs;
use crate::plan::MixPlan;
use crate::{put, slow::Grains, AudioEngine, Shared, SCRUB_FADE_FRAMES};
use std::sync::atomic::Ordering::{AcqRel, Acquire, Release};

mod spectral;
mod tape;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Speech = 1,
    Spectral,
    VariSpeed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cursor {
    ticks: u64,
    percent: i32,
    mode: Mode,
}

impl Cursor {
    fn new(at: usize, percent: i32, mode: Mode) -> Self {
        Self {
            ticks: (at as u64).saturating_mul(100).min(u64::MAX >> 15),
            percent,
            mode,
        }
    }

    fn encode(self) -> u64 {
        (self.ticks << 15) | (((self.percent + 3200) as u64) << 2) | self.mode as u64
    }

    fn decode(bits: u64) -> Option<Self> {
        let mode = match bits & 3 {
            1 => Mode::Speech,
            2 => Mode::Spectral,
            3 => Mode::VariSpeed,
            _ => return None,
        };
        Some(Self {
            mode,
            ticks: bits >> 15,
            percent: ((bits >> 2) & 8191) as i32 - 3200,
        })
    }

    fn at(self) -> usize {
        (if self.percent < 0 {
            self.ticks.div_ceil(100)
        } else {
            self.ticks / 100
        }) as usize
    }

    fn advance(self, frames: usize) -> Self {
        Self {
            ticks: self
                .ticks
                .saturating_add_signed(i64::from(self.percent) * frames as i64),
            ..self
        }
    }
}

#[cfg(test)]
pub(crate) fn test_command(at: usize, step: i32) -> u64 {
    Cursor::new(at, step * 100, Mode::VariSpeed).encode()
}

impl AudioEngine {
    pub fn shuttle(&self, seconds: f64, percent: i32, mode: Mode) {
        if self.is_playing() || percent == 0 {
            return;
        }
        let percent = percent.clamp(-3200, 3200);
        let at = (seconds * f64::from(self.device_rate)).round() as usize;
        let wanted = Cursor::new(at, percent, mode);
        if let Some(now) = Cursor::decode(self.shared.shuttle.load(Acquire)) {
            let tolerance = self.device_rate as usize * percent.unsigned_abs() as usize / 1500;
            if now.percent == percent && now.mode == mode && now.at().abs_diff(at) <= tolerance {
                return;
            }
        }
        self.shared.scrub.store(0, Release);
        self.shared.shuttle.store(wanted.encode(), Release);
        self.wake();
    }

    pub fn stop_shuttle(&self) {
        self.shared.shuttle.store(0, Release);
    }
}

pub(crate) struct Window {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) cursor: usize,
    decode_to: usize,
    pub(crate) reverse: bool,
    pub(crate) history: usize,
}

impl Window {
    pub(crate) fn current(shared: &Shared, rate: u32) -> Option<Self> {
        let c = Cursor::decode(shared.shuttle.load(Acquire))?;
        let rate = rate as usize;
        let margin = rate / 16;
        let travel = (rate * c.percent.unsigned_abs() as usize / 1000).min(rate / 2);
        let reverse = c.percent < 0;
        let next = if reverse {
            c.at().saturating_sub(travel)
        } else {
            c.at().saturating_add(travel)
        };
        Some(Self {
            start: c.at().min(next).saturating_sub(margin),
            end: c.at().max(next).saturating_add(margin),
            cursor: c.at(),
            decode_to: c.advance(rate / 8).at(),
            reverse,
            history: (rate / 6).max(crate::rack::AUDIO_BLOCK_FRAMES),
        })
    }
}

pub(super) fn warm(shared: &Shared, rate: u32, plan: &MixPlan) -> bool {
    let Some(window) = Window::current(shared, rate) else {
        return false;
    };
    let padding = if plan.racks.is_empty() {
        0
    } else {
        rate as usize / crate::rack::LIVE_RUN_IN
    };
    let history = if window.reverse && !plan.racks.is_empty() {
        window.history
    } else {
        0
    };
    let lo = window
        .start
        .min(window.decode_to)
        .saturating_sub(padding + history);
    let hi = window
        .end
        .max(window.decode_to)
        .saturating_add(padding)
        .min(plan.total_frames);
    if lo < hi {
        plan.warm(lo, hi);
    }
    true
}

struct Source<'a> {
    plan: &'a MixPlan,
    work: &'a mut MixWork,
    meters: &'a mut MeterAccs,
    missed: usize,
}

impl Source<'_> {
    fn read(&mut self, start: i64, reverse: bool, out: &mut [f32]) {
        let frames = out.len() / 2;
        let lo = if reverse {
            start - frames as i64 + 1
        } else {
            start
        };
        let skip = (-lo).max(0) as usize;
        let first = lo.max(0) as usize;
        let count = frames
            .saturating_sub(skip)
            .min(self.plan.total_frames.saturating_sub(first));
        if count < frames {
            out.fill(0.0);
        }
        if count == 0 {
            return;
        }
        let mut rings = RingSource::default();
        self.missed += self.plan.mix_block(
            first,
            &mut out[skip * 2..(skip + count) * 2],
            self.work,
            &mut rings,
            Some(self.meters),
            None,
        );
        self.missed += rings.missed + rings.waiting;
        if reverse {
            for i in 0..frames / 2 {
                let j = frames - 1 - i;
                out.swap(i * 2, j * 2);
                out.swap(i * 2 + 1, j * 2 + 1);
            }
        }
    }
}

pub(super) struct Processor {
    speech: Grains,
    music: spectral::Vocoder,
    tape: tape::Tape,
    next: u64,
    last: [f32; 2],
    edge: [f32; 2],
    fade: usize,
}

impl Processor {
    pub(super) fn new(rate: u32) -> Self {
        Self {
            speech: Grains::new(rate),
            music: spectral::Vocoder::new(rate),
            tape: tape::Tape::new(),
            next: 0,
            last: [0.0; 2],
            edge: [0.0; 2],
            fade: 0,
        }
    }

    pub(super) fn active(&self) -> bool {
        self.next != 0 || self.fade > 0
    }

    pub(super) fn reset(&mut self) {
        self.next = 0;
        self.fade = 0;
        self.last = [0.0; 2];
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn fill(
        &mut self,
        shared: &Shared,
        command: u64,
        plan: &MixPlan,
        work: &mut MixWork,
        meters: &mut MeterAccs,
        out: &mut [f32],
        channels: usize,
    ) -> usize {
        if command != self.next {
            self.edge = self.last;
            self.fade = SCRUB_FADE_FRAMES;
            self.speech.reset();
            self.music.reset();
            self.tape.reset();
        }
        let mut source = Source {
            plan,
            work,
            meters,
            missed: 0,
        };
        let mut cursor = Cursor::decode(command);
        for frame in out.chunks_exact_mut(channels) {
            let mut pair = [0.0; 2];
            if let Some(c) = &mut cursor {
                let reverse = c.percent < 0;
                let at = c.at() as i64;
                if c.at() < plan.total_frames {
                    pair = match c.mode {
                        _ if c.percent.unsigned_abs() == 100 => self.tape.next(&mut source, *c),
                        Mode::VariSpeed => self.tape.next(&mut source, *c),
                        Mode::Speech => {
                            if self.speech.empty() {
                                let seek = self.speech.seek;
                                source.read(
                                    at - i64::from(c.percent.signum()) * seek as i64,
                                    reverse,
                                    &mut self.speech.span,
                                );
                                self.speech.join(seek, seek);
                            }
                            self.speech.next()
                        }
                        Mode::Spectral => self.music.next(&mut source, at, reverse),
                    };
                }
                if reverse && c.ticks < u64::from(c.percent.unsigned_abs()) {
                    cursor = None;
                } else {
                    *c = c.advance(1);
                }
            }
            if self.fade > 0 {
                let weight = self.fade as f32 / SCRUB_FADE_FRAMES as f32;
                for (value, from) in pair.iter_mut().zip(self.edge) {
                    *value += (from - *value) * weight;
                }
                self.fade -= 1;
            }
            self.last = pair;
            put(
                frame,
                pair[0].clamp(-1.0, 1.0),
                pair[1].clamp(-1.0, 1.0),
                Some(1.0),
            );
            if cursor.is_none() && self.fade == 0 {
                break;
            }
        }
        self.next = cursor.map_or(0, Cursor::encode);
        if command != 0 {
            let _ = shared
                .shuttle
                .compare_exchange(command, self.next, AcqRel, Acquire);
        }
        source.missed
    }
}

#[cfg(test)]
mod tests;
