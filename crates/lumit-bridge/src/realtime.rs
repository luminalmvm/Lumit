//! The realtime preview-tier controller, wired into the Viewer render path.
//!
//! # In plain terms
//!
//! During playback the machine may not keep up at full resolution. The realtime
//! controller watches how long frames actually take and, when they get too slow
//! for the frame budget, drops the preview to a coarser resolution (Full → Half
//! → Third → Quarter); when frames are comfortably fast for a sustained stretch
//! it earns the resolution back — quick to worsen, slow to improve, so the
//! picture never flickers between qualities. That decision core is
//! [`lumit_eval::schedule::RealtimeController`], already built and tested; it was
//! historically unwired. This module runs one instance for the session
//! and connects it to the bridge's pull-model rendering.
//!
//! The fit to the pull model: the Viewer render path measures the wall-clock
//! cost of each *genuine* GPU render (a cache hit is not a render, so it is not
//! measured) and reports it here via [`observe`]. The controller updates its
//! smoothed cost and picks the tier. Dart reads the tier back with
//! [`current`] (exposed as the `playback_tier` op) to show the Viewer readout
//! and, in **Auto** resolution mode, to choose the scale for the next frame.
//!
//! Manual override (the resolution picker set to Half/Third/Quarter rather than
//! Auto) is a Dart-side decision: Dart simply passes its chosen scale to the
//! render and ignores the tier. So it does not corrupt the controller, [`observe`]
//! only feeds a cost when the render was issued at the controller's *own* tier
//! scale (an Auto render). A manual render at a different scale is measured for
//! nothing — the controller keeps modelling the Auto tier. [`reset`] restarts the
//! controller (Dart calls it when playback stops, the comp changes, or the user
//! switches back to Auto), so a fresh run starts optimistic at Full.

use lumit_eval::schedule::{RealtimeController, COARSEST_TIER, FINEST_TIER};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

/// The session-lifetime controller behind its own lock (independent of the
/// document and renderer locks — reading the tier never blocks an edit).
static CONTROLLER: OnceLock<Mutex<RealtimeController>> = OnceLock::new();

fn with_controller<R>(f: impl FnOnce(&mut RealtimeController) -> R) -> R {
    let mutex = CONTROLLER.get_or_init(|| Mutex::new(RealtimeController::new()));
    let mut guard = mutex.lock().unwrap_or_else(|poison| poison.into_inner());
    f(&mut guard)
}

/// The preview divisor for a tier (1 = Full, 2 = Half, 3 = Third, 4 = Quarter)
/// as a render scale (`1.0 / tier`). The one mapping Dart and the render path
/// share, so "am I rendering at the controller's tier?" is one comparison.
pub(crate) fn tier_scale(tier: u32) -> f32 {
    1.0 / tier.clamp(FINEST_TIER, COARSEST_TIER) as f32
}

/// Whether the user has asked for live drags to be rendered at the Viewer's own
/// resolution — Settings → Performance, and off by default.
///
/// The switch exists because a coarse drag is a trade, not a truth: it
/// buys a picture that keeps up with the pointer by giving up sharpness, and
/// somebody with a fast card and a light composition is paying the price
/// without needing to. Off is still the default, because the machine that
/// cannot afford full-resolution drags is the one that cannot tell you so.
///
/// An atomic rather than a seat in the controller's lock: it is read on every
/// drag frame and written twice a session, and it has nothing to do with what
/// the controller is measuring.
static FULL_RES_DRAGS: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_full_res_drags(on: bool) {
    FULL_RES_DRAGS.store(on, Ordering::Relaxed);
}

pub(crate) fn full_res_drags() -> bool {
    FULL_RES_DRAGS.load(Ordering::Relaxed)
}

/// The divisor limit is shared by adaptive playback, scrubbing and live edits.
/// Zero uses each controller's default. One keeps the chosen Viewer size.
static DRAG_LIMIT: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_drag_limit(divisor: u32) {
    let limit = match divisor {
        1 | 2 | 4 | 8 | 16 => divisor,
        _ => 0,
    };
    if DRAG_LIMIT.swap(limit, Ordering::Relaxed) != limit {
        reset();
    }
}

pub(crate) fn playback_limit() -> u32 {
    match drag_limit() {
        0 => COARSEST_TIER,
        limit => limit.min(COARSEST_TIER),
    }
}

pub(crate) fn drag_limit() -> u32 {
    DRAG_LIMIT.load(Ordering::Relaxed)
}

/// **Wireframe while dragging** (Settings → Performance, off by default): a
/// drag frame draws every layer as the outline of its rectangle, with no
/// effects, styles, mattes or motion blur, placed exactly as the frame places
/// it, and the release draws the real frame. After Effects CS6's Wireframe
/// fast preview.
static WIREFRAME_DRAGS: AtomicBool = AtomicBool::new(false);

