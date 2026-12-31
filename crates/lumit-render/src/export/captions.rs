//! Captions at export: drawn into the picture, written beside the file, or
//! carried inside it as a subtitle stream.
//!
//! Only the comp's own layers count: a caption layer inside a precomp is part
//! of that precomp's picture. The captions are read frame by frame over the
//! frames the export writes, so they follow cuts, Retime and the layer's in
//! and out exactly as the picture would have, and their times are the
//! file's: the export's first frame is nought.
//!
//! # Thread role
//!
//! The export's own thread, and its writer for the embedded streams. Reads
//! the export's snapshot. The caption files are written before the picture
//! starts.

use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(test)]
use lumit_core::captions::Captions;
use lumit_core::captions::{cues::Cue, show, srt, vtt};
use lumit_core::expression::ExpressionContext;
use lumit_core::model::{Composition, Document, Layer, LayerKind, ProjectItem};
use lumit_core::time::Rational;
use lumit_ingress::names::composed;
use uuid::Uuid;

use super::{apply_render_overrides, frame::Span, write::Sink, ExportSpec};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum CaptionsOut {
    #[default]
    Burn,
    File(SubtitleFormat),
    Embed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum SubtitleFormat {
    Srt,
    Vtt,
}

impl SubtitleFormat {
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            SubtitleFormat::Srt => "srt",
            SubtitleFormat::Vtt => "vtt",
        }
    }
}

fn is_caption(layer: &Layer) -> bool {
    lumit_core::captions::titles::has_captions(layer)
        || matches!(&layer.kind, LayerKind::Text{document} if document.captions.is_some())
}

#[must_use]
pub fn has_caption_layer(comp: &Composition) -> bool {
    comp.layers.iter().any(is_caption)
}

pub(super) fn check(spec: &ExportSpec) -> Result<(), String> {
    if spec.captions == CaptionsOut::Embed && !spec.format.caps().subtitles {
        return Err(format!("{} cannot carry captions", spec.format.extension()));
    }
    Ok(())
}

/// The export's snapshot with the comp's own caption layers left out of the
/// picture, or `None` when they stay in it. Only their picture goes: a caption
/// layer makes no sound.
pub(super) fn leave_out(
    doc: &Arc<Document>,
    comp: Uuid,
    spec: &ExportSpec,
) -> Option<Arc<Document>> {
    let hides = |l: &Layer| l.switches.visible && is_caption(l);
    if spec.captions == CaptionsOut::Burn || !doc.comp(comp)?.layers.iter().any(hides) {
        return None;
    }
    let mut copy = Document::clone(doc);
    for item in &mut copy.items {
        if let ProjectItem::Composition(c) = item {
            if c.id == comp {
                for layer in Arc::make_mut(c).layers.iter_mut().filter(|l| hides(l)) {
                    if let LayerKind::Sequence { clips } = &mut layer.kind {
                        *clips = clips
                            .iter()
                            .filter(|c| !lumit_core::captions::titles::is_caption(c))
                            .cloned()
                            .collect::<Vec<_>>()
                            .into();
                    } else {
                        layer.switches.visible = false;
                    }
                }
            }
        }
    }
    Some(Arc::new(copy))
}

struct Stream {
    language: String,
    cues: Vec<Cue>,
}

