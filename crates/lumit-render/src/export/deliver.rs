use super::*;

pub(super) fn drawn(doc: &Arc<Document>, comp: Uuid, spec: &ExportSpec) -> Arc<Document> {
    let doc = apply_render_overrides(doc, &spec.render_options()).unwrap_or_else(|| doc.clone());
    let doc = captions::leave_out(&doc, comp, spec).unwrap_or(doc);
    super::rate::drawn(&doc, comp, spec).unwrap_or(doc)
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
    #[cfg(not(target_arch = "wasm32"))] mut pass: Option<&mut resume::Pass<'_>>,
) -> Result<Vec<Result<f64, String>>, String> {
    if let ExportFormat::Stems(_) | ExportFormat::Captions(_) = spec.format {
        return Ok(Vec::new());
    }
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
    let doc = &drawn(doc, comp_id, spec);
    // A Stabilise drawn before its analysis lands would go out unsteadied.
    // No progress is sent until it has, so the queue reads Preparing and the
    // strip stays at nought meanwhile.
    let _steadied = (!matches!(spec.format, ExportFormat::Audio(_)))
        .then(|| crate::stabilise::hold_export(doc, comp_id, cancel));
    let comp = doc.comp(comp_id).ok_or("composition missing")?;
    let span = frame::Span::of(comp, spec);
    let (out_fps, total) = (span.out_fps, span.total);
    let limits: Vec<_> = specs
        .iter()
        .map(|file| match file.bitrate {
            Bitrate::MaxSize { bytes, .. } => Some(bytes),
            _ => None,
        })
        .collect();
    let mut wrote = Vec::with_capacity(specs.len());
    let specs: Vec<_> = specs
        .iter()
        .map(|file| {
            let mut file = file.clone();
            file.include_audio &= !audio_jobs.is_empty();
            let fitted = file.fitted(frame::delivered(&file, comp), out_fps, total);
            wrote.push(fitted.as_ref().map(|_| 0.0).map_err(String::clone));
            fitted.ok()
        })
        .collect();
    let paths: Vec<_> = outputs::paths(out_path, spec).collect();
    all_failed(&paths, &wrote)?;
    #[cfg(not(target_arch = "wasm32"))]
    let skip = match pass.as_deref_mut() {
        Some(p) => p.prepare(doc, comp, &span, spec, cancel)?,
        None => 0,
    };
    #[cfg(target_arch = "wasm32")]
    let skip = 0;
    let _ = tx.send(ExportEvent::Progress { frame: skip, total });
    let mut picking: Vec<_> = paths
        .iter()
        .zip(&specs)
        .map(|(path, out)| sink::pick(out.as_ref()?, spec.also.is_empty(), comp, path, out_fps))
        .collect();

    let alone = matches!(spec.format, ExportFormat::Audio(_));
    let mixed = if spec.loudness.is_some() {
        total / 2
    } else {
        0
    };
    // Mixed once, for the first file that carries sound: a still sequence
    // carries none, so a video beside one still has its sound.
    let sounding = specs
        .iter()
        .flatten()
        .find(|s| frame::carries_sound(s))
        .unwrap_or(spec);
    #[cfg(not(target_arch = "wasm32"))]
    if spec.loudness.is_some() && frame::carries_sound(sounding) && !audio_jobs.is_empty() {
        if let Some(p) = pass.as_ref() {
            p.phase(super::resume::Phase::Mixing, true);
        }
    }
    let audio_mix = frame::sound(sounding, doc, comp, audio_jobs, &span, cancel, &mut |f| {
        if alone {
            let frame = (f * mixed as f64) as usize;
            let _ = tx.send(ExportEvent::Progress { frame, total });
        }
    })?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }

    if let ExportFormat::Audio(format) = spec.format {
        return sound_only::run_audio_only(
            out_path,
            format,
            spec,
            audio_mix.ok_or_else(|| crate::mix::graph::GraphError::MissingLayer.to_string())?,
            (mixed, total),
            tx,
            cancel,
        )
        .map(|()| wrote);
    }

    // Made again if its device is lost partway.
    let open = || write::renderer(doc, spec);
    let mut renderer = open()?;
    // Every file is opened before the first frame. Only the first of them
    // reports its encoder and its progress.
    let (quiet, _) = channel();
    let mut outs = Vec::with_capacity(specs.len());
    let mut opened = Vec::with_capacity(specs.len());
    let files = specs.into_iter().zip(subtitles).zip(limits).zip(&paths);
    for (n, (((out_spec, subtitles), limit), path)) in files.enumerate() {
        let Some(out_spec) = out_spec else {
            continue;
        };
        let sound = audio_mix.is_some() && frame::carries_sound(&out_spec);
        let picked = picking.get_mut(n).and_then(Option::take);
        match sink::open(
            &out_spec,
            comp,
            path,
            out_fps,
            sound,
            &subtitles,
            picked,
            if outs.is_empty() { tx } else { &quiet },
            skip,
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            (spec.also.is_empty()).then_some(&renderer),
        ) {
            Ok(sink) => {
                let mut out = out::Out::new(out_spec, path.clone(), subtitles, sink, comp);
                out.limit = limit;
                outs.push(out);
                opened.push(n);
            }
            Err(e) => {
                let _ = std::fs::remove_file(path);
                if let Some(file) = wrote.get_mut(n) {
                    *file = Err(e);
                }
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let kept = pass.is_some();
    #[cfg(target_arch = "wasm32")]
    let kept = false;
    let mut result = all_failed(&paths, &wrote);
    if result.is_ok() {
        let drawn = write::frames(
            &mut renderer,
            &open,
            doc,
            comp_id,
            &span,
            &mut outs,
            audio_mix,
            tx,
            cancel,
            true,
            #[cfg(not(target_arch = "wasm32"))]
            pass,
        );
        result = drawn.map(|drawn| {
            for (n, file) in opened.into_iter().zip(drawn) {
                if let Some(slot) = wrote.get_mut(n) {
                    *slot = file;
                }
            }
        });
    }
    renderer.ledger().end_export();
    // The one way out of a run that did not finish. Its files are in a folder
    // of their own, which is the caller's to remove.
    if kept && result.is_err() {
        for out in &mut outs {
            out.sink.leave();
        }
    } else if result.is_err() || cancel.load(Ordering::Relaxed) {
        for out in &outs {
            out.sink.remove_written();
        }
    }
    result.map(|()| wrote)
}

fn all_failed(paths: &[PathBuf], wrote: &[Result<f64, String>]) -> Result<(), String> {
    if wrote.iter().any(Result::is_ok) {
        return Ok(());
    }
    let wrote = wrote.iter().map(|file| file.clone().map(|_| ()));
    out::verdict(&paths.iter().cloned().zip(wrote).collect::<Vec<_>>())
}
