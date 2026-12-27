use super::*;
use crate::index::tests_support::ffmpeg_bin;
use std::process::Command;

fn audio_fixture(dir: &Path) -> Option<std::path::PathBuf> {
    let bin = ffmpeg_bin()?;
    let out = dir.join("tone.m4a");
    let status = Command::new(bin)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=0.5*sin(440*2*PI*t)|0.5*sin(440*2*PI*t):s=44100:d=2",
            "-c:a",
            "aac",
        ])
        .arg(&out)
        .status()
        .ok()?;
    status.success().then_some(out)
}

#[test]
fn decodes_and_resamples_a_sine_correctly() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = audio_fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let buf = decode_all(&file, 48_000).unwrap();
    assert_eq!(buf.rate, 48_000);

    assert!(
        (buf.duration_seconds() - 2.0).abs() < 0.15,
        "duration {}",
        buf.duration_seconds()
    );

    let mid = &buf.samples[buf.samples.len() / 4..buf.samples.len() / 2];
    let rms = (mid
        .iter()
        .map(|s| f64::from(*s) * f64::from(*s))
        .sum::<f64>()
        / mid.len() as f64)
        .sqrt();
    assert!((rms - 0.3535).abs() < 0.035, "rms {rms}");
    let l = buf.samples[1000];
    let r = buf.samples[1001];
    assert!((l - r).abs() < 1e-3, "L {l} vs R {r}");
}

#[test]
fn a_surround_source_folds_down_inside_full_scale() {
    let dir = tempfile::tempdir().unwrap();
    let Some(bin) = ffmpeg_bin() else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let file = dir.path().join("surround.wav");
    let tone = "0.5*sin(440*2*PI*t)";
    let made = Command::new(bin)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!(
            "aevalsrc={}:c=5.1:s=48000:d=1",
            [tone; 6].join("|")
        ))
        .arg(&file)
        .status()
        .is_ok_and(|status| status.success());
    if !made {
        eprintln!("skipping: this ffmpeg cannot write the fixture");
        return;
    }
    let buf = decode_all(&file, 48_000).unwrap();
    let peak = buf.samples.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
    assert!(peak < 0.6, "peak {peak}");
    assert!(peak > 0.3, "the fold-down still carries the sound: {peak}");
}

#[test]
fn a_sample_that_is_not_a_number_reads_as_silence() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("damaged.wav");
    let mut samples = vec![0.25f32; 4_800];
    (samples[1_000], samples[2_000]) = (f32::NAN, f32::INFINITY);
    let data = samples.len() as u32 * 4;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([3u16, 2].map(u16::to_le_bytes).concat());
    wav.extend([48_000u32, 48_000 * 8].map(u32::to_le_bytes).concat());
    wav.extend([8u16, 32].map(u16::to_le_bytes).concat());
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    wav.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(&file, wav).unwrap();
    let read = decode_all(&file, 48_000).unwrap().samples;
    assert_eq!((read[1_000], read[2_000]), (0.0, 0.0));
    assert_eq!((read[1_001], read[3_000]), (0.25, 0.25));
}

#[test]
fn decode_all_on_video_only_file_errors_not_panics() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = crate::index::tests_support::fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    assert!(matches!(
        decode_all(&file, 48_000),
        Err(MediaError::NoStreams)
    ));
}

#[test]
fn decode_all_on_truncated_file_errors_not_panics() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = audio_fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let truncated = crate::index::tests_support::truncated_copy(&file, dir.path(), 200);
    let _ = decode_all(&truncated, 48_000);
}

#[test]
fn a_files_audio_streams_are_read_apart_and_together() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = crate::index::tests_support::two_audio_streams(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available for fixture generation");
        return;
    };
    const RATE: u32 = 48_000;
    let first = decode_all(&file, RATE).unwrap();
    let second = decode_sound(&SoundSource::streams_of(&file, &[1]), RATE).unwrap();
    let both = decode_sound(&SoundSource::streams_of(&file, &[1, 0]), RATE).unwrap();
    assert_eq!(first.frames(), 3 * RATE as usize);
    assert_eq!(second.frames(), 4 * RATE as usize);
    assert_eq!(both.frames(), second.frames(), "as long as the longest");

    let pitch = |samples: &[f32]| {
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        let rises = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0);
        rises.count() as f64 / (left.len() as f64 / f64::from(RATE))
    };
    assert!((pitch(&first.samples) - 220.0).abs() < 2.0);
    assert!((pitch(&second.samples) - 1760.0).abs() < 2.0);
    for (i, sum) in both.samples.iter().enumerate() {
        let apart = first.samples.get(i).copied().unwrap_or(0.0) + second.samples[i];
        assert!((sum - apart).abs() < 1e-6, "sample {i}");
    }

    let mut reader = SoundReader::open(&SoundSource::streams_of(&file, &[0, 1]), RATE).unwrap();
    let from = 2 * RATE as usize + 321;
    let (got, exact) = reader.read(from as u64, RATE as usize * 2, true).unwrap();
    assert!(exact && got == both.samples[from * 2..]);
    assert_eq!(reader.length().unwrap(), both.frames() as u64);

    let missing = SoundSource::streams_of(&file, &[0, 7]);
    assert!(decode_sound(&missing, RATE).unwrap().samples == first.samples);
    assert!(matches!(
        decode_sound(&SoundSource::streams_of(&file, &[7]), RATE),
        Err(MediaError::NoStreams)
    ));
}

