//! The render driver: the order the actions go in, and what comes back.
//!
//! # In plain terms
//!
//! Asking an OFX plugin for a frame is not one call. It is a short
//! conversation, and **the order is not negotiable** — plugins are written
//! against it, cache things between its steps, and crash when a host improvises
//! (docs/impl/ofx-host.md §3, docs/12 §2.1):
//!
//! 1. **How big are you?** `getRegionOfDefinition` — the region the effect can
//!    produce at all, which for a blur is bigger than its input.
//! 2. **What do you need to see?** `getRegionsOfInterest`. This host renders
//!    whole frames, never tiles, so the answer it *gives* is always the full
//!    region of definition — the plugin is asked, and then handed everything,
//!    because saying "tiles" and meaning "frames" is the classic host bug.
//! 3. **What shape are the pictures?** `getClipPreferences`. The honest answers
//!    are already in the host table: fp32 RGBA, premultiplied, square pixels.
//! 4. **Which frames do you need?** `getFramesNeeded` — the one a retimer lives
//!    on. Nothing is prefetched in this package, but the answer is carried out
//!    in [`Rendered::frames_needed`], because that is what the evaluation
//!    graph's temporal edges are made from.
//! 5. **Are you a no-op right now?** `isIdentity`. A plugin at its default
//!    settings usually is, and the honest short-circuit is to hand its input
//!    straight through without a render at all.
//! 6. **Render**, wrapped in `beginSequenceRender` and `endSequenceRender`.
//!    The wrapping is not decoration: a plugin allocates its scratch in the
//!    begin and frees it in the end, and a render without them leaks or
//!    crashes depending on the vendor.
//!
//! **Cancellation.** The driver checks its epoch token between every one of
//! those steps, and the plugin's own `abort` — which it polls inside its render
//! loop — is answered from the same token (docs/13 §6, docs/14). A scrub that
//! lands mid-frame stops the work rather than waiting it out.
//!
//! **Failure is a value.** A plugin that answers with a failure status yields a
//! typed [`RenderError`], never a panic; and the output buffer it was part way
//! through is dropped rather than handed on, because half a picture that looks
//! like a whole one is worse than no picture.
//!
//! **Concurrency is the plugin's declaration.** Two instances of a
//! `kOfxImageEffectRenderFullySafe` plugin render at once; an unsafe one
//! queues behind one lock (docs/12 §2.3, [`crate::instance::ThreadSafety`]).

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU32, Ordering};

use lumit_eval::epoch::{Cancelled, EpochToken};
use thiserror::Error;

use crate::bundle::PluginRef;
use crate::describe::Context;
use crate::ffi::{
    actions, frames_needed_key, prop_keys as keys, prop_values as values, region_of_interest_key,
};
use crate::gpu::{DeviceImages, GpuRender};
use crate::handles::Handle;
use crate::host::state;
use crate::image::{Frame16, Image, RectI, RowOrder};
use crate::instance::{add_images_at, set_images, take_images, time_key, Instance};
use crate::ipc::proto::FrameWanted;
use crate::props::{PropValue, PropertySet};
use crate::status::Status;

/// The actions the driver dispatches for one frame, in the order it dispatches
/// them. Written down so the order is a thing a test can compare against rather
/// than a thing spread across a function (docs/impl/ofx-host.md §3).
pub const RENDER_ACTIONS: [&str; 8] = [
    actions::GET_REGION_OF_DEFINITION,
    actions::GET_REGIONS_OF_INTEREST,
    actions::GET_CLIP_PREFERENCES,
    actions::GET_FRAMES_NEEDED,
    actions::IS_IDENTITY,
    actions::BEGIN_SEQUENCE_RENDER,
    actions::RENDER,
    actions::END_SEQUENCE_RENDER,
];

pub const OUTPUT_CLIP: &str = "Output";
pub const SOURCE_CLIP: &str = "Source";
pub const SOURCE_FROM_CLIP: &str = "SourceFrom";
pub const SOURCE_TO_CLIP: &str = "SourceTo";

/// The clip the layer's picture goes in as: a transition's is the one it
/// leaves, and a generator has none.
pub(crate) fn source_clip(context: Context) -> Option<&'static str> {
    match context {
        Context::Filter | Context::General => Some(SOURCE_CLIP),
        Context::Transition => Some(SOURCE_FROM_CLIP),
        Context::Generator => None,
    }
}

