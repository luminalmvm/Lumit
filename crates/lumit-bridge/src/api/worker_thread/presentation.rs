use super::*;

#[derive(Default)]
#[frb(ignore)]
pub(super) struct Pressure {
    reduced: bool,
    once: bool,
    yields: u32,
    retry: Option<web_time::Instant>,
}

impl Playback {
    pub(super) fn yield_frame(&mut self, frame: u64) {
        self.next = frame;
        self.ended = false;
        self.pressure.reduced = std::mem::replace(&mut self.pressure.once, true);
        self.prefetched_to = None;
        self.cut_ahead_to = None;
        let backoff = self.pressure.yields;
        self.pressure.yields = backoff.saturating_add(1);
        self.pressure.retry = (backoff > 0).then(|| {
            web_time::Instant::now() + std::time::Duration::from_millis(250 << (backoff - 1).min(3))
        });
    }
}

#[frb(ignore)]
pub(super) fn finish_showing(state: &mut WorkerState) {
    let Some(playback) = state.playback.as_mut() else {
        return;
    };
    if let Some(showing) = playback.showing.take() {
        state.renderer.wait_until_shown(&showing);
    }
    if std::mem::take(&mut playback.tracing) {
        state.renderer.hear_back(true);
    }
}

#[frb(ignore)]
pub(super) fn play_one_frame(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    // File whatever the decode-ahead thread has finished into the renderer's
    // cache, so the renders below find their source pixels already decoded.
    for done in state.prefetcher.drain() {
        state.renderer.preload_decoded(done);
    }

    // The pre-roll: the sound starts once the picture has something banked to
    // start alongside it (or the budget is spent), not at the press of play.
    if let Some(playback) = &mut state.playback {
        if !playback.pre_rolled && playback.pre_roll_done(playback.ring.len()) {
            playback.pre_rolled = true;
            let document = playback.pending_audio.take();
            let start = playback.sound_at(playback.from as f64 / playback.fps);
            // The clock's baseline is now, not when the request arrived: the
            // pre-roll's own milliseconds are not playback time, and counting
            // them would have adaptive skip straight over the frames just
            // banked. A silent leg needs the baseline too.
            playback.started = web_time::Instant::now();
            start_audio(
                playback.comp.id,
                start,
                document,
                playback.slow,
                playback.audio_span(),
            );
            playback.settle_audio();
        }
        shuttle::follow(playback);
    }

    // Present first: at a frame boundary the due picture goes out BEFORE the
    // next render is started, so an expensive render never delays a present
    // that was already payable.
    if let Some(playback) = &mut state.playback {
        if playback.tracing {
            state.renderer.hear_back(false);
        }
        let queued: Vec<u64> = playback.ring.iter().map(|(frame, ..)| *frame).collect();
        if playback
            .showing
            .as_ref()
            .is_some_and(|showing| state.renderer.shown(showing))
        {
            playback.showing = None;
        }
        let draw_on = playback.showing.is_some()
            && playback.may_draw_on()
            && playback.pressure.retry.is_none();
        let choice = playback.present_choice(&queued).filter(|_| !draw_on);
        if let Some(chosen) = choice {
            if let Some(showing) = playback.showing.take() {
                state.renderer.wait_until_shown(&showing);
            }
            let first = playback.last_presented.is_none();
            // Everything before the chosen entry arrived too late — adaptive's
            // clock has passed it (every-frame always chooses the front, so
            // this drops nothing there). Rendered but never shown; the frame
            // cache keeps the work.
            let Some((frame, tier, prepared)) = playback.ring.drain(..=chosen).last() else {
                return;
            };
            let now = web_time::Instant::now();
            playback.last_presented = Some(now);
            // How long after it was due this picture is going out. The first
            // of a run was not due at any time.
            let late = playback
                .next_present_due
                .map(|due| now.saturating_duration_since(due));
            if matches!(playback.mode, BridgePlaybackMode::EveryFrame) {
                // Step the present grid: the next frame is due one comp period
                // after this one was SCHEDULED, not after it went out, so the
                // rate holds however untidy each individual present is.
                let period = std::time::Duration::from_secs_f64(1.0 / playback.fps.max(1.0));
                let (catching_up, due) = crate::playback::catch_up_due(
                    playback.catching_up,
                    playback.next_present_due,
                    now,
                    period,
                );
                playback.catching_up = catching_up;
                playback.next_present_due = Some(due);
                state.present_due = playback.next_present_due;
            }
            // Playback moves the playhead: keep the idle fill's anchor with
            // it, so a stop resumes filling from where the user actually is.
            state.last_shown = Some((
                playback.view,
                playback.comp.clone(),
                playback.source_frame(frame),
                playback.scale,
            ));
            state.fill_at = None;
            state.fill_exhausted = false;
            // Not on a reverse leg, which the jog sounds: no forward mix.
            if matches!(playback.mode, BridgePlaybackMode::EveryFrame)
                && !playback.reverse
                && playback.catching_up.is_none()
            {
                chase_audio(playback, frame, late);
            }
            let present_started = web_time::Instant::now();
            // The time the angle viewer may take: up to half a frame past
            // the program's next picture, which the present grid takes up.
            // None while this picture was that late itself or the ring is
            // under half: the program comes first.
            let period = 1.0 / playback.fps.max(1.0);
            let room = (playback.ring.len() * 2 >= playback.capacity())
                .then(|| period * 1.5 - late.map_or(0.0, |l| l.as_secs_f64()))
                .filter(|room| *room > period);
            let program = playback.comp.id;
            let frame = playback.source_frame(frame);
            playback.showing = present_ring_frame(
                &mut state.renderer,
                frame,
                tier,
                &prepared,
                stream,
                playback.view,
            );
            if let Some(showing) = playback.showing.take_if(|_| first) {
                state.renderer.wait_until_shown(&showing);
            }
            // What the hand-off cost, and the sparse pace line it feeds.
            playback
                .present_costs
                .push(present_started.elapsed().as_secs_f64());
            // The angle viewer moves with the program.
            item::follow(state, stream, program, frame, room);
            let waiting = std::mem::take(&mut state.scope_waiting);
            if !waiting.is_empty() {
                for req in waiting {
                    #[cfg(not(target_arch = "wasm32"))]
                    if let Some(playback) = state
                        .playback
                        .as_mut()
                        .filter(|p| (p.comp.id, p.view) == (req.comp.id, req.view))
                    {
                        playback.tracing = true;
                        trace_shown(req, &state.renderer, &prepared, stream);
                        continue;
                    }
                    if let Err(err) = trace_scope(req, state, stream) {
                        note!("Dropping the trace: {err}");
                    }
                }
                return;
            }
            let Some(playback) = &mut state.playback else {
                return;
            };
            playback.report_pace();
            return;
        }
    }

    let Some(playback) = &mut state.playback else {
        return;
    };

    // Render ahead while the ring has room and frames remain.
    if let Some(due) = playback.pressure.retry {
        let left = due.saturating_duration_since(web_time::Instant::now());
        if !left.is_zero() {
            crate::turns::pause(left.min(std::time::Duration::from_millis(4)));
            return;
        }
        playback.pressure.retry = None;
    }

    if playback.ring.len() < playback.capacity() {
        let store = {
            let Ok(document) = state.project.state() else {
                return;
            };
            let Ok(document) = document.read() else {
                return;
            };
            std::sync::Arc::clone(&document.store)
        };
        let (document, revision, committed, heard) = staged::playing(&store);
        // An edit landed while the run was going. The frames banked ahead
        // were made from the document as it was, so all but the one about to
        // go out are made again: the edit is on screen a frame later, not a
        // ring later. One stays so the next present is not late for want of
        // a picture. A frame the edit did not touch keeps its name and comes
        // straight back off the card. Read before `has_more`, so an edit is
        // still heard while the last frames of a leg drain.
        if revision != playback.revision {
            playback.revision = revision;
            if let Some(stale) = playback.ring.get(1).map(|(frame, ..)| *frame) {
                playback.ring.truncate(1);
                playback.next = stale;
                playback.ended = false;
            }
            if committed != playback.heard {
                playback.heard = committed;
                refresh_audio(playback, &heard);
            }
        }
        if playback.has_more() {
            if let Some(left) = playback.hold_for_present() {
                crate::turns::pause(left.min(std::time::Duration::from_millis(4)));
                return;
            }
            let _stop = lumit_render::cancel::Scope::new(state.epochs.transport.token());
            // Playback shows what the Viewer shows: with the chip on, the run
            // plays the cut picture, and every name below is of the cut
            // document so the look-ahead and the tiers agree with the frame
            // that gets composited.
            let document = viewed_kept(
                &mut state.viewed,
                state.prefix,
                state.camera_views.get(&playback.view).copied(),
                revision,
                document,
            );
            // The adaptive tier applies at RENDER time — the whole point of a
            // coarser tier is a cheaper composite, so it must be in
            // force while the frame is made, not when it is shown. Read before
            // the render so the cost can be attributed to it afterwards.
            let tier = if playback.pressure.reduced {
                lumit_eval::schedule::COARSEST_TIER
            } else if matches!(playback.mode, BridgePlaybackMode::Adaptive) {
                crate::realtime::tier()
            } else {
                1
            };
            let quality = playback_quality(playback.scale, BridgePlaybackMode::Adaptive, tier);
            let comp_id = playback.comp.id;
            // BGRA on the Windows shared-texture path (ANGLE only opens BGRA
            // surfaces); RGBA everywhere else.
            let bgra = zero_copy_wants_bgra();
            state.renderer.sync_colour(&document);
            #[cfg(target_arch = "wasm32")]
            let (quality, tier) = if tier > 1 && playback.pressure.yields == 0 {
                let own = quality_for(playback.scale);
                let (next, view) = (
                    playback.source_frame(playback.next),
                    state.view_id.load(std::sync::atomic::Ordering::Relaxed),
                );
                let name = named(
                    &mut state.names,
                    &state.renderer,
                    (&document, revision),
                    (view, comp_id, next),
                    own,
                );
                if name.is_some_and(|key| held_in_a_tier(&state.renderer, &state.disk, key, bgra)) {
                    (own, 1)
                } else {
                    (quality, tier)
                }
            } else {
                (quality, tier)
            };
            crate::name_ahead::name_ahead(
                &mut state.names,
                &state.renderer,
                &document,
                (
                    revision,
                    state.view_id.load(std::sync::atomic::Ordering::Relaxed),
                    comp_id,
                    crate::names::tag(quality),
                ),
                quality,
                playback.source_frame(playback.next),
                if playback.reverse { 0 } else { playback.last },
                playback.speed,
            );
            // Every-frame only: when the NEXT frame's bytes are on their way
            // up from disk, hold the composite a bounded moment — the copy is
            // far cheaper than making the frame again, and every-frame
            // promises every frame, not any particular arrival time
            // ([`crate::playback::wait_for_disk`]). Adaptive keeps chasing
            // its clock instead.
            let mut from_cache = false;
            if matches!(playback.mode, BridgePlaybackMode::EveryFrame) {
                let peek = playback.next;
                // The field, not `state.view_id()`: `playback` is a live borrow
                // of a sibling field, and reading one field is disjoint from
                // borrowing another.
                let view = state.view_id.load(std::sync::atomic::Ordering::Relaxed);
                let name = named(
                    &mut state.names,
                    &state.renderer,
                    (&document, revision),
                    (view, comp_id, peek),
                    quality,
                );
                if let Some(key) = name {
                    from_cache = state.renderer.has_frame_texture(key, bgra)
                        || crate::framecache::contains(key);
                    if playback.serving_cache && !from_cache && !playback.ring.is_empty() {
                        crate::turns::pause(std::time::Duration::from_micros(500));
                        return;
                    }
                    // With a picture banked this frame is ahead of need, so
                    // it waits for a read-back slot rather than cost the
                    // frame it would push off the card.
                    if !state.renderer.has_frame_texture(key, bgra)
                        && !playback.ring.is_empty()
                        && card_backed_up(&state.renderer)
                    {
                        crate::turns::pause(std::time::Duration::from_micros(500));
                        return;
                    }
                    if !state.renderer.has_frame_texture(key, bgra)
                        && !crate::framecache::contains(key)
                    {
                        if state.disk.contains(key) && !state.disk_wanted.contains_key(&key) {
                            let provenance = lumit_render::headless::FrameProvenance {
                                comp: comp_id,
                                frame: peek,
                                scale_q: lumit_render::headless::preview_scale_q(quality),
                                quality,
                            };
                            line_up_frame(
                                &mut state.renderer,
                                &state.disk,
                                &mut state.disk_wanted,
                                key,
                                provenance,
                            );
                        }
                        let asked_ago =
                            state.disk_wanted.get(&key).map(|want| want.asked.elapsed());
                        let banked = !playback.ring.is_empty();
                        if crate::playback::wait_for_disk(asked_ago, banked) {
                            // A sliver of sleep, not a spin: the copy is
                            // collected at the top of the next turn, and a
                            // stop arriving mid-wait is still seen promptly.
                            crate::turns::pause(std::time::Duration::from_micros(500));
                            return;
                        }
                        if asked_ago.is_some() {
                            // The read never came (the file has gone from
                            // under the session): composite below, and stop
                            // counting the ask as pending.
                            state.disk_wanted.remove(&key);
                        }
                    }
                }
            }
            if let Some(position) = playback.advance() {
                let ahead_started = web_time::Instant::now();
                let frame = playback.source_frame(position);
                #[cfg(not(target_arch = "wasm32"))]
                let (quality, observed_tier) =
                    if matches!(playback.mode, BridgePlaybackMode::Adaptive)
                        && playback.pressure.yields == 0
                    {
                        adaptive_preview::ready_quality(
                            state, &document, frame, quality, tier, bgra,
                        )
                    } else {
                        (quality, tier)
                    };
                #[cfg(target_arch = "wasm32")]
                let observed_tier = tier;
                let Some(playback) = &mut state.playback else {
                    return;
                };
                #[cfg(not(target_arch = "wasm32"))]
                let tier = if quality == quality_for(playback.scale) {
                    1
                } else {
                    observed_tier
                };
                if position > playback.last && playback.source_frame(position - 1) >= frame {
                    playback.prefetched_to = None;
                    playback.cut_ahead_to = None;
                    playback.turn_lined_to = None;
                }
                // Post the COMING frames' source decodes to the decode-ahead
                // thread before this frame's render occupies the loop, so those
                // decodes and this composite run at the same time. The watermark
                // posts each frame once per run; an adaptive skip jumps it
                // along with the playhead. A reverse leg walks down instead,
                // and a shuttle asks only for the frames its stride lands on.
                let speed = playback.speed;
                let starting = playback.last_presented.is_none() || from_cache;
                let reach = if playback.last_presented.is_none() && !from_cache {
                    0
                } else if from_cache {
                    2 * speed
                } else if playback.ring.is_empty() {
                    speed
                } else {
                    crate::playback::PREFETCH_AHEAD * speed
                };
                let coming: Vec<u64> = if playback.reverse {
                    let stop = frame.saturating_sub(reach);
                    let start = playback
                        .prefetched_to
                        .map_or(frame, |posted| posted.min(frame));
                    (stop..start)
                        .rev()
                        .filter(|ahead| (frame - ahead).is_multiple_of(speed))
                        .collect()
                } else {
                    let ahead_to = frame.saturating_add(reach).min(playback.last);
                    let from = playback
                        .prefetched_to
                        .map_or(frame + 1, |posted| posted + 1)
                        .max(frame + 1);
                    (from..=ahead_to)
                        .filter(|ahead| (ahead - frame).is_multiple_of(speed))
                        .collect()
                };
                let mut coming_held = true;
                let unread = playback.prefetched_to.is_none_or(|posted| {
                    if playback.reverse {
                        posted > frame
                    } else {
                        posted < frame
                    }
                });
                if unread && reach > 0 && !from_cache {
                    let wants = state
                        .renderer
                        .prefetch_wants(&document, comp_id, frame, quality)
                        .into_iter()
                        .filter(|w| {
                            !state
                                .renderer
                                .holds_decoded(w.item, w.frame, w.target_width)
                        })
                        .collect();
                    state.renderer.read_ahead(&mut state.prefetcher, wants);
                }
                for &future in &coming {
                    let view = state.view_id.load(std::sync::atomic::Ordering::Relaxed);
                    let name = named(
                        &mut state.names,
                        &state.renderer,
                        (&document, revision),
                        (view, comp_id, future),
                        quality,
                    );
                    // Only a frame that has to be composited needs its footage.
                    // Decoding for one a tier already holds is work nobody
                    // uses, and it made the pictures of a cached span go out
                    // late.
                    let held = name
                        .is_some_and(|key| held_in_a_tier(&state.renderer, &state.disk, key, bgra));
                    coming_held &= held;
                    if !held {
                        let wants = state
                            .renderer
                            .prefetch_wants(&document, comp_id, future, quality);
                        state.renderer.read_ahead(&mut state.prefetcher, wants);
                    }
                    if let Some(key) = name {
                        let provenance = lumit_render::headless::FrameProvenance {
                            comp: comp_id,
                            frame: future,
                            scale_q: lumit_render::headless::preview_scale_q(quality),
                            quality,
                        };
                        let uploaded = line_up_frame(
                            &mut state.renderer,
                            &state.disk,
                            &mut state.disk_wanted,
                            key,
                            provenance,
                        );
                        if uploaded {
                            mark_banked(
                                state.published_bar,
                                &mut state.bar_strip,
                                &mut state.bar_dirty,
                                comp_id,
                                future,
                                provenance.scale_q,
                            );
                        }
                    }
                }
                if let Some(&edge) = coming.last() {
                    playback.prefetched_to = Some(edge);
                }
                // A loop about to turn: bring the first frames of the next
                // lap up the tiers as this one runs out, so the turn does not
                // wait on a read off disk.
                if let Some(start) = playback.loops_to {
                    let left = playback.last.saturating_sub(frame);
                    let reach = start
                        .saturating_add(DISK_PRE_ASK.saturating_sub(left))
                        .min(frame);
                    let from = playback.turn_lined_to.map_or(start, |done| done + 1);
                    for early in from..reach {
                        let view = state.view_id.load(std::sync::atomic::Ordering::Relaxed);
                        let name = named(
                            &mut state.names,
                            &state.renderer,
                            (&document, revision),
                            (view, comp_id, early),
                            quality,
                        );
                        if let Some(key) = name {
                            let provenance = lumit_render::headless::FrameProvenance {
                                comp: comp_id,
                                frame: early,
                                scale_q: lumit_render::headless::preview_scale_q(quality),
                                quality,
                            };
                            line_up_frame(
                                &mut state.renderer,
                                &state.disk,
                                &mut state.disk_wanted,
                                key,
                                provenance,
                            );
                        }
                        playback.turn_lined_to = Some(early);
                    }
                }
                // And a second ahead, the clips about to start: their files
                // are opened now, so the cut does not wait for it. Forward
                // only, a reverse leg crosses its edit points as it always
                // did.
                // Not while the frames coming are held: nothing in them will
                // be decoded. The asking picks up where it left off at the
                // first frame that is not.
                let cached_span = coming_held && !coming.is_empty();
                if !starting && !playback.reverse && !cached_span {
                    let fps = document.comp(comp_id).map_or(60.0, |c| c.frame_rate.fps());
                    let window = crate::playback::cut_window(
                        frame,
                        playback.cut_ahead_to,
                        fps,
                        speed,
                        playback.last,
                    );
                    if let Some((after, through)) = window {
                        let wants = state
                            .renderer
                            .cut_wants(&document, comp_id, after, through, quality);
                        // Kept open until the clips have started, which is
                        // this many rendered frames away at most.
                        let frames_ahead = (through - frame) / speed.max(1);
                        state.prefetcher.request_ahead(wants, frames_ahead);
                        playback.cut_ahead_to = Some(through);
                    }
                }
                // Every frame promises each frame as it is, so a Lens flare
                // bakes inside the frame. One drawn with the lens before it is
                // not kept, and making it again on the next lap stops the sound.
                let retry = playback.pressure.yields > 0 && tier > 1 && !from_cache;
                let exact = matches!(playback.mode, BridgePlaybackMode::EveryFrame);
                #[cfg(target_arch = "wasm32")]
                if web::footage_waits(state, &document, comp_id, frame, quality) {
                    return;
                }
                if exact {
                    state.renderer.set_deferred_flare_bakes(false);
                }
                let started = web_time::Instant::now();
                let before = over_budget::mark(state);
                let yields = state.renderer.frames_yielded();
                let rendered = {
                    let _draft =
                        retry.then(|| lumit_render::plan::drag_preview(quality.display_scale));
                    let name = (!retry)
                        .then(|| frame_name(state, &document, revision, comp_id, frame, quality))
                        .flatten();
                    prepare_named(state, &document, comp_id, frame, quality, bgra, name)
                };
                if exact {
                    state.renderer.set_deferred_flare_bakes(true);
                }
                let cost = started.elapsed().as_secs_f64();
                // `prepare_frame` borrowed the whole worker, so the playback state
                // has to be picked up again to file the result.
                let Some(playback) = &mut state.playback else {
                    return;
                };
                match rendered {
                    Ok(prepared) => {
                        playback.serving_cache = from_cache;
                        playback.ahead_cost = ahead_started.elapsed();
                        playback.pressure.retry = None;
                        playback.pressure.yields = 0;
                        playback.ring.push_back((position, tier, prepared));
                        playback.costs.push(cost);
                        // Tell the realtime controller what that frame cost, so
                        // playback can drop to a coarser preview when this machine
                        // cannot hold the composition's rate. Here because
                        // this is the only place that knows both halves: what the
                        // worker measured, and whether the clock has run away from
                        // it regardless (`observed_cost`).
                        let held_up = std::mem::take(&mut playback.held_up);
                        if matches!(playback.mode, BridgePlaybackMode::Adaptive) && !held_up {
                            crate::realtime::observe(
                                playback.observed_cost(cost),
                                playback.fps,
                                crate::realtime::tier_scale(observed_tier),
                            );
                        }
                    }
                    Err(_) if lumit_render::cancel::requested() => {
                        playback.next = position;
                        playback.ended = false;
                    }
                    Err(_)
                        if state.renderer.frames_yielded() != yields
                            && playback.pressure.yields < 6 =>
                    {
                        playback.yield_frame(position);
                    }
                    Err(err) => {
                        // A frame that will not render stops playback rather than
                        // spinning on it — the alternative is a silent loop burning
                        // a core on a comp that cannot be drawn.
                        note!("Playback stopped: {err}");
                        let revision = playback.revision;
                        finish_showing(state);
                        state.playback = None;
                        _ = stream.add(WorkerResponse::PlaybackEnded);
                        over_budget::tell(state, stream, before, revision, comp_id, false);
                    }
                }
                return;
            }
        }
        // Nothing left to schedule: playback ends once the ring has drained
        // and the last picture has had its frame on screen. That frame is
        // also when a loop's next leg is asked for, and a leg that arrives
        // inside it carries on from this one without the frontend hearing of
        // an end in between.
        if playback.ring.is_empty() {
            let period = std::time::Duration::from_secs_f64(1.0 / playback.fps.max(1.0));
            if playback
                .last_presented
                .is_some_and(|at| at.elapsed() < period)
            {
                crate::turns::pause(std::time::Duration::from_micros(500));
                return;
            }
            finish_showing(state);
            state.playback = None;
            _ = stream.add(WorkerResponse::PlaybackEnded);
            return;
        }
    }

    // Ring full (or everything is rendered) and nothing due: wait, in slices
    // capped well below a frame so a stop or a seek arriving mid-wait is still
    // acted on promptly — the loop simply comes back round.
    let queued: Vec<u64> = playback.ring.iter().map(|(frame, ..)| *frame).collect();
    if let Some(wait) = playback.wait_until_present(&queued) {
        // The last stretch before the due time is spun, not slept: an OS sleep
        // is only as fine as the system timer, and oversleeping the due time by
        // one timer tick is a whole frame at 100 fps. The spin is bounded by
        // the same 2 ms, so a stop arriving mid-wait is still seen promptly.
        const SPIN: std::time::Duration = std::time::Duration::from_millis(2);
        if wait > SPIN {
            crate::turns::pause((wait - SPIN).min(std::time::Duration::from_millis(4)));
        } else {
            crate::turns::spin(wait);
        }
    }
}