/// Every caption layer of `comp` the picture would have shown, top first,
/// with what each shows across the export on the file's clock. `doc` is the
/// export's snapshot with the render settings already applied. `stop` says
/// when the export has been cancelled, and the reading gives up.
fn streams(
    doc: &Arc<Document>,
    comp_id: Uuid,
    spec: &ExportSpec,
    stop: &dyn Fn() -> bool,
) -> Vec<Stream> {
    let Some(comp) = doc.comp(comp_id) else {
        return Vec::new();
    };
    let span = Span::of(comp, spec);
    let time = |n: usize| {
        i64::try_from(n)
            .ok()
            .and_then(|n| comp.frame_rate.time_of_frame(n).ok())
            .map_or(0.0, |t| t.0.to_f64())
    };
    // The moment each written frame shows, so the captions change where the
    // picture would have.
    let written = |n| match span.clock {
        Some(clock) => clock.exact(n as u64).to_f64(),
        None => time(span.source(n)),
    };
    let times: Vec<f64> = (0..span.total).map(written).collect();
    let shift = Rational::from_f64_on_grid(time(span.first), 1000).unwrap_or(Rational::ZERO);
    let back = |t: Rational| {
        t.checked_sub(shift)
            .unwrap_or(Rational::ZERO)
            .max(Rational::ZERO)
    };
    let solo = lumit_core::model::any_picture_solo(comp);
    comp.layers
        .iter()
        .filter(|l| l.switches.visible && (!solo || l.switches.solo))
        .filter_map(|l| Some((l.id, lumit_core::captions::titles::read(doc, l)?)))
        .map(|(layer, captions)| {
            let context = ExpressionContext {
                document: Arc::clone(doc),
                comp: Some(comp_id),
                layer: Some(layer),
                comp_time: 0.0,
                current_depth: 0,
                inputs: None,
            };
            let cues = show::spans(&captions, &context, &times, time(span.end), stop)
                .into_iter()
                .map(|mut cue| {
                    cue.start = back(cue.start);
                    cue.end = back(cue.end);
                    for word in &mut cue.words {
                        word.start = back(word.start);
                        word.end = back(word.end);
                    }
                    cue
                })
                .collect();
            Stream {
                language: captions.language.clone(),
                cues,
            }
        })
        .collect()
}

/// Where each of the caption files an export to `out` writes goes: beside it,
/// `<stem>.srt` for one, `<stem>.<language>.srt` for each of several. An image
/// sequence's go beside its frames under the name it was given.
fn sidecar_paths(out: &Path, format: SubtitleFormat, languages: &[&str]) -> Vec<PathBuf> {
    let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("export");
    let ext = format.extension();
    if languages.len() == 1 {
        return vec![out.with_file_name(format!("{stem}.{ext}"))];
    }
    let mut names: Vec<String> = Vec::new();
    for language in languages {
        let base = if language.is_empty() { "und" } else { language };
        let base = super::outputs::part_of_a_name(base);
        let mut name = base.clone();
        let mut n = 1;
        while names.contains(&name) {
            n += 1;
            name = format!("{base}-{n}");
        }
        names.push(name);
    }
    names
        .iter()
        .map(|name| out.with_file_name(format!("{stem}.{name}.{ext}")))
        .collect()
}

/// Whether a caption file an export to `out` with `captions` could write is
/// there already, so the question about writing over a file covers it too.
#[must_use]
pub fn sidecar_taken(out: &Path, captions: CaptionsOut) -> bool {
    let CaptionsOut::File(format) = captions else {
        return false;
    };
    let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("export");
    let stem = &*composed(stem);
    let ext = format!(".{}", format.extension());
    let folder = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let Ok(entries) = lumit_ingress::files::list(folder) else {
        return false;
    };
    entries.iter().any(|(name, _)| {
        // `<stem>.srt`, or `<stem>.<language>.srt`.
        composed(name)
            .strip_prefix(stem)
            .and_then(|rest| rest.strip_suffix(ext.as_str()))
            .is_some_and(|middle| {
                middle.is_empty()
                    || middle
                        .strip_prefix('.')
                        .is_some_and(|m| !m.is_empty() && !m.contains('.'))
            })
    })
}

