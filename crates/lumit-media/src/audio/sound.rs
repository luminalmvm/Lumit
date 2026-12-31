use super::{AudioReader, SoundReader, SoundSource};
use crate::MediaError;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::{avformat::AVFormatContextInput, ffi};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(target_arch = "wasm32"))]
const LEAST_APART_SECONDS: f64 = 0.002;
#[cfg(not(target_arch = "wasm32"))]
const MOST_APART_SECONDS: f64 = 600.0;

pub(super) struct Track {
    reader: AudioReader,
    after: u64,
    before: u64,
}

impl Track {
    fn open(sound: &SoundSource, stream: u32, rate: u32) -> Result<Self, MediaError> {
        #[allow(unused_mut)]
        let mut reader = AudioReader::open_stream(&sound.path, stream, rate)?;
        #[cfg(not(target_arch = "wasm32"))]
        let apart = (reader.starts_after_picture() * f64::from(rate)).round() as i64;
        #[cfg(target_arch = "wasm32")]
        let apart = 0i64;
        Ok(Self {
            reader,
            after: apart.max(0).unsigned_abs(),
            before: apart.min(0).unsigned_abs(),
        })
    }

    fn own(&self, frame: u64) -> u64 {
        (frame + self.before).saturating_sub(self.after)
    }

    fn placed(&self, total: u64) -> u64 {
        (total + self.after).saturating_sub(self.before)
    }

    fn part(
        &mut self,
        start: u64,
        frames: usize,
        exact: bool,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(Vec<f32>, bool), MediaError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.reader.read_until(start, frames, exact, cancel)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = cancel;
            self.reader.read(start, frames, exact)
        }
    }

    fn read(
        &mut self,
        start: u64,
        frames: usize,
        exact: bool,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(Vec<f32>, bool), MediaError> {
        let lead = usize::try_from(self.after.saturating_sub(start)).unwrap_or(frames);
        if lead == 0 {
            return self.part(self.own(start), frames, exact, cancel);
        }
        let lead = lead.min(frames);
        let mut out = vec![0.0; lead * 2];
        let (rest, exact) = self.part(self.before, frames - lead, exact, cancel)?;
        out.extend_from_slice(&rest);
        Ok((out, exact))
    }
}