/// The request with its clips named the way the instance's context names
/// them. The engine always hands the layer over as `Source`. A transition
/// takes it as `SourceFrom`, with the incoming `SourceTo` beside it, and a
/// generator takes nothing at all.
fn in_context(
    request: &RenderRequest,
    context: Context,
) -> Result<Cow<'_, RenderRequest>, RenderError> {
    let Some(source) = request.inputs.get(SOURCE_CLIP) else {
        return Ok(Cow::Borrowed(request));
    };
    let inputs = match context {
        Context::Filter | Context::General => return Ok(Cow::Borrowed(request)),
        Context::Generator => BTreeMap::new(),
        Context::Transition => BTreeMap::from([
            (SOURCE_FROM_CLIP.to_owned(), source.clone()),
            (
                SOURCE_TO_CLIP.to_owned(),
                match request.inputs.get(SOURCE_TO_CLIP) {
                    Some(to) => to.clone(),
                    None => Frame16::black(source.width(), source.height())?,
                },
            ),
        ]),
    };
    let neighbours = match context {
        Context::Generator => Vec::new(),
        _ => request.neighbours.clone(),
    };
    Ok(Cow::Owned(RenderRequest {
        inputs,
        neighbours,
        ..*request
    }))
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum RenderError {
    #[error("the render was cancelled")]
    Cancelled,
    #[error("the plugin answered {status:?} to {action}")]
    Plugin {
        action: &'static str,
        status: Status,
    },
    #[error("the host could not render ({0:?})")]
    Host(Status),
    /// The graphics card would not take the frame, or give it back. The broker
    /// renders the frame again on the CPU.
    #[error("{0}")]
    Gpu(String),
}

impl From<Status> for RenderError {
    fn from(status: Status) -> Self {
        Self::Host(status)
    }
}

impl From<Cancelled> for RenderError {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

#[derive(Clone)]
pub struct RenderRequest {
    pub time: f64,
    pub bounds: RectI,
    /// Which way up the pictures are handed over. Both are legal and the tests
    /// render the same frame through both, but what a plugin is actually sent
    /// is bottom-up with positive row bytes: a shipped plugin (ntsc-rs) applies
    /// a negative stride in the wrong units and writes past the block.
    pub order: RowOrder,
    pub inputs: BTreeMap<String, Frame16>,
    /// The Source clip at other times, by source-relative frame offset: the
    /// frames either side that a motion blur or a retimer reads, decoded by
    /// the engine beside the frame in hand and the same size as it. Empty for
    /// a plain filter.
    pub neighbours: Vec<(i32, Frame16)>,
    /// The graphics card path this frame takes, or `None` for the CPU. Only a
    /// broker that opened a card ([`crate::gpu`]) sets it.
    pub gpu: Option<GpuRender>,
}

impl RenderRequest {
    /// The common case: one source, one output, bottom-up (so positive row
    /// bytes), at the source's own size.
    #[must_use]
    pub fn filter(time: f64, source: Frame16) -> Self {
        let bounds = RectI::sized(
            i32::try_from(source.width()).unwrap_or(0),
            i32::try_from(source.height()).unwrap_or(0),
        );
        let mut inputs = BTreeMap::new();
        inputs.insert(SOURCE_CLIP.to_owned(), source);
        Self {
            time,
            bounds,
            order: RowOrder::BottomUp,
            inputs,
            neighbours: Vec::new(),
            gpu: None,
        }
    }

    /// The first and last frame the Source clip has a picture for in this
    /// request: the frame in hand, widened by the neighbours either side of it.
    #[must_use]
    pub fn frame_span(&self) -> (f64, f64) {
        self.span(self.neighbours.iter().map(|(offset, _)| offset))
    }

    fn span<'a>(&self, offsets: impl Iterator<Item = &'a i32>) -> (f64, f64) {
        let (mut low, mut high) = (0, 0);
        for offset in offsets {
            low = low.min(*offset);
            high = high.max(*offset);
        }
        (self.time + f64::from(low), self.time + f64::from(high))
    }
}

pub struct Rendered {
    pub frame: Frame16,
    pub region_of_definition: RectI,
    /// `getFramesNeeded`'s answer: per clip, the first and last frame the
    /// plugin wants to see. The evaluation graph's temporal edges are made from
    /// this (docs/05 §4.2), and the engine decodes the frames it names for the
    /// next render's [`RenderRequest::neighbours`].
    pub frames_needed: BTreeMap<String, (f64, f64)>,
    /// The clip the plugin said it was a pass-through of, if it said so. When
    /// this is set, no render happened at all.
    pub identity_of: Option<String>,
}

