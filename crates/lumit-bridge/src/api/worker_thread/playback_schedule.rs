use super::*;

#[frb(ignore)]
pub(super) fn play_one_frame(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    for done in state.prefetcher.drain() {
        state.renderer.preload_decoded(done);
    }

    if let Some(playback) = &mut state.playback {
        if !playback.pre_rolled && playback.pre_roll_done(playback.ready_frames().count()) {
            playback.pre_rolled = true;
            let document = playback.pending_audio.take();
            let start = playback.sound_at(playback.from as f64 / playback.fps);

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

    if let Some(playback) = &mut state.playback {
        if let Some((shown, prepared)) = playback.show_next(&mut state.renderer, stream) {
            let frame = shown.frame;
            let now = shown.at;
            playback.last_presented = Some(now);

            let late = playback
                .next_present_due
                .map(|due| now.saturating_duration_since(due));
            if matches!(playback.mode, BridgePlaybackMode::EveryFrame) {
                let period = std::time::Duration::from_secs_f64(1.0 / playback.fps.max(1.0));
                let (catching_up, due) = shown.paced.unwrap_or_else(|| {
                    crate::playback::catch_up_due(
                        playback.catching_up,
                        playback.next_present_due,
                        now,
                        period,
                    )
                });
                playback.catching_up = catching_up;
                playback.next_present_due = Some(due);
                state.present_due = playback.next_present_due;
            }

            state.last_shown = Some((playback.view, playback.comp.clone(), frame, playback.scale));
            state.fill_at = None;
            state.fill_exhausted = false;

            if matches!(playback.mode, BridgePlaybackMode::EveryFrame)
                && !playback.reverse
                && playback.catching_up.is_none()
            {
                chase_audio(playback, frame, late, shown.audio);
            }

            let period = 1.0 / playback.fps.max(1.0);
            let room = (playback.ring.len() * 2 >= playback.capacity())
                .then(|| period * 1.5 - late.map_or(0.0, |l| l.as_secs_f64()))
                .filter(|room| *room > period);
            let program = playback.comp.id;
            playback.present_costs.push(shown.cost);

            item::follow(state, stream, program, frame, room);
            let waiting = std::mem::take(&mut state.scope_waiting);
            if !waiting.is_empty() {
                for req in waiting {
                    #[cfg(not(target_arch = "wasm32"))]
                    if state
                        .playback
                        .as_ref()
                        .is_some_and(|p| (p.comp.id, p.view) == (req.comp.id, req.view))
                    {
                        scope::trace_shown(req, &state.renderer, &prepared, stream);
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

        if revision != playback.revision {
            playback.revision = revision;
            frame_trace::mark("play_edit", playback.session, revision, playback.next);
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            state.renderer.prepare_project_pipelines(&document);
            playback.revise_pictures();
            state.disk.cancel_reads();
            state.disk_wanted.clear();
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
            let document = viewed_kept(
                &mut state.viewed,
                state.prefix.clone(),
                state.camera_views.get(&playback.view).copied(),
                revision,
                document,
            );

            let tier = if playback.pressure.reduced {
                lumit_eval::schedule::COARSEST_TIER
            } else if matches!(playback.mode, BridgePlaybackMode::Adaptive) {
                crate::realtime::tier()
            } else {
                lumit_eval::schedule::FINEST_TIER
            };
            let quality = playback_quality(playback.scale, BridgePlaybackMode::Adaptive, tier);
            let comp_id = playback.comp.id;

            let bgra = zero_copy_wants_bgra();

            let preview_cache = crate::framecache::preview_enabled();
            if preview_cache {
                state.renderer.sync_colour(&document);
            }
            #[cfg(target_arch = "wasm32")]
            let (quality, tier) = if tier > 1 && playback.pressure.yields == 0 {
                let own = quality_for(playback.scale);
                let (next, view) = (
                    playback.source_frame(playback.next),
                    state.view_id.load(std::sync::atomic::Ordering::Relaxed),
                );
                let name = preview_cache
                    .then(|| {
                        state.names.get_or_compute(
                            revision,
                            view,
                            comp_id,
                            next,
                            crate::names::tag(own),
                            || {
                                state
                                    .renderer
                                    .frame_key_presynced(&document, comp_id, next, own)
                            },
                        )
                    })
                    .flatten();
                if name.is_some_and(|key| held_in_a_tier(&state.renderer, &state.disk, key, bgra)) {
                    (own, 1)
                } else {
                    (quality, tier)
                }
            } else {
                (quality, tier)
            };

            if preview_cache && !playback.reverse {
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
                    playback.last,
                    playback.rate.frames(1),
                );
            }
            let mut from_cache = false;
            if preview_cache && matches!(playback.mode, BridgePlaybackMode::EveryFrame) {
                let peek = playback.source_frame(playback.next);

                let view = state.view_id.load(std::sync::atomic::Ordering::Relaxed);
                let name = state.names.get_or_compute(
                    revision,
                    view,
                    comp_id,
                    peek,
                    crate::names::tag(quality),
                    || {
                        state
                            .renderer
                            .frame_key_presynced(&document, comp_id, peek, quality)
                    },
                );
                if let Some(key) = name {
                    from_cache = state.renderer.has_frame_texture(key, bgra)
                        || crate::framecache::contains(key);
                    if playback.serving_cache
                        && !from_cache
                        && !playback.ring.is_empty()
                        && !playback.presents_itself()
                    {
                        crate::turns::pause(std::time::Duration::from_micros(500));
                        return;
                    }
                    if !state.renderer.has_frame_texture(key, bgra)
                        && !playback.ring.is_empty()
                        && card_backed_up(&state.renderer)
                    {
                        crate::turns::pause(std::time::Duration::from_micros(500));
                        return;
                    }
                    if !from_cache && playback.pressure.arrived.take() != Some(key) {
                        if state.disk.contains(key) {
                            let provenance = lumit_render::headless::FrameProvenance {
                                comp: comp_id,
                                frame: peek,
                                scale_q: lumit_render::headless::preview_scale_q(quality),
                                quality,
                            };
                            cache_transfers::request_disk(
                                &state.disk,
                                &mut state.disk_wanted,
                                key,
                                provenance,
                                bgra,
                            );
                        }
                        let asked_ago =
                            state.disk_wanted.get(&key).map(|want| want.asked.elapsed());
                        let banked = !playback.ring.is_empty();
                        if crate::playback::wait_for_disk(asked_ago, banked) {
                            crate::turns::pause(std::time::Duration::from_micros(500));
                            return;
                        }
                        if asked_ago.is_some() {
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
                    lumit_eval::schedule::FINEST_TIER
                } else {
                    observed_tier
                };

                if position > playback.last && playback.source_frame(position - 1) >= frame {
                    playback.prefetched_to = None;
                    playback.cut_ahead_to = None;
                    playback.turn_lined_to = None;
                }
                let rate = playback.rate;
                let tick = rate.ticks(playback.from.abs_diff(frame));
                // The first picture has the decoders to itself, and one that
                // comes straight out of a cache is not held up by uploads.
                let starting = playback.last_presented.is_none() || from_cache;
                let reach = if from_cache && !playback.presents_itself() {
                    2
                } else if from_cache {
                    crate::playback::PREFETCH_AHEAD
                } else if playback.last_presented.is_none() {
                    0
                } else if playback.ring.is_empty() {
                    1
                } else {
                    crate::playback::PREFETCH_AHEAD
                };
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
                let mut coming: Vec<u64> = (1..=reach)
                    .map(|n| rate.frames(tick + n))
                    .map(|delta| {
                        if playback.reverse {
                            playback.from.saturating_sub(delta).max(playback.first)
                        } else {
                            playback.from.saturating_add(delta).min(playback.last)
                        }
                    })
                    .take_while(|future| *future != frame)
                    .filter(|&future| {
                        playback.prefetched_to.is_none_or(|posted| {
                            if playback.reverse {
                                future < posted
                            } else {
                                future > posted
                            }
                        })
                    })
                    .collect();
                coming.dedup();
                let mut coming_held = true;
                for &future in &coming {
                    let view = state.view_id.load(std::sync::atomic::Ordering::Relaxed);
                    let name = preview_cache
                        .then(|| {
                            state.names.get_or_compute(
                                revision,
                                view,
                                comp_id,
                                future,
                                crate::names::tag(quality),
                                || {
                                    state
                                        .renderer
                                        .frame_key_presynced(&document, comp_id, future, quality)
                                },
                            )
                        })
                        .flatten();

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

                if let Some(start) = playback.loops_to.filter(|_| preview_cache) {
                    let left = playback.last.saturating_sub(frame);
                    let ahead = if state.renderer.ram_preview() {
                        crate::playback::PREFETCH_AHEAD
                    } else {
                        DISK_PRE_ASK
                    };
                    let reach = start.saturating_add(ahead.saturating_sub(left)).min(frame);
                    let from = playback.turn_lined_to.map_or(start, |done| done + 1);
                    for early in from..reach {
                        let view = state.view_id.load(std::sync::atomic::Ordering::Relaxed);
                        let name = state.names.get_or_compute(
                            revision,
                            view,
                            comp_id,
                            early,
                            crate::names::tag(quality),
                            || {
                                state
                                    .renderer
                                    .frame_key_presynced(&document, comp_id, early, quality)
                            },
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

                let cached_span = coming_held && !coming.is_empty();
                if !starting && !playback.reverse && !cached_span {
                    let fps = document.comp(comp_id).map_or(60.0, |c| c.frame_rate.fps());
                    let window = crate::playback::cut_window(
                        frame,
                        playback.cut_ahead_to,
                        fps,
                        rate,
                        playback.last,
                    );
                    if let Some((after, through)) = window {
                        let wants = state
                            .renderer
                            .cut_wants(&document, comp_id, after, through, quality);

                        let frames_ahead = rate.ticks(through - frame);
                        state.prefetcher.request_ahead(wants, frames_ahead);
                        playback.cut_ahead_to = Some(through);
                    }
                }

                let _trace =
                    frame_trace::begin(comp_id, playback.view, frame, Some(playback.session));
                let retry = playback.pressure.yields > 0 && tier > 1 && !from_cache;
                let exact = matches!(playback.mode, BridgePlaybackMode::EveryFrame);
                #[cfg(target_arch = "wasm32")]
                if web::footage_waits(state, &document, comp_id, frame, quality) {
                    return;
                }
                if exact {
                    state.renderer.set_exact_playback_render(true);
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
                    presentation::prepare_named(
                        state, &document, comp_id, frame, quality, bgra, name,
                    )
                };
                if exact {
                    state.renderer.set_exact_playback_render(false);
                }

                let Some(playback) = &mut state.playback else {
                    return;
                };
                match rendered {
                    Ok(prepared) => {
                        let picture = playback_picture::PlaybackPicture::new(
                            &mut state.renderer,
                            prepared,
                            tier,
                            playback.view,
                        );
                        let cost = started.elapsed().as_secs_f64();
                        playback.serving_cache = from_cache;
                        playback.ahead_cost = ahead_started.elapsed();
                        playback.pressure.retry = None;
                        playback.pressure.yields = 0;
                        playback.ring.push_back((position, picture));
                        playback.costs.push(cost);

                        let held_up = std::mem::take(&mut playback.held_up);
                        if matches!(playback.mode, BridgePlaybackMode::Adaptive) && !held_up {
                            crate::realtime::observe(
                                playback.observed_cost(cost),
                                playback.fps,
                                crate::realtime::tier_scale(observed_tier),
                            );
                        }
                    }
                    Err(err)
                        if lumit_render::cancel::requested()
                            || err == lumit_render::cancel::CANCELLED =>
                    {
                        playback.retry_frame(position);
                    }
                    Err(_)
                        if state.renderer.frames_yielded() != yields
                            && state.renderer.frames_over_budget() == before.0
                            && playback.pressure.yields < 6 =>
                    {
                        playback.yield_frame(position);
                        frame_trace::mark("play_retry", playback.session, frame, 0);
                    }
                    Err(err) => {
                        note!("Playback stopped: {err}");
                        let revision = playback.revision;
                        state.playback = None;
                        _ = stream.add(WorkerResponse::PlaybackEnded);
                        over_budget::tell(state, stream, before, revision, comp_id, false);
                    }
                }
                return;
            }
        }

        if playback.ring.is_empty() {
            let period = std::time::Duration::from_secs_f64(1.0 / playback.fps.max(1.0));
            if playback
                .last_presented
                .is_some_and(|at| at.elapsed() < period)
            {
                crate::turns::pause(std::time::Duration::from_micros(500));
                return;
            }
            state.playback = None;
            _ = stream.add(WorkerResponse::PlaybackEnded);
            return;
        }
    }

    if playback.pending_pictures() > 0 {
        let wait = playback
            .next_present_due
            .map(|due| due.saturating_duration_since(web_time::Instant::now()))
            .unwrap_or_default();
        crate::turns::pause(wait.clamp(
            std::time::Duration::from_micros(250),
            std::time::Duration::from_millis(4),
        ));
        return;
    }
    let queued: Vec<u64> = playback.ready_frames().collect();
    if let Some(wait) = playback.wait_until_present(&queued) {
        const SPIN: std::time::Duration = std::time::Duration::from_millis(2);
        if wait > SPIN {
            crate::turns::pause((wait - SPIN).min(std::time::Duration::from_millis(4)));
        } else {
            crate::turns::spin(wait);
        }
    } else if queued.is_empty() && !playback.ring.is_empty() {
        crate::turns::pause(std::time::Duration::from_micros(450));
    }
}

#[frb(ignore)]
pub(super) fn start_playback(req: PlayRequest, state: &mut WorkerState) -> Result<(), BridgeError> {
    // The chip is the active view's, so another view plays without it.
    if state.last_shown.as_ref().is_some_and(|s| s.0 != req.view) {
        set_prefix(state, None);
    }
    state.set_view_id(req.view);

    state.presented = None;
    look_at(state, req.view);
    let (document, revision) = {
        let document = state.project.state()?;
        let document = document.read().map_err(|_| BridgeError::ReadFailed)?;
        document.store.snapshot_and_revision()
    };

    let document = viewed_through(state.prefix.clone(), state.camera_view(), document);
    let comp = document.comp(req.comp.id).ok_or(BridgeError::InvalidComp)?;
    let comp_id = req.comp.id;
    let fps = comp.frame_rate.fps();

    let frames = comp
        .frame_rate
        .frame_at(lumit_core::time::CompTime(comp.duration.0));
    let last = frames.max(1).saturating_sub(1) as u64;

    let (first, last) = match req.until {
        Some(until) if req.reverse => (until.min(last), last),
        Some(until) => (0, until.min(last)),
        None => (0, last),
    };

    let from = if req.reverse {
        req.from.min(last)
    } else if req.from >= last {
        0
    } else {
        req.from
    };

    let rate = crate::playback::Rate::new(req.speed, req.slow);
    let slow = if req.speed <= 1 {
        req.slow.clamp(1, 8)
    } else {
        1
    };
    let session = frame_trace::play_start(req.view, from, rate.frames(1));
    let loop_from = req.loop_from.filter(|&first| {
        first < last
            && !req.reverse
            && rate.percent() == 100
            && slow == 1
            && matches!(req.mode, BridgePlaybackMode::Adaptive)
    });
    let from = if req.from == last {
        loop_from.unwrap_or(from)
    } else {
        from
    };
    let leg = (comp_id, from, last);
    let loops_to =
        (state.last_leg == Some(leg) && !req.reverse && rate.percent() == 100).then_some(from);
    state.last_leg = Some(leg);
    state.disk.cancel_reads();
    state.disk_wanted.clear();
    if crate::framecache::preview_enabled() && state.disk.stats().1 > 0 {
        let quality = quality_for(req.scale);
        let bgra = zero_copy_wants_bgra();

        state.renderer.sync_colour(&document);

        let asks = (0..=DISK_PRE_ASK)
            .map(|tick| rate.frames(tick))
            .take_while(|&offset| offset <= DISK_PRE_ASK)
            .map_while(|offset| {
                if req.reverse {
                    from.checked_sub(offset).filter(|&f| f >= first)
                } else {
                    from.checked_add(offset).filter(|&f| f <= last)
                }
            });
        let view = state.view_id();
        let preflight = web_time::Instant::now();
        for frame in asks {
            if preflight.elapsed() >= std::time::Duration::from_millis(2) {
                break;
            }
            let name = state.names.get_or_compute(
                revision,
                view,
                comp_id,
                frame,
                crate::names::tag(quality),
                || {
                    state
                        .renderer
                        .frame_key_presynced(&document, comp_id, frame, quality)
                },
            );
            let Some(key) = name else { continue };
            if !state.renderer.has_frame_texture(key, bgra) {
                let provenance = lumit_render::headless::FrameProvenance {
                    comp: comp_id,
                    frame,
                    scale_q: lumit_render::headless::preview_scale_q(quality),
                    quality,
                };
                cache_transfers::request_disk(
                    &state.disk,
                    &mut state.disk_wanted,
                    key,
                    provenance,
                    bgra,
                );
            }
        }
    }

    sharpen::clear(state);
    state.playback = Some(Playback {
        catching_up: None,
        held_up: false,
        session,
        comp: req.comp,
        view: req.view,
        pending_audio: req.audio,
        next: from,
        last,
        first,
        reverse: req.reverse,
        rate,
        shuttle: shuttle::Sound::new(req.shuttle_audio),
        slow,
        ended: false,
        pre_rolled: false,

        mode: if rate.percent() > 100 {
            BridgePlaybackMode::Adaptive
        } else {
            req.mode
        },
        scale: req.scale,
        fps: if fps > 0.0 { fps } else { 60.0 } / f64::from(slow),
        from,
        started: web_time::Instant::now(),
        last_presented: None,

        next_present_due: state.present_due.take(),
        ring: std::collections::VecDeque::new(),
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        presenter: None,
        revision,
        heard: revision,
        pressure: Default::default(),
        serving_cache: false,
        ahead_cost: std::time::Duration::ZERO,
        costs: crate::playback::CostWindow::default(),
        prefetched_to: None,
        cut_ahead_to: None,
        loops_to: loop_from.or(loops_to),
        loop_from,
        turn_lined_to: None,
        audio_held_for_picture: false,
        on_time_run: 0,
        audio_settles: None,
        skipped: 0,
        present_costs: crate::playback::CostWindow::default(),
        pace_reported: web_time::Instant::now(),
    });

    crate::realtime::reset();
    Ok(())
}

impl Playback {
    pub(super) fn report_pace(&mut self) {
        const PACE_REPORT_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
        if self.pace_reported.elapsed() < PACE_REPORT_EVERY {
            return;
        }
        self.pace_reported = web_time::Instant::now();
        let ms = |cost: Option<f64>| cost.map_or(0.0, |secs| secs * 1000.0);
        note!(
            "Playback pace: present p95 {:.2} ms, render p95 {:.2} ms, ring {}, budget {:.2} ms",
            ms(self.present_costs.p95()),
            ms(self.costs.p95()),
            self.ring.len(),
            1000.0 / self.fps.max(1.0),
        );
    }
}
