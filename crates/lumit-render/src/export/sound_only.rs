use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use super::format::{AudioDepth, AudioFormat};
use super::frame::{carries_sound, desk, range_sound, Sound, Span};
use super::{ExportEvent, ExportFormat, ExportSpec};
use crate::mix::jobs::AudioJob;

pub(super) fn run_audio_only(
    out_path: &Path,
    format: AudioFormat,
    spec: &ExportSpec,
    mix: Sound,
    (from, total): (usize, usize),
    tx: &Sender<ExportEvent>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    write_sound(
        out_path,
        format,
        spec,
        mix,
        cancel,
        &mut |label| {
            let _ = tx.send(ExportEvent::Encoder(label));
        },
        &mut |done| {
            // Progress against the picture's own clock, so the queue row
            // reads the same way whatever an item writes.
            let frame = from + ((total - from) as f64 * done) as usize;
            let _ = tx.send(ExportEvent::Progress {
                frame: frame.min(total),
                total,
            });
        },
    )?;
    let _ = tx.send(ExportEvent::Progress {
        frame: total,
        total,
    });
    Ok(())
}

fn write_sound(
    out_path: &Path,
    format: AudioFormat,
    spec: &ExportSpec,
    mut mix: Sound,
    cancel: &AtomicBool,
    on_encoder: &mut dyn FnMut(&'static str),
    on_progress: &mut dyn FnMut(f64),
) -> Result<(), String> {
    let rate = spec.audio_rate;
    let chans = usize::from(spec.audio_layout.channels());
    let mut encoder = lumit_media::encode::Encoder::open_sound(
        out_path,
        &lumit_media::encode::AudioSettings {
            rate,
            bit_rate: spec.audio_bit_rate,
            codec: format.codec(spec.audio_depth),
            channels: spec.audio_layout.channels(),
        },
        mix.len() * chans,
        &spec.metadata,
    )
    .map_err(|e| e.to_string())?;
    on_encoder(encoder.encoder_label());
    let total = mix.len().max(1);
    mix.through(usize::MAX, cancel, |block, at| {
        super::held::wait(cancel);
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::mix::graph::GraphError::Cancelled.to_string());
        }
        encoder.write_audio(block).map_err(|e| e.to_string())?;
        on_progress((at + block.len() / chans) as f64 / total as f64);
        Ok(())
    })?;
    encoder.finish().map_err(|e| e.to_string())
}

/// **Stems**: each top-level bus of the comp written to a file of its own
/// beside `out_path`, named `<file stem> - <bus name>.<ext>`: the bus after
/// its own fader, with the master's fader and limiter left out, cut to the
/// export range like the main file's sound. Nothing when the spec asks for no
/// stems or the file carries no sound. A stem this wrote is removed again if
/// a later one fails or the export is stopped.
pub(super) fn write_stems(
    doc: &Arc<Document>,
    comp_id: Uuid,
    jobs: &[AudioJob],
    out_path: &Path,
    spec: &ExportSpec,
    earlier: &mut super::earlier::Earlier,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, String> {
    if !spec.stems || !carries_sound(spec) {
        return Ok(Vec::new());
    }
    let comp = doc.comp(comp_id).ok_or("composition missing")?;
    let span = Span::of(comp, spec);
    let (plan, info) = desk(spec, doc, comp, jobs, cancel)?;
    let format = stem_format(spec.format);
    let mut written: Vec<PathBuf> = Vec::new();
    let tidy = |written: &[PathBuf]| {
        for path in written {
            let _ = std::fs::remove_file(path);
        }
    };
    for (i, node) in info.nodes.iter().enumerate().filter(|(_, n)| n.bus) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Some(stem) = crate::mix::render::stem(&plan, i as u16) else {
            continue;
        };
        let audio = range_sound(spec, &span, stem, false);
        let name = comp
            .layers
            .iter()
            .find(|l| l.id == node.layer)
            .map_or("Bus", |l| l.name.as_str());
        let path = next_stem(out_path, name, format, &written);
        if let Err(e) = super::own_footage::refuse(doc, comp_id, jobs, [path.as_path()]) {
            tidy(&written);
            return Err(e);
        }
        earlier.set_aside([path.clone()]);
        written.push(path.clone());
        let result = write_sound(&path, format, spec, audio, cancel, &mut |_| {}, &mut |_| {});
        if let Err(e) = result {
            tidy(&written);
            return Err(e);
        }
    }
    if cancel.load(Ordering::Relaxed) {
        tidy(&written);
        written.clear();
    }
    Ok(written)
}

pub fn stem_names(comp: &Composition, spec: &ExportSpec) -> Vec<String> {
    let buses = comp.layers.iter().filter(|l| l.is_bus());
    let writes = spec.stems && carries_sound(spec);
    buses
        .filter(|_| writes)
        .map(|bus| bus.name.clone())
        .collect()
}

pub fn stem_files(names: &[String], out_path: &Path, format: ExportFormat) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for name in names {
        files.push(next_stem(out_path, name, stem_format(format), &files));
    }
    files
}

fn next_stem(out_path: &Path, bus: &str, format: AudioFormat, had: &[PathBuf]) -> PathBuf {
    let name = shortened(bus, out_path);
    let mut path = stem_path(out_path, name, format.extension());
    let mut n = 1;
    while had.iter().any(|w| same_name(w, &path)) {
        n += 1;
        let numbered = format!("{} {n}", name.trim());
        path = stem_path(out_path, &numbered, format.extension());
    }
    path
}

/// What a stem is written as: the export's own sound format, PCM in a `.wav`
/// beside a picture whose sound is PCM, AAC in an `.m4a` beside the rest.
fn stem_format(format: ExportFormat) -> AudioFormat {
    match format {
        ExportFormat::Audio(f) | ExportFormat::Stems(f) => f,
        f if f.video_codec().is_some() && f.audio_codec(AudioDepth::default()).is_pcm() => {
            AudioFormat::Wav
        }
        _ => AudioFormat::M4a,
    }
}

/// `<file stem> - <bus name>.<ext>` beside `out_path`, with anything a file
/// name cannot hold in the bus's name made an underscore.
fn stem_path(out_path: &Path, bus: &str, ext: &str) -> PathBuf {
    let stem = out_path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let bus = super::outputs::part_of_a_name(bus);
    out_path.with_file_name(format!("{stem} - {}.{ext}", bus.trim()))
}

fn shortened<'a>(bus: &'a str, out_path: &Path) -> &'a str {
    let beside = out_path.file_stem().map_or(0, |s| s.len());
    let room = 235usize.saturating_sub(beside).max(16);
    let end = bus.char_indices().map(|(i, c)| i + c.len_utf8());
    let end = end.take_while(|end| *end <= room).last().unwrap_or(0);
    bus.get(..end).unwrap_or(bus)
}

fn same_name(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_bus_name_leaves_a_stem_a_name_that_can_be_written() {
        for (bus, file) in [("b".repeat(400), "x"), ("音".repeat(200), "a long export")] {
            let out = PathBuf::from(format!("{file}.wav"));
            let name = shortened(&bus, &out);
            assert!(bus.starts_with(name) && name.len() > 200);
            let path = stem_path(&out, &format!("{name} 12"), "wav");
            assert!(path.as_os_str().len() <= 255, "{}", path.as_os_str().len());
        }
        assert_eq!(shortened("Music", Path::new("x.wav")), "Music");
    }
}
