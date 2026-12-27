use super::*;

fn finish_reading(media: Uuid, outcome: Option<Progress>) {
    if !running(media) {
        finish(media, outcome);
    }
}

fn running(media: Uuid) -> bool {
    let held = jobs().lock();
    held.is_ok_and(|held| held.running.as_ref().is_some_and(|(m, _)| *m == media))
}

pub(crate) fn run(job: Job, cancel: &AtomicBool) {
    let media = job.media;
    if !job.analyse && running(media) {
        return;
    }
    let finish = if job.analyse { finish } else { finish_reading };
    let key = job.key;
    let kind = job.kind;
    let dir = cache_dir();

    if let Some((fps, clip_frames, answer)) = key
        .zip(dir.as_deref())
        .and_then(|(key, d)| read_sidecar(d, key))
    {
        let lost = matches!(&answer, Answer::Planar(t) if t.frames.len() < clip_frames);
        if !(lost && job.analyse) && file(media, kind, fps, clip_frames, answer, cancel) {
            finish(media, Some(Progress::Done));
            return;
        }
    }
    if cancel.load(Ordering::Relaxed) {
        if job.analyse {
            finish(media, Some(Progress::Cancelled));
        }
        return;
    }
    if !job.analyse {
        finish(media, solved(media, 0).map(|_| Progress::Done));
        return;
    }

    match analyse(job, cancel, &|step| report(media, step)) {
        Ok((fps, clip_frames, answer)) => {
            if let (Some(key), Some(dir)) = (key, dir.as_deref()) {
                write_sidecar(dir, key, fps, clip_frames, &answer);
            }
            let done = file(media, kind, fps, clip_frames, answer, cancel);
            finish(
                media,
                Some(if done {
                    Progress::Done
                } else {
                    Progress::Cancelled
                }),
            );
        }
        Err(AnalysisError::Cancelled) => finish(media, Some(Progress::Cancelled)),
        Err(e) => finish(media, Some(Progress::Failed(e))),
    }
}

pub(super) fn if_open(cancel: &AtomicBool, publish: impl FnOnce()) -> bool {
    let Ok(_held) = jobs().lock() else {
        return false;
    };
    if cancel.load(Ordering::Relaxed) {
        return false;
    }
    publish();
    true
}

pub(super) fn file(
    id: Uuid,
    kind: JobKind,
    fps: f64,
    clip_frames: usize,
    answer: Answer,
    cancel: &AtomicBool,
) -> bool {
    match answer {
        Answer::Camera(solve) => {
            let solved = Solved::new(fps, clip_frames, *solve);
            if_open(cancel, || {
                if let Some(solved) = solved {
                    solves::put(id, solved);
                }
            })
        }
        Answer::Planar(track) => if_open(cancel, || publish_planar(id, fps, clip_frames, *track)),
        Answer::Points(tracks) => if_open(cancel, || {
            if let JobKind::TrackPoints(analysis) = kind {
                track_points::publish(
                    id,
                    Baked {
                        analysis,
                        fps,
                        frames: u32::try_from(clip_frames).unwrap_or(u32::MAX),
                        tracks,
                    },
                );
            }
        }),
        Answer::Bake(bytes) => unpack_bake(&bytes)
            .is_some_and(|baked| if_open(cancel, || bake_points::publish(id, baked))),
    }
}

