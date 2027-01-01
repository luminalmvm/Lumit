//! Composited-comp rendering for the Viewer — gated behind the `render` feature.
//!
//! # In plain terms
//!
//! The Viewer needs the *real* picture — every layer composited, transformed,
//! blended, with its effects — not one raw footage layer. That compositor lives
//! in `lumit-render`, the engine crate the egui Viewer and the exporter drive
//! too; the bridge reaches it through its headless seam
//! (`lumit_render::headless`). Nothing here depends on a frontend.
//!
//! Without the `render` feature this module is absent and
//! [`crate::ffi::lumit_bridge_render_comp_frame`] always returns null.

pub(crate) mod asked;

use asked::Asked;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use uuid::Uuid;

pub(crate) const HARDWARE_RETRY: std::time::Duration = std::time::Duration::from_secs(10);

enum Slot {
    Uninit,
    Busy(std::thread::ThreadId),
    Failed(web_time::Instant),
    /// A live renderer, holding its GPU context, engines and decoder pool.
    /// Boxed: the renderer is far larger than the empty variants, so the enum
    /// stays small and moving it between states is a pointer move.
    Ready(
        Box<lumit_render::headless::HeadlessRenderer>,
        web_time::Instant,
    ),
}

impl Slot {
    fn close(&mut self) {
        if !matches!(self, Self::Ready(..)) {
            return;
        }
        let left = std::mem::replace(self, Self::Uninit);
        if cfg!(not(target_arch = "wasm32")) {
            let _ = std::thread::Builder::new()
                .name("lumit-stills-close".into())
                .spawn(move || drop(left));
        }
    }
}

static RENDERER: Mutex<Slot> = Mutex::new(Slot::Uninit);
static CLOSED: AtomicBool = AtomicBool::new(false);
static RETURNED: Condvar = Condvar::new();

const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_millis(50);

struct Acquired(Slot);

