use super::*;

pub(super) fn report(instance: Uuid, step: Progress) {
    if let Ok(mut held) = jobs().lock() {
        if !closed(&held, instance) {
            held.progress.insert(instance, step);
        }
    }
}

/// Take the job off the running slot and publish its outcome. `None` **forgets**
/// the instance: a warm pass that found nothing has nothing to say about it.
pub(super) fn finish(instance: Uuid, outcome: Option<Progress>, owns_slot: bool) {
    if let Ok(mut held) = jobs().lock() {
        if closed(&held, instance) {
            if owns_slot {
                held.running = None;
            }
            return;
        }
        let running = held.running.as_ref().is_some_and(|(i, _)| *i == instance);
        if running && !owns_slot {
            return;
        }
        if running {
            held.running = None;
        }
        match outcome {
            Some(step) => held.progress.insert(instance, step),
            None => held.progress.remove(&instance),
        };
    }
}

/// The whole of one job, on the propagation thread: read the sidecar, and only
/// if there is nothing there, propagate.
pub(crate) fn run(job: RotoJob, cancel: &AtomicBool) {
    let instance = job.instance;
    let owns_slot = job.propagate;
    let key = job.key;
    let dir = cache_dir();

    let found = dir.as_deref().filter(|_| !job.rereads());
    if let Some((from, hit)) = found.and_then(|d| {
        let from = filed::filed(d, &job).or_else(|| filed::lent(d, &job))?;
        Some((from, read_sidecar(d, from)?))
    }) {
        filed::note(key, from);
        // A whole run answers anybody, and a partial one answers a warm pass
        // and a stop-after ask it already reaches. A **Propagate** over a
        // partial run falls through instead: the resume §6 promises, with the
        // file's own frames lent back by chain hash — a cancelled or
        // stopped-early run used to answer `Done` here and never carry on.
        let satisfied = match (job.stop_after, job.range) {
            (Some(s), _) => hit.chain(s).is_some(),
            (None, Some((first, last))) => {
                let end = i64::try_from(hit.clip_frames).unwrap_or(i64::MAX) - 1;
                hit.first_frame <= first.max(0) && hit.last_frame >= last.min(end)
            }
            (None, None) => !hit.is_partial(),
        };
        if !job.propagate || satisfied {
            store(instance, hit, owns_slot, cancel);
            if owns_slot {
                finish(instance, Some(Progress::Done), true);
            }
            return;
        }
    }
    if !job.propagate {
        // A warm pass found nothing. That is not a failure and must not look
        // like one: nobody asked for this shot to be cut.
        finish(instance, None, owns_slot);
        return;
    }

    match propagate(job, cancel, &|step| report(instance, step)) {
        Ok((run, cancelled)) => {
            // Written before the store is filled, so a run the interface can see
            // is a run the next session will find. A **cancelled** run is
            // cached like any other: its frames are correct and correctly
            // named, and re-deriving them would take the same minutes to reach
            // the same place.
            if let (Some(key), Some(dir)) = (key, dir.as_deref()) {
                write_sidecar(dir, key, &run);
                filed::note(Some(key), key);
            }
            store(instance, run, owns_slot, cancel);
            finish(
                instance,
                Some(if cancelled {
                    Progress::Cancelled
                } else {
                    Progress::Done
                }),
                owns_slot,
            );
        }
        Err(e) => finish(instance, Some(Progress::Failed(e)), owns_slot),
    }
}

/// Every tap deciding frame `frame`, gathered into one question: the points in
/// document order and a label each.
///
/// One question rather than one per prompt, because that is how the model is
/// asked: a second tap **refines** the first rather than proposing a second
/// subject, and running the decoder twice would throw the first answer away. A
/// prompt whose labels do not match its points reads the missing ones as taps
/// on the subject, which is the tasteful default a bad file gets (docs/14 §4).
pub(super) fn prompt_at(block: &RotoBlock, frame: i64) -> (Vec<(f32, f32)>, Vec<u8>) {
    let mut points = Vec::new();
    let mut labels = Vec::new();
    for prompt in block.contributing_prompts(frame) {
        for (at, point) in prompt.points.iter().enumerate() {
            points.push(*point);
            labels.push(prompt.labels.get(at).copied().unwrap_or(1));
        }
    }
    (points, labels)
}