thread_local! {
    /// The token the render on this thread is carrying, as an address.
    ///
    /// A raw address rather than a borrow because the plugin's `abort` is
    /// reached through a C function pointer with no context to hang anything
    /// on. It is set and cleared by [`CancelScope`] around the plugin call on
    /// the same thread that made it, so the token it names is alive at every
    /// moment it can be read.
    ///
    /// A thread `multiThread` spawned sees nought, and so is told to carry on.
    /// That is the ceiling: cancellation is polled by the plugin's main render
    /// thread, which is where every plugin in the test bench polls it, and
    /// carrying the token into the fan-out is work for the package that makes
    /// the fan-out worth having.
    static CANCEL_TOKEN: Cell<usize> = const { Cell::new(0) };
}

struct CancelScope {
    previous: usize,
}

impl CancelScope {
    fn new(token: &EpochToken) -> Self {
        let previous = CANCEL_TOKEN.with(|slot| {
            let previous = slot.get();
            slot.set(std::ptr::from_ref(token) as usize);
            previous
        });
        Self { previous }
    }
}

impl Drop for CancelScope {
    fn drop(&mut self) {
        CANCEL_TOKEN.with(|slot| slot.set(self.previous));
    }
}

thread_local! {
    /// The word the host raises to stop the frame in flight, as an address, in
    /// a broker. Set by [`HostCancelScope`] the way [`CANCEL_TOKEN`] is set.
    static HOST_CANCEL: Cell<usize> = const { Cell::new(0) };
}

/// Answers this thread's `abort` from a word another process raises, for as
/// long as it is alive. The broker's word is in the frame ring
/// ([`crate::ipc::shm::Ring::cancel_word`]), which outlives the render.
pub struct HostCancelScope {
    previous: usize,
}

impl HostCancelScope {
    #[must_use]
    pub fn new(word: &AtomicU32) -> Self {
        let previous = HOST_CANCEL.with(|slot| slot.replace(std::ptr::from_ref(word) as usize));
        Self { previous }
    }
}

impl Drop for HostCancelScope {
    fn drop(&mut self) {
        HOST_CANCEL.with(|slot| slot.set(self.previous));
    }
}

fn host_cancelled() -> bool {
    let address = HOST_CANCEL.with(Cell::get);
    // SAFETY: the address was written by a live `HostCancelScope` on this
    // thread, which borrows the word for its whole life.
    address != 0 && unsafe { &*(address as *const AtomicU32) }.load(Ordering::Acquire) != 0
}

fn check(token: &EpochToken) -> Result<(), RenderError> {
    if token.cancelled() || host_cancelled() {
        return Err(RenderError::Cancelled);
    }
    Ok(())
}

#[must_use]
pub fn render_is_cancelled() -> bool {
    if host_cancelled() {
        return true;
    }
    let address = CANCEL_TOKEN.with(Cell::get);
    if address == 0 {
        return false;
    }
    // SAFETY: the address was written by a live `CancelScope` on this thread
    // and is cleared by that scope's `Drop`, so the token it names is on this
    // thread's stack, alive, and not moved. Nothing else writes the slot.
    let token = unsafe { &*(address as *const EpochToken) };
    token.cancelled()
}

/// What fetches the frames a plugin asked for and does not have.
///
/// It is handed the frames `getFramesNeeded` named that did not come with the
/// request, one entry each, and answers with the pictures, keyed by clip and
/// [`crate::instance::time_key`]. In process there is nothing to fetch from and
/// the answer is empty. In the broker it is one round trip for the lot, which
/// is the whole reason `getFramesNeeded` is dispatched before the render rather
/// than after (docs/impl/ofx-host.md §4).
pub type Prefetch<'a> =
    &'a mut dyn FnMut(&[FrameWanted]) -> Result<BTreeMap<(String, i64), Frame16>, RenderError>;

/// Every frame `getFramesNeeded` asked for that is not the one being rendered,
/// as one flat list. The ranges come back per clip as a first and a last frame.
/// A retimer's t±5 is eleven frames, and eleven is what goes on the wire, once.
#[must_use]
pub fn frames_wanted(needed: &BTreeMap<String, (f64, f64)>, time: f64) -> Vec<FrameWanted> {
    /// A range no plugin means, and a list no host should build. A plugin that
    /// asks for a thousand frames of one output frame has asked for something
    /// the ring can't hold anyway.
    const MAX_FRAMES: usize = 256;

    let mut wanted = Vec::new();
    for (clip, (first, last)) in needed {
        if !first.is_finite() || !last.is_finite() || last < first {
            continue;
        }
        let mut frame = first.floor();
        while frame <= *last && wanted.len() < MAX_FRAMES {
            if time_key(frame) != time_key(time) {
                wanted.push(FrameWanted {
                    clip: clip.clone(),
                    time: frame,
                });
            }
            frame += 1.0;
        }
    }
    wanted
}

