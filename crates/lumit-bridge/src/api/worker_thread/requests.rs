use super::*;

/// Take everything queued, throw away what has been superseded, and serve the
/// rest.
#[frb(ignore)]
pub(super) fn handle_requests(
    request: WorkerRequest,
    receiver: &Receiver<WorkerRequest>,
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
) {
    {
        // Latest wins — but *per kind*, which is the whole point.
        //
        // Anything that queued while the previous frame rendered is superseded:
        // a drag emits a request every ~20 ms and a render takes longer, so
        // without this the worker works through a backlog nothing will ever
        // see, each one delaying the only frame the user is waiting for
        // (docs/13 §2, B3: the *first* frame after an interaction is budgeted).
        //
        // What a picture supersedes is another picture. Draining to the single
        // newest request of any kind meant a Scopes trace threw away every
        // frame render queued behind it — and during playback the Scopes panel
        // asks every 120 ms while the Viewer asks every tick, so the picture
        // froze on its first frame while the scopes kept updating. A trace and
        // a frame are different jobs; neither is the other's replacement.
        let (pictures, scopes, sample, superseded) =
            drain_to_newest(request, receiver, classify_request, state.active_view());
        // Deliberately not logged. Superseding is the normal, healthy case —
        // it is how a drag stays attached to the pointer — and a line per
        // completed render is console I/O on the worker thread for something
        // that happens sixty times a second. `cache_stats` is where to look for
        // how the Viewer is actually doing.
        let _ = superseded;

        // Pictures first: they are what the user is looking at, and a trace of
        // a frame that is about to be replaced is worth less than the frame.
        //
        // A frame that cannot be rendered is dropped, not fatal: the worker has
        // to survive to serve the next request.
        for request in pictures.into_iter().chain(scopes).chain(sample) {
            if !(matches!(request, WorkerRequest::TraceScope(_)) && state.playback.is_some()) {
                finish_showing(state);
            }
            let outcome = match request {
                // A newer picture for the same view stops this one part way.
                #[cfg(any(windows, target_os = "macos"))]
                WorkerRequest::ResolveFrame(request) => {
                    let result = resolve::frame(
                        state,
                        &request.composition,
                        request.seconds,
                        request.gpu,
                        request.end,
                    );
                    let _ = request.reply.send(result);
                    Ok(())
                }
                WorkerRequest::RenderComp(req) => {
                    let mut watch = vec![state.epochs.lane(req.view).token()];
                    if req.view == state.active_view() {
                        watch.push(state.epochs.lane(PREVIEW_LANE).token());
                    }
                    let epochs = state.epochs.clone();
                    let mut at_once = Vec::new();
                    if state.playback.is_some() {
                        at_once.push(state.epochs.transport.token());
                    }
                    let turn = crate::lanes::Lanes::begin(&epochs.stops, req.view, watch, at_once);
                    let out = render_comp(req, state, stream);
                    crate::lanes::Lanes::end(&epochs.stops, turn);
                    if let Some(playback) = &mut state.playback {
                        playback.catching_up = Some(crate::playback::CatchUp::START);
                        playback.held_up = true;
                    }
                    out
                }
                WorkerRequest::SamplePixels(req) => sample_pixels(req, state, stream),
                // Named for what it does rather than "render", so the three
                // variants do not all share a prefix that says nothing.
                // While playing, a trace waits for the moment after a
                // picture has gone out, which is when the most time is free.
                // It reads a whole frame back off the card, 5 to 15 ms, and
                // served as it arrived that came out of the next picture.
                WorkerRequest::TraceScope(req) if state.playback.is_some() => {
                    state
                        .scope_waiting
                        .retain(|older| older.lane() != req.lane());
                    state.scope_waiting.push(req);
                    Ok(())
                }
                WorkerRequest::TraceScope(req) => trace_scope(req, state, stream),
                WorkerRequest::RenderStaged(at) => staged::render(state, stream, at),
                WorkerRequest::Play(req) => start_playback(req, state),
                WorkerRequest::StopPlayback => {
                    state.playback = None;
                    Ok(())
                }
                WorkerRequest::SetCameraView {
                    comp,
                    pose,
                    view,
                    draft,
                    ground,
                    canvas,
                    display,
                } => {
                    let matte = state.camera_views.get(&view).and_then(|v| v.matte);
                    let shown = pose.is_some() || display != Default::default() || matte.is_some();
                    let latch = shown.then(|| ViewLatch {
                        comp,
                        pose: pose.map(|p| p.core()),
                        draft,
                        canvas,
                        display,
                        matte,
                    });
                    let ground = ground.and_then(|colour| ground_of(state, comp, colour));
                    set_view(state, view, latch, ground);
                    Ok(())
                }
                WorkerRequest::SetMatteView { view, matte } => {
                    views::set_matte_view(state, view, matte);
                    Ok(())
                }
                WorkerRequest::RenderItem(req) => item::render_item(req, state, stream),
                WorkerRequest::CloseView(view) => {
                    close_view(state, view);
                    Ok(())
                }
                WorkerRequest::SetViewerLook {
                    stops,
                    tone_map,
                    transparent_background,
                    region,
                    colour_view,
                    view,
                } => {
                    // Kept as well as applied, so a renderer rebuilt after a
                    // device loss is looked *through* the same way.
                    state.looks.insert(
                        view,
                        ViewerLook {
                            stops,
                            tone_map,
                            transparent_background,
                            region,
                            colour_view,
                            ..Default::default()
                        },
                    );
                    let shown = state.playback.as_ref().map_or(view, |p| p.view);
                    look_at(state, shown);
                    // The look is folded into every frame's name
                    // (`named_under_view`), so this message renames every
                    // frame without moving the document revision — the one
                    // case the name memo's revision check cannot see. Left
                    // standing, the memo kept serving the old look's names:
                    // the cache bar read all-zero and the idle fill
                    // re-rendered frames it had already banked, for as long
                    // as the grid was up — which is its default state.
                    state.names.clear();
                    // And both readers of those names start over: the bar
                    // sweep rebuilds against the new names rather than
                    // refining a strip of the old ones, and the fill gets to
                    // find its window cold again.
                    state.published_bar = None;
                    state.fill_exhausted = false;
                    Ok(())
                }
            };
            if let Err(err) = outcome {
                note!("Dropping frame: {err}");
            }
        }
    }
}

