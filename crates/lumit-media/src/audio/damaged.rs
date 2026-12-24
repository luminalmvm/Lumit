use super::ffmpeg::{resampler, silent, Layout};
use super::AudioReader;
use crate::MediaError;
use rsmpeg::avcodec::AVPacket;
use rsmpeg::avutil::AVFrame;
use rsmpeg::error::RsmpegError;
use rsmpeg::ffi;

const LONGEST_HOLE_SECONDS: i64 = 60;

const GAPS_A_SECOND: i64 = 10;

#[derive(Default)]
pub(super) struct Damage {
    met: Option<MediaError>,
    hole: bool,
    end: Option<i64>,
}

impl Damage {
    pub(super) fn jumped(&mut self) {
        self.hole = false;
        self.end = None;
    }
}

impl AudioReader {
    pub(super) fn decode(&mut self, packet: Option<&AVPacket>) -> Result<(), MediaError> {
        if let Err(e) = self.decoder.send_packet(packet) {
            self.pass_over(e)?;
        }
        loop {
            match self.decoder.receive_frame() {
                Ok(frame) => {
                    self.bridge(&frame)?;
                    self.take_in(&frame)?;
                }
                Err(RsmpegError::DecoderDrainError | RsmpegError::DecoderFlushedError) => break,
                Err(e) => self.pass_over(e)?,
            }
        }
        match self.damage.met.take() {
            Some(e) if packet.is_none() && self.origin.is_none() => Err(e),
            met => {
                self.damage.met = met;
                Ok(())
            }
        }
    }

    fn pass_over(&mut self, e: RsmpegError) -> Result<(), MediaError> {
        if e.raw_error() == Some(ffi::AVERROR(ffi::ENOMEM)) {
            return Err(e.into());
        }
        self.damage.met = Some(e.into());
        self.damage.hole = true;
        Ok(())
    }

    fn take_in(&mut self, frame: &AVFrame) -> Result<(), MediaError> {
        if self.inexact {
            return Ok(());
        }
        if !self.fed.is_of(frame) {
            if self.landing.is_some() {
                self.inexact = true;
                return Ok(());
            }
            let fed = Layout::of_frame(frame);
            let swr = match resampler(&fed, self.rate) {
                Ok(swr) => swr,
                Err(e) => {
                    self.damage.met = Some(e);
                    return Ok(());
                }
            };
            self.lands &= self.origin.is_none();
            self.push(None, 0)?;
            (self.swr, self.fed) = (swr, fed);
            self.in_rate = u64::try_from(frame.sample_rate).unwrap_or(0);
        }
        let Some(skip) = self.placed(frame) else {
            self.inexact = true;
            return Ok(());
        };
        self.push(Some(frame), skip)
    }

    fn bridge(&mut self, frame: &AVFrame) -> Result<(), MediaError> {
        let (num, den) = self.time_base;
        let rate = i64::from(frame.sample_rate);
        let stamped = Some(frame.pts).filter(|pts| *pts != ffi::AV_NOPTS_VALUE);
        let Some(pts) = stamped.or(self.damage.end) else {
            return Ok(());
        };
        if num <= 0 || den <= 0 || rate <= 0 {
            return Ok(());
        }
        let scale = |n: i64, by: i64, over: i64| {
            i64::try_from(i128::from(n) * i128::from(by) / i128::from(over).max(1)).unwrap_or(0)
        };
        if let Some(end) = self.damage.end {
            let gap = scale(pts.saturating_sub(end), num * rate, den);
            let meant = self.damage.hole || gap > rate / GAPS_A_SECOND;
            let mut filled = 0;
            while meant && gap <= LONGEST_HOLE_SECONDS * rate && filled < gap {
                let some = (gap - filled).min(rate);
                let at = end + scale(filled, den, num * rate);
                let quiet = silent(&self.decoder, i32::try_from(some).unwrap_or(0), at)?;
                self.take_in(&quiet)?;
                filled += some;
            }
        }
        self.damage.hole &= stamped.is_none();
        let length = scale(i64::from(frame.nb_samples), den, num * rate);
        self.damage.end = pts.checked_add(length);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::{decode_all, AudioReader};
    use crate::index::tests_support::ffmpeg_bin;
    use std::process::Command;

    #[test]
    fn a_damaged_stretch_is_silent_and_the_rest_still_plays_in_time() {
        const RATE: u32 = 48_000;
        let dir = tempfile::tempdir().unwrap();
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        for (name, args) in [
            ("tone.m4a", &["-c:a", "aac", "-movflags", "+faststart"][..]),
            ("tone.flac", &["-c:a", "flac"][..]),
        ] {
            let file = dir.path().join(name);
            let made = Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("aevalsrc=0.4*sin(2*PI*(200+30*t)*t):s=48000:d=12")
                .args(args)
                .arg(&file)
                .status()
                .is_ok_and(|status| status.success());
            if !made {
                eprintln!("skipping: this ffmpeg cannot write the fixture");
                return;
            }
            let whole = decode_all(&file, RATE).unwrap();
            let mut bytes = std::fs::read(&file).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle..middle + 2000].fill(0);
            std::fs::write(&file, &bytes).unwrap();

            let hurt = decode_all(&file, RATE).unwrap();
            assert_eq!(hurt.frames(), whole.frames(), "{name}");
            let differs = |second: usize| {
                let at = second * RATE as usize * 2;
                hurt.samples[at..at + 2 * RATE as usize]
                    .iter()
                    .zip(&whole.samples[at..])
                    .any(|(a, b)| (a - b).abs() > 0.02)
            };
            let wrong: Vec<usize> = (0..12).filter(|&s| differs(s)).collect();
            assert!(wrong.len() <= 2, "{name}: seconds {wrong:?}");

            let mut reader = AudioReader::open(&file, RATE).unwrap();
            let from = 9 * RATE as usize;
            let (late, _) = reader.read(from as u64, RATE as usize, false).unwrap();
            let apart = late.iter().zip(&hurt.samples[from * 2..]);
            assert!(apart.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max) < 0.02);
        }

