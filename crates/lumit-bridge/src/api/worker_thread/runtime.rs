use super::*;

/// Build the Viewer's renderer, with everything a Viewer's renderer carries —
/// the turn-taking, the deferred flare bakes, and the two profiler sinks.
/// `None` when there is no reason or no way to build one.
///
/// One function rather than a block inside [`worker_loop`] because it is done
/// **twice**: once when the worker starts, and again after a device loss. A
/// rebuild that missed any of this would come back subtly different from the
/// renderer it replaced — a flare freezing the picture again, or a progress
/// bar that never moves — which is the kind of fault nobody connects to a
/// driver reset five minutes earlier.
#[frb(ignore)]
fn build_viewer_renderer(
    project: &ProjectReference,
    stream: &WorkerResponseStream,
    view: &std::sync::Arc<std::sync::atomic::AtomicU32>,
) -> Option<HeadlessRenderer> {
    // **One renderer is built at a time, and none at all for a project that
    // has already gone**. Building one means a GPU device and every
    // pipeline the compositor needs — seconds of driver work where there is no
    // warm shader cache — and it cannot be interrupted once started. The
    // editor never notices this lock, because it has one project open and so
    // one worker; a process that opens projects faster than they build does,
    // and it is the reason for both halves:
    //
    // * Serialised, the peak is one device under construction rather than one
    //   per project opened in the meantime. Twenty at once is not faster than
    //   twenty in turn — the driver serialises them anyway — and it exhausted
    //   the card, at which point every later device request failed and the
    //   Viewer went blank for projects that were perfectly healthy.
    // * Once the lock is ours, the project may have been closed while we
    //   waited. `state()` answers `InvalidProject` the moment it is, and a
    //   renderer for a project nobody can ask anything of is a device built to
    //   be dropped — so the queue drains at once instead of building each one.
    //
    // The frb test suite is where this shows: it makes a project per test and
    // draws in most of them, so a file of ninety tests asked for ninety
    // devices inside a few seconds. Poisoning is nothing to fail over: the
    // lock guards the turn-taking and a set nobody is using.
    let mut pool = ENGINES.lock().unwrap_or_else(|e| e.into_inner());
    // The worker of a project that has closed is on its way out with a set,
    // and stops at the end of its turn, so it is waited for as long as a build
    // would take. The page can't wait for a later turn, so it builds its own.
    let give_up = web_time::Instant::now() + pool.built_in;
    loop {
        if !worth_building_for(project) {
            // Quietly: a project closing while its worker waited its turn is
            // the ordinary end of a session, not a fault.
            return None;
        }
        let coming = pool.parked.is_none()
            && pool
                .out
                .iter()
                .any(|id| !worth_building_for(&ProjectReference::new(*id)));
        let left = give_up.saturating_duration_since(web_time::Instant::now());
        if !coming || left.is_zero() || cfg!(target_arch = "wasm32") {
            break;
        }
        pool = ENGINES_BACK
            .wait_timeout(pool, left)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    crate::framecache::real::note_floor();
    if lumit_budget::machine().0 == 0 {
        crate::framecache::governor::publish_machine();
    }
    let _ = std::thread::Builder::new().spawn(crate::api::presets::shipped_dir);
    let mut renderer = match pool.parked.take() {
        Some(set) => HeadlessRenderer::reusing(set),
        None => {
            let began = web_time::Instant::now();
            match HeadlessRenderer::new() {
                Ok(renderer) => {
                    pool.built_in = began.elapsed();
                    renderer
                }
                Err(err) => {
                    note!("Could not create the renderer, stopping the worker: {err}");
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| crate::faults::record(&format!("No renderer: {err}")));
                    return None;
                }
            }
        }
    };
    if !pool.out.contains(&project.id) {
        pool.out.push(project.id);
    }
    drop(pool);
    // Which card that renderer is on, in the file a bug report is written
    // from. Once a session, however many renderers it builds.
    crate::faults::record_adapter();
    // The governor's ceilings, from what this machine actually has (docs/13 §3:
    // 70% of the card, 60% of physical, and one share of the pool rather than
    // two when the card *is* the machine's memory). The renderer sized the
    // card's tier from its own adapter as it opened; host memory is set here,
    // because this is the layer that can ask what the machine has — a graphics
    // context has no business making a system call about RAM.
    //
    // Every reading the degradation ladder makes is a fraction of these two
    // numbers, so a governor left on its fallbacks is a governor stepping the
    // ladder at the wrong moments on every machine that is not the size of the
    // fallback.
    // `video_memory_bytes` is the one place that knows how to ask each
    // platform — DXGI here on Windows, Metal and Vulkan through the
    // renderer elsewhere — and answers 0 where none of them will say.
    let card = crate::api::system::video_memory_bytes();
    {
        let (vram, ram) = lumit_budget::budgets_for(
            card,
            crate::api::system::system_memory_bytes(),
            renderer.unified_memory(),
        );
        renderer.set_memory_budgets(vram, ram);
        renderer.ledger().join_process();
        lumit_budget::process::set_process_budgets(vram, ram);
        crate::framecache::account::account_against(renderer.ledger());
        crate::framecache::size_to_machine(vram, ram, crate::api::system::free_memory_bytes());
    }
    // This is the *Viewer's* renderer, so a Lens flare's bake is made beside
    // the frame rather than inside it: picking a lens shows the lens
    // before it and swaps the new one in when the optics are done, instead of
    // stopping the picture for about half a second. The exporter builds its
    // own renderer and keeps its synchronous bake.
    renderer.set_deferred_flare_bakes(true);
    renderer.copy_viewer_readbacks_in_background();
    renderer.file_repeated_effect_outputs(true);
    // A frame that can never fit the memory budget is not drawn here but
    // said ([`over_budget::tell`]). An export draws it anyway.
    // A budget from no figure is not held to. A card that shares the machine's
    // memory is budgeted from that memory, so it is held to it.
    renderer.refuse_frames_over_budget(card != 0 || renderer.unified_memory());

    // The two profiler sinks (docs/13 §7.1), installed for the session and fed
    // from inside a render — which is why they take a *clone* of the reply
    // stream rather than borrowing the one the loop below writes through: a
    // report is raised while the render still holds the thread, long before
    // control returns to a place that could hand it the borrow.
    //
    // Which frames actually use them is decided per request (`watch_frames` /
    // `measure_frames`): a scrub describes itself, a playing frame does not.
    let progress_stream = stream.clone();
    let progress_view = std::sync::Arc::clone(view);
    renderer.set_progress_sink(Some(std::sync::Arc::new(
        move |p: lumit_render::profile::FrameProgress| {
            _ = progress_stream.add(WorkerResponse::RenderProgress(
                crate::api::state::BridgeRenderProgress {
                    frame: p.frame,
                    stage: p.stage.code(),
                    fraction: f64::from(p.fraction),
                    // The engine never sends the last word: a frame that faults
                    // would then leave a bar standing for ever. The worker ends
                    // every bar it started, below.
                    done: false,
                    view: progress_view.load(std::sync::atomic::Ordering::Relaxed),
                },
            ));
        },
    )));
    let profile_stream = stream.clone();
    let profile_view = std::sync::Arc::clone(view);
    renderer.set_profile_sink(Some(std::sync::Arc::new(
        move |p: lumit_render::profile::FrameProfile| {
            // One line per switching on, never per frame — see
            // `profiling::announce_first`.
            crate::profiling::announce_first(p.frame, p.layers.len(), p.total_ms);
            _ = profile_stream.add(WorkerResponse::FrameProfile(profile_of(
                &p,
                profile_view.load(std::sync::atomic::Ordering::Relaxed),
            )));
        },
    )));
    Some(renderer)
}