fn sweep(dir: &Path, name: &str, rate: u32, args: &[&str]) -> Option<PathBuf> {
    let bin = ffmpeg_bin()?;
    let out = dir.join(name);
    let source =
        format!("aevalsrc=0.4*sin(2*PI*(200+30*t)*t)|0.3*sin(2*PI*(900-20*t)*t):s={rate}:d=12");
    let status = Command::new(bin)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &source])
        .args(args)
        .arg(&out)
        .status()
        .ok()?;
    status.success().then_some(out)
}

#[test]
fn seek_after_a_recorder_clock_adjustment_counts_the_decoded_prefix() {
    let Some(bin) = ffmpeg_bin() else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("clock-adjustment.m4a");
    let status = Command::new(bin)
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "aevalsrc=0.4*sin(2*PI*(200+3*t)*t):s=48000:d=45",
            "-af",
            "asetpts='PTS-if(gte(T,3),768,0)'",
            "-c:a",
            "aac",
            "-aac_pns",
            "0",
        ])
        .arg(&file)
        .status()
        .unwrap();
    assert!(status.success());
    let whole = decode_all(&file, 48000).unwrap();
    let mut reader = AudioReader::open(&file, 48000).unwrap();
    assert!(reader.continuous_from > 0);
    for sec in [37, 39, 2, 35] {
        let at = sec * 48000;
        let (got, _) = reader.read(at, 4096, false).unwrap();
        assert_eq!(
            got,
            whole.samples[at as usize * 2..(at as usize + 4096) * 2]
        );
        assert!(reader.lands());
    }
}

#[test]
fn a_stretch_decoded_alone_matches_the_whole_file_across_a_seam() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (
            "plain.m4a",
            44_100,
            &["-c:a", "aac", "-aac_pns", "0"][..],
            true,
            true,
        ),
        ("sweep.wav", 48_000, &["-c:a", "pcm_s16le"][..], true, true),
        ("noisy.m4a", 44_100, &["-c:a", "aac"][..], true, false),
        ("sweep.mka", 44_100, &["-c:a", "aac"][..], false, true),
    ];
    const RATE: u32 = 48_000;
    const BLOCK: usize = 2 * RATE as usize;
    for (name, rate, args, lands, same) in cases {
        let Some(file) = sweep(dir.path(), name, rate, args) else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let whole = decode_all(&file, RATE).unwrap();
        let blocks = whole.frames().div_ceil(BLOCK);
        assert!(blocks >= 6, "{name}: {} frames", whole.frames());
        let held = |block: usize| {
            let from = (block * BLOCK * 2).min(whole.samples.len());
            let to = ((block + 1) * BLOCK * 2).min(whole.samples.len());
            &whole.samples[from..to]
        };

        let order = [4, 1, 2, 3, blocks - 1, 0, 5, blocks + 2, 2];
        let mut reader = AudioReader::open(&file, RATE).unwrap();
        assert_eq!(reader.lands(), lands, "{name}");
        for block in order {
            let (got, exact) = reader.read((block * BLOCK) as u64, BLOCK, false).unwrap();
            let want = held(block);
            assert_eq!(got.len(), want.len(), "{name}: block {block}");
            if same || exact {
                assert!(got == want, "{name}: block {block} is not the whole file's");
            } else {
                let worst = got
                    .iter()
                    .zip(want)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                assert!(worst < 0.02, "{name}: block {block} is out by {worst}");
            }
        }
        assert_eq!(reader.lands(), lands, "{name}: every landing checked out");

        for block in order {
            let (got, exact) = reader.read((block * BLOCK) as u64, BLOCK, true).unwrap();
            assert!(
                exact && got == held(block),
                "{name}: block {block}, exactly"
            );
        }

        let mut fresh = AudioReader::open(&file, RATE).unwrap();
        assert_eq!(fresh.length().unwrap(), whole.frames() as u64, "{name}");
        let odd = 5 * RATE as usize + 12_345;
        let (got, _) = fresh.read(odd as u64, 1000, true).unwrap();
        assert!(got == whole.samples[odd * 2..(odd + 1000) * 2], "{name}");
    }
}
