//! A sound's left and right channels summarised apart, for a timeline that
//! draws them stacked as Vegas does. The mixed summary in [`crate::peaks`] is
//! untouched: these are two more pyramids of the same kind, one a channel,
//! built in one pass through the file and kept in peak files of their own.

use std::path::{Path, PathBuf};

use lumit_media::audio::SoundSource;

use crate::peaks::{peak_path, PeakPyramid, PyramidBuilder};

const BUILD_FRAMES: usize = 1 << 15;

fn channel_path(
    dir: &Path,
    fp: &lumit_media::Fingerprint,
    sound: &SoundSource,
    rate: u32,
    side: &str,
) -> PathBuf {
    peak_path(dir, fp, sound.streams(), rate).with_extension(format!("{side}.peak"))
}

/// This sound's left and right pyramids at `sample_rate`, read from their peak
/// files in `cache_dir` or built by decoding the file once and written there.
/// `None` when the file cannot be decoded, or when its two channels are the
/// same, which is a mono sound and has its one wave.
#[must_use]
pub fn load_or_build_channels(
    sound: &SoundSource,
    sample_rate: u32,
    cache_dir: Option<&Path>,
) -> Option<[PeakPyramid; 2]> {
    let fingerprint = lumit_media::Fingerprint::of(&sound.path).ok();
    if let (Some(dir), Some(fp)) = (cache_dir, &fingerprint) {
        let read = |side: &str| {
            std::fs::read(channel_path(dir, fp, sound, sample_rate, side))
                .ok()
                .and_then(|bytes| PeakPyramid::from_bytes(&bytes, fp, sample_rate))
        };
        if let (Some(mut left), Some(mut right)) = (read("l"), read("r")) {
            left.source = Some((sound.clone(), |f| f[0]));
            right.source = Some((sound.clone(), |f| f[1]));
            return Some([left, right]);
        }
        // A mono sound leaves a marker naming the file as it was, so the next
        // run does not decode it again to find that out.
        let mono = std::fs::read_to_string(channel_path(dir, fp, sound, sample_rate, "mono"));
        if mono.is_ok_and(|key| key == fp.cache_key()) {
            return None;
        }
    }
    let mut reader = lumit_media::audio::SoundReader::open(sound, sample_rate).ok()?;
    let mut left = PyramidBuilder::new(sample_rate);
    let mut right = PyramidBuilder::new(sample_rate);
    let mut differs = false;
    let mut at = 0u64;
    let mut l = Vec::new();
    let mut r = Vec::new();
    loop {
        let (chunk, _) = reader.read(at, BUILD_FRAMES, true).ok()?;
        if chunk.is_empty() {
            break;
        }
        at += (chunk.len() / 2) as u64;
        l.clear();
        r.clear();
        for frame in chunk.chunks_exact(2) {
            differs |= frame[0] != frame[1];
            // Each channel goes in as both sides, so the builder's mix of
            // the two is that channel alone.
            l.extend_from_slice(&[frame[0], frame[0]]);
            r.extend_from_slice(&[frame[1], frame[1]]);
        }
        left.push(&l);
        right.push(&r);
    }
    if !differs {
        if let (Some(dir), Some(fp)) = (cache_dir, &fingerprint) {
            if std::fs::create_dir_all(dir).is_ok() {
                let _ = std::fs::write(
                    channel_path(dir, fp, sound, sample_rate, "mono"),
                    fp.cache_key(),
                );
            }
        }
        return None;
    }
    let pyramids = [left.finish(), right.finish()];
    if pyramids[0].is_empty() {
        return None;
    }
    if let (Some(dir), Some(fp)) = (cache_dir, &fingerprint) {
        if std::fs::create_dir_all(dir).is_ok() {
            for (side, pyramid) in ["l", "r"].iter().zip(&pyramids) {
                let _ = std::fs::write(
                    channel_path(dir, fp, sound, sample_rate, side),
                    pyramid.to_bytes(fp),
                );
            }
        }
    }
    Some(pyramids)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::peaks::Band;

    #[test]
    fn a_side_read_back_from_its_file_still_draws_its_own_samples() {
        const RATE: u32 = 8_000;
        let dir = crate::stream::tests::Scratch::new("sides");
        let path = crate::stream::tests::ramp_wav(&dir.0, "ramp.wav", RATE, 2);
        let sound = SoundSource::file(path);
        let built = load_or_build_channels(&sound, RATE, Some(&dir.0)).unwrap();
        let read = load_or_build_channels(&sound, RATE, Some(&dir.0)).unwrap();
        for (built, read) in built.iter().zip(&read) {
            for n in 0..50 {
                let from = 1.0 + f64::from(n * 4) / f64::from(RATE);
                let to = from + 4.0 / f64::from(RATE);
                let (a, b) = (
                    built.window(Band::Full, from, to),
                    read.window(Band::Full, from, to),
                );
                assert_eq!((a.min, a.max), (b.min, b.max), "{n}");
            }
        }
    }
}