impl SoundReader {
    pub const TIMING_VERSION: &str = "placed";

    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn is_mono(&self) -> bool {
        self.tracks
            .iter()
            .all(|r| r.reader.decoder.ch_layout.nb_channels == 1)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn duration_hint(&self) -> Option<u64> {
        self.tracks.iter().try_fold(0, |longest, r| {
            Some(longest.max(r.placed(r.reader.total.or(r.reader.hint)?)))
        })
    }

    pub fn open(sound: &SoundSource, target_rate: u32) -> Result<Self, MediaError> {
        let mut tracks = Vec::with_capacity(sound.streams().len());
        for &stream in sound.streams() {
            match Track::open(sound, stream, target_rate) {
                Ok(track) => tracks.push(track),
                Err(MediaError::NoStreams) => {}
                Err(error) => return Err(error),
            }
        }
        if tracks.is_empty() {
            return Err(MediaError::NoStreams);
        }
        Ok(Self { tracks })
    }

    #[must_use]
    pub fn reaches(&self, start: u64, exact: bool) -> Option<u64> {
        let mut furthest = 0;
        for track in &self.tracks {
            furthest = furthest.max(track.reader.reaches(track.own(start), exact)?);
        }
        Some(furthest)
    }

    #[must_use]
    pub fn total(&self) -> Option<u64> {
        let mut longest = 0;
        for track in &self.tracks {
            longest = longest.max(track.placed(track.reader.total()?));
        }
        Some(longest)
    }

    pub fn set_total(&mut self, total: u64) {
        if let [only] = self.tracks.as_mut_slice() {
            only.reader.set_total(only.own(total));
        }
    }

    pub fn read(
        &mut self,
        start: u64,
        frames: usize,
        exact: bool,
    ) -> Result<(Vec<f32>, bool), MediaError> {
        self.read_until(start, frames, exact, &AtomicBool::new(false))
    }

    pub fn read_until(
        &mut self,
        start: u64,
        frames: usize,
        exact: bool,
        cancel: &AtomicBool,
    ) -> Result<(Vec<f32>, bool), MediaError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(MediaError::Interrupted);
        }
        let mut sum: Vec<f32> = Vec::new();
        let mut all_exact = true;
        for (i, track) in self.tracks.iter_mut().enumerate() {
            let (part, part_exact) = track.read(start, frames, exact, cancel)?;
            all_exact &= part_exact;
            if i == 0 {
                sum = part;
                continue;
            }
            if part.len() > sum.len() {
                sum.resize(part.len(), 0.0);
            }
            for (into, sample) in sum.iter_mut().zip(&part) {
                *into += sample;
            }
        }
        Ok((sum, all_exact))
    }

    pub fn length(&mut self) -> Result<u64, MediaError> {
        let mut longest = 0;
        for track in &mut self.tracks {
            let total = track.reader.length()?;
            longest = longest.max(track.placed(total));
        }
        Ok(longest)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl AudioReader {
    fn starts_after_picture(&mut self) -> f64 {
        let Some(picture) = self.picture_starts else {
            return 0.0;
        };
        while (self.first.is_none() || self.lands && self.origin.is_none())
            && matches!(self.step(), Ok(true))
        {}
        let start = self.origin.or(self.first);
        let Some(origin) = start.filter(|at| *at != ffi::AV_NOPTS_VALUE) else {
            return 0.0;
        };
        let (num, den) = self.time_base;
        let apart = origin as f64 * num as f64 / den as f64 - picture;
        let sensible = (LEAST_APART_SECONDS..=MOST_APART_SECONDS).contains(&apart.abs());
        if sensible {
            apart
        } else {
            0.0
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn picture_starts(input: &AVFormatContextInput) -> Option<f64> {
    let streams = input.streams();
    let picture = streams.get(crate::undated::picture(input)?)?;
    let still = picture.disposition & ffi::AV_DISPOSITION_ATTACHED_PIC as i32 != 0;
    let (num, den) = (picture.time_base.num, picture.time_base.den);
    if still || picture.start_time == ffi::AV_NOPTS_VALUE || num <= 0 || den <= 0 {
        return None;
    }
    Some(picture.start_time as f64 * f64::from(num) / f64::from(den))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::decode_all;
    use super::{SoundReader, SoundSource};
    use crate::index::tests_support::ffmpeg_bin;
    use std::process::Command;

    #[test]
    fn sound_that_starts_apart_from_the_picture_keeps_its_place() {
        const RATE: u32 = 48_000;
        let dir = tempfile::tempdir().unwrap();
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let beep = "aevalsrc=0.5*sin(2*PI*1000*t)*between(t\\,1\\,1.2):s=48000:d=3";
        let picture = "testsrc2=s=64x64:r=30:d=3";
        let cases = [
            ("together.mkv", "aac", "[0]null[v];[1]anull[a]", 1.0),
            ("padded.mkv", "ac3", "[0]null[v];[1]anull[a]", 1.0),
            ("late.mkv", "aac", "[0]null[v];[1]atrim=0.5[a]", 1.0),
            ("late.mp4", "aac", "[0]null[v];[1]atrim=0.5[a]", 1.0),
            ("early.mp4", "aac", "[0]trim=0.5[v];[1]anull[a]", 0.5),
        ];
        for (name, codec, cut, want) in cases {
            let file = dir.path().join(name);
            let made = Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i", picture])
                .args(["-f", "lavfi", "-i", beep, "-filter_complex", cut])
                .args(["-map", "[v]", "-map", "[a]", "-c:v", "mpeg4", "-c:a", codec])
                .arg(&file)
                .status()
                .is_ok_and(|status| status.success());
            if !made {
                eprintln!("skipping: this ffmpeg cannot write the fixture");
                return;
            }
            let whole = decode_all(&file, RATE).unwrap();
            let heard = |s: &f32| s.abs() > 0.1;
            let at = whole.samples.iter().position(heard).unwrap() as f64 / 2.0 / f64::from(RATE);
            assert!((at - want).abs() < 0.002, "{name}: heard at {at}");

            let mut reader = SoundReader::open(&SoundSource::file(&file), RATE).unwrap();
            assert_eq!(reader.length().unwrap(), whole.frames() as u64, "{name}");
            for from in [40_000usize, 0, 20_000, 24_100] {
                let (got, _) = reader.read(from as u64, 9_000, true).unwrap();
                assert!(
                    got == whole.samples[from * 2..(from + 9_000) * 2],
                    "{name}: {from}"
                );
            }
        }
    }
}