/// The document's stroke, as the arithmetic crate wants it. Two types for one
/// idea, because `lumit-core` sits below `lumit-roto` and may not depend on it
/// (docs/05 §1.1) — the split the Camera track's density table already takes.
pub(super) fn to_engine(stroke: &lumit_core::roto::RotoStroke) -> RotoStroke {
    RotoStroke {
        id: stroke.id,
        points: stroke.points.clone(),
        radius: stroke.radius,
        kind: match stroke.kind {
            RotoStrokeKind::Foreground => StrokeKind::Foreground,
            RotoStrokeKind::Background => StrokeKind::Background,
            RotoStrokeKind::Refine => StrokeKind::Refine,
        },
        frame: stroke.frame,
    }
}

pub(super) fn to_rgb(rgba: &[u8], out: &mut Vec<f32>) {
    out.clear();
    out.reserve(rgba.len() / 4 * 3);
    for px in rgba.chunks_exact(4) {
        out.push(f32::from(px[0]) / 255.0);
        out.push(f32::from(px[1]) / 255.0);
        out.push(f32::from(px[2]) / 255.0);
    }
}

pub(super) fn flow_settings(settings: RotoSettings) -> lumit_flow::FlowSettings {
    lumit_flow::FlowSettings {
        divisor: lumit_core::fx::effects::roto_brush::flow_divisor(settings.flow_resolution),
        smoothness: settings.flow_smoothness,
        ..lumit_flow::FlowSettings::default()
    }
}

pub(super) fn solver_settings(settings: RotoSettings) -> lumit_roto::RotoSettings {
    lumit_roto::RotoSettings {
        guide_radius: settings.refine_radius.clamp(0.0, 256.0) as u32,
        ..lumit_roto::RotoSettings::default()
    }
}