/// The frame offsets an OFX absolute frame range comes to, relative to `time`.
///
/// OFX answers `getFramesNeeded` in absolute frames per clip; the neighbour
/// machinery counts in offsets from the frame being rendered. The range is
/// widened outwards to whole frames — a plugin asking for `t − 2.5` is asking
/// for a frame between two of ours, and fetching both is the answer that never
/// leaves it short. `None` when every clip wants only the current frame, which
/// is the honest "nothing more specific to say than the declaration".
pub(crate) fn offsets_of(frames: &BTreeMap<String, (f64, f64)>, time: f64) -> Option<Vec<i32>> {
    let mut offsets = vec![0i32];
    for (first, last) in frames.values() {
        let (low, high) = ((first - time).floor(), (last - time).ceil());
        if !low.is_finite() || !high.is_finite() {
            continue;
        }
        // A plugin asking for a thousand frames either side is asking for more
        // than the neighbour decode will ever hold; the ring's own byte budget
        // (docs/impl/ofx-host.md §4) is what refuses it, and clamping here keeps
        // this from building the list that would then be refused.
        let (low, high) = (low.max(-64.0) as i32, high.min(64.0) as i32);
        offsets.extend(low..=high);
    }
    offsets.sort_unstable();
    offsets.dedup();
    (offsets.len() > 1).then_some(offsets)
}

pub fn render(
    plugin: &PluginRef,
    instance: &Instance,
    request: &RenderRequest,
    token: &EpochToken,
) -> Result<Rendered, RenderError> {
    render_with_prefetch(plugin, instance, request, token, &mut |_| {
        Ok(BTreeMap::new())
    })
}

pub fn render_with_prefetch(
    plugin: &PluginRef,
    instance: &Instance,
    request: &RenderRequest,
    token: &EpochToken,
    prefetch: Prefetch<'_>,
) -> Result<Rendered, RenderError> {
    check(token)?;
    let adapted = in_context(request, instance.context())?;
    let request: &RenderRequest = &adapted;
    let source = source_clip(instance.context()).unwrap_or(SOURCE_CLIP);

    // **The pictures go on before the first question, not before the render.**
    // A plugin's `getRegionOfDefinition` and `isIdentity` ask their input clip
    // how big it is and, often, for the image itself; a host that only binds
    // the clips in time for `kOfxImageEffectActionRender` answers "there is no
    // image" to all of that, and a well-written plugin answers `kOfxStatFailed`
    // to the action. Most of openfx-misc does exactly that, which is how this
    // was found. They come off again on every path out, below.
    let mut images = BTreeMap::new();
    for (name, frame) in &request.inputs {
        images.insert(name.clone(), Image::from_frame(frame, request.order)?);
    }
    images.insert(
        OUTPUT_CLIP.to_owned(),
        Image::black(request.bounds, request.order)?,
    );
    // The frames either side go on with the picture, each under the time the
    // plugin will ask for it at. They can't wait for `getFramesNeeded`: a
    // plugin answers that after reading how long its clip is, and a motion
    // blur fetches its neighbours inside the render itself.
    let mut images_at = BTreeMap::new();
    for (offset, frame) in &request.neighbours {
        images_at.insert(
            (source.to_owned(), *offset),
            Image::from_frame(frame, request.order)?,
        );
    }

    let (answers, output) = prepared(
        plugin, instance, request, token, prefetch, images, images_at,
    )?;
    let frame = match &answers.identity_of {
        // The honest short-circuit: the plugin says this frame is its input, so
        // the input is the frame. No begin, no render, no end, and the buffer
        // that was allocated for an output goes back unused.
        Some(clip) => answers
            .identity_frame
            .or_else(|| request.inputs.get(clip).cloned())
            .ok_or(RenderError::Host(Status::ErrUnknown))?,
        None => {
            let mut output = output.ok_or(RenderError::Host(Status::ErrFatal))?;
            if answers.unmultiplied {
                output.multiply_by_alpha();
            }
            output.to_frame()?
        }
    };
    Ok(Rendered {
        frame,
        region_of_definition: answers.region_of_definition,
        frames_needed: answers.frames_needed,
        identity_of: answers.identity_of,
    })
}

pub mod shared;

