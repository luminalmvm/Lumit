use super::*;
use crate::retained::ExportAnalyses;
use lumit_core::analysis::Points;

fn finish_reading(media: Uuid, outcome: Option<Progress>) {
    if !running(media) {
        finish(media, outcome);
    }
}

fn running(media: Uuid) -> bool {
    let held = jobs().lock();
    held.is_ok_and(|held| held.running.as_ref().is_some_and(|(m, _)| *m == media))
}

/// The whole of one job, on the analysis thread: read the sidecar, and only if
/// there is nothing there, track and solve.
pub(crate) fn run(job: Job, cancel: &AtomicBool) {
    let media = job.media;
    if !job.analyse && running(media) {
        return;
    }
    let finish = if job.analyse { finish } else { finish_reading };
    let key = job.key;
    let kind = job.kind;
    let dir = cache_dir();

    if let Some(Found {
        fps,
        clip_frames,
        answer,
        misfits,
    }) = dir.as_deref().and_then(|d| repair::filed(d, &job))
    {
        // A shape that was lost part way is looked for again when asked. A file
        // that held nothing readable is treated as no file.
        let lost = matches!(&answer, Answer::Planar(t) if t.frames.len() < clip_frames);
        if !(lost && job.analyse)
            && file_with(media, kind, fps, clip_frames, answer, misfits, cancel)
        {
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
        // A warm pass found nothing. That is not a failure and must not look
        // like one: nobody asked for this clip to be tracked.
        finish(media, solved(media, 0).map(|_| Progress::Done));
        return;
    }

    let found = match job.repair.clone() {
        Some(asked) => repair::run(job, asked, cancel),
        None => found(job, cancel, &|step| report(media, step)),
    };
    match found {
        Ok(Found {
            fps,
            clip_frames,
            answer,
            misfits,
        }) => {
            // Written before the store is filled, so a solve the interface can
            // see is a solve the next session will find (and never the other
            // way round). Cancellation writes nothing at all, which is what
            // makes a stopped run leave no trace. A **partial** solve is
            // cached like any other: it is the honest answer for that file at
            // those settings, and re-deriving it would only take the same
            // minutes to stop in the same place. A source with no key — a
            // nested comp — is filed nowhere and lives for the session.
            if let (Some(key), Some(dir)) = (key, dir.as_deref()) {
                if !misfits.is_empty() {
                    let list = Answer::Misfits(misfits.clone());
                    write_sidecar(dir, key.misfits(), fps, clip_frames, &list);
                }
                write_sidecar(dir, key, fps, clip_frames, &answer);
            }
            let done = file_with(media, kind, fps, clip_frames, answer, misfits, cancel);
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

pub(super) struct Found {
    pub fps: f64,
    pub clip_frames: usize,
    pub answer: Answer,
    pub misfits: Vec<(u32, f32)>,
}

#[cfg(test)]
pub(super) fn file(
    id: Uuid,
    kind: JobKind,
    fps: f64,
    clip_frames: usize,
    answer: Answer,
    cancel: &AtomicBool,
) -> bool {
    file_with(id, kind, fps, clip_frames, answer, Vec::new(), cancel)
}

fn file_with(
    id: Uuid,
    kind: JobKind,
    fps: f64,
    clip_frames: usize,
    answer: Answer,
    misfits: Vec<(u32, f32)>,
    cancel: &AtomicBool,
) -> bool {
    match answer {
        Answer::Tracks(_) | Answer::Misfits(_) => false,
        Answer::Camera(solve) => {
            let solved = Solved::new(fps, clip_frames, *solve);
            let solved = solved.map(|s| s.with_misfits(misfits));
            if_open(cancel, || {
                if let Some(solved) = solved {
                    solves::put(id, solved);
                }
            })
        }
        Answer::Planar(track) => if_open(cancel, || publish_planar(id, fps, clip_frames, *track)),
        Answer::Points(tracks) => if_open(cancel, || {
            // The rows it was analysed under come from the job and not from the
            // sidecar, so a file another project wrote is filed under this
            // project's own footage item.
            if let Some(baked) = followed(kind, fps, clip_frames, tracks) {
                track_points::publish(id, baked);
            }
        }),
        Answer::Bake(bytes) => unpack_bake(&bytes)
            .is_some_and(|baked| if_open(cancel, || bake_points::publish(id, baked))),
    }
}

fn followed(kind: JobKind, fps: f64, clip_frames: usize, tracks: Vec<Followed>) -> Option<Baked> {
    let JobKind::TrackPoints(analysis) = kind else {
        return None;
    };
    Some(Baked {
        analysis,
        fps,
        frames: u32::try_from(clip_frames).unwrap_or(u32::MAX),
        tracks,
    })
}

pub(crate) fn read(job: &Job, into: &mut ExportAnalyses, points: &mut Points) -> Option<()> {
    let Found {
        fps,
        clip_frames,
        answer,
        ..
    } = repair::filed(&cache_dir()?, job)?;
    let id = job.media;
    match answer {
        Answer::Tracks(_) | Answer::Misfits(_) => return None,
        Answer::Camera(solve) => {
            let solved = Solved::new(fps, clip_frames, *solve)?;
            solves::place(id, solved, &mut into.cameras);
        }
        Answer::Planar(track) => {
            let track = PlanarSolved {
                fps,
                clip_frames,
                track: *track,
            };
            into.planar.insert(id, Arc::new(track));
        }
        Answer::Points(tracks) => {
            let baked = followed(job.kind, fps, clip_frames, tracks)?;
            points.tracked.insert(id, Arc::new(baked));
        }
        Answer::Bake(bytes) => {
            points.baked.insert(id, Arc::new(unpack_bake(&bytes)?));
        }
    }
    Some(())
}

/// Decode, track, solve. The whole cost of an analysis, and — given the same
/// frames — a pure function of its inputs.
///
/// Separated from [`run`] so the engine tests can drive it directly with a
/// deterministic progress log, rather than racing a thread to observe one.
#[cfg(test)]
pub(super) fn analyse(
    job: Job,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(f64, usize, Answer), AnalysisError> {
    found(job, cancel, report).map(|f| (f.fps, f.clip_frames, f.answer))
}

fn found(job: Job, cancel: &AtomicBool, report: &dyn Fn(Progress)) -> Result<Found, AnalysisError> {
    let kind = job.kind;
    let focal = job.settings.focal();
    let plain = |(fps, clip_frames, answer)| Found {
        fps,
        clip_frames,
        answer,
        misfits: Vec::new(),
    };
    if let JobKind::TrackPoints(analysis) = kind {
        return follow_points(job, analysis, cancel, report).map(plain);
    }
    let (media, key) = (job.media, job.key);
    let (fps, clip_frames, mut set, scale) = track_frames(job, cancel, report)?;

    report(Progress::Solving);
    let stop = || cancel.load(Ordering::Relaxed);

    // The one branch by job kind, and it is here rather than anywhere earlier:
    // every line above this point is the same work whichever question is being
    // asked.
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
        return Ok(plain((fps, clip_frames, Answer::Planar(Box::new(track)))));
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
        return Ok(plain((fps, clip_frames, Answer::Planar(Box::new(track)))));
    }

    repair::Kept::of(fps, clip_frames, scale, &set).keep(media, key);
    let (solve, misfits) = solve_set(&mut set, focal, scale, cancel)?;
    Ok(Found {
        fps,
        clip_frames,
        answer: Answer::Camera(Box::new(solve)),
        misfits,
    })
}

pub(super) fn solve_set(
    set: &mut lumit_track::TrackSet,
    focal: Option<f64>,
    scale: f64,
    cancel: &AtomicBool,
) -> Result<(CameraSolve, Vec<(u32, f32)>), AnalysisError> {
    let stop = || cancel.load(Ordering::Relaxed);
    let pairs = select_keyframes(set, &GeometrySettings::default());
    segment_dynamic_tracks(set, &pairs, &SegmentSettings::default());
    let zooms = detect_zoom(set, &ZoomSettings::default());
    let settings = SolveSettings {
        focal_px: focal.map(|mm| {
            let width = set.source_size().0 as f64;
            lumit_core::camera::zoom_for_focal(mm, lumit_core::camera::FILM_MM, width)
        }),
        ..SolveSettings::default()
    };
    let mut solve =
        solve_camera_cancellable(set, &pairs, &zooms, &settings, &stop).map_err(|e| match e {
            SolveError::Cancelled => AnalysisError::Cancelled,
            other => AnalysisError::Solve(other),
        })?;
    let misfits = lumit_track::kept::misfits(set, &solve);
    rescale(&mut solve, scale);
    Ok((solve, misfits))
}

/// The most a bake's file may say it unpacks to: twice what a bake is
/// allowed to hold. A bake's frames are counted against
/// [`bake_points::MAX_BYTES`] at the size they are written, and the rest of
/// the file is under a megabyte, so every file this program wrote fits.
const BAKE_BYTES: usize = 2 * bake_points::MAX_BYTES;

/// A bake as its sidecar holds it: laid out for a compressor by
/// [`bake_points::Baked::stored`], then LZ4.
pub(super) fn pack_bake(baked: &bake_points::Baked) -> Option<Vec<u8>> {
    let body = bincode::serialize(&baked.stored()).ok()?;
    Some(lz4_flex::compress_prepend_size(&body))
}

/// The inverse. The size the file announces is checked before anything is
/// allocated for it, since the file's number is not this program's.
fn unpack_bake(bytes: &[u8]) -> Option<bake_points::Baked> {
    let announced = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    if announced as usize > BAKE_BYTES {
        return None;
    }
    let body = lz4_flex::decompress_size_prepended(bytes).ok()?;
    bake_points::Baked::restored(&bincode::deserialize(&body).ok()?)
}

pub(crate) fn refiled(job: &Job, bytes: &[u8]) -> Option<Vec<u8>> {
    let key = job.key?;
    if job.kind != JobKind::Bake {
        return decode(bytes, key).map(|_| bytes.to_vec());
    }
    let body = sidecar::unframe(bytes, MAGIC, FORMAT_VERSION)?;
    let mut record: Record = bincode::deserialize(body).ok()?;
    record.key = key.0;
    let body = bincode::serialize(&record).ok()?;
    matches!(record.answer, Answer::Bake(_)).then(|| sidecar::frame(MAGIC, FORMAT_VERSION, &body))
}

pub(super) fn is_bake_points(fx: &&EffectInstance) -> bool {
    fx.effect.match_name == bake_points::MATCH_NAME
}
/// The whole of one bake, on the analysis thread: every frame of the layer's
/// span inside the composition, and the stream wired into the effect at each.
///
/// Each frame is asked of the draw builder first, which answers without
/// drawing anything for every stream it can work out. A stream whose points
/// depend on a picture is not one of those. For that the frame is drawn, on a
/// renderer this thread owns so the Viewer's is left alone, and the stream is
/// read as the walk hands it to the effect.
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

    // What the frames are made from: the document with this effect on Bypass,
    // so it is handed the live stream whatever bake is in hand, and with
    // nothing after it on the layer, which no stream above could depend on.
    // The layer is shown and nothing is soloed, so a walk reaches it, and
    // there is no motion blur, so the one walk is at the frame's own moment.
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

/// A Track points analysis: every frame of the clip through the feature
/// tracker or the blob tracker, and each followed point's whole path back.
///
/// [`track_frames`] is not reused because it stops where a camera solve would
/// have nothing to stand on, and there is no solve here: a frame with three
/// points on it is three points.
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

    // The Camera track's own mapping of Feature density, and the tracker's
    // defaults for everything the effect has no row for.
    let (across, down, per_bucket) =
        lumit_core::fx::effects::camera_track::density(analysis.density);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut features = Tracker::new(TrackSettings {
        grid: (across, down),
        per_bucket,
        quality: analysis.quality,
        min_separation: f64::from(analysis.spacing),
        // The row is the whole window, which is twice this and one more.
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

    // The answer stays the clip's length, which is what a layer's frame is
    // looked up against, and the span is only how far the progress runs.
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
            features.push(n as i64, plane)
        }
        .map_err(AnalysisError::Tracking)?;
        pushed += 1;
    }
    report(Progress::Tracking {
        done: pushed,
        total: last - first + 1,
    });

    // The frames are numbered from nought, so a first frame always fits.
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
            // A feature seen on one frame and lost on the next was never
            // followed anywhere. Empty buckets throw up a few of those every
            // frame, and they would only flicker.
            .filter(|t| t.points.len() > 1)
            .map(|t| Followed {
                id: t.id,
                first: first(t.first_frame()),
                // How well the patch still matched the one the track began
                // with. The first frame is that patch, so it matches fully.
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