/// Come back from a lost graphics device (budget B9).
///
/// **In plain terms.** A graphics device can be taken away from a program that
/// has done nothing wrong: a driver update mid-session, a dispatch the
/// watchdog killed, a laptop switching cards. Everything on the card goes with
/// it, so there is nothing here to mend — the renderer is thrown away and
/// another built in its place, on the same road the worker used at startup.
/// The frames the card was holding are gone with it, which is the one thing the
/// caches have to be told; the RAM and disk tiers are untouched, and are what
/// makes the picture come back quickly rather than from nothing (docs/13 §4:
/// the lower tiers are the recovery data by design).
///
/// Nothing at all when the device is healthy, which is every turn but one in a
/// session's life — an atomic load.
#[frb(ignore)]
pub(super) fn recover_lost_device(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    if !state.renderer.device_lost() || state.hardware_check.is_some() {
        return;
    }
    let said = "The graphics device was lost; rebuilding the renderer";
    note!("{said}");
    crate::faults::record(said);
    rebuild_renderer(state, stream);
}

/// Throw this worker's renderer away and build another in its place, then put
/// the picture back.
///
/// **In plain terms.** Two different accidents leave the same wreckage — a
/// graphics device taken away by the driver, and a turn of the loop that
/// panicked partway through a frame — and both are mended the same way: the
/// renderer, its device and everything the card was holding are dropped, and a
/// fresh one is built on the road the worker used at startup. Mending in place
/// is not on offer for either: after a device loss there is nothing left to
/// mend, and after a panic the renderer is *half* through a frame, holding an
/// open command batch that will never be closed — which is the exact shape of
/// "the app is fine but the preview never updates again".
#[frb(ignore)]
pub(super) fn rebuild_renderer(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    let was_on_card = !state.renderer.software() || state.hardware_check.is_some();
    let Some(mut renderer) = build_viewer_renderer(&state.project, stream, &state.view_id) else {
        // No second device to be had, or the project has closed under us.
        // Nothing is replaced, so the worker keeps the renderer it has and the
        // editor stays usable, exactly as it does when the first build fails on
        // a machine with no adapter.
        if state.renderer.device_lost() {
            if state.hardware_check.is_none() {
                let said = "No graphics card answers; the renderer waits for one";
                note!("{said}");
                crate::faults::record(said);
            }
            state.hardware_check = Some(web_time::Instant::now() + HARDWARE_RETRY);
        }
        return;
    };
    // A renderer replaced is not a renderer reset: the way the user was
    // looking at the picture is session state, not something the device owned.
    apply_viewer_look(&mut renderer, &state.applied_look.1);
    lumit_budget::Ledger::stop_drawing(std::mem::replace(&mut state.renderer, renderer).ledger());
    // A card that faulted can be away for a while as its driver resets it,
    // and a rebuild in that window lands on the CPU rasteriser, which draws a
    // heavy comp a frame every few seconds. It is a stopgap, not a new home.
    state.hardware_check = (was_on_card && state.renderer.software())
        .then(|| web_time::Instant::now() + HARDWARE_RETRY);
    if state.hardware_check.is_some() {
        let said = "The renderer is on the CPU rasteriser until the graphics card answers again";
        note!("{said}");
        crate::faults::record(said);
    }
    // The card's cache went with the card. Nothing needs clearing — a new
    // renderer's stores are empty — but the budget must be applied again (it
    // lives on the renderer) and the published figures must stop describing
    // frames that no longer exist.
    state.applied_vram_budget = 0;
    state.published_vram = (0, 0);
    crate::framecache::vram::publish(0, 0);
    // Everything the idle work had concluded was concluded about a different
    // renderer: there are frames to fill and frames to back up again, and the
    // cache bar is drawing a card that has been emptied.
    state.fill_exhausted = false;
    state.backup_exhausted = false;
    state.published_bar = None;
    // Held pictures belong to the old device.
    state.stand_ins.clear();
    _ = stream.add(WorkerResponse::DeviceReset);
    // And put the picture back, on the new device.
    republish_last_frame(state, stream);
}