fn prepared(
    plugin: &PluginRef,
    instance: &Instance,
    request: &RenderRequest,
    token: &EpochToken,
    prefetch: Prefetch<'_>,
    images: BTreeMap<String, Image>,
    neighbours: BTreeMap<(String, i32), Image>,
) -> Result<(Answers, Option<Image>), RenderError> {
    let handle = instance.handle();
    let inputs: Vec<_> = images
        .keys()
        .filter(|n| n.as_str() != OUTPUT_CLIP)
        .cloned()
        .collect();
    // Taken with no host lock held, and now held for the whole conversation
    // rather than for the render alone: every action in it calls into the
    // plugin, and a plugin that says two of its renders may not overlap is not
    // saying its `getRegionOfDefinition` may (docs/14 §7).
    let guard = instance.render_lock();
    let _held = guard.as_ref().map(crate::instance::RenderGuard::hold);

    let (first, last) = request.span(neighbours.keys().map(|(_, offset)| offset));
    let images_at: BTreeMap<_, _> = neighbours
        .into_iter()
        .map(|((name, offset), image)| ((name, time_key(request.time + f64::from(offset))), image))
        .collect();
    let in_hand: BTreeSet<_> = images_at.keys().cloned().collect();
    let previous = set_images(handle, images, images_at)?;
    drop(previous);
    // The project is the frame being rendered, and the plugin is told so before
    // it is asked anything: a generator places itself by these two numbers.
    crate::instance::set_project_size(
        handle,
        f64::from(request.bounds.x2 - request.bounds.x1),
        f64::from(request.bounds.y2 - request.bounds.y1),
    )?;
    // And the clip is as long as the frames in hand. A plugin that reads the
    // frames either side clamps what it asks for to its clip's range, so a
    // range that stops at the frame in hand is a plugin that never sees a
    // second frame and finds no motion in the first. A clip the request has
    // no picture for is unconnected, so nothing asks for it.
    crate::instance::set_clip_state(
        handle,
        |name| name == OUTPUT_CLIP || inputs.iter().any(|n| n == name),
        first,
        last,
    )?;
    // What the host changed since the last frame is told now: between
    // renders, as the note requires, and with the pictures on so the plugin
    // may look at its clip while it reacts. A plugin that fails the action
    // still gets its render; the values stand either way.
    let _ = instance.tell_changes(plugin, request.time);

    let outcome = ask(
        plugin, instance, request, token, prefetch, &inputs, &in_hand,
    );

    // The pictures come back off the instance whatever happened, so a failed
    // render leaves nothing behind for the next one to find.
    let mut images = take_images(handle)?;
    let output = images.remove(OUTPUT_CLIP);
    drop(images);
    let answers = outcome?;

    Ok((answers, output))
}

struct Answers {
    region_of_definition: RectI,
    frames_needed: BTreeMap<String, (f64, f64)>,
    /// The clip the plugin said this frame is a copy of, if it said so — in
    /// which case no render happened at all.
    identity_of: Option<String>,
    identity_frame: Option<Frame16>,
    unmultiplied: bool,
}

/// The whole ordered conversation, from the first question to the last action
/// (docs/impl/ofx-host.md §3). Split out so that the pictures it works on are
/// put on the instance before it starts and taken off after it ends, on every
/// path — including the ones that fail.
fn ask(
    plugin: &PluginRef,
    instance: &Instance,
    request: &RenderRequest,
    token: &EpochToken,
    prefetch: Prefetch<'_>,
    inputs: &[String],
    in_hand: &BTreeSet<(String, i64)>,
) -> Result<Answers, RenderError> {
    let handle = instance.handle();
    let region_of_definition = get_region_of_definition(plugin, handle, request)?;
    check(token)?;

    get_regions_of_interest(plugin, handle, request, region_of_definition, inputs)?;
    check(token)?;

    // fp32 RGBA with square pixels is the only thing the host table offers, so
    // the one answer read back is whether the output's colour is multiplied by
    // its alpha.
    let (status, preferences) = dispatch_for_answer(
        plugin,
        handle,
        actions::GET_CLIP_PREFERENCES,
        PropertySet::new(),
        PropertySet::new(),
    )?;
    if !matches!(status, Status::Ok | Status::ReplyDefault) {
        return Err(RenderError::Plugin {
            action: actions::GET_CLIP_PREFERENCES,
            status,
        });
    }
    let unmultiplied = preferences
        .get_string(keys::PRE_MULTIPLICATION, 0)
        .is_ok_and(|said| said.to_bytes() == values::IMAGE_UN_PRE_MULTIPLIED.as_bytes());
    check(token)?;

    let frames_needed = get_frames_needed(
        plugin,
        handle,
        request.time,
        inputs.iter().map(String::as_str),
    )?;
    check(token)?;

    // Whatever the plugin wants beyond the frames that came with the request
    // is asked for here, after it has said which frames those are and before
    // it is asked for anything else. One call, however many frames, since a
    // retimer's per-frame fetches are the thing this exists to keep off the
    // wire. A frame already in hand is not asked for again.
    let wanted: Vec<FrameWanted> = frames_wanted(&frames_needed, request.time)
        .into_iter()
        .filter(|want| !in_hand.contains(&(want.clip.clone(), time_key(want.time))))
        .collect();
    let temporal = if wanted.is_empty() {
        BTreeMap::new()
    } else {
        prefetch(&wanted)?
    };
    let mut images_at = BTreeMap::new();
    for (key, frame) in &temporal {
        images_at.insert(key.clone(), Image::from_frame(frame, request.order)?);
    }
    add_images_at(handle, images_at)?;
    check(token)?;

    let source = source_clip(instance.context()).unwrap_or(SOURCE_CLIP);
    if let Some((clip, at)) = is_identity(plugin, handle, request)? {
        let key = time_key(at);
        let beside = || {
            let mut near = request.neighbours.iter();
            near.find(|(offset, _)| {
                clip == source && time_key(request.time + f64::from(*offset)) == key
            })
        };
        let identity_frame = (key != time_key(request.time))
            .then(|| {
                let fetched = temporal.get(&(clip.clone(), key));
                fetched.or_else(|| beside().map(|(_, frame)| frame))
            })
            .flatten()
            .cloned();
        return Ok(Answers {
            region_of_definition,
            frames_needed,
            identity_of: Some(clip),
            identity_frame,
            unmultiplied,
        });
    }
    check(token)?;

    render_sequence(plugin, handle, request, token)?;
    Ok(Answers {
        region_of_definition,
        frames_needed,
        identity_of: None,
        identity_frame: None,
        unmultiplied,
    })
}