/// How the drain treats each request kind.
///
/// A [`WorkerRequest::RenderComp`] is always newest-wins, WHATEVER its mode:
/// since playback moved into the worker the only RenderComp traffic
/// is "show me the frame under the playhead", and a playhead position the
/// user has already dragged past will never be looked at. Treating every-frame
/// scrubs as keep-all — a leftover from the deleted Dart-side playback
/// pipeline — made a playhead drag render every frame it crossed, in order,
/// long after the user had let go.
///
/// Transport commands are not pictures and must never be dropped: superseding
/// a Stop would leave playback running with nothing left to stop it. A display
/// view is not a picture either, and for the same reason: the last one
/// queued is the state the renderer must end up in, so dropping one because a
/// newer request of another kind arrived would leave the Viewer exposing frames
/// after the user had set it back to neutral.
#[frb(ignore)]
pub(super) fn classify_request(r: &WorkerRequest) -> DrainClass {
    match r {
        #[cfg(any(windows, target_os = "macos"))]
        WorkerRequest::ResolveFrame(_) => DrainClass::PictureKeepAll,
        WorkerRequest::TraceScope(req) => DrainClass::Scope(req.lane()),
        WorkerRequest::SamplePixels(_) => DrainClass::Sample,
        WorkerRequest::Play(_)
        | WorkerRequest::StopPlayback
        | WorkerRequest::SetCameraView { .. }
        | WorkerRequest::SetMatteView { .. }
        | WorkerRequest::CloseView(_)
        | WorkerRequest::SetViewerLook { .. } => DrainClass::PictureKeepAll,
        WorkerRequest::RenderComp(req) => DrainClass::PictureNewestWins(req.view),
        WorkerRequest::RenderItem(req) => DrainClass::PictureNewestWins(req.view),
        // A staged drag preview names no view of its own: it inherits
        // whichever view was latched, and a drag fronts the view it is in
        // before it stages anything (docs/impl/multi-viewer.md §2.1). So the
        // whole preview lane collapses together, as it always did.
        WorkerRequest::RenderStaged(_) => DrainClass::PictureNewestWins(PREVIEW_LANE),
    }
}