/// Milliseconds since the first call, and never 0: the turn watch's clock.
fn turn_clock() -> u64 {
    static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(web_time::Instant::now);
    u64::try_from(start.elapsed().as_millis())
        .unwrap_or(u64::MAX)
        .max(1)
}

/// How long one turn may take before the watch writes it down.
const TURN_TOO_LONG_MS: u64 = 30_000;

/// Write it to the diagnostics file when the render worker has been on one
/// turn for [`TURN_TOO_LONG_MS`]. A turn waits for requests at most 200 ms,
/// and the heaviest frame takes seconds, so a turn that long is stuck: the
/// worker cannot say so itself, and without this line a frozen Viewer leaves
/// nothing behind to say when it froze.
#[cfg(not(target_arch = "wasm32"))]
fn watch_turns(busy_since: std::sync::Arc<std::sync::atomic::AtomicU64>) {
    let _ = std::thread::Builder::new()
        .name("lumit-render-watch".into())
        .spawn(move || {
            let mut reported = 0;
            // The worker holds the other handle; once it has gone, so does this.
            while std::sync::Arc::strong_count(&busy_since) > 1 {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let since = busy_since.load(std::sync::atomic::Ordering::Relaxed);
                if since == 0 || since == reported {
                    continue;
                }
                let took = turn_clock().saturating_sub(since);
                if took >= TURN_TOO_LONG_MS {
                    reported = since;
                    let said = format!(
                        "The render worker has been on one turn for {} s; the Viewer will not change until it ends",
                        took / 1000
                    );
                    note!("{said}");
                    crate::faults::record(&said);
                }
            }
        });
}