/// The caption files `spec` asks for beside `out`: where each goes and what
/// it says. `doc` is the export's own snapshot, before its caption layers are
/// left out of the picture.
pub(super) fn files(
    doc: &Arc<Document>,
    comp: Uuid,
    out: &Path,
    spec: &ExportSpec,
    stop: &dyn Fn() -> bool,
) -> Vec<(PathBuf, String)> {
    let CaptionsOut::File(format) = spec.captions else {
        return Vec::new();
    };
    let delivery = apply_render_overrides(doc, &spec.render_options());
    let streams = streams(delivery.as_ref().unwrap_or(doc), comp, spec, stop);
    let languages: Vec<&str> = streams.iter().map(|s| s.language.as_str()).collect();
    streams
        .iter()
        .zip(sidecar_paths(out, format, &languages))
        .map(|(stream, path)| {
            let text = match format {
                SubtitleFormat::Srt => srt::write(&stream.cues),
                SubtitleFormat::Vtt => vtt::write(&stream.cues, &stream.language),
            };
            (path, text)
        })
        .collect()
}

/// Write the caption files `spec` asks for beside `out`, before the picture
/// starts. Answers the files written, so a cancel can take them away again. A
/// file that fails takes the ones before it with it.
pub(super) fn write_files(
    doc: &Arc<Document>,
    comp: Uuid,
    out: &Path,
    spec: &ExportSpec,
    earlier: &mut super::earlier::Earlier,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<PathBuf>, String> {
    let mut written: Vec<PathBuf> = Vec::new();
    let files = files(doc, comp, out, spec, stop);
    if stop() {
        return Ok(written);
    }
    for (path, text) in files {
        earlier.set_aside([path.clone()]);
        if let Err(e) = lumit_ingress::files::write(&path, text.as_bytes()) {
            for done in &written {
                let _ = lumit_ingress::files::remove_file(done);
            }
            return Err(format!("{}: {e}", path.display()));
        }
        written.push(path);
    }
    Ok(written)
}

pub(super) struct Embedded {
    streams: Vec<Stream>,
    next: Vec<usize>,
}

impl Embedded {
    /// The streams `spec` carries, read from the export's snapshot before its
    /// caption layers leave the picture. None unless it asks for them.
    pub(super) fn of(
        doc: &Arc<Document>,
        comp: Uuid,
        spec: &ExportSpec,
        stop: &dyn Fn() -> bool,
    ) -> Self {
        let streams = if spec.captions == CaptionsOut::Embed && spec.format.caps().subtitles {
            streams(doc, comp, spec, stop)
        } else {
            Vec::new()
        };
        let next = vec![0; streams.len()];
        Self { streams, next }
    }

    pub(super) fn languages(&self) -> Vec<String> {
        self.streams.iter().map(|s| s.language.clone()).collect()
    }

    /// Write every caption that starts before `upto` seconds into the file,
    /// so they go in beside the frames they belong with.
    pub(super) fn feed(&mut self, sink: &mut Sink, upto: f64) -> Result<(), String> {
        let Sink::Video { encoder, .. } = sink else {
            return Ok(());
        };
        let ms = |t: Rational| t.num().saturating_mul(1000) / t.den().max(1);
        for (at, (stream, next)) in self.streams.iter().zip(&mut self.next).enumerate() {
            while let Some(cue) = stream.cues.get(*next).filter(|c| c.start.to_f64() < upto) {
                encoder
                    .write_subtitle(at, ms(cue.start), ms(cue.end), &cue.lines())
                    .map_err(|e| e.to_string())?;
                *next += 1;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::export::{start, ExportEvent, ExportFormat};
    use lumit_core::captions::cues::CueWord;

    #[test]
    fn captions_the_disk_spells_another_way_are_not_written_over_unasked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("e\u{301}.fr.srt"), b"").unwrap();
        let out = dir.path().join("\u{e9}.mp4");
        assert!(sidecar_taken(&out, CaptionsOut::File(SubtitleFormat::Srt)));
        assert!(!sidecar_taken(&out, CaptionsOut::File(SubtitleFormat::Vtt)));
    }

    #[test]
    fn caption_files_go_beside_the_export() {
        let out = Path::new("films").join("cut.mp4");
        let said = ["en", "", r"a\b", "c/d", "e:f", "en"];
        let files = sidecar_paths(&out, SubtitleFormat::Srt, &said);
        assert!(files.iter().all(|file| file.parent() == out.parent()));
        let names = files.iter().map(|file| file.file_name().unwrap());
        let names: Vec<_> = names.map(|name| name.to_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "cut.en.srt",
                "cut.und.srt",
                "cut.a_b.srt",
                "cut.c_d.srt",
                "cut.e_f.srt",
                "cut.en-2.srt"
            ]
        );
    }

    fn caption_doc() -> (Arc<Document>, Uuid, Uuid) {
        let (doc, comp_id) = super::super::tests::solid_doc(32, 16);
        let mut doc = Document::clone(&doc);
        let at = |s: i64| Rational::new(s, 1).unwrap();
        let captions = Captions {
            source: None,
            cues: vec![Cue {
                start: at(1),
                end: at(2),
                words: vec![CueWord {
                    text: "Hello".into(),
                    start: at(1),
                    end: at(2),
                    speaker: None,
                    emphasis: false,
                }],
                breaks: Vec::new(),
                label: None,
                dashes: false,
                item: None,
                offset: None,
                extra: serde_json::Map::new(),
            }],
            language: "en".into(),
            limits: Default::default(),
            speakers: Vec::new(),
            extra: serde_json::Map::new(),
        };
        let caption_id = Uuid::now_v7();
        for item in &mut doc.items {
            if let ProjectItem::Composition(c) = item {
                let c = Arc::make_mut(c);
                let mut layer = c.layers[0].clone();
                layer.id = caption_id;
                layer.kind = LayerKind::Text {
                    document: lumit_core::model::TextDocument {
                        text: String::new(),
                        expression: None,
                        keys: None,
                        number: None,
                        size: 24.0,
                        fill: lumit_core::model::LinearColour([1.0, 1.0, 1.0, 1.0]),
                        path: None,
                        path_offset: lumit_core::anim::Property::zero(),
                        animators: Vec::new(),
                        style: Default::default(),
                        paragraph: Default::default(),
                        captions: Some(Arc::new(captions.clone())),
                        extra: serde_json::Map::new(),
                    },
                };
                c.layers.insert(0, layer);
            }
        }
        (Arc::new(doc), comp_id, caption_id)
    }

    fn export(doc: &Arc<Document>, comp: Uuid, out: &Path, spec: ExportSpec) -> Option<()> {
        let handle = start(Arc::clone(doc), comp, Vec::new(), out.to_path_buf(), spec);
        for event in handle.events.iter() {
            match event {
                ExportEvent::Done(_) => return Some(()),
                ExportEvent::Failed(e) if e.starts_with("export renderer:") => {
                    lumit_gpu::no_adapter();
                    return None;
                }
                ExportEvent::Failed(e) => panic!("the export failed: {e}"),
                _ => {}
            }
        }
        panic!("the export ended without a word");
    }

    #[test]
    fn stills_and_captions_a_stopped_export_was_to_replace_come_back() {
        use std::sync::atomic::Ordering;
        const EARLIER: &[u8] = b"the finished export";
        let (doc, comp, _) = caption_doc();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("shot.png");
        let still = |n| lumit_media::encode::sequence_frame_path(&out, n);
        let srt = dir.path().join("shot.srt");
        let there: Vec<_> = (1..=150).map(still).chain([srt.clone()]).collect();
        for file in &there {
            std::fs::write(file, EARLIER).unwrap();
        }
        let spec = ExportSpec {
            format: ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
            include_audio: false,
            captions: CaptionsOut::File(SubtitleFormat::Srt),
            ..ExportSpec::default()
        };
        let handle = start(doc, comp, Vec::new(), out.clone(), spec);
        let mut replaced = false;
        for event in handle.events.iter() {
            match event {
                ExportEvent::Progress { frame, .. } if frame > 0 => {
                    replaced |= std::fs::read(&srt).unwrap() != EARLIER;
                    handle.cancel.store(true, Ordering::Relaxed);
                }
                ExportEvent::Failed(e) if e.starts_with("export renderer:") => {
                    lumit_gpu::no_adapter();
                    return;
                }
                ExportEvent::Failed(e) => assert_eq!(e, "cancelled"),
                ExportEvent::Done(_) => panic!("it was stopped"),
                _ => {}
            }
        }
        assert!(
            !replaced,
            "nothing is written over until the export is whole"
        );
        for file in &there {
            assert!(std::fs::read(file).unwrap() == EARLIER, "{file:?}");
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), there.len());
    }

    #[test]
    fn captions_can_be_the_whole_export() {
        let (doc, comp, _) = caption_doc();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("shot.srt");
        std::fs::write(&out, b"earlier").unwrap();
        let spec = ExportSpec {
            format: ExportFormat::Captions(SubtitleFormat::Srt),
            captions: CaptionsOut::File(SubtitleFormat::Srt),
            ..ExportSpec::default()
        };
        let Some(()) = export(&doc, comp, &out, spec) else {
            return;
        };
        assert!(std::fs::read_to_string(&out).unwrap().contains("Hello"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_soloed_sound_leaves_the_captions_in_their_file() {
        let (doc, comp, caption) = caption_doc();
        let spec = ExportSpec {
            captions: CaptionsOut::File(SubtitleFormat::Srt),
            ..ExportSpec::default()
        };
        let texts = |doc: &Arc<Document>| -> Vec<String> {
            let files = files(doc, comp, Path::new("shot.mp4"), &spec, &|| false);
            files.into_iter().map(|(_, text)| text).collect()
        };
        let said = texts(&doc);
        assert!(said.len() == 1 && said[0].contains("Hello"), "{said:?}");
        let mut soloed = Document::clone(&doc);
        let layers = &mut soloed.comp_mut(comp).unwrap().layers;
        let mut music = layers.iter().find(|l| l.id != caption).unwrap().clone();
        music.id = Uuid::now_v7();
        music.audio_only = true;
        music.switches.solo = true;
        layers.push(music);
        assert_eq!(texts(&Arc::new(soloed)), said);
    }

    /// Captions as a file: the `.srt` holds the caption on the file's clock,
    /// and the picture is the one an export with no caption layer at all
    /// would have written, where burning it in would not have been.
    #[test]
    fn an_export_with_captions_as_a_file_writes_them_and_leaves_them_out_of_the_picture() {
        let (doc, comp, caption) = caption_doc();
        let mut without = Document::clone(&doc);
        for item in &mut without.items {
            if let ProjectItem::Composition(c) = item {
                let c = Arc::make_mut(c);
                c.layers.retain(|l| l.id != caption);
            }
        }
        let without = Arc::new(without);
        let dir = tempfile::tempdir().unwrap();
        // Comp frames 27 to 32: the caption comes in at frame 30, a tenth of
        // a second into the file, and is still up when it ends.
        let spec = |captions| ExportSpec {
            format: ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
            include_audio: false,
            range: Some((27, 33)),
            captions,
            ..ExportSpec::default()
        };
        let file = CaptionsOut::File(SubtitleFormat::Srt);
        let (one, two, three) = (
            dir.path().join("with.png"),
            dir.path().join("without.png"),
            dir.path().join("burnt.png"),
        );
        let Some(()) = export(&doc, comp, &one, spec(file)) else {
            return;
        };
        export(&without, comp, &two, spec(file)).expect("an adapter was there a moment ago");
        export(&doc, comp, &three, spec(CaptionsOut::Burn)).expect("and still is");

        let srt = std::fs::read_to_string(dir.path().join("with.srt")).unwrap();
        assert_eq!(
            srt,
            "1
00:00:00,100 --> 00:00:00,200
Hello

"
        );
        assert!(
            !dir.path().join("without.srt").exists(),
            "no caption layer, no file"
        );
        assert!(!dir.path().join("burnt.srt").exists(), "burnt in, no file");
        let read =
            |p: &Path| std::fs::read(lumit_media::encode::sequence_frame_path(p, 6)).unwrap();
        assert_eq!(read(&one), read(&two), "the caption is not in the picture");
        assert_ne!(read(&three), read(&two), "burnt in, it is");
    }
}