/// **Live Update** (the Viewer's switch, on by default): off, a drag draws no
/// frame at all, and the Viewer keeps the last one until the release commits,
/// as After Effects' Live Update switch.
static LIVE_UPDATE: AtomicBool = AtomicBool::new(true);

pub(crate) fn set_wireframe_drags(on: bool) {
    WIREFRAME_DRAGS.store(on, Ordering::Relaxed);
}

pub(crate) fn wireframe_drags() -> bool {
    WIREFRAME_DRAGS.load(Ordering::Relaxed)
}

pub(crate) fn set_live_update(on: bool) {
    LIVE_UPDATE.store(on, Ordering::Relaxed);
}

pub(crate) fn live_update() -> bool {
    LIVE_UPDATE.load(Ordering::Relaxed)
}

/// **Decode footage at shown size** (Settings → Performance), on by default: a
/// plain 2D footage layer shown smaller than its own size is decoded for the
/// preview no larger than it is shown (`lumit_core::shown_size`). Export
/// never reads this.
static SHOWN_SIZE: AtomicBool = AtomicBool::new(true);

pub(crate) fn set_decode_at_shown_size(on: bool) {
    SHOWN_SIZE.store(on, Ordering::Relaxed);
}

pub(crate) fn decode_at_shown_size() -> bool {
    SHOWN_SIZE.load(Ordering::Relaxed)
}

/// Strip a drag frame's document down to what a wireframe shows: no effect,
/// style, matte or motion blur on any layer, every layer blended Normal, so
/// each one's outline is drawn where it sits and nothing hides or gates it.
/// The document is the drag's own clone; the project is untouched.
pub(crate) fn wireframe_document(document: &mut lumit_core::model::Document) {
    for item in &mut document.items {
        let lumit_core::model::ProjectItem::Composition(comp) = item else {
            continue;
        };
        for layer in &mut std::sync::Arc::make_mut(comp).layers {
            lumit_core::planes::sources::each_stack_mut(layer, &mut |stack| {
                stack.iter_mut().for_each(|fx| fx.enabled = false);
            });
            layer.styles.iter_mut().for_each(|fx| fx.enabled = false);
            layer.matte = None;
            layer.switches.motion_blur = false;
            layer.blend = lumit_core::model::BlendMode::default();
        }
    }
}

/// Drop every Lens flare in `document` to Draft for a drag frame. The flare
/// renders about 6 times faster there, and the committed frame after the drag
/// is drawn at its own quality. Left alone with full-resolution drags, which
/// render a drag exactly as a committed frame.
pub(crate) fn draft_flares(document: &mut lumit_core::model::Document) {
    if FULL_RES_DRAGS.load(Ordering::Relaxed) {
        return;
    }
    for item in &mut document.items {
        let lumit_core::model::ProjectItem::Composition(comp) = item else {
            continue;
        };
        if !comp
            .effects()
            .any(|fx| fx.effect.match_name == "lens_flare")
        {
            continue;
        }
        for fx in std::sync::Arc::make_mut(comp).effects_mut() {
            if fx.effect.match_name != "lens_flare" {
                continue;
            }
            if let Some(quality) = fx.params.iter_mut().find(|p| p.id == "quality") {
                quality.value = lumit_core::model::EffectValue::Choice(0);
            }
        }
    }
}

/// Report one genuine render's measured `cost_secs` at frame rate `fps`, but
/// only when it was issued at the controller's own tier scale (an Auto render) —
/// a manual render at a different `scale` is not the controller's business and
/// is ignored, so it cannot mislead the model. Returns the tier in force after
/// the report (unchanged on an ignored cost). Called only from the render path
/// (the `render` feature); the tier read-back ops compile in every build.
pub(crate) fn observe(cost_secs: f64, fps: f64, scale: f32) -> u32 {
    with_controller(|c| {
        let limit = playback_limit();
        if limit == FINEST_TIER {
            return FINEST_TIER;
        }
        let expected = tier_scale(c.tier());
        // A small tolerance: Dart's Auto scale is derived from the same
        // `tier_scale`, so an exact match is expected, but float equality is
        // fragile — accept anything within half a tier step.
        if (scale - expected).abs() <= 0.01 {
            c.record_limited(cost_secs, fps, limit)
        } else {
            c.tier()
        }
    })
}

/// The tier currently in force (1..=4).
pub(crate) fn tier() -> u32 {
    with_controller(|c| c.tier().min(playback_limit()))
}

/// Restart the controller — optimistic at Full again. Called when playback
/// stops, the composition changes, or the user switches back to Auto, so a fresh
/// run does not inherit a stale tier.
pub(crate) fn reset() {
    with_controller(|c| *c = RealtimeController::new());
}