/// Put the renderer back on the graphics card once it answers again, after a
/// rebuild left it on the CPU rasteriser ([`rebuild_renderer`]).
#[frb(ignore)]
pub(super) fn return_to_hardware(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    let Some(at) = state.hardware_check else {
        return;
    };
    if web_time::Instant::now() < at {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let back = lumit_gpu::device::hardware_adapter_ready();
    #[cfg(target_arch = "wasm32")]
    let back = false;
    if !back && !state.renderer.device_lost() {
        state.hardware_check = Some(web_time::Instant::now() + HARDWARE_RETRY);
        return;
    }
    if back {
        let said = "The graphics card answers again; moving the renderer back onto it";
        note!("{said}");
        crate::faults::record(said);
    }
    rebuild_renderer(state, stream);
}

#[frb(ignore)]
pub(super) fn worker_loop(
    project: ProjectReference,
    receiver: Receiver<WorkerRequest>,
    stream: WorkerResponseStream,
    epochs: std::sync::Arc<WorkerEpochs>,
) {
    // Before anything else the worker does, because everything it does after
    // this can fault. The hook is what makes a panic name itself on disk — the
    // console `note!` writes to does not exist in a windowed build, which is why
    // the crash reports so far have carried no message at all.
    crate::faults::watch();
    note!(
        "Worker thread started; faults are recorded in {:?}",
        crate::faults::path()
    );
    let mut stream = stream;
    crate::turns::raise_timer_resolution();
    crate::turns::opt_out_of_power_throttling();

    // Made before the renderer, because the two profiler sinks it installs
    // read it from inside a render.
    let view_id = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));

    let Some(renderer) = build_viewer_renderer(&project, &stream, &view_id) else {
        if worth_building_for(&project) {
            crate::faults::record("No renderer could be built; the Viewer shows no picture");
            _ = stream.add(WorkerResponse::NoGraphics);
        }
        return;
    };
    #[cfg(windows)]
    if let Some(until_driver_changes) = lumit_gpu::device::crash_to_tell() {
        _ = stream.add(WorkerResponse::PlainStart {
            until_driver_changes,
        });
    }
    let out = EnginesOut(project.id);

    let state = WorkerState {
        project,
        renderer,
        playback: None,
        present_due: None,
        unparked: std::collections::VecDeque::new(),
        last_leg: None,
        scope_waiting: Vec::new(),
        viewed: Vec::new(),
        prioritised: false,
        prefetcher: lumit_render::prefetch::Prefetcher::default(),
        last_shown: None,
        fill_at: None,
        #[cfg(any(windows, target_os = "macos"))]
        resolve_scales: Default::default(),
        beside_shown: Vec::new(),
        angles: None,
        // The first view a frontend asks for. It sends the real look as soon
        // as its Viewer is up; until then this is the renderer's own default,
        // which is what it already held.
        view_id,
        looks: std::collections::HashMap::new(),
        applied_look: (0, ViewerLook::default()),
        prefix: None,
        camera_views: std::collections::HashMap::new(),
        grounds: std::collections::HashMap::new(),
        disk: lumit_render::diskio::spawn(),
        disk_wanted: std::collections::HashMap::new(),
        names: crate::names::NameCache::default(),
        // Zero and "never opened", so the first sync applies whatever the
        // settings hold and opens the folder for the project that is loaded —
        // see the note on `applied_vram_budget` below.
        applied_disk_budget: 0,
        applied_disk_room: u64::MAX,
        disk_room_asked: crate::turns::long_ago(DISK_ROOM_EVERY),
        seen_disk_clears: crate::framecache::disk::clears(),
        seen_disk_location: (u64::MAX, None),
        // NOT the wish's current value. A fresh renderer's cache holds the
        // built-in default, and the settings' value is usually already in that
        // atomic by the time a worker starts — restored at launch, or left there
        // by the previous project. Seeding this from it therefore claimed the
        // budget was applied when it never had been, and the cache stayed at
        // its 512 MiB default for the whole session while Settings read 8 GB.
        // Zero means "nothing applied yet", so the first sync applies whatever
        // the wish is.
        applied_vram_budget: 0,
        seen_vram_clears: crate::framecache::vram::clears(),
        refusals: Default::default(),
        published_vram: (0, 0),
        published_bar: None,
        bar_strip: Vec::new(),
        bar_refined_to: 0,
        bar_anchor: 0,
        bar_dirty: false,
        bar_published_at: crate::turns::long_ago(BAR_MIN_INTERVAL),
        fill_exhausted: true,
        backup_exhausted: true,
        ahead_done: true,
        ahead_turn: false,
        hardware_check: None,
        last_request: web_time::Instant::now(),
        bakes_seen: 0,
        black: None,
        layer_sample: None,
        pending_measure: None,
        decoded_next: None,
        sharpen: None,
        stand_ins: Vec::new(),
        presented: None,
        epochs,
    };

    // How many turns in a row have panicked. Reset by the first turn that
    // finishes, so a fault every few minutes is nursed for ever while a fault
    // that repeats immediately is given up on rather than spun on: rebuilding a
    // renderer costs seconds of driver work, and a panic that recurs on every
    // turn would spend the session doing nothing else.
    let mut faults_in_a_row = 0u32;
    let mut state = Some(state);
    // When the turn under way began, for the watch below; 0 between turns.
    let busy_since = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    #[cfg(not(target_arch = "wasm32"))]
    watch_turns(std::sync::Arc::clone(&busy_since));
    // One turn, and whether to take another. A thread of its own on the
    // desktop, which goes straight round again; turns from the page's timer in
    // the browser build (`crate::turns`).
    let turn = move || -> bool {
        let _out = &out;
        let Some(running) = state.as_mut() else {
            return false;
        };
        // **The crash net.** Everything a turn does is inside it, because
        // everything a turn does can panic: an effect kernel, a decoder, a
        // wgpu call, an arithmetic overflow in a parameter nobody has typed a
        // number that large into before. Without this, one panic ended the
        // thread — leaving the editor perfectly responsive, the Viewer frozen
        // for the rest of the session, and nobody told. See `rebuild_renderer`
        // for why the renderer cannot simply carry on afterwards.
        busy_since.store(turn_clock(), std::sync::atomic::Ordering::Relaxed);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            one_turn(running, &receiver, &mut stream)
        }));
        busy_since.store(0, std::sync::atomic::Ordering::Relaxed);
        match outcome {
            Ok(Turn::Continue) => {
                if !running.renderer.device_lost() {
                    faults_in_a_row = 0;
                }
                #[cfg(target_arch = "wasm32")]
                crate::turns::engine_ready();
                return true;
            }
            Ok(Turn::Stop) => {}
            Err(payload) => {
                faults_in_a_row += 1;
                // Both, and not one or the other: the console line is what a
                // developer running from a terminal reads as it happens, and the
                // file is what a bug report can be written from afterwards.
                let said = format!(
                    "The render worker faulted ({}); rebuilding the renderer: {}",
                    faults_in_a_row,
                    panics::panic_message(&*payload),
                );
                note!("{said}");
                crate::faults::record(&said);
                if faults_in_a_row > MAX_FAULTS_IN_A_ROW {
                    let stopping = "The render worker faulted on every attempt; it is stopping";
                    note!("{stopping}");
                    crate::faults::record(stopping);
                    state = None;
                    return false;
                }
                // The rebuild draws the last picture again, on a device that
                // may be no healthier than the one that faulted, so it is held
                // in the same net: a panic here used to end the thread, leaving
                // the Viewer on its last picture for the rest of the session.
                let rebuilt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    rebuild_renderer(running, &mut stream);
                }));
                if let Err(payload) = rebuilt {
                    faults_in_a_row += 1;
                    let said = format!(
                        "The renderer faulted as it was rebuilt ({}): {}",
                        faults_in_a_row,
                        panics::panic_message(&*payload),
                    );
                    note!("{said}");
                    crate::faults::record(&said);
                    if faults_in_a_row > MAX_FAULTS_IN_A_ROW {
                        let stopping = "The render worker faulted on every attempt; it is stopping";
                        note!("{stopping}");
                        crate::faults::record(stopping);
                        state = None;
                        return false;
                    }
                }
                return true;
            }
        }
        if let Some(set) = state
            .take()
            .filter(|state| !state.renderer.device_lost())
            .and_then(|state| state.renderer.into_engines())
        {
            #[cfg(windows)]
            {
                set.ctx.settle();
                if std::env::var_os("LUMIT_DIAG_PARKED_GPU").is_some() {
                    let report = set.ctx.device.generate_allocator_report();
                    note!(
                        "Parked GPU: {:?} bytes, {:?} objects",
                        set.ctx.allocator_bytes(),
                        set.ctx.live_objects()
                    );
                    if let Some(report) = report {
                        note!(
                            "Parked blocks: {:?}",
                            report
                                .blocks
                                .iter()
                                .map(|b| (b.size, b.allocations.clone()))
                                .collect::<Vec<_>>()
                        );
                        note!("Parked allocations: {:?}", report.allocations);
                    }
                }
            }
            ENGINES.lock().unwrap_or_else(|e| e.into_inner()).parked = Some(set);
        }
        false
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut turn = turn;
        while turn() {}
    }
    #[cfg(target_arch = "wasm32")]
    crate::turns::start(turn);
}