impl Acquired {
    fn take(asked: Option<&Asked>) -> Option<Self> {
        let thread = std::thread::current().id();
        let mut slot = RENDERER.lock().unwrap_or_else(PoisonError::into_inner);
        let unwanted = || asked.is_some_and(Asked::unwanted);
        while let Slot::Busy(owner) = *slot {
            if owner == thread || cfg!(target_arch = "wasm32") || unwanted() {
                return None;
            }
            crate::api::export::forecast::step_aside();
            slot = RETURNED
                .wait_timeout(slot, LOOK_AGAIN)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if unwanted() {
            RETURNED.notify_one();
            return None;
        }
        Some(Self(std::mem::replace(&mut *slot, Slot::Busy(thread))))
    }
}

impl Drop for Acquired {
    fn drop(&mut self) {
        let mut slot = RENDERER.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::swap(&mut *slot, &mut self.0);
        if CLOSED.swap(false, Ordering::Relaxed) {
            slot.close();
        }
        drop(slot);
        RETURNED.notify_one();
    }
}

/// The preview quality one Viewer render asks for. The Dart side sends a single
/// `scale`, which the realtime controller drives; below 1.0 it means
/// "this frame is being shown smaller than the comp, so decode it smaller".
///
/// Auto rather than a fixed divisor because the scale is continuous — it tracks
/// the viewport and the adaptive tier, not a Full/Half/Quarter picker.
///
/// Shared with the frb render worker (`api::worker_thread`) rather than copied:
/// two implementations of the same quality policy would drift, and then the two
/// frontends would decode at different sizes for the same on-screen scale.
pub(crate) fn quality_for(scale: f32) -> lumit_render::plan::Quality {
    let sane = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let rung = preview_rung(sane);
    lumit_render::plan::Quality {
        draft: false,
        auto_res: rung < 1.0,
        display_scale: rung,
        divisor: 1,
        shown_size: crate::realtime::decode_at_shown_size(),
    }
}

/// How many steps the preview scale is allowed to take between "nothing" and
/// comp resolution.
///
/// Thirty-two, so a step is at most 3 % of the picture's width — finer than the
/// eye can tell from the step below it, and coarse enough that the whole range
/// is a short list.
const PREVIEW_RUNGS: f32 = 32.0;

/// The scale a preview is actually rendered at, given the one the Viewer asked
/// for: the next rung **up**, never down, so the picture is never softer than
/// what was asked for.
///
/// # Why a ladder at all
///
/// The Viewer reports the fraction of comp resolution its panel can show, and
/// that fraction is continuous — dragging a dock seam walks it through a new
/// value on every layout, dozens a second. Each distinct value is a differently
/// sized composite, and on the zero-copy path a differently sized composite is
/// a **new shared texture with a new handle**: the renderer mints one, the
/// frontend has to register it with the platform over a round trip, the old
/// registration is torn down, and every present in between makes the render
/// thread wait for the graphics card twice (see `SharedTexture::present`).
///
/// One handle per layout is the registration storm `lumit-render`'s
/// `shared_present` tests were written for. The target pool there stopped the
/// storm for sizes that *alternate* — one comp's renders finishing while
/// another's begin — but a seam drag does not alternate, it walks, and a walk
/// mints a fresh handle at every step no pool can hold. That is what made
/// dragging the Viewer's split flicker and then take the whole editor down with
/// it: the wait piles up, the frame stops arriving, and the driver eventually
/// resets the device out from under the process.
///
/// Snapping ends the walk. A drag now crosses a handful of rungs instead of one
/// value per pixel of pointer movement, the rungs repeat as the pointer moves
/// back, and the pool holds them. Two things fall out of it for free: a rung is
/// an exact binary fraction, so the same panel size always names the same
/// texture; and the frame cache keys on this scale (`preview_scale_q`), so
/// resizing a panel no longer throws away every frame already rendered.
///
/// It is deliberately *not* the playback tier ladder (`realtime::tier_scale`).
/// That one is four rungs, chosen to shed cost when a run cannot keep time; this
/// one is about how many *different* pictures a session asks for, and it must
/// stay fine enough that a Viewer docked small is still cheap to draw.
pub(crate) fn preview_rung(scale: f32) -> f32 {
    ((scale * PREVIEW_RUNGS).ceil() / PREVIEW_RUNGS).clamp(1.0 / PREVIEW_RUNGS, 1.0)
}
pub(crate) fn with_ready<R: Send>(
    f: impl FnOnce(&mut lumit_render::headless::HeadlessRenderer) -> R + Send,
) -> Option<R> {
    let asked = Asked::now();
    crate::workers::aside(|| lumit_render::drawing_thread::within(|| ready(asked, f)).flatten())
}

fn ready<R>(
    asked: Option<Asked>,
    f: impl FnOnce(&mut lumit_render::headless::HeadlessRenderer) -> R,
) -> Option<R> {
    let mut renderer = Acquired::take(asked.as_ref())?;
    let _stop =
        asked.map(|asked| lumit_render::cancel::Scope::when(Box::new(move || asked.unwanted())));
    let guard = &mut renderer.0;
    if matches!(&*guard, Slot::Ready(renderer, _) if renderer.device_lost())
        || matches!(&*guard, Slot::Failed(at) if at.elapsed() >= HARDWARE_RETRY)
    {
        *guard = Slot::Uninit;
    }
    if matches!(*guard, Slot::Uninit) {
        *guard = match lumit_render::headless::HeadlessRenderer::new() {
            Ok(renderer) => Slot::Ready(Box::new(renderer), web_time::Instant::now()),
            Err(_) => Slot::Failed(web_time::Instant::now()),
        };
    }
    let Slot::Ready(renderer, used) = guard else {
        return None;
    };
    if let Some((vram, ram)) = lumit_budget::process::process_budgets() {
        renderer.set_memory_budgets(vram, ram);
        renderer.ledger().join_process();
    }
    let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(renderer)));
    let made = match drawn {
        Ok(made) => made,
        Err(panic) => {
            *guard = Slot::Uninit;
            std::panic::resume_unwind(panic)
        }
    };
    *used = web_time::Instant::now();
    if lumit_budget::process::exporting() || renderer.ledger().spare(lumit_budget::Tier::Vram) == 0
    {
        leave_room(guard);
    }
    Some(made)
}

