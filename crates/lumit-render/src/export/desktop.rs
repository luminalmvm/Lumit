use super::*;

pub(super) fn start(
    doc: Arc<Document>,
    comp_id: Uuid,
    audio: Vec<AudioJob>,
    out_path: PathBuf,
    spec: ExportSpec,
) -> ExportHandle {
    let (tx, events) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    held::set(false);
    still::clear();
    let analyses = crate::retained::ExportAnalyses::current(&doc);
    std::thread::spawn(move || {
        analyses.with(|| {
            crate::model::stop_reads_with(Arc::clone(&flag));
            let stopped = Arc::clone(&flag);
            let _stop =
                crate::cancel::Scope::when(Box::new(move || stopped.load(Ordering::Relaxed)));
            let opened = AtomicBool::new(false);
            if let Some(dir) = out_path.parent() {
                let _ = lumit_ingress::files::create_dir_all(dir);
            }
            let mut sidecars = Vec::new();
            let mut beside = Vec::new();
            let mut earlier = earlier::Earlier::default();
            // The caption files go beside the file, and go first: one that
            // cannot be written stops the export before the picture starts, not
            // after it, when failing would take the finished file with it.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                earlier
                    .make_way(&doc, comp_id, &audio, &out_path, &spec, &flag)
                    .map(|written| sidecars = written)
                    .and_then(|()| {
                        run(
                            &doc,
                            comp_id,
                            &audio,
                            &out_path,
                            &spec,
                            &tx,
                            &flag,
                            &opened,
                            &mut beside,
                        )
                    })
            }))
            .unwrap_or_else(|_| Err("the export stopped unexpectedly".into()));
            // No half files, but only a file this export began. One that failed
            // before it opened anything has written nothing, and an image
            // sequence never writes to the name it was given, so whatever is
            // there under that name was there before and is somebody's.
            let unfinished = || {
                if opened.load(Ordering::Relaxed) {
                    let _ = std::fs::remove_file(&out_path);
                }
                for file in sidecars.iter().chain(&beside) {
                    let _ = std::fs::remove_file(file);
                }
                earlier.put_back();
            };
            let _ = match result {
                Ok(()) if flag.load(Ordering::Relaxed) => {
                    unfinished();
                    tx.send(ExportEvent::Failed("cancelled".into()))
                }
                Ok(()) => {
                    earlier.let_go();
                    tx.send(ExportEvent::Done(out_path))
                }
                Err(e) => {
                    unfinished();
                    tx.send(ExportEvent::Failed(e))
                }
            };
        })
    });
    ExportHandle { events, cancel }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    doc: &Arc<Document>,
    comp_id: Uuid,
    audio_jobs: &[AudioJob],
    out_path: &std::path::Path,
    spec: &ExportSpec,
    tx: &Sender<ExportEvent>,
    cancel: &AtomicBool,
    // Raised just before the output file is opened, which is the first moment
    // there is anything of this export's at `out_path`.
    opened: &AtomicBool,
    // Given every file finished beside the chosen one, for the caller to
    // remove if what comes after fails.
    beside: &mut Vec<PathBuf>,
) -> Result<(), String> {
    // The render settings that change the document do it on this export's own
    // throwaway snapshot, never on the project (docs/06 §7.2).
    // Files beside this one are refused before anything is drawn.
    outputs::check(spec)?;
    let overridden = apply_render_overrides(doc, &spec.render_options());
    let doc = overridden.as_ref().unwrap_or(doc);
    let specs: Vec<ExportSpec> = std::iter::once(spec.clone())
        .chain(spec.also.iter().map(|also| outputs::spec_for(spec, also)))
        .collect();
    let stop = || cancel.load(Ordering::Relaxed);
    let subtitles: Vec<_> = specs
        .iter()
        .map(|s| captions::Embedded::of(doc, comp_id, s, &stop))
        .collect();
    let hidden = captions::leave_out(doc, comp_id, spec);
    let doc = hidden.as_ref().unwrap_or(doc);
    // A Stabilise drawn before its analysis lands would go out unsteadied.
    // No progress is sent until it has, so the queue reads Preparing and the
    // strip stays at nought meanwhile.
    let _steadied = (!matches!(spec.format, ExportFormat::Audio(_)))
        .then(|| crate::stabilise::hold_export(doc, comp_id, cancel));
    let comp = doc.comp(comp_id).ok_or("composition missing")?;
    let span = frame::Span::of(comp, spec);
    let (out_fps, total) = (span.out_fps, span.total);
    let _ = tx.send(ExportEvent::Progress { frame: 0, total });
    let mut picking: Vec<_> = std::iter::once(out_path.to_path_buf())
        .chain(
            spec.also
                .iter()
                .map(|also| outputs::path_for(out_path, also)),
        )
        .zip(&specs)
        .map(|(path, spec)| {
            let settings = video_settings(spec, comp, out_fps)?;
            lumit_media::encode::ahead::Ahead::start(&path, settings)
        })
        .collect();

    // Sound alone counts its mixing runs as the export's progress, the
    // writing taking the last share.
    let alone = matches!(spec.format, ExportFormat::Audio(_));
    let runs = if spec.loudness.is_some() { 2 } else { 1 };
    let mixed = total * runs / (runs + 1);
    // Mixed once, for the first file that carries sound: a still sequence
    // carries none, so a video beside one still has its sound.
    let sounding = specs
        .iter()
        .find(|s| frame::carries_sound(s))
        .unwrap_or(spec);
    let audio_mix = frame::sound(sounding, doc, comp, audio_jobs, &span, cancel, &mut |f| {
        if alone {
            let frame = (f * mixed as f64) as usize;
            let _ = tx.send(ExportEvent::Progress { frame, total });
        }
    });
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }

    // Sound with no picture needs no compositor and no graphics card at all:
    // the mix is already made, and there is nothing to render.
    if let ExportFormat::Audio(format) = spec.format {
        opened.store(true, Ordering::Relaxed);
        return sound_only::run_audio_only(
            out_path,
            format,
            spec,
            audio_mix.as_deref(),
            (mixed, total),
            tx,
            cancel,
        );
    }

    // Made again if its device is lost partway.
    let open = || write::renderer(doc, spec);
    let mut renderer = open()?;
    // Every file is opened before the first frame, so one that cannot be
    // stops the export before anything is written. Only the chosen file
    // reports its encoder and its progress.
    let (quiet, _) = channel();
    let begun: Vec<AtomicBool> = spec.also.iter().map(|_| AtomicBool::new(false)).collect();
    let mut outs = Vec::with_capacity(specs.len());
    let mut result = Ok(());
    for (n, (out_spec, subtitles)) in specs.into_iter().zip(subtitles).enumerate() {
        let (path, events, flag) = match n.checked_sub(1) {
            None => (out_path.to_path_buf(), tx, opened),
            Some(i) => (
                outputs::path_for(out_path, &spec.also[i]),
                &quiet,
                &begun[i],
            ),
        };
        let sound = audio_mix
            .as_deref()
            .filter(|_| frame::carries_sound(&out_spec));
        let picked = picking.get_mut(n).and_then(Option::take);
        match open_sink(
            &out_spec, comp, &path, out_fps, sound, &subtitles, picked, events, flag,
        ) {
            Ok(sink) => outs.push(write::Out::new(out_spec, path, subtitles, sink, comp)),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    if result.is_ok() {
        result = write::frames(
            &mut renderer,
            &open,
            doc,
            comp_id,
            &span,
            &mut outs,
            audio_mix.as_deref(),
            tx,
            cancel,
        );
    }
    renderer.ledger().end_export();
    // The one way out of a run that did not finish: the stills removed, every
    // file closed, then the files beside the chosen one removed. The chosen
    // file and its caption files are the caller's to remove.
    if result.is_err() || cancel.load(Ordering::Relaxed) {
        for out in &outs {
            out.sink.remove_written(&out.path);
        }
        drop(outs);
        for (also, begun) in spec.also.iter().zip(&begun) {
            if begun.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(outputs::path_for(out_path, also));
            }
        }
    } else {
        for out in outs.iter().skip(1) {
            beside.extend(out.sink.files(&out.path));
        }
    }
    result
}