/// How the drain treats one queued request.
#[frb(ignore)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DrainClass {
    /// A stale one is worthless: only the newest survives (a scrub — the
    /// playhead position behind the newest will never be looked at).
    ///
    /// **Per view.** Collapsing every picture to one newest would starve every
    /// Viewer view but whichever asked last, so the newest survives *for each
    /// view* and the views keep their arrival order between them
    /// (docs/impl/multi-viewer.md §2.4 rule 2).
    PictureNewestWins(u32),
    /// Every one is served, in order (transport commands: Play and Stop; and
    /// the display view, which is a setting rather than a picture).
    PictureKeepAll,
    /// A trace; the newest of each lane survives, served after the pictures.
    Scope(u64),
    /// A dropper read; the newest survives, served after the pictures — and in
    /// its own lane, not the trace's. The two are different questions, and a
    /// Scopes panel open while the dropper is armed must not make either one
    /// throw the other away (the same reasoning that gave a trace its own lane
    /// against a frame).
    Sample,
}

/// The lane every drag preview shares, whichever view it is in.
pub(super) const PREVIEW_LANE: u32 = u32::MAX;

/// Take everything queued and keep what its class says to keep.
///
/// Generic over the classifier so the policy can be tested on its own — a
/// `WorkerRequest` needs a live project behind it, and the rule being tested has
/// nothing to do with rendering.
///
/// Returns `(pictures_in_order, scopes, sample, superseded_count)`.
#[frb(ignore)]
pub(super) fn drain_to_newest<T>(
    first: T,
    receiver: &Receiver<T>,
    classify: impl Fn(&T) -> DrainClass,
    priority: u32,
) -> (Vec<T>, Vec<T>, Option<T>, usize) {
    let mut kept: Vec<T> = Vec::new();
    // One survivor per view, in the order the views first asked.
    let mut newest_wins: Vec<(u32, T)> = Vec::new();
    // One trace per lane, in the order the lanes first asked.
    let mut scopes: Vec<(u64, T)> = Vec::new();
    let mut sample = None;
    let mut superseded = 0usize;
    let mut newest = Some(first);
    while let Some(item) = newest.take() {
        match classify(&item) {
            DrainClass::Scope(lane) => match scopes.iter_mut().find(|(l, _)| *l == lane) {
                Some(slot) => {
                    slot.1 = item;
                    superseded += 1;
                }
                None => scopes.push((lane, item)),
            },
            DrainClass::Sample => {
                if sample.replace(item).is_some() {
                    superseded += 1;
                }
            }
            DrainClass::PictureKeepAll => kept.push(item),
            DrainClass::PictureNewestWins(view) => {
                // A frame of the view being worked in, asked after a drag
                // preview, is the frame the drag ended on: the preview is
                // older than it, and run after it (the active view goes
                // first) it would leave the drag's last, reduced picture on
                // screen until the playhead moved.
                if view == priority && view != PREVIEW_LANE {
                    if let Some(at) = newest_wins.iter().position(|(v, _)| *v == PREVIEW_LANE) {
                        newest_wins.remove(at);
                        superseded += 1;
                    }
                }
                match newest_wins.iter_mut().find(|(v, _)| *v == view) {
                    Some(slot) => {
                        slot.1 = item;
                        superseded += 1;
                    }
                    None => newest_wins.push((view, item)),
                }
            }
        }
        newest = receiver.try_recv().ok();
    }
    // **The view being worked in goes first** (docs/impl/multi-viewer.md §2.4
    // rule 3). Renders are serial on this thread, so a background view's frame
    // ahead of the active one's is that whole render of added latency on the
    // picture the pointer is in. Stable, so the other views keep the order
    // they asked in. Only the pictures are re-ordered: the kept ones are
    // transport commands, and a Stop that ran after the render it was meant to
    // stop would leave playback going.
    newest_wins.sort_by_key(|(view, _)| *view != priority);
    // A surviving newest-wins picture runs after the kept ones: the kept ones
    // were asked for earlier, and order is part of every-frame's contract.
    kept.extend(newest_wins.into_iter().map(|(_, item)| item));
    let scopes = scopes.into_iter().map(|(_, item)| item).collect();
    (kept, scopes, sample, superseded)
}
