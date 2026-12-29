use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Instant;

use lumit_core::model::Document;
use lumit_media::encode::sequence_frame_path;
use uuid::Uuid;

use super::{frame, outputs, preview, Channels, ExportEvent, ExportFormat, ExportSpec};
use crate::headless::HeadlessRenderer;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Forecast {
    pub bytes: Option<u64>,
    pub under: bool,
    pub seconds: Option<f64>,
    pub rough: bool,
}

const SPEND: f64 = if cfg!(test) { f64::INFINITY } else { 2.0 };
const MOST: f64 = if cfg!(test) { f64::INFINITY } else { 8.0 };
const LONG: f64 = 24.0;
const RATED: (usize, usize) = (4, 30);
const STORED: (usize, usize) = (8, 15);
const FEW: usize = 3;
const SURE: usize = 60;

struct Pass {
    bytes: Vec<f64>,
    each: f64,
    drawn: usize,
    total: usize,
    fps: f64,
}

pub fn forecast(
    renderer: &mut HeadlessRenderer,
    doc: &Arc<Document>,
    id: Uuid,
    spec: &ExportSpec,
    folder: &Path,
    longer: bool,
    cancel: &AtomicBool,
) -> Result<Option<Forecast>, String> {
    if matches!(spec.format, ExportFormat::Audio(_)) {
        return Ok(None);
    }
    outputs::check(spec)?;
    let comp = doc.comp(id).ok_or("missing composition")?;
    let path = folder
        .join("forecast")
        .with_extension(spec.format.extension());
    let mut files = vec![(path.clone(), spec.clone())];
    for also in &spec.also {
        files.push((
            outputs::path_for(&path, also),
            outputs::spec_for(spec, also),
        ));
    }
    let sounds: Vec<_> = files.iter().map(|(_, file)| sound(file)).collect();
    for (_, file) in &mut files {
        file.include_audio = false;
    }
    let whole = files.iter().any(|(_, file)| {
        let format = file.format;
        matches!(format, ExportFormat::Gif | ExportFormat::Webp { .. })
    });
    let rated = files.iter().any(|(_, file)| file.format.caps().bit_rate);
    let (places, run) = if rated { RATED } else { STORED };
    let sizes = |runs: &Pass, dear: bool| -> Option<Vec<(f64, bool)>> {
        let long = runs.total as f64 / runs.fps;
        let sizes = files.iter().enumerate().map(|(n, (_, file))| {
            let sampled = runs.bytes[n] * runs.total as f64 / runs.drawn as f64;
            let rate = file.resolved_bitrate(frame::delivered(file, comp), runs.fps);
            let (picture, under) = match rate {
                _ if runs.drawn >= runs.total => (sampled, false),
                Some((_, _)) if dear => return None,
                Some((rate, _)) => settled(sampled, rate as f64 / 8.0 * long)?,
                None if file.format.caps().bit_rate => return None,
                None => (sampled, false),
            };
            Some((picture + sounds[n] / 8.0 * long, under))
        });
        sizes.collect()
    };
    let said = |sized: Option<Vec<(f64, bool)>>, runs: &Pass, rough: bool| Forecast {
        bytes: sized.as_ref().map(|s| s.iter().map(|s| s.0 as u64).sum()),
        under: sized.is_some_and(|s| s.iter().any(|s| s.1)),
        seconds: Some(runs.each * runs.total as f64),
        rough,
    };
    renderer.set_transparent_background(spec.channels == Channels::RgbAlpha);
    let mut pass = |places, run| pass(renderer, doc, id, &files, (places, run), cancel);
    let mut look = || {
        let Some(stills) = pass(places, 1)? else {
            return Ok(None);
        };
        if longer {
            let run = ((MOST / stills.each) as usize / places).max(SURE);
            let found = pass(places, run)?;
            return Ok(found.map(|ran| said(sizes(&ran, false), &ran, false)));
        }
        let afford = (SPEND / stills.each) as usize;
        if whole && afford < stills.total {
            return Ok(Some(Forecast::default()));
        }
        let (places, run) = match rated {
            _ if whole => (1, stills.total),
            true => ((afford / run).clamp(1, places), run),
            false => (places, (afford / places).clamp(FEW, run)),
        };
        let dear = stills.each * (places * run).min(stills.total) as f64 > MOST;
        let (places, run) = match dear {
            true => (1, (MOST / stills.each) as usize),
            false => (places, run),
        };
        let ran = match dear && run < FEW {
            true => None,
            false => match pass(places, run)? {
                None => return Ok(None),
                ran => ran,
            },
        };
        let sized = sizes(ran.as_ref().filter(|_| !dear).unwrap_or(&stills), dear);
        let timed = ran.unwrap_or(stills);
        let least = timed.total.min(RATED.0 * SURE) as f64;
        let rough = sized.is_none() && timed.each * least <= LONG;
        Ok(Some(said(sized, &timed, rough)))
    };
    let found = look();
    renderer.set_transparent_background(false);
    found
}

fn sound(spec: &ExportSpec) -> f64 {
    let depths = spec.format.caps().audio_depths;
    match depths.len() {
        _ if !spec.include_audio => 0.0,
        0 => 0.0,
        1 => spec.audio_bit_rate as f64,
        _ => {
            let sample = spec.audio_depth.bits() * u32::from(spec.audio_layout.channels());
            f64::from(spec.audio_rate) * f64::from(sample)
        }
    }
}