fn leave_room(slot: &mut Slot) -> u64 {
    let Slot::Ready(renderer, _) = &*slot else {
        return 0;
    };
    let vram = lumit_budget::Tier::Vram;
    let held = renderer.ledger().used(vram);
    if held <= renderer.ledger().budget(vram) / 8 {
        return 0;
    }
    *slot = Slot::Uninit;
    held
}

pub(crate) fn make_room() -> u64 {
    match RENDERER.try_lock() {
        Ok(mut slot) => leave_room(&mut slot),
        _ => 0,
    }
}

const UNUSED_FOR: std::time::Duration = std::time::Duration::from_secs(30);

pub(crate) fn let_go_if_unused() {
    let Ok(mut slot) = RENDERER.try_lock() else {
        return;
    };
    if !matches!(&*slot, Slot::Ready(_, used) if used.elapsed() >= UNUSED_FOR) {
        return;
    }
    slot.close();
}

pub(crate) fn let_go() {
    let mut slot = RENDERER.lock().unwrap_or_else(PoisonError::into_inner);
    if matches!(*slot, Slot::Busy(_)) {
        CLOSED.store(true, Ordering::Relaxed);
    }
    slot.close();
}

/// One small still of `comp` at `frame`, composited at `scale` — the picture a
/// project's welcome row carries.
///
/// **This renderer, not the worker's.** The worker's renderer is a queue of
/// frames somebody is watching; a still taken because a project was saved has
/// no business waiting behind one, and less business holding one up. It is the
/// same instance the export-input builder drives, so a thumbnail taken beside
/// an export shares its warm probes rather than opening a second device.
///
/// `None` on a machine with no graphics adapter — the calm nothing every other
/// render answers there, and a row with no picture is an ordinary state.
pub(crate) fn thumbnail(
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    scale: f32,
) -> Option<(Vec<u8>, u32, u32)> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    drawn(doc, comp, frame, scale).ok()
}

pub(crate) fn held_still(
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    max_edge: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let (width, height, rgba) = with_ready(|renderer| {
        renderer.frame_key(doc, comp, frame, quality_for(1.0))?;
        crate::framecache::best_frame(comp, frame, |key, quality| {
            renderer.frame_key_presynced(doc, comp, frame, quality) == Some(key)
        })
    })
    .flatten()?;
    Some(crate::media::downscale_to_max_edge(
        width, height, &rgba, max_edge,
    ))
}

fn drawn(
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    scale: f32,
) -> Result<(Vec<u8>, u32, u32), String> {
    with_ready(|renderer| {
        // The colour choice decides the display transform the picture is read
        // back through, so a thumbnail taken without it would be a different
        // picture from the one the Viewer shows of the same frame.
        renderer.sync_colour(doc);
        still(renderer, doc, comp, frame, scale)
    })
    .unwrap_or_else(|| Err("no graphics card could be opened".into()))
}

pub(crate) enum PreviewAlpha {
    Straight,
    Premultiplied,
}

pub(crate) fn preset_picture(
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    edge: u32,
    alpha: PreviewAlpha,
) -> Option<(Vec<u8>, u32, u32)> {
    use lumit_core::pixels::{srgb_decode, srgb_encode};
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let scene = doc.comp(comp)?;
    let longest = scene.width.max(scene.height).max(1);
    let scale = if edge == 0 {
        1.0
    } else {
        edge.min(longest) as f32 / longest as f32
    };
    let (mut pixels, width, height) = with_ready(|renderer| {
        renderer.sync_colour(doc);
        renderer.set_transparent_background(true);
        let result = still(renderer, doc, comp, frame, scale);
        renderer.set_transparent_background(false);
        result
    })?
    .ok()?;
    for pixel in pixels.chunks_exact_mut(4) {
        let a = pixel[3];
        if a == 255 {
            continue;
        }
        if a == 0 {
            pixel.fill(0);
            continue;
        }
        for channel in &mut pixel[..3] {
            let straight = srgb_encode(srgb_decode(*channel) * (255.0 / f32::from(a)));
            *channel = match alpha {
                PreviewAlpha::Straight => straight,
                PreviewAlpha::Premultiplied => {
                    ((u16::from(straight) * u16::from(a) + 127) / 255) as u8
                }
            };
        }
    }
    Some((pixels, width, height))
}