/// The most consecutive faulting turns to nurse before the worker gives up.
/// Reaching it ends the thread, which closes the response stream — the
/// frontend's `onDone` is what turns that into a visible preview failure rather
/// than a silence.
const MAX_FAULTS_IN_A_ROW: u32 = 3;

#[frb(ignore)]
fn wait_for_card(state: &WorkerState) -> Turn {
    if !worth_building_for(&state.project) {
        return Turn::Stop;
    }
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::sleep(
        state
            .hardware_check
            .map_or(std::time::Duration::ZERO, |at| {
                at.saturating_duration_since(web_time::Instant::now())
            })
            .min(std::time::Duration::from_millis(200)),
    );
    Turn::Continue
}

/// Whether the worker loop should go round again.
#[frb(ignore)]
pub(super) enum Turn {
    Continue,
    Stop,
}

/// One turn of the worker loop: recover, sync, take a request if there is one,
/// serve it, and play a frame if the transport is running.
///
/// Its own function so the loop above can put a panic net round the whole of it
/// (see there); nothing else about it changed when it moved.
#[frb(ignore)]
pub(super) fn one_turn(
    state: &mut WorkerState,
    receiver: &Receiver<WorkerRequest>,
    stream: &mut WorkerResponseStream,
) -> Turn {
    let _memo = lumit_eval::key_memo::KeyMemo::enter();
    // Before anything else asks the renderer for anything: a device that
    // has gone answers nothing, and every step below would fail one at a
    // time until the session looked broken.
    recover_lost_device(state, stream);
    return_to_hardware(state, stream);
    if state.renderer.device_lost() {
        return wait_for_card(state);
    }
    if state.playback.is_some() != state.prioritised {
        state.prioritised = state.playback.is_some();
        crate::turns::playback_priority(state.prioritised);
        crate::turns::playing(state.prioritised);
    }
    // An export that ended behind other windows lets Windows save power again.
    crate::turns::follow_power();
    sync_caches(state);
    #[cfg(target_arch = "wasm32")]
    web::finish(state, stream);

    // While playing the worker has work of its own, so it must not block on
    // the channel — it takes whatever has arrived and gets on with the next
    // frame. Idle, it waits — indefinitely in spirit, but waking after a
    // 200 ms lull to fill the cache around the playhead (docs/06 §5.5),
    // then on a short leash while that filling is productive so it
    // proceeds briskly yet yields to any request within one frame's
    // render. With nothing left to fill the wake does no work at all, so
    // an editor sitting still spins no core worth speaking of.
    let waited = state.epochs.any.token();
    let request = if state.playback.is_some() {
        match receiver.try_recv() {
            Ok(request) => Some(request),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                note!("Receiver disconnected, stopping the worker");
                return Turn::Stop;
            }
        }
    } else {
        // Idle work of any kind means come back soon; with none left, wait
        // long enough that an idle editor costs nothing.
        let wait = if state.ahead_done
            && (!crate::framecache::caching::on()
                || (state.fill_exhausted && state.backup_exhausted))
        {
            std::time::Duration::from_millis(200)
        } else {
            std::time::Duration::from_millis(2)
        };
        let wait = sharpen::wait(state).map_or(wait, |due| due.min(wait));
        match sharpen::take(receiver, wait) {
            Ok(request) => Some(request),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if sharpen::run(state, stream) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // A lens finished baking: the picture on screen was drawn
                // with the lens before it, so make it again. This
                // is what turns the old half-second freeze into a wait —
                // the frame the user is looking at keeps its old flare and
                // is replaced the moment the new optics are ready.
                republish_after_bake(state, stream);
                republish_once_there_is_room(state, stream);
                let after = sharpen::fill_lull(state);
                if after.is_none() {
                    state.fill_exhausted = true;
                }
                let rest = after.unwrap_or(std::time::Duration::from_millis(200));
                let lull = state.last_request.elapsed() >= rest;
                if lull && state.sharpen.is_none() {
                    state.renderer.warm_shaders();
                    if after.is_none() {
                        decode_next(state);
                    }
                    // The numbers for the frame on screen, if a tier served
                    // it unmeasured — before the fill, so the column
                    // fills one idle turn after the picture.
                    if !waited.cancelled() {
                        sharpen::measure(state);
                    }
                    let caching = crate::framecache::caching::on();
                    if caching && !state.fill_exhausted && !waited.cancelled() {
                        idle_fill(state, stream);
                    }
                    // Alongside the fill, not after it. On a long
                    // composition the fill has frames to make for as long as
                    // the budget lasts, thus "when the fill is finished"
                    // would mean "never" — and never is how long the disk
                    // tier stayed empty.
                    if caching && !state.backup_exhausted {
                        idle_backup(state);
                    }
                    state.ahead_turn = !state.ahead_turn;
                    if !state.ahead_done && (state.fill_exhausted || state.ahead_turn) {
                        ahead::read_sims_ahead(state);
                    }
                    // Nothing left to draw, so nothing needs the compositor's
                    // multisample attachment either.
                    if !caching || (state.fill_exhausted && state.backup_exhausted) {
                        state.renderer.drop_attachments();
                        crate::render::let_go_if_unused();
                    }
                }
                None
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                note!("Receiver disconnected, stopping the worker");
                return Turn::Stop;
            }
        }
    };

    let quiet = if request.is_some() {
        state.epochs.any.token()
    } else {
        waited
    };
    if let Some(request) = request {
        state.last_request = web_time::Instant::now();
        state.black = None;
        state.ahead_done = false;
        // No second sync before serving. There used to be one, and it
        // mattered: a commit landing while the worker was parked in `recv`
        // retired every held frame, and the sync at the top of the turn had
        // already run — so the request the commit provoked was answered from
        // the caches that commit had just invalidated, and the Viewer kept
        // the pre-edit picture until something else moved the playhead. With
        // content-hash names there is no invalidation to be on the wrong side
        // of: the edited document asks for different names and misses.
        handle_requests(request, receiver, state, stream);
    }

    play_one_frame(state, stream);
    // A trace asked for as playback stopped is still owed.
    if state.playback.is_none() {
        for req in std::mem::take(&mut state.scope_waiting) {
            if let Err(err) = trace_scope(req, state, stream) {
                note!("Dropping the trace: {err}");
            }
        }
    }
    // After the frame, not before it: naming a long composition's frames can
    // take half a second, which a frame somebody asked for should not wait
    // behind.
    publish_cache_bar(state, stream, &quiet);
    Turn::Continue
}