pub(super) fn analyse(
    job: Job,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(f64, usize, Answer), AnalysisError> {
    let kind = job.kind;
    let focal = job.settings.focal();
    if let JobKind::TrackPoints(analysis) = kind {
        return follow_points(job, analysis, cancel, report);
    }
    let (fps, clip_frames, mut set, scale) = track_frames(job, cancel, report)?;

    report(Progress::Solving);
    let stop = || cancel.load(Ordering::Relaxed);

    if let JobKind::Points { regions } = kind {
        let first = set.frame_range().map_or(0, |(f, _)| f);
        let mut track = solve_points_cancellable(
            &set,
            first,
            regions.used(),
            regions.quad(),
            &regions.settings(),
            &stop,
        )
        .map_err(|e| match e {
            PlanarError::Cancelled => AnalysisError::Cancelled,
            other => AnalysisError::Planar(other),
        })?;
        rescale_planar(&mut track, scale);
        return Ok((fps, clip_frames, Answer::Planar(Box::new(track))));
    }
    if let JobKind::Planar { quad } = kind {
        let first = set.frame_range().map_or(0, |(f, _)| f);
        let mut track = solve_planar_cancellable(
            &set,
            first,
            quad,
            set.source_size(),
            &PlanarSettings::default(),
            &stop,
        )
        .map_err(|e| match e {
            PlanarError::Cancelled => AnalysisError::Cancelled,
            other => AnalysisError::Planar(other),
        })?;
        rescale_planar(&mut track, scale);
        return Ok((fps, clip_frames, Answer::Planar(Box::new(track))));
    }

    let pairs = select_keyframes(&set, &GeometrySettings::default());
    segment_dynamic_tracks(&mut set, &pairs, &SegmentSettings::default());
    let zooms = detect_zoom(&set, &ZoomSettings::default());
    let settings = SolveSettings {
        focal_px: focal.map(|mm| {
            let width = set.source_size().0 as f64;
            lumit_core::camera::zoom_for_focal(mm, lumit_core::camera::FILM_MM, width)
        }),
        ..SolveSettings::default()
    };
    let mut solve =
        solve_camera_cancellable(&set, &pairs, &zooms, &settings, &stop).map_err(|e| match e {
            SolveError::Cancelled => AnalysisError::Cancelled,
            other => AnalysisError::Solve(other),
        })?;
    rescale(&mut solve, scale);
    Ok((fps, clip_frames, Answer::Camera(Box::new(solve))))
}

const BAKE_BYTES: usize = 2 * bake_points::MAX_BYTES;

pub(super) fn pack_bake(baked: &bake_points::Baked) -> Option<Vec<u8>> {
    let body = bincode::serialize(&baked.stored()).ok()?;
    Some(lz4_flex::compress_prepend_size(&body))
}

fn unpack_bake(bytes: &[u8]) -> Option<bake_points::Baked> {
    let announced = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    if announced as usize > BAKE_BYTES {
        return None;
    }
    let body = lz4_flex::decompress_size_prepended(bytes).ok()?;
    bake_points::Baked::restored(&bincode::deserialize(&body).ok()?)
}

pub(super) fn is_bake_points(fx: &&EffectInstance) -> bool {
    fx.effect.match_name == bake_points::MATCH_NAME
}
pub(super) fn bake(
    doc: &Arc<Document>,
    comp_id: Uuid,
    layer_id: Uuid,
    effect: Uuid,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<bake_points::Baked, AnalysisError> {
    let find = |doc: &Arc<Document>| {
        let comp = doc.comp(comp_id)?;
        let layer = comp.layers.iter().find(|l| l.id == layer_id)?;
        let at = layer.effects.iter().position(|e| e.id == effect)?;
        Some((comp.frame_rate, comp.duration, layer.clone(), at))
    };
    let (rate, duration, layer, at) = find(doc).ok_or(AnalysisError::Unreadable)?;
    let fingerprint = doc
        .comp(comp_id)
        .and_then(|comp| bake_points::fingerprint(doc, comp, &layer, effect))
        .ok_or(AnalysisError::Unreadable)?;
    let first = rate.frame_at(layer.in_point).max(0);
    let end = rate
        .frame_at(layer.out_point)
        .min(rate.frame_at(lumit_core::time::CompTime(duration.0)));
    let span = usize::try_from(end.saturating_sub(first)).unwrap_or(0);
    if span == 0 {
        return Err(AnalysisError::NoFrames);
    }

    let mut staged = Document::clone(doc);
    if let Some(comp) = staged.comp_mut(comp_id) {
        comp.motion_blur.enabled = false;
        for l in &mut comp.layers {
            l.switches.solo = false;
            if l.id != layer_id {
                continue;
            }
            l.switches.visible = true;
            l.effects.truncate(at + 1);
            if let Some(mode) = l
                .effects
                .last_mut()
                .and_then(|e| e.params.iter_mut().find(|p| p.id == "mode"))
            {
                mode.value = EffectValue::Choice(bake_points::MODE_BYPASS);
            }
        }
    }
    let staged = Arc::new(staged);
    let (_, _, layer, _) = find(&staged).ok_or(AnalysisError::Unreadable)?;
    let comp = staged.comp(comp_id).ok_or(AnalysisError::Unreadable)?;
    let inst = layer.effects.last().ok_or(AnalysisError::Unreadable)?;

    let total = span.min(bake_points::MAX_FRAMES);
    let mut baked = bake_points::Baked::new(
        fingerprint,
        rate.fps(),
        first,
        u32::try_from(span).unwrap_or(u32::MAX),
    );
    let mut renderer: Option<crate::headless::HeadlessRenderer> = None;
    let mut held = 0usize;
    for k in 0..total {
        if cancel.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        report(Progress::Tracking { done: k, total });
        let frame = first.saturating_add(k as i64);
        let t = rate
            .time_of_frame(frame)
            .map_err(|_| AnalysisError::NoFrames)?
            .0
            .to_f64();
        let mut stream = match crate::build::points_input_at(&staged, comp, &layer, inst, t) {
            Some(stream) => stream,
            None => {
                let renderer = match &mut renderer {
                    Some(renderer) => renderer,
                    slot => {
                        let mut made = crate::headless::HeadlessRenderer::new()
                            .map_err(|_| AnalysisError::Unreadable)?;
                        made.sync_colour(&staged);
                        slot.insert(made)
                    }
                };
                crate::fxops::watch_points(Some(effect));
                let drawn =
                    renderer.render_rgba(&staged, comp_id, u64::try_from(frame).unwrap_or(0), 1.0);
                let seen = crate::fxops::take_watched_points();
                crate::fxops::watch_points(None);
                drawn.map_err(|_| AnalysisError::Unreadable)?;
                seen.unwrap_or_default()
            }
        };
        stream.keep_newest(bake_points::MAX_POINTS);
        match baked.push(&stream, bake_points::MAX_BYTES.saturating_sub(held)) {
            Some(added) => held += added,
            None => break,
        }
    }
    report(Progress::Tracking {
        done: baked.frames.len(),
        total,
    });
    baked.seal();
    Ok(baked)
}

const MAX_BLOBS: usize = 1000;

fn follow_points(
    job: Job,
    analysis: Analysis,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(f64, usize, Answer), AnalysisError> {
    let mut frames = (job.open)().ok_or(AnalysisError::Unreadable)?;
    let (total, width, height, fps) = frames.info();
    if total == 0 || width == 0 || height == 0 || fps <= 0.0 || !fps.is_finite() {
        return Err(AnalysisError::NoFrames);
    }
    let (w, h) = (width as usize, height as usize);

    let (across, down, per_bucket) =
        lumit_core::fx::effects::camera_track::density(analysis.density);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut features = Tracker::new(TrackSettings {
        grid: (across, down),
        per_bucket,
        quality: analysis.quality,
        min_separation: f64::from(analysis.spacing),
        half_window: (((analysis.window - 1.0) / 2.0).round().clamp(2.0, 31.0)) as usize,
        ..TrackSettings::default()
    });
    let mut blobs = BlobTracker::new(BlobSettings {
        threshold: analysis.threshold,
        invert: analysis.invert,
        min_area: f64::from(analysis.min_area),
        max_area: f64::from(analysis.max_area),
        max_move: f64::from(analysis.max_distance),
        max_blobs: MAX_BLOBS,
    });

    let (first, last) = frames_in(job.range, fps, total);
    let mut pushed = 0usize;
    for n in first..=last {
        if cancel.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        report(Progress::Tracking {
            done: n - first,
            total: last - first + 1,
        });
        let Some(luma) = frames.luma(n) else {
            break;
        };
        let plane = FramePlane::new(&luma, w, h).map_err(AnalysisError::Tracking)?;
        if analysis.blobs {
            blobs.push(n as i64, plane)
        } else {
            features.push(n as i64, plane, None)
        }
        .map_err(AnalysisError::Tracking)?;
        pushed += 1;
    }
    report(Progress::Tracking {
        done: pushed,
        total: last - first + 1,
    });

    let first = |frame: i64| u32::try_from(frame).unwrap_or(0);
    #[allow(clippy::cast_possible_truncation)]
    let tracks: Vec<Followed> = if analysis.blobs {
        blobs
            .finish()
            .iter()
            .map(|t| Followed {
                id: t.id,
                first: first(t.points.first().map_or(0, |p| p.frame)),
                at: t
                    .points
                    .iter()
                    .map(|p| [p.x as f32, p.y as f32, p.area as f32])
                    .collect(),
            })
            .collect()
    } else {
        features
            .finish()
            .tracks()
            .iter()
            .filter(|t| t.points.len() > 1)
            .map(|t| Followed {
                id: t.id,
                first: first(t.first_frame()),
                at: std::iter::once(1.0)
                    .chain(t.steps.iter().map(|s| s.ncc.clamp(0.0, 1.0)))
                    .zip(&t.points)
                    .map(|(ncc, p)| [p.x as f32, p.y as f32, ncc as f32])
                    .collect(),
            })
            .collect()
    };
    Ok((fps, total, Answer::Points(tracks)))
}