/// `comp` at `frame` as scene-linear floats, four a pixel and premultiplied,
/// composited at about `scale`: the picture before any view or display
/// transform, clear where nothing is drawn. What the grade solvers and the
/// window tracker read. Drawn by the same renderer as [`thumbnail`], for the
/// same reason.
pub(crate) fn linear_still(
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    scale: f32,
) -> Option<(Vec<f32>, u32, u32)> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    with_ready(|renderer| {
        renderer.sync_colour(doc);
        renderer.set_transparent_background(true);
        let out = renderer
            .render_preview_linear(doc, comp, frame, quality_for(scale))
            .ok();
        renderer.set_transparent_background(false);
        out
    })
    .flatten()
}

#[cfg(not(target_arch = "wasm32"))]
fn still(
    renderer: &mut lumit_render::headless::HeadlessRenderer,
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    scale: f32,
) -> Result<(Vec<u8>, u32, u32), String> {
    again_if_starved(
        renderer,
        |renderer| {
            renderer.watch_faults();
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                renderer.render_preview(doc, comp, frame, quality_for(scale), scale)
            }));
            let fault = renderer.faults();
            (
                made.unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                fault,
            )
        },
        |renderer| {
            if renderer.device_lost() {
                return false;
            }
            renderer.start_again();
            true
        },
    )
}

fn again_if_starved<R, T>(
    renderer: &mut R,
    draw: impl Fn(&mut R) -> (Result<T, String>, Option<lumit_gpu::device::Fault>),
    let_go: impl Fn(&mut R) -> bool,
) -> Result<T, String> {
    use lumit_gpu::device::Fault;
    let (made, fault) = match draw(renderer) {
        (_, Some(Fault::Starved(_))) if let_go(renderer) => draw(renderer),
        first => first,
    };
    match fault {
        Some(Fault::Starved(why) | Fault::Refused(why)) => {
            let_go(renderer);
            Err(why)
        }
        None => made,
    }
}

/// The browser build can't wait for a still to come off the card. The first
/// ask starts it and answers nothing, and an ask after it has landed takes it.
#[cfg(target_arch = "wasm32")]
fn still(
    renderer: &mut lumit_render::headless::HeadlessRenderer,
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    scale: f32,
) -> Result<(Vec<u8>, u32, u32), String> {
    type Asked = ((Uuid, u64, u32), lumit_gpu::PendingReadback);
    thread_local! {
        static STILLS: std::cell::RefCell<Vec<Asked>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let key = (comp, frame, scale.to_bits());
    let landed = STILLS.with(|stills| {
        let mut stills = stills.borrow_mut();
        if let Some(at) = stills.iter().position(|(asked, _)| *asked == key) {
            let (width, height) = stills[at].1.size();
            let landed = renderer.poll_read(&mut stills[at].1)?;
            stills.remove(at);
            return landed.ok().map(|rgba| (rgba, width, height));
        }
        if stills.len() >= 16 {
            stills.remove(0);
        }
        let read = renderer
            .start_preview_scaled(doc, comp, frame, quality_for(scale), scale)
            .ok()?;
        stills.push((key, read));
        None
    });
    landed.ok_or_else(|| "the frame is not back from the card yet".into())
}

/// Frame `frame` of `comp` at `scale` of its size, seen through the config's
/// `[display, view]` the way a Viewer showing it through them sees it, or
/// through the built-in transform for `None`. Drawn by the thumbnail's
/// renderer, which is put back to the built-in view after.
pub(crate) fn viewed_frame(
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    view: Option<(String, String)>,
    scale: f32,
) -> Option<(Vec<u8>, u32, u32)> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    with_ready(|renderer| {
        renderer.sync_colour(doc);
        renderer.set_colour_view(view);
        let made = still(renderer, doc, comp, frame, scale).ok();
        renderer.set_colour_view(None);
        made
    })
    .flatten()
}