        let blank = dir.path().join("tone.m4a");
        let mut bytes = std::fs::read(&blank).unwrap();
        let data = bytes.windows(4).position(|w| w == b"mdat").unwrap() + 4;
        bytes[data..].fill(0);
        std::fs::write(&blank, &bytes).unwrap();
        assert!(decode_all(&blank, RATE).is_err());
    }

    #[test]
    fn sound_that_changes_partway_keeps_its_pitch_and_length() {
        const RATE: usize = 48_000;
        let dir = tempfile::tempdir().unwrap();
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let part = |channels: &str, rate: &str| {
            let file = dir.path().join("part.mp2");
            let made = Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg(format!("aevalsrc=0.4*sin(2*PI*440*t):s={rate}:d=4"))
                .args(["-ac", channels, "-c:a", "mp2"])
                .arg(&file)
                .status()
                .is_ok_and(|status| status.success());
            made.then(|| std::fs::read(&file).unwrap())
        };
        let (Some(stereo), Some(mono), Some(slow)) =
            (part("2", "48000"), part("1", "48000"), part("2", "32000"))
        else {
            eprintln!("skipping: this ffmpeg cannot write the fixture");
            return;
        };
        for (name, parts) in [
            ("to-mono.mp2", [&stereo, &mono]),
            ("to-stereo.mp2", [&mono, &stereo]),
            ("to-32k.mp2", [&stereo, &slow]),
        ] {
            let file = dir.path().join(name);
            std::fs::write(&file, parts.map(Vec::as_slice).concat()).unwrap();
            let sound = decode_all(&file, RATE as u32).unwrap();
            assert!(sound.frames().abs_diff(8 * RATE) < RATE / 5, "{name}");
            for second in [1, 6] {
                let at = second * RATE * 2;
                for side in 0..2 {
                    let one = sound.samples[at + side..at + RATE * 2].iter().step_by(2);
                    let one: Vec<f32> = one.copied().collect();
                    let turns = one.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0);
                    assert!(turns.count().abs_diff(440) < 3, "{name}: second {second}");
                }
            }
            let mut reader = AudioReader::open(&file, RATE as u32).unwrap();
            let (late, _) = reader.read(6 * RATE as u64, 9_000, true).unwrap();
            assert!(late == sound.samples[12 * RATE..12 * RATE + 18_000]);
        }
    }

    #[test]
    fn a_gap_in_a_recording_is_silent_and_the_rest_still_plays_in_time() {
        const RATE: usize = 48_000;
        let dir = tempfile::tempdir().unwrap();
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        for (name, codec) in [("gap.m4a", "aac"), ("gap.mka", "flac")] {
            let write = |file: &std::path::Path, keep: &str| {
                Command::new(bin)
                    .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                    .arg("aevalsrc=0.05*t*sin(2*PI*440*t):s=48000:d=12")
                    .args(["-af", keep, "-c:a", codec])
                    .arg(file)
                    .status()
                    .is_ok_and(|status| status.success())
            };
            let (file, all) = (
                dir.path().join(name),
                dir.path().join(format!("all-{name}")),
            );
            if !write(&file, "aselect='not(between(t,4,6))'") || !write(&all, "anull") {
                eprintln!("skipping: this ffmpeg cannot write the fixture");
                return;
            }
            let whole = decode_all(&all, RATE as u32).unwrap();
            let gapped = decode_all(&file, RATE as u32).unwrap();
            assert!(
                gapped.frames().abs_diff(whole.frames()) < RATE / 20,
                "{name}"
            );
            let second = |sound: &[f32], s: usize| sound[s * RATE * 2..(s + 1) * RATE * 2].to_vec();
            let far = |a: &[f32], b: &[f32]| {
                let apart = a.iter().zip(b).map(|(a, b)| (a - b).abs());
                apart.fold(0.0, f32::max)
            };
            let loud = |sound: &[f32]| sound.iter().map(|v| v * v).sum::<f32>().sqrt();
            let after = second(&gapped.samples, 9);
            assert!(
                far(&second(&gapped.samples, 5), &[0.0; 960]) < 0.01,
                "{name}"
            );
            let grown = loud(&after) / loud(&second(&whole.samples, 9));
            assert!((grown - 1.0).abs() < 0.02, "{name}: {grown}");
            let mut reader = AudioReader::open(&file, RATE as u32).unwrap();
            let (late, _) = reader.read(9 * RATE as u64, RATE, false).unwrap();
            assert!(far(&late, &after) < 0.02, "{name}: played as exported");
        }
    }
}
