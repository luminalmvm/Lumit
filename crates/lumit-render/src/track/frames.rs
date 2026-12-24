use super::*;
use lumit_track::moving::MovingRegion;

/// The region that follows what a planar or point track follows, and none for a
/// job that is not confined to one.
fn moving_region(kind: JobKind, first: i64, size: (usize, usize)) -> Option<MovingRegion> {
    match kind {
        JobKind::Planar { quad } => Some(MovingRegion::surface(
            first,
            quad,
            size,
            PlanarSettings::default(),
        )),
        JobKind::Points { regions } => Some(MovingRegion::points(
            first,
            regions.used(),
            regions.quad(),
            regions.settings(),
        )),
        JobKind::Camera | JobKind::TrackPoints(_) | JobKind::Bake => None,
    }
}

/// The decode-and-follow half: every frame of the clip through the tracker, one
/// at a time, with the frame loop as the cancellation seam.
///
/// Separate from the solve because it is the half that reads pixels, and so the
/// half whose claims — the mask exclusion, the progress readings — are about
/// tracks rather than about cameras.
///
/// **It can stop before the end of the clip**, and the set it hands back then
/// covers only the span that worked (`(fps, the span's frame count, the
/// tracks, the scale they were measured at)`). Two things end a run early and they are reported the same way,
/// because they mean the same thing to everything downstream: the frames stop
/// arriving ([`LumaFrames::luma`] answering `None`), or the tracking itself
/// fails — fewer than [`MIN_CARRIED`] tracks carrying across a frame boundary.
/// The frames after such a boundary are dropped rather than solved: they are
/// not a poorer answer, they are no answer, and half a shot honestly measured
/// is worth more than a whole one with an invented tail.
pub(super) fn track_frames(
    job: Job,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(f64, usize, lumit_track::TrackSet, f64), AnalysisError> {
    let mut frames = (job.open)().ok_or(AnalysisError::Unreadable)?;
    let (clip, width, height, fps) = frames.info();
    if clip == 0 || width == 0 || height == 0 || fps <= 0.0 || !fps.is_finite() {
        return Err(AnalysisError::NoFrames);
    }
    let (w, h) = (width as usize, height as usize);
    // A limited run is a whole answer when it reaches the end of its span, so
    // the span is the length the answer is measured against.
    let (first, last) = frames_in(job.range, fps, clip);
    let total = last - first + 1;

    let mut tracker = Tracker::new(job.settings.tracker());
    // A still mask is flattened once for the whole run; a keyed one is
    // re-flattened per frame, below. Per frame rather than per span because a
    // path flatten is a few hundred line segments off a handful of cubics —
    // microseconds — against a pyramid build and several hundred KLT solves for
    // the same frame, which are milliseconds. A span table would be a second
    // thing to keep honest about where the shape actually is, to save a cost
    // that does not show.
    let still = !job.masks.animated();
    let mut moving = moving_region(job.kind, first as i64, (w, h));
    let mut pushed = 0usize;
    let mut severed: Option<i64> = None;
    for n in first..=last {
        // The frame loop is the cancellation seam (docs/14 §1.4): one check per
        // frame, and the crate being driven owns no long uninterruptible run of
        // its own.
        if cancel.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        report(Progress::Tracking {
            done: n - first,
            total,
        });
        let Some(luma) = frames.luma(n) else {
            break;
        };
        if let Some(moving) = &moving {
            let regions = std::iter::once(moving.region());
            tracker.set_masks(regions.chain(job.masks.drawn(n as f64 / fps)).collect());
        } else if n == first || !still {
            // Source frame `n` shows at layer time `n / fps`, which is the
            // clock the mask's keys are on (see [`MaskTrack`]).
            tracker.set_masks(job.masks.at(n as f64 / fps));
        }
        let plane = FramePlane::new(&luma, w, h).map_err(AnalysisError::Tracking)?;
        tracker
            .push(n as i64, plane, None)
            .map_err(AnalysisError::Tracking)?;
        // Nothing carries into the first frame, so there is nothing to judge
        // until the second one. A shape needs fewer than a camera does, and
        // says itself when it is lost.
        if moving.is_none() && n > first && tracker.carried_count() < MIN_CARRIED {
            severed = Some(n as i64);
            break;
        }
        if !moving.as_mut().is_none_or(|m| m.follow(&tracker, n as i64)) {
            break;
        }
        pushed += 1;
    }
    report(Progress::Tracking {
        done: pushed,
        total,
    });
    let mut set = tracker.finish();
    if let Some(n) = severed {
        // The failing frame itself is dropped with everything after it: the
        // last frame anything is known about is the one before the boundary
        // that nothing crossed.
        set.truncate(n - 1);
    }
    Ok((fps, total, set, frames.analysis_scale()))
}