/// Show one already-rendered ring frame — the present half of the pipeline,
/// one GPU copy plus the handle relay to Dart. A failed present drops the
/// frame and says so; it never takes playback down.
#[frb(ignore)]
fn present_ring_frame(
    renderer: &mut HeadlessRenderer,
    frame: u64,
    tier: u32,
    prepared: &lumit_render::headless::PreparedFrame,
    stream: &mut WorkerResponseStream,
    view: u32,
) -> Option<lumit_render::headless::Showing> {
    #[cfg(any(
        all(windows, feature = "shared-texture"),
        all(target_os = "macos", feature = "shared-texture-macos"),
        target_arch = "wasm32"
    ))]
    {
        let (reach, cut) = (prepared.reach(), prepared.cut());
        let preparing = renderer.effects_preparing();
        let stream = stream.clone();
        let told = move |shared: lumit_render::headless::SharedFrameInfo| {
            _ = stream.add(WorkerResponse::RenderedSharedTexture(
                BridgeSharedFrameInfo {
                    handle: shared.handle,
                    frame,
                    width: shared.width,
                    height: shared.height,
                    tier,
                    view,
                    reach: reach.map(|r| r.rect.map(f64::from)),
                    reach_at_limit: reach.is_some_and(|r| r.at_limit),
                    cut,
                    stand_in: false,
                    preparing,
                },
            ));
        };
        match renderer.show_prepared(prepared, view, told) {
            Ok(showing) => Some(showing),
            Err(err) => {
                note!("Shared-texture present failed, dropping frame: {err}");
                None
            }
        }
    }

    #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
    match renderer.present_prepared_dmabuf(prepared, view) {
        Ok(shared) => {
            _ = stream.add(WorkerResponse::RenderedDMABuf(BridgeSharedFrameInfoLinux {
                fd: shared.fd,
                frame,
                width: shared.width,
                height: shared.height,
                stride: shared.stride,
                offset: shared.offset,
                drm_fourcc: shared.drm_fourcc,
                modifier: shared.modifier,
                render_node: shared
                    .render_node
                    .map(|(major, minor)| BridgeDrmNode { major, minor }),
                primary_node: shared
                    .primary_node
                    .map(|(major, minor)| BridgeDrmNode { major, minor }),
                tier,
                view,
                reach: prepared.reach().map(|r| r.rect.map(f64::from)),
                reach_at_limit: prepared.reach().is_some_and(|r| r.at_limit),
                cut: prepared.cut(),
                stand_in: false,
                preparing: renderer.effects_preparing(),
            }));
        }
        Err(err) => note!("Shared DMA-BUF present failed, dropping frame: {err}"),
    }
    #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
    {
        None
    }

    #[cfg(not(any(
        all(windows, feature = "shared-texture"),
        all(target_os = "linux", feature = "shared-texture-linux"),
        all(target_os = "macos", feature = "shared-texture-macos"),
        target_arch = "wasm32"
    )))]
    {
        let _ = (renderer, frame, tier, prepared, stream, view);
        note!("No zero-copy transport in this build; dropping the frame");
        None
    }
}