/// Begin, render, end — the part that must not be interrupted halfway. The
/// pictures are already on the instance and the lock, if this plugin needs one,
/// is already held.
fn render_sequence(
    plugin: &PluginRef,
    handle: Handle,
    request: &RenderRequest,
    token: &EpochToken,
) -> Result<(), RenderError> {
    // On the card from the begin to the end, and only then: a plugin that
    // looks at its pictures while it is asked its region or whether it is an
    // identity reads host memory, as the spec's flags are only in these three.
    let device = match request.gpu {
        Some(gpu) => Some(DeviceImages::upload(gpu, handle)?),
        None => None,
    };
    let device = device.as_ref();
    dispatch(
        plugin,
        handle,
        actions::BEGIN_SEQUENCE_RENDER,
        Some(sequence_args(request, device)),
    )?;
    check(token)?;
    let scope = CancelScope::new(token);
    let render = dispatch(
        plugin,
        handle,
        actions::RENDER,
        Some(render_args(request, device)),
    );
    drop(scope);
    // The end action runs whatever the render answered: a plugin that
    // allocated in the begin must be given its chance to free, and a host
    // that skips the end on the failure path is the reason plugins leak.
    let end = dispatch(
        plugin,
        handle,
        actions::END_SEQUENCE_RENDER,
        Some(sequence_args(request, device)),
    );
    render?;
    end?;
    if let Some(device) = device {
        device.download(handle)?;
    }
    check(token)?;
    Ok(())
}

fn dispatch(
    plugin: &PluginRef,
    handle: Handle,
    action: &'static str,
    in_args: Option<PropertySet>,
) -> Result<(), RenderError> {
    let in_args = match in_args {
        Some(set) => Some(state().props.insert(set)?),
        None => None,
    };
    let status = plugin.action(action, Some(handle), in_args, None);
    if let Some(in_args) = in_args {
        let _ = state().props.remove(in_args);
    }
    if matches!(status, Status::Ok | Status::ReplyDefault) {
        Ok(())
    } else {
        Err(RenderError::Plugin { action, status })
    }
}

/// Dispatch one action that answers into an `outArgs`, and hand the answer
/// back. `seed` is what the host puts in the bag before asking, which is the
/// answer a plugin that does not implement the action leaves there.
fn dispatch_for_answer(
    plugin: &PluginRef,
    handle: Handle,
    action: &'static str,
    in_args: PropertySet,
    seed: PropertySet,
) -> Result<(Status, PropertySet), RenderError> {
    let (in_args, out_args) = {
        let mut state = state();
        let in_args = state.props.insert(in_args)?;
        let out_args = state.props.insert(seed)?;
        (in_args, out_args)
    };
    let status = plugin.action(action, Some(handle), Some(in_args), Some(out_args));
    let answer = {
        let mut state = state();
        let _ = state.props.remove(in_args);
        state.props.remove(out_args)?
    };
    Ok((status, answer))
}