/// Decode, cut, carry. The whole cost of a propagation, and — given the same
/// frames — a pure function of its inputs.
///
/// Separated from [`run`] so the engine tests can drive it directly with a
/// deterministic progress log, rather than racing a thread to observe one.
/// Answers `(the run, whether it was cancelled)`: a cancelled run is an answer,
/// not an error.
pub(super) fn propagate(
    job: RotoJob,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(RotoRun, bool), RotoFailure> {
    let base = job.block.base_frame.ok_or(RotoFailure::NoBaseFrame)?;
    let rereads = job.rereads();
    let mut frames = (job.open)().ok_or(RotoFailure::Unreadable)?;
    let (count, width, height, fps) = frames.info();
    if count == 0 || width == 0 || height == 0 {
        return Err(RotoFailure::NoFrames);
    }
    let last_index = i64::try_from(count.saturating_sub(1)).unwrap_or(i64::MAX);
    let base = base.clamp(0, last_index);
    let stop = job.stop_after.map(|f| f.clamp(0, last_index));
    let (first, last) = job.range.map_or((0, last_index), |(a, b)| {
        (a.min(base).max(0), b.max(base).min(last_index))
    });
    let total = usize::try_from(last - first + 1).unwrap_or(count);

    // The flow engine, and the one refusal only it can answer. `new_auto` opens
    // a headless device of its own; a build with no GPU flow degrades to the CPU
    // oracle, which is exactly what this job may not use (§8). Not opened at all
    // when no step could need a warp — a stop-after run ending at the base, or a
    // one-frame clip — which is why the release-time solve of the scribbled base
    // frame works on a machine with no GPU flow.
    let needs_flow = first < last && stop != Some(base);
    let mut flow = needs_flow.then(lumit_flow::FlowEngine::new_auto);
    if let Some(engine) = &flow {
        if !engine.backend().starts_with("dis-gpu") {
            return Err(RotoFailure::FlowUnavailable);
        }
    }
    let flow_set = flow_settings(job.settings);

    let dir = cache_dir();
    let lend = match (job.key, dir.as_deref()) {
        (Some(key), Some(d)) if !rereads => lendable(d, key, (width, height)),
        _ => HashMap::new(),
    };

    let mut solver = RotoSolver::new(solver_settings(job.settings));
    let mut seeds = Seeds::new(width, height).map_err(|_| RotoFailure::NoFrames)?;
    let mut rgb: Vec<f32> = Vec::new();
    let n = (width as usize) * (height as usize);
    let mut matte = vec![0f32; n];
    let mut records: Vec<FrameRecord> = Vec::new();
    let mut reused = 0usize;
    let mut cancelled = false;

    // The base frame first: both directions start from its answer.
    let base_chain = chain_hash(&job.block, job.settings, base).ok_or(RotoFailure::NoBaseFrame)?;
    let mut made_with = String::new();
    let base_plane = match lend.get(&base_chain) {
        Some((record, from)) => {
            reused += 1;
            // Carried off the file the base frame came out of. A resume, or a
            // correction on a later frame, lends the base rather than cutting
            // it again, and without this the record of which pack seeded the
            // matte would be blanked on the first such press.
            made_with = from.to_string();
            expand(record, width, height)
        }
        None => {
            let rgba = frames.rgba(base as usize).ok_or(RotoFailure::NoFrames)?;
            let strokes: Vec<RotoStroke> = job
                .block
                .contributing(base)
                .into_iter()
                .map(to_engine)
                .collect();
            // The prompt, when the seed row asks for one: the model proposes
            // the subject and the strokes are stamped over its answer, so the
            // user still outranks the machine per pixel, the rule the warped
            // seeds already follow (docs/impl/addons.md §6.2).
            let taps = prompt_at(&job.block, base);
            let base_field = if job.settings.segments() && !taps.0.is_empty() {
                let mut model = (job.model)()?;
                model.embed(&rgba, width, height)?;
                let mask = model.mask(&taps.0, &taps.1)?;
                made_with = model.made_with();
                let mut field = Seeds::new(width, height).map_err(|_| RotoFailure::NoFrames)?;
                lumit_roto::warp::mask_seeds(&mask, width, height, &mut field)
                    .map_err(|_| RotoFailure::NoSeeds)?;
                field.stamp_all(&strokes);
                field
            } else {
                base_seeds(width, height, &strokes).map_err(|_| RotoFailure::NoSeeds)?
            };
            to_rgb(&rgba, &mut rgb);
            let frame = FrameRgb::new(&rgb, width, height).map_err(|_| RotoFailure::NoFrames)?;
            solver
                .solve(frame, &base_field, &mut matte)
                .map_err(|_| RotoFailure::NoSeeds)?;
            to_gray8(&matte)
        }
    };
    records.push(record_of(base, base_chain, &base_plane, width, height));
    report(Progress::Solving {
        done: 1,
        total,
        reused,
    });

    // Then outward, one direction at a time (docs/impl/roto.md §3).
    let mut done = 1usize;
    // Refilled by each solved frame, as `rgb` and `matte` are.
    let mut interleaved: Vec<f32> = Vec::with_capacity(n * 2);
    let mut prev_f: Vec<f32> = Vec::with_capacity(n);
    let validity = vec![1u8; n];
    for direction in [1i64, -1] {
        // A stop-after run solves only toward its frame, and copies the other
        // side as far as an earlier run can lend it.
        let copy_only = stop.is_some_and(|s| (s - base).signum() != direction);
        let mut prev_plane = base_plane.clone();
        let mut prev_rgba: Option<Vec<u8>> = None;
        let mut cursor = base;
        loop {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let next = cursor + direction;
            if next < first || next > last {
                break;
            }
            let Some(chain) = chain_hash(&job.block, job.settings, next) else {
                break;
            };
            if let Some((record, _)) = lend.get(&chain) {
                // **Copied, not re-solved.** No decode, no flow, no sweep —
                // which is what makes a correction at frame 200 cost a hundred
                // solves rather than three hundred.
                prev_plane = expand(record, width, height);
                records.push(record.clone());
                reused += 1;
                prev_rgba = None;
            } else if copy_only {
                break;
            } else {
                let previous = match prev_rgba.take() {
                    Some(bytes) => bytes,
                    None => match frames.rgba(cursor as usize) {
                        Some(bytes) => bytes,
                        None => break,
                    },
                };
                let Some(current) = frames.rgba(next as usize) else {
                    break;
                };
                if previous.len() != n * 4 || current.len() != n * 4 {
                    break;
                }
                let a = lumit_flow::to_gray(&previous, width as usize, height as usize);
                let b = lumit_flow::to_gray(&current, width as usize, height as usize);
                // `a → b` is previous → next; the field a backward warp of the
                // *next* frame needs is `b → a`, and its confidence is measured
                // with the forward field as the reference.
                // Unreachable without an engine — `needs_flow` covers every
                // path that solves — but a break is honest where a panic is
                // not (docs/14).
                let Some(engine) = flow.as_mut() else {
                    break;
                };
                let (fwd, bwd) = engine.flow_pair_with(&a, &b, &flow_set);
                let conf = lumit_flow::confidence(&bwd, &fwd);
                let (u, v, conf) =
                    lumit_flow::field_to_size(&bwd, &conf, width as usize, height as usize);
                interleaved.clear();
                for i in 0..n {
                    interleaved.push(u.get(i).copied().unwrap_or(0.0));
                    interleaved.push(v.get(i).copied().unwrap_or(0.0));
                }
                prev_f.clear();
                prev_f.extend(prev_plane.iter().map(|&b| f32::from(b) / 255.0));
                let field = FlowField::new(&interleaved, &validity, &conf, width, height)
                    .map_err(|_| RotoFailure::NoFrames)?;
                if lumit_roto::warp::warp_and_seed(
                    &prev_f,
                    &field,
                    solver_settings(job.settings).confidence_floor,
                    &mut seeds,
                )
                .is_err()
                {
                    break;
                }
                // The frame's own corrections outrank the warped seeds, per
                // pixel, which is how the user outranks the machine.
                let corrections: Vec<RotoStroke> = job
                    .block
                    .strokes
                    .iter()
                    .filter(|s| s.frame == next)
                    .map(to_engine)
                    .collect();
                seeds.stamp_all(&corrections);
                to_rgb(&current, &mut rgb);
                let Ok(frame) = FrameRgb::new(&rgb, width, height) else {
                    break;
                };
                if solver.solve(frame, &seeds, &mut matte).is_err() {
                    // No seed of one kind survived — the subject left the
                    // frame, or the flow trusted nothing. The span ends here
                    // rather than inventing an answer.
                    break;
                }
                prev_plane = to_gray8(&matte);
                records.push(record_of(next, chain, &prev_plane, width, height));
                prev_rgba = Some(current);
            }
            cursor = next;
            done += 1;
            report(Progress::Solving {
                done,
                total,
                reused,
            });
            if stop == Some(cursor) {
                // The frame the release asked for is filed; Propagate is the
                // road to the rest of the shot.
                break;
            }
        }
        if cancelled {
            break;
        }
    }

    let have: std::collections::HashSet<i64> = records.iter().map(|r| r.frame).collect();
    let still = |r: &&FrameRecord| {
        !have.contains(&r.frame) && chain_hash(&job.block, job.settings, r.frame) == Some(r.chain)
    };
    records.extend(lend.values().map(|(r, _)| r).filter(still).cloned());
    records.sort_by_key(|r| r.frame);
    let first_frame = records.first().map_or(base, |r| r.frame);
    let last_frame = records.last().map_or(base, |r| r.frame);
    Ok((
        RotoRun {
            width,
            height,
            fps,
            clip_frames: count,
            first_frame,
            last_frame,
            made_with,
            records,
            warm: Mutex::new(Vec::new()),
        },
        cancelled,
    ))
}

pub(super) fn to_gray8(matte: &[f32]) -> Vec<u8> {
    matte
        .iter()
        .map(|a| (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        .collect()
}

pub(super) fn record_of(
    frame: i64,
    chain: [u8; 32],
    plane: &[u8],
    width: u32,
    height: u32,
) -> FrameRecord {
    let (bbox, lz4) = shrink(plane, width, height);
    FrameRecord {
        frame,
        chain,
        bbox,
        lz4,
    }
}

fn closed(held: &Jobs, instance: Uuid) -> bool {
    held.running
        .as_ref()
        .is_some_and(|(id, flag)| *id == instance && flag.load(Ordering::Relaxed))
        && !held.progress.contains_key(&instance)
}

pub(super) fn store(instance: Uuid, run: RotoRun, owns_slot: bool, cancel: &AtomicBool) {
    let Ok(mut held) = jobs().lock() else {
        return;
    };
    if closed(&held, instance) {
        return;
    }
    if !owns_slot {
        if cancel.load(Ordering::Relaxed)
            || held.running.as_ref().is_some_and(|(id, _)| *id == instance)
        {
            return;
        }
        held.progress.insert(instance, Progress::Done);
    }
    publish(instance, run);
}

pub(super) fn warm(jobs: Vec<RotoJob>) {
    if jobs.is_empty() {
        return;
    }
    let Ok(pending) = super::jobs().lock().map(|mut held| {
        jobs.into_iter()
            .map(|job| {
                let flag = held.warming.register(job.instance);
                (job, flag)
            })
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("lumit-roto-warm".into())
        .spawn(move || {
            for (mut job, flag) in pending {
                let running = || super::jobs().lock().ok()?.running.clone();
                if !crate::retained::settled(job.instance, &flag, running) {
                    continue;
                }
                job.propagate = false;
                run(job, &flag);
            }
        });
}