fn settled(sampled: f64, rate: f64) -> Option<(f64, bool)> {
    match sampled / rate {
        full if full >= 0.8 => Some((rate, false)),
        light if light < 0.5 => Some((rate, true)),
        _ => None,
    }
}

fn picked(total: usize, places: usize, run: usize) -> Vec<usize> {
    if places * run >= total {
        return (0..total).collect();
    }
    (0..places)
        .flat_map(|n| {
            let middle = (2 * n + 1) * total / (2 * places);
            let from = middle.saturating_sub(run / 2).min(total - run);
            from..from + run
        })
        .collect()
}

fn pass(
    renderer: &mut HeadlessRenderer,
    doc: &Arc<Document>,
    id: Uuid,
    files: &[(PathBuf, ExportSpec)],
    (places, run): (usize, usize),
    cancel: &AtomicBool,
) -> Result<Option<Pass>, String> {
    let (tx, events) = channel();
    let mut total = 0;
    let shape = |span: frame::Span| {
        total = span.total;
        Ok(span.only(picked(total, places, run)))
    };
    let (span, mut at) = std::thread::scope(|s| {
        let marks = s.spawn(move || {
            let written = events
                .iter()
                .filter(|e| matches!(e, ExportEvent::Progress { .. }));
            written.map(|_| Instant::now()).collect::<Vec<_>>()
        });
        let span = preview::draw(renderer, doc, id, files, shape, &tx, cancel);
        drop(tx);
        (span, marks.join().unwrap_or_default())
    });
    at.push(Instant::now());
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let span = span?;
    let steps: Vec<f64> = at
        .windows(2)
        .enumerate()
        .filter(|(n, _)| run == 1 || (n + 1) % run != 0 || n + 2 == at.len())
        .map(|(_, w)| w[1].duration_since(w[0]).as_secs_f64())
        .collect();
    let bytes = files.iter().map(|(path, spec)| {
        let len = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len()) as f64;
        match spec.format {
            ExportFormat::Images(_) => (1..=span.total)
                .map(|n| len(&sequence_frame_path(path, n)))
                .sum(),
            _ => len(path),
        }
    });
    Ok(Some(Pass {
        bytes: bytes.collect(),
        each: steps.iter().sum::<f64>() / steps.len().max(1) as f64,
        drawn: span.total,
        total,
        fps: span.out_fps,
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::tests::{run_now, solid_doc, spec};
    use super::*;
    use lumit_media::encode::{ImageFormat, VideoCodec};

    #[test]
    fn the_samples_are_spread_out_and_never_repeated() {
        assert_eq!(picked(10, 4, 30), (0..10).collect::<Vec<_>>());
        for total in [121, 125, 1000] {
            let found = picked(total, 4, 30);
            assert_eq!(found.len(), 120);
            assert!(found.windows(2).all(|w| w[0] < w[1]) && found[119] < total);
        }
    }

    #[test]
    fn a_light_picture_is_only_said_to_be_under_its_bit_rate() {
        assert_eq!(settled(11.0, 10.0), Some((10.0, false)));
        assert_eq!(settled(8.0, 10.0), Some((10.0, false)));
        assert_eq!(settled(6.5, 10.0), None);
        assert_eq!(settled(2.0, 10.0), Some((10.0, true)));
    }

    #[test]
    fn the_size_is_the_size_of_the_file_written() {
        let (doc, comp) = solid_doc(64, 36);
        let dir = tempfile::tempdir().unwrap();
        let Ok(mut renderer) = HeadlessRenderer::new() else {
            return;
        };
        let never = AtomicBool::new(false);
        for (format, fps, longer) in [
            (ExportFormat::Images(ImageFormat::Png), 200.0, false),
            (ExportFormat::Gif, 10.0, false),
            (ExportFormat::Video(VideoCodec::ProRes422), 10.0, false),
            (ExportFormat::Video(VideoCodec::H264), 25.0, true),
        ] {
            let mut asked = spec(format, 64, 36);
            asked.fps = Some(fps);
            let inner = tempfile::tempdir().unwrap();
            let found = forecast(
                &mut renderer,
                &doc,
                comp,
                &asked,
                inner.path(),
                longer,
                &never,
            );
            let found = found.unwrap().unwrap();
            let out = dir.path().join("film").with_extension(format.extension());
            run_now(&doc, comp, &out, &asked).unwrap().unwrap();
            let wrote: u64 = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|f| f.unwrap().metadata().unwrap().len())
                .sum();
            let said = found.bytes.unwrap() as f64 / wrote as f64;
            assert!((said - 1.0).abs() < 0.05, "{format:?}: {said}");
            assert!(found.seconds.unwrap() > 0.0);
            for f in std::fs::read_dir(dir.path()).unwrap() {
                std::fs::remove_file(f.unwrap().path()).unwrap();
            }
        }
        never.store(true, Ordering::Relaxed);
        let asked = spec(ExportFormat::Gif, 64, 36);
        let found = forecast(&mut renderer, &doc, comp, &asked, dir.path(), false, &never);
        assert_eq!(found.unwrap(), None);
    }
}