fn get_region_of_definition(
    plugin: &PluginRef,
    handle: Handle,
    request: &RenderRequest,
) -> Result<RectI, RenderError> {
    let mut in_args = PropertySet::new();
    in_args.seed(keys::TIME, PropValue::double(request.time));
    in_args.seed(keys::RENDER_SCALE, PropValue::Double(vec![1.0, 1.0]));

    let mut seed = PropertySet::new();
    seed.seed(keys::REGION_OF_DEFINITION, rect_as_doubles(request.bounds));

    let (status, answer) = dispatch_for_answer(
        plugin,
        handle,
        actions::GET_REGION_OF_DEFINITION,
        in_args,
        seed,
    )?;
    // `kOfxStatReplyDefault` means "use the default", which is the region we
    // seeded — so the two success codes take the same path.
    if !matches!(status, Status::Ok | Status::ReplyDefault) {
        return Err(RenderError::Plugin {
            action: actions::GET_REGION_OF_DEFINITION,
            status,
        });
    }
    Ok(rect_from_doubles(&answer, keys::REGION_OF_DEFINITION).unwrap_or(request.bounds))
}

/// `kOfxImageEffectActionGetRegionsOfInterest`.
///
/// The plugin is asked and the answer is **not used**: this host does not tile
/// (`kOfxImageEffectPropSupportsTiles` is nought in the host table), so every
/// clip is handed its full region of definition whatever it asked for. Asking
/// anyway is deliberate — plugins do work in this handler, and one that is
/// never called behaves differently from one that is.
fn get_regions_of_interest(
    plugin: &PluginRef,
    handle: Handle,
    request: &RenderRequest,
    region_of_definition: RectI,
    inputs: &[String],
) -> Result<(), RenderError> {
    let mut in_args = PropertySet::new();
    in_args.seed(keys::TIME, PropValue::double(request.time));
    in_args.seed(keys::RENDER_SCALE, PropValue::Double(vec![1.0, 1.0]));
    in_args.seed(
        keys::REGION_OF_INTEREST,
        rect_as_doubles(region_of_definition),
    );

    let mut seed = PropertySet::new();
    for name in inputs {
        seed.seed(
            &region_of_interest_key(name),
            rect_as_doubles(region_of_definition),
        );
    }

    let (status, _) = dispatch_for_answer(
        plugin,
        handle,
        actions::GET_REGIONS_OF_INTEREST,
        in_args,
        seed,
    )?;
    if !matches!(status, Status::Ok | Status::ReplyDefault) {
        return Err(RenderError::Plugin {
            action: actions::GET_REGIONS_OF_INTEREST,
            status,
        });
    }
    Ok(())
}

pub fn needed_offsets(
    plugin: &PluginRef,
    instance: &Instance,
    time: f64,
) -> Result<Option<Vec<i32>>, RenderError> {
    let _guard = instance.render_lock();
    let context = instance.context();
    let inputs = source_clip(context)
        .into_iter()
        .chain((context == Context::Transition).then_some(SOURCE_TO_CLIP));
    let frames = get_frames_needed(plugin, instance.handle(), time, inputs)?;
    Ok(offsets_of(&frames, time))
}

fn get_frames_needed<'a>(
    plugin: &PluginRef,
    handle: Handle,
    time: f64,
    inputs: impl Iterator<Item = &'a str> + Clone,
) -> Result<BTreeMap<String, (f64, f64)>, RenderError> {
    let mut in_args = PropertySet::new();
    in_args.seed(keys::TIME, PropValue::double(time));

    let mut seed = PropertySet::new();
    for name in inputs.clone() {
        seed.seed(
            &frames_needed_key(name),
            PropValue::Double(vec![time, time]),
        );
    }

    let (status, answer) =
        dispatch_for_answer(plugin, handle, actions::GET_FRAMES_NEEDED, in_args, seed)?;
    if !matches!(status, Status::Ok | Status::ReplyDefault) {
        return Err(RenderError::Plugin {
            action: actions::GET_FRAMES_NEEDED,
            status,
        });
    }

    let mut needed = BTreeMap::new();
    for name in inputs.clone() {
        let span = span_of(&answer, &frames_needed_key(name)).unwrap_or((time, time));
        needed.insert(name.to_owned(), span);
    }
    Ok(needed)
}

fn span_of(answer: &PropertySet, key: &str) -> Option<(f64, f64)> {
    let PropValue::Double(ends) = answer.get(key).ok()? else {
        return None;
    };
    ends.chunks(2)
        .filter_map(|range| Some((*range.first()?, *range.last()?)))
        .filter(|(first, last)| first.is_finite() && last.is_finite())
        .reduce(|(first, last), (low, high)| (first.min(low), last.max(high)))
}

