use clap_sys::events::{
    clap_event_header, clap_event_transport, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_TRANSPORT,
    CLAP_TRANSPORT_HAS_BEATS_TIMELINE, CLAP_TRANSPORT_HAS_SECONDS_TIMELINE,
    CLAP_TRANSPORT_HAS_TEMPO, CLAP_TRANSPORT_HAS_TIME_SIGNATURE, CLAP_TRANSPORT_IS_PLAYING,
};
use clap_sys::fixedpoint::{CLAP_BEATTIME_FACTOR, CLAP_SECTIME_FACTOR};
use lumit_core::markers::BeatGrid;
use serde::{Deserialize, Serialize};
use vst3::Steinberg::Vst::ProcessContext_::StatesAndFlags_::{
    kBarPositionValid, kContTimeValid, kPlaying, kProjectTimeMusicValid, kTempoValid, kTimeSigValid,
};
use vst3::Steinberg::Vst::{Chord, FrameRate, ProcessContext};

pub const DEFAULT_TEMPO: f64 = 120.0;

const DEFAULT_BEATS_PER_BAR: u32 = 4;

const BEAT_NOTE: u16 = 4;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Transport {
    pub steady: i64,
    pub frame: i64,
    pub rate: u32,
    pub tempo: f64,
    pub beats: f64,
    pub beats_per_bar: u32,
}

impl Transport {
    #[must_use]
    pub fn new(steady: i64, origin: i64, rate: u32, grid: Option<BeatGrid>) -> Self {
        let (tempo, beats_per_bar, phase) = grid
            .filter(BeatGrid::holds)
            .map_or((DEFAULT_TEMPO, DEFAULT_BEATS_PER_BAR, 0.0), |grid| {
                (grid.bpm, grid.beats_per_bar, grid.phase.to_f64())
            });
        let mut at = Self {
            steady,
            frame: origin.saturating_add(steady),
            rate,
            tempo,
            beats: 0.0,
            beats_per_bar,
        };
        at.beats = (at.seconds() - phase) * tempo / 60.0;
        at
    }

    fn seconds(&self) -> f64 {
        if self.rate == 0 {
            0.0
        } else {
            self.frame as f64 / f64::from(self.rate)
        }
    }

    fn bar(&self) -> f64 {
        (self.beats / f64::from(self.beats_per_bar.max(1))).floor()
    }

    fn bar_start(&self) -> f64 {
        self.bar() * f64::from(self.beats_per_bar.max(1))
    }

    pub(crate) fn clap(&self) -> clap_event_transport {
        let beats = |at: f64| (at * CLAP_BEATTIME_FACTOR as f64).round() as i64;
        clap_event_transport {
            header: clap_event_header {
                size: u32::try_from(size_of::<clap_event_transport>()).unwrap_or(0),
                time: 0,
                space_id: CLAP_CORE_EVENT_SPACE_ID,
                type_: CLAP_EVENT_TRANSPORT,
                flags: 0,
            },
            flags: CLAP_TRANSPORT_HAS_TEMPO
                | CLAP_TRANSPORT_HAS_BEATS_TIMELINE
                | CLAP_TRANSPORT_HAS_SECONDS_TIMELINE
                | CLAP_TRANSPORT_HAS_TIME_SIGNATURE
                | CLAP_TRANSPORT_IS_PLAYING,
            song_pos_beats: beats(self.beats),
            song_pos_seconds: (self.seconds() * CLAP_SECTIME_FACTOR as f64).round() as i64,
            tempo: self.tempo,
            tempo_inc: 0.0,
            loop_start_beats: 0,
            loop_end_beats: 0,
            loop_start_seconds: 0,
            loop_end_seconds: 0,
            bar_start: beats(self.bar_start()),
            bar_number: self.bar() as i32,
            tsig_num: u16::try_from(self.beats_per_bar).unwrap_or(u16::MAX),
            tsig_denom: BEAT_NOTE,
        }
    }

    #[allow(clippy::unnecessary_cast)]
    pub(crate) fn vst3(&self) -> ProcessContext {
        ProcessContext {
            state: kPlaying as u32
                | kProjectTimeMusicValid as u32
                | kTempoValid as u32
                | kBarPositionValid as u32
                | kTimeSigValid as u32
                | kContTimeValid as u32,
            sampleRate: f64::from(self.rate),
            projectTimeSamples: self.frame,
            systemTime: 0,
            continousTimeSamples: self.steady,
            projectTimeMusic: self.beats,
            barPositionMusic: self.bar_start(),
            cycleStartMusic: 0.0,
            cycleEndMusic: 0.0,
            tempo: self.tempo,
            timeSigNumerator: i32::try_from(self.beats_per_bar).unwrap_or(i32::MAX),
            timeSigDenominator: i32::from(BEAT_NOTE),
            chord: Chord {
                keyNote: 0,
                rootNote: 0,
                chordMask: 0,
            },
            smpteOffsetSubframes: 0,
            frameRate: FrameRate {
                framesPerSecond: 0,
                flags: 0,
            },
            samplesToNextClock: 0,
        }
    }
}