pub(super) fn video_settings(
    spec: &ExportSpec,
    comp: &lumit_core::model::Composition,
    out_fps: f64,
) -> Option<lumit_media::encode::VideoSettings> {
    let ExportFormat::Video(codec) = spec.format else {
        return None;
    };
    let (fps_num, fps_den) = fps_rational(out_fps);
    let delivered = frame::delivered(spec, comp);
    // Encoded frame dimensions must be even for 4:2:0 H.264/HEVC.
    let (width, height) = ((delivered.0 & !1).max(2), (delivered.1 & !1).max(2));
    let (bit_rate, max_rate) = match spec.resolved_bitrate((width, height), out_fps) {
        Some((target, peak)) => (Some(target), peak),
        None => (None, None),
    };
    Some(lumit_media::encode::VideoSettings {
        codec,
        width,
        height,
        fps_num,
        fps_den,
        bit_rate,
        max_rate,
        cbr: spec.rate_control == RateControl::Cbr,
        colour: spec.colour_space.tags(),
        depth: spec.depth,
    })
}

/// Open the file one export writes, ready for its first frame. `opened` is
/// raised just before anything exists at `out_path`.
#[allow(clippy::too_many_arguments)]
pub(super) fn open_sink(
    spec: &ExportSpec,
    comp: &lumit_core::model::Composition,
    out_path: &std::path::Path,
    out_fps: f64,
    audio_mix: Option<&[f32]>,
    subtitles: &captions::Embedded,
    picked: Option<lumit_media::encode::ahead::Ahead>,
    tx: &Sender<ExportEvent>,
    opened: &AtomicBool,
) -> Result<write::Sink, String> {
    use write::Sink;
    let rate = spec.audio_rate;
    let (out_num, out_den) = fps_rational(out_fps);
    // One sink, several shapes: the mp4 muxer, or one image file per frame.
    // The loop in `write` is shared, as a second frame loop would be a second
    // chance to disagree about sampling, cancellation or progress.
    let delivered = frame::delivered(spec, comp);
    let sink = match spec.format {
        ExportFormat::Video(_) => {
            let settings = video_settings(spec, comp, out_fps).ok_or("not a video export")?;
            let audio_settings = audio_mix
                .as_ref()
                .map(|_| lumit_media::encode::AudioSettings {
                    rate,
                    bit_rate: spec.audio_bit_rate,
                    codec: spec.format.audio_codec(spec.audio_depth),
                    channels: spec.audio_layout.channels(),
                });
            opened.store(true, Ordering::Relaxed);
            let encoder = lumit_media::encode::Encoder::open_picked(
                out_path,
                &settings,
                picked,
                audio_settings.as_ref(),
                &subtitles.languages(),
                &spec.metadata,
            )
            .map_err(|e| e.to_string())?;
            let _ = tx.send(ExportEvent::Encoder(encoder.encoder_label()));
            Sink::Video {
                encoder,
                size: (settings.width, settings.height),
            }
        }
        ExportFormat::Images(format) => {
            // Stills have no chroma subsampling, so no evenness rule.
            let (tw, th) = (delivered.0.max(1), delivered.1.max(1));
            let encoder = lumit_media::encode::ImageSequenceEncoder::open(
                out_path,
                format,
                tw,
                th,
                out_num,
                out_den,
                spec.depth,
                spec.colour_space.tags(),
            )
            .map_err(|e| e.to_string())?;
            let _ = tx.send(ExportEvent::Encoder(format.label()));
            Sink::Images {
                encoder,
                size: (tw, th),
                path: out_path.to_path_buf(),
                written: 0,
            }
        }
        ExportFormat::Gif => {
            let (tw, th) = (delivered.0.max(1), delivered.1.max(1));
            opened.store(true, Ordering::Relaxed);
            let encoder = lumit_media::encode::gif::GifEncoder::open(
                out_path, tw, th, out_num, out_den, spec.gif,
            )
            .map_err(|e| e.to_string())?;
            let _ = tx.send(ExportEvent::Encoder("GIF"));
            Sink::Gif {
                encoder,
                size: (tw, th),
            }
        }
        ExportFormat::Webp { lossless } => {
            let (tw, th) = (delivered.0.max(1), delivered.1.max(1));
            opened.store(true, Ordering::Relaxed);
            let encoder = lumit_media::encode::webp::WebpEncoder::open(
                out_path, tw, th, out_num, out_den, lossless,
            )
            .map_err(|e| e.to_string())?;
            let _ = tx.send(ExportEvent::Encoder("WebP"));
            Sink::Webp {
                encoder,
                size: (tw, th),
            }
        }
        ExportFormat::Audio(_) => return Err("audio-only export took the picture path".into()),
    };
    Ok(sink)
}