fn is_identity(
    plugin: &PluginRef,
    handle: Handle,
    request: &RenderRequest,
) -> Result<Option<(String, f64)>, RenderError> {
    let mut in_args = PropertySet::new();
    in_args.seed(keys::TIME, PropValue::double(request.time));
    in_args.seed(keys::RENDER_SCALE, PropValue::Double(vec![1.0, 1.0]));
    in_args.seed(
        keys::RENDER_WINDOW,
        PropValue::Int(request.bounds.as_array().to_vec()),
    );
    if let Ok(field) = PropValue::string(values::IMAGE_FIELD_NONE) {
        in_args.seed(keys::FIELD_TO_RENDER, field);
    }

    let mut seed = PropertySet::new();
    if let Ok(empty) = PropValue::string("") {
        seed.seed(keys::NAME, empty);
    }
    seed.seed(keys::TIME, PropValue::double(request.time));

    let (status, answer) =
        dispatch_for_answer(plugin, handle, actions::IS_IDENTITY, in_args, seed)?;
    match status {
        // `kOfxStatOK` from this action means "yes, and here is the clip".
        Status::Ok => {
            let name = answer
                .get_string(keys::NAME, 0)
                .map(|text| text.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.is_empty() {
                Ok(None)
            } else {
                let at = answer.get_double(keys::TIME, 0).unwrap_or(request.time);
                Ok(Some((name, at)))
            }
        }
        // `kOfxStatReplyDefault` is "no, render me properly".
        Status::ReplyDefault => Ok(None),
        status => Err(RenderError::Plugin {
            action: actions::IS_IDENTITY,
            status,
        }),
    }
}

/// The `inArgs` of `beginSequenceRender` and `endSequenceRender`. One frame is
/// a sequence of one; the host is not a render farm node, so nothing here is
/// sequential or interactive.
fn sequence_args(request: &RenderRequest, device: Option<&DeviceImages>) -> PropertySet {
    let mut args = PropertySet::new();
    args.seed(
        keys::FRAME_RANGE,
        PropValue::Double(vec![request.time, request.time]),
    );
    args.seed(keys::FRAME_STEP, PropValue::double(1.0));
    args.seed(keys::IS_INTERACTIVE, PropValue::int(0));
    args.seed(keys::RENDER_SCALE, PropValue::Double(vec![1.0, 1.0]));
    args.seed(keys::SEQUENTIAL_RENDER_STATUS, PropValue::int(0));
    args.seed(keys::INTERACTIVE_RENDER_STATUS, PropValue::int(0));
    // The stock support library reads every GPU argument on the begin, the
    // render and the end, so all of them are there whichever path this is.
    crate::gpu::render_args(&mut args, device);
    args
}

fn render_args(request: &RenderRequest, device: Option<&DeviceImages>) -> PropertySet {
    let mut args = PropertySet::new();
    args.seed(keys::TIME, PropValue::double(request.time));
    if let Ok(field) = PropValue::string(values::IMAGE_FIELD_NONE) {
        args.seed(keys::FIELD_TO_RENDER, field);
    }
    args.seed(
        keys::RENDER_WINDOW,
        PropValue::Int(request.bounds.as_array().to_vec()),
    );
    args.seed(keys::RENDER_SCALE, PropValue::Double(vec![1.0, 1.0]));
    args.seed(keys::SEQUENTIAL_RENDER_STATUS, PropValue::int(0));
    args.seed(keys::INTERACTIVE_RENDER_STATUS, PropValue::int(0));
    args.seed(keys::RENDER_QUALITY_DRAFT, PropValue::int(0));
    crate::gpu::render_args(&mut args, device);
    args
}

fn rect_as_doubles(rect: RectI) -> PropValue {
    PropValue::Double(vec![
        f64::from(rect.x1),
        f64::from(rect.y1),
        f64::from(rect.x2),
        f64::from(rect.y2),
    ])
}

/// A pixel rectangle out of a double property, rounded **outwards** — a region
/// rounded inwards loses a row of the picture at its edge.
fn rect_from_doubles(props: &PropertySet, key: &str) -> Option<RectI> {
    let read = |index: usize| props.get_double(key, index).ok();
    let (x1, y1, x2, y2) = (read(0)?, read(1)?, read(2)?, read(3)?);
    let floor = |value: f64| {
        value
            .floor()
            .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    };
    let ceil = |value: f64| value.ceil().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    Some(RectI {
        x1: floor(x1),
        y1: floor(y1),
        x2: ceil(x2),
        y2: ceil(y2),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