/// Straight RGBA8 pixels as the bytes of a PNG file.
pub(crate) fn png_of(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(rgba).and_then(|()| writer.finish()))?;
    Ok(bytes)
}

/// Frame `frame` of `comp` at `scale`, written to a new PNG at `out`, never
/// over a file. Answers its width and height. The thumbnail's renderer draws
/// it, so a script's frame neither waits behind the Viewer nor holds it up.
pub(crate) fn save_frame(
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    frame: u64,
    scale: f32,
    out: &std::path::Path,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<(u32, u32), String> {
    use std::io::Write;
    if cfg!(target_arch = "wasm32") {
        return Err("The frame could not be rendered.".into());
    }
    let stopped = || stop.load(std::sync::atomic::Ordering::Relaxed);
    if !lumit_render::stabilise::wait_for(doc, Some(comp), &stopped) {
        return Err("The frame was stopped.".into());
    }
    let (rgba, width, height) = drawn(doc, comp, frame, scale)
        .map_err(|why| format!("The frame could not be drawn: {why}"))?;
    let bytes = png_of(&rgba, width, height)
        .map_err(|e| format!("The frame could not be made into a PNG: {e}."))?;
    // Made new, so a file that appeared since the name was chosen is kept.
    std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(out)
        .and_then(|mut file| file.write_all(&bytes))
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!(
                "{} is already there, and a frame never writes over a file.",
                out.display()
            ),
            _ => format!("{} could not be written: {e}.", out.display()),
        })?;
    Ok((width, height))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::{again_if_starved, preview_rung, quality_for};
    use lumit_gpu::device::Fault;

    #[test]
    fn a_still_the_card_had_no_room_for_is_drawn_once_more() {
        let still = |faults: Vec<Option<Fault>>, lost: bool| {
            let mut card = (faults, 0, 0);
            let made = again_if_starved(
                &mut card,
                |card| {
                    card.1 += 1;
                    (Ok(card.1), card.0.remove(0))
                },
                |card| {
                    card.2 += 1;
                    !lost
                },
            );
            (made, card.1, card.2)
        };
        let starved = || Some(Fault::Starved("no room".into()));
        assert_eq!(still(vec![None], false), (Ok(1), 1, 0));
        assert_eq!(still(vec![starved(), None], false), (Ok(2), 2, 1));
        assert!(matches!(
            still(vec![starved(), starved()], false),
            (Err(_), 2, 2)
        ));
        assert!(matches!(still(vec![starved()], true), (Err(_), 1, 2)));
        let refused = still(vec![Some(Fault::Refused("bad".into()))], false);
        assert!(matches!(refused, (Err(_), 1, 1)));
    }

    #[test]
    fn a_rung_is_never_below_the_scale_it_was_asked_for() {
        let mut scale = 0.001_f32;
        while scale <= 1.0 {
            let rung = preview_rung(scale);
            assert!(
                rung >= scale,
                "{scale} snapped down to {rung}, which is a softer picture than \
                 was asked for"
            );
            assert!(rung <= 1.0, "{scale} snapped above comp resolution");
            scale += 0.0007;
        }
        assert_eq!(preview_rung(1.0), 1.0);
        assert_eq!(preview_rung(0.5), 0.5);
        // Nothing may reach zero: a zero-sized composite is a zero-sized
        // texture, and no graphics API will make one.
        assert!(preview_rung(f32::MIN_POSITIVE) > 0.0);
    }

    /// **The regression.** A dock seam being dragged reports a new fraction on
    /// every layout — hundreds of them across one gesture. Each distinct one is
    /// a differently sized composite, and on the zero-copy path each is a fresh
    /// shared-texture handle the frontend has to register with the platform.
    /// That storm is what took the editor down; the ladder is what bounds it.
    #[test]
    fn a_seam_drag_asks_for_a_handful_of_sizes_not_one_per_layout() {
        let asked: Vec<f32> = (0..640).map(|i| 0.33 + i as f32 * 0.0005).collect();
        let mut raw: Vec<u32> = asked.iter().map(|s| (s * 1920.0).round() as u32).collect();
        raw.sort_unstable();
        raw.dedup();
        assert!(
            raw.len() > 200,
            "the drag itself has to be a storm, or this test proves nothing"
        );

        let mut rungs: Vec<u32> = asked
            .iter()
            .map(|s| (quality_for(*s).display_scale * 1920.0).round() as u32)
            .collect();
        rungs.sort_unstable();
        rungs.dedup();
        assert!(
            rungs.len() <= 12,
            "the drag asked the renderer for {} different sizes; a handle per \
             size is the registration storm this ladder exists to stop",
            rungs.len()
        );
    }

    #[test]
    fn a_renderer_that_failed_to_build_is_tried_again() {
        let slot = &super::RENDERER;
        let failed = web_time::Instant::now()
            .checked_sub(super::HARDWARE_RETRY)
            .expect("the machine has been up ten seconds");
        let mut ours = super::Acquired::take(None).expect("our turn");
        ours.0 = super::Slot::Failed(failed);
        drop(ours);
        let _ = super::with_ready(|_| ());
        assert!(
            !matches!(
                &*slot.lock().unwrap_or_else(|e| e.into_inner()),
                super::Slot::Failed(at) if *at == failed
            ),
            "a failure older than the retry is built again"
        );
    }

    #[test]
    fn a_renderer_nobody_uses_is_let_go() {
        if super::with_ready(|_| ()).is_none() {
            return;
        }
        let slot = &super::RENDERER;
        let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
        let super::Slot::Ready(_, used) = &mut *held else {
            return;
        };
        *used = web_time::Instant::now()
            .checked_sub(super::UNUSED_FOR)
            .expect("the machine has been up half a minute");
        super::let_go_if_unused();
        assert!(matches!(&*held, super::Slot::Ready(..)), "still in use");
        drop(held);
        super::let_go_if_unused();
        let held = slot.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!matches!(&*held, super::Slot::Ready(_, at) if at.elapsed() >= super::UNUSED_FOR));
    }

    #[test]
    fn a_closed_project_takes_the_renderer_with_it() {
        let held = |close_while_busy: bool| {
            let card = super::with_ready(|renderer| {
                if close_while_busy {
                    super::let_go();
                }
                renderer.card()
            })?;
            if !close_while_busy {
                super::let_go();
            }
            let began = web_time::Instant::now();
            while card.strong_count() > 0 && began.elapsed().as_secs() < 20 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Some(card.strong_count())
        };
        for busy in [false, true] {
            let Some(left) = held(busy) else { return };
            assert_eq!(left, 0, "closed while busy: {busy}");
        }
    }

    #[test]
    fn a_renderer_holding_much_of_the_card_makes_room() {
        let Ok(renderer) = lumit_render::headless::HeadlessRenderer::new() else {
            return;
        };
        let ledger = std::sync::Arc::clone(renderer.ledger());
        let vram = lumit_budget::Tier::Vram;
        let mut slot = super::Slot::Ready(Box::new(renderer), web_time::Instant::now());
        assert_eq!(super::leave_room(&mut slot), 0);
        assert!(matches!(slot, super::Slot::Ready(..)));
        let _held = ledger.reserve(vram, ledger.budget(vram) / 4);
        assert!(super::leave_room(&mut slot) > 0);
        assert!(matches!(slot, super::Slot::Uninit));
    }

    #[test]
    fn a_nonsense_scale_falls_back_to_comp_resolution() {
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let q = quality_for(bad);
            assert_eq!(q.display_scale, 1.0);
            assert!(!q.auto_res);
        }
    }
}
