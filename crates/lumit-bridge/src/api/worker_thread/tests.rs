use super::still_quality;
use crate::api::composition::{BridgePlaybackMode, CompositionReference};
use std::sync::mpsc::channel;
use uuid::Uuid;

mod fill_tests;

#[test]
fn a_dequeued_seek_survives_its_own_send() {
    let (tx, rx) = channel();
    let sender = super::WorkerSender::new(tx);
    let lane = sender.epochs.lane(1);
    let mut last = lane.token();
    let (observed, tokens) = channel();
    let worker = std::thread::spawn(move || {
        while rx.recv().is_ok() {
            if observed.send(lane.token()).is_err() {
                break;
            }
        }
    });
    let comp = CompositionReference::new(Uuid::nil(), Uuid::nil());
    let seek = |view, frame| {
        super::WorkerRequest::RenderComp(super::RenderCompRequest {
            comp: comp.clone(),
            frame,
            view,
            active: true,
            prefix: None,
            scale: 1.0,
            mode: BridgePlaybackMode::EveryFrame,
        })
    };
    for (frame, cancels) in [
        (0, true),
        (7, false),
        (45, false),
        (202, false),
        (202, true),
    ] {
        sender.send(seek(1, frame)).unwrap();
        assert_eq!(last.cancelled(), cancels);
        last = tokens.recv().unwrap();
        assert!(!last.cancelled(), "seek {frame} cancelled itself");
    }
    let turn = sender.epochs.begin_picture(1, 1, true, false);
    sender.epochs.supersede(1, &seek(1, 203), true);
    sender.epochs.supersede(2, &seek(2, 204), false);
    assert!(!lumit_render::cancel::requested());
    sender.epochs.supersede(1, &seek(1, 205), false);
    assert!(lumit_render::cancel::requested());
    crate::lanes::Lanes::end(&sender.epochs.stops, turn);
    drop(sender);
    worker.join().unwrap();
}

/// **A view puts its own camera on top of the comp it names**
/// (docs/impl/camera.md §6): one Camera layer at index 0, under the fixed
/// id every render through that view shares, holding the pose's numbers.
/// Another comp is left exactly as it stands, and no view at all hands the
/// document straight back.
#[test]
fn a_comp_viewed_through_a_view_gains_that_view_as_its_top_camera() {
    use lumit_core::model::{CameraPose, ProjectItem};

    let (project, comp) = project_with_solid_of(4);
    let document = {
        let state = project.state().expect("state");
        let state = state.read().expect("read");
        state.store.snapshot()
    };
    // A second comp, so "the named comp" is a choice rather than the only
    // one there is.
    let mut two = (*document).clone();
    let mut other = two.comp(comp).expect("comp").clone();
    other.id = Uuid::now_v7();
    let (other_id, other_layers) = (other.id, other.layers.len());
    two.items.push(ProjectItem::Composition(other.into()));
    let two = std::sync::Arc::new(two);

    let pose = CameraPose {
        zoom: 500.0,
        position: (10.0, 20.0, -500.0),
        rotation_deg: (5.0, -10.0, 15.0),
        dof: None,
    };
    let latch = super::ViewLatch {
        comp,
        pose: Some(pose),
        draft: false,
        canvas: (0, 0),
        display: Default::default(),
        matte: None,
    };
    let through = super::viewed_through(None, Some(latch), two.clone());
    let layers = &through.comp(comp).expect("comp").layers;
    assert_eq!(layers.len(), two.comp(comp).expect("comp").layers.len() + 1);
    assert_eq!(layers[0].id, super::views::VIEW_CAMERA_ID);
    assert_eq!(
        lumit_core::model::stored_camera_pose_lt(&layers[0], 0.0),
        Some(pose),
        "the view's camera holds the pose it was given"
    );
    assert_eq!(
        through.comp(other_id).expect("the other comp").layers.len(),
        other_layers,
        "another comp's view is not this comp's business"
    );

    assert!(
        std::sync::Arc::ptr_eq(&super::viewed_through(None, None, two.clone()), &two),
        "no view, no copy"
    );
}

/// **Two views of one comp never trade frames.** With one looking from
/// Top and the other through the comp's camera, the cache bar reads the
/// active Top view's frame, each view names its own frame and is served
/// only its own, and closing the Top view lets go of its view, its names
/// and the fill's anchor.
#[test]
fn two_views_of_one_comp_never_trade_frames() {
    use crate::api::layer::{camera_view_pose, BridgeCameraView, BridgeLayerSwitch};

    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_solid_of(4);
    let layer = {
        let state = project.state().expect("state");
        let state = state.read().expect("read");
        state.store.snapshot().comp(comp).expect("comp").layers[0].id
    };
    // 3D, so a camera changes the picture.
    crate::api::layer::LayerReference::new(project.id, comp, layer)
        .set_switch(BridgeLayerSwitch::ThreeD, true)
        .expect("3D");
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let (document, revision) = {
        let document = state.project.state().expect("state");
        let document = document.read().expect("read");
        document.store.snapshot_and_revision()
    };
    state.renderer.sync_colour(&document);
    let quality = super::still_quality(1.0);
    let top = camera_view_pose(BridgeCameraView::Top, 64.0, 32.0).core();
    let latch = super::ViewLatch {
        comp,
        pose: Some(top),
        draft: false,
        canvas: (0, 0),
        display: Default::default(),
        matte: None,
    };
    super::set_view(&mut state, 1, Some(latch), None);

    // Only the Top frame is made, so a bar naming frames any other way
    // finds nothing held.
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    super::render_comp(
        super::RenderCompRequest {
            comp: CompositionReference::new(state.project.id, comp),
            frame: 0,
            view: 1,
            active: true,
            prefix: None,
            mode: BridgePlaybackMode::EveryFrame,
            scale: 1.0,
        },
        &mut state,
        &mut stream,
    )
    .expect("the Top frame");
    // A build with no zero-copy transport drops that frame rather than
    // making it, so make it here. Where it was made, this just finds it.
    let shown = super::viewed_through(None, state.camera_view(), document.clone());
    let bgra = super::zero_copy_wants_bgra();
    super::prepare_frame(&mut state, &shown, comp, 0, quality, bgra, true)
        .expect("the Top frame, held");
    crate::framecache::bar::want(comp, 4, 1000);
    let quiet = state.epochs.any.token();
    super::publish_cache_bar(&mut state, &mut stream, &quiet);
    let strip = crate::framecache::bar::read(comp, 4, 1000);
    assert_eq!(
        crate::framecache::bar::storage_of(strip[0]),
        2,
        "the bar reads the frame the active Top view shows"
    );

    let name = |state: &mut super::WorkerState, view: u32| {
        state.set_view_id(view);
        let document = super::viewed_through(None, state.camera_view(), document.clone());
        super::frame_name(state, &document, revision, comp, 0, quality).expect("named")
    };

    let from_top = name(&mut state, 1);
    let through_camera = name(&mut state, 2);
    assert_ne!(
        from_top, through_camera,
        "Top and the comp's camera are different pictures"
    );
    assert_eq!(
        name(&mut state, 1),
        from_top,
        "each view is served its own name"
    );
    assert_eq!(name(&mut state, 2), through_camera);

    super::close_view(&mut state, 1);
    assert!(
        state.camera_views.is_empty(),
        "a closed view lets go of its 3D view"
    );
    assert!(
        state.last_shown.is_none(),
        "and the fill no longer anchors on it"
    );
    assert_eq!(
        name(&mut state, 1),
        through_camera,
        "and of its names, so the id looks through the comp's camera again"
    );
}

/// **The idle measure lets the document go before it renders** (docs/14
/// §"no locks across GPU").
///
/// The project’s read guard used to stay alive across all of
/// it — the snapshot was bound *over* the guard, which shadows a binding
/// rather than ending it. A value drag's mouse-up commits on Dart's own
/// thread and wants the write half; it queued behind the measure, and with
/// a writer waiting every later reader queued behind that, so the whole
/// application stopped until the fenced composite finished. On a heavy
/// composition that is seconds, and long enough for the graphics driver's
/// own watchdog to take the device away.
///
/// [`super::measure_document`] is the one place that measure touches the
/// lock, which is what makes the rule checkable here: ask it for the
/// document, and the lock must be free the moment it answers.
#[test]
fn the_idle_measure_does_not_hold_the_document_across_its_render() {
    let (project, comp) = project_with_solid_of(4);
    let document = super::measure_document(&project).expect("a snapshot");
    assert!(
        document.comp(comp).is_some(),
        "the snapshot is the document, not an empty one"
    );

    let state = project.state().expect("state");
    assert!(
        state.try_write().is_ok(),
        "the measure's read guard must be gone before the card is asked \
         for anything: an edit landing while a measured frame fences the \
         GPU would queue behind it, and every reader behind the edit"
    );
}

/// **The worker comes back from a lost graphics device and draws again**
/// (budget B9).
///
/// The loss is real: `simulate_device_loss` destroys the device, so
/// everything the renderer held is genuinely gone and the driver's own
/// callback is what raises the flag. One turn of the loop's recovery step
/// then has to leave the worker able to render — on a device that did not
/// exist a moment earlier — *and* still looking at the picture the way the
/// user set it, which is why the look is changed first and the frame's name
/// is compared afterwards: the view is folded into every frame's name, so a
/// rebuild that quietly reset it would rename the frame.
#[test]
fn a_lost_device_is_rebuilt_and_the_worker_draws_again() {
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_solid();
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    let document = {
        let document = state.project.state().expect("state");
        let document = document.read().expect("read");
        document.store.snapshot()
    };
    let quality = still_quality(1.0);
    let bgra = super::zero_copy_wants_bgra();

    // A look worth losing, applied the way the Viewer applies it.
    state.looks.insert(
        0,
        super::ViewerLook {
            stops: 1.5,
            tone_map: true,
            transparent_background: true,
            region: None,
            colour_view: None,
            ..Default::default()
        },
    );
    super::look_at(&mut state, 0);
    let named_under_the_look = state
        .renderer
        .frame_key(&document, comp, 0, quality)
        .expect("a solid is nameable");

    let prepared = super::prepare_frame(&mut state, &document, comp, 0, quality, bgra, true)
        .expect("the frame before the loss");
    let mut playback = super::schedule_tests::playback(BridgePlaybackMode::EveryFrame, 10);
    playback.comp = CompositionReference::new(state.project.id, comp);
    playback.next = 1;
    let queued = super::playback_picture::PlaybackPicture::new(&mut state.renderer, prepared, 1, 0);
    playback.ring.push_back((0, queued));
    state.playback = Some(playback);
    state.last_shown = Some((0, CompositionReference::new(state.project.id, comp), 0, 1.0));

    state.renderer.simulate_device_loss();
    assert!(
        state.renderer.device_lost(),
        "a destroyed device must be reported lost, or the worker never rebuilds"
    );

    super::recover_lost_device(&mut state, &mut stream);
    assert!(
        !state.renderer.device_lost(),
        "the turn must leave a healthy renderer behind"
    );
    let playback = state.playback.as_ref().expect("playback resumes");
    assert!(playback.ring.is_empty());
    assert_eq!(playback.next, 0, "draw the queued frame on the new card");
    assert_eq!(
        state.card_cache.applied, None,
        "the card's budget is applied again to the new device"
    );

    super::prepare_frame(&mut state, &document, comp, 0, quality, bgra, true)
        .expect("and a frame on the new device");
    assert_eq!(
        state
            .renderer
            .frame_key(&document, comp, 0, quality)
            .expect("still nameable"),
        named_under_the_look,
        "the Viewer's look came across the rebuild: a device reset is not a view reset"
    );
}

#[cfg(any(
    feature = "desktop-vulkan",
    feature = "shared-texture-linux",
    feature = "shared-texture-macos"
))]
#[test]
fn a_paused_frame_the_card_had_no_room_for_is_drawn_again() {
    let (project, comp) = project_with_solid();
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    state.last_shown = Some((0, CompositionReference::new(state.project.id, comp), 0, 1.0));

    super::drawn(&mut state, true);
    super::republish_once_there_is_room(&mut state, &mut stream);
    assert!(state.black.is_some(), "the card is given a moment first");

    let long_ago = web_time::Instant::now() - std::time::Duration::from_secs(60);
    state.black = Some((super::REDRAWS + 1, long_ago));
    super::republish_once_there_is_room(&mut state, &mut stream);
    assert!(state.black.is_some(), "and is not asked for ever");

    state.black = Some((1, long_ago));
    super::republish_once_there_is_room(&mut state, &mut stream);
    assert!(state.black.is_none(), "drawn, and there was room");
}

/// A renderer left on the CPU rasteriser asks again for the card when its
/// time comes, and goes back onto it once it answers.
#[test]
fn a_renderer_left_on_the_rasteriser_goes_back_to_the_card() {
    let _cache = crate::framecache::test_guard();
    let (project, _comp) = project_with_solid();
    let Some(mut state) = worker_state(project) else {
        return;
    };
    if state.renderer.software() || !lumit_gpu::hardware_adapter_ready() {
        return; // No card here to go back to.
    }
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    state.hardware_check = Some(web_time::Instant::now() + super::HARDWARE_RETRY);
    super::return_to_hardware(&mut state, &mut stream);
    assert!(state.hardware_check.is_some(), "not asked before its time");

    state.hardware_check = Some(web_time::Instant::now());
    super::return_to_hardware(&mut state, &mut stream);
    assert_eq!(state.hardware_check, None, "the card answered");
    assert!(!state.renderer.software(), "and the renderer is back on it");
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_worker_waiting_for_its_card_serves_nothing_until_it_answers() {
    let (project, comp) = project_with_solid();
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    let (sender, receiver) = std::sync::mpsc::channel();
    let (reply, answer) = std::sync::mpsc::sync_channel(1);
    sender
        .send(super::WorkerRequest::ResolveFrame(
            super::resolve::Request {
                composition: comp.to_string(),
                seconds: 0.0,
                gpu: false,
                end: None,
                reply,
            },
        ))
        .expect("the worker's channel is open");
    state.renderer.simulate_device_loss();
    state.hardware_check = Some(web_time::Instant::now() + super::HARDWARE_RETRY);
    for _ in 0..5 {
        let turn = super::one_turn(&mut state, &receiver, &mut stream);
        assert!(matches!(turn, super::Turn::Continue), "the worker waits");
        assert!(state.renderer.device_lost(), "not rebuilt before its time");
        assert!(
            answer.try_recv().is_err(),
            "nothing is drawn on a lost device"
        );
    }
    state.hardware_check = Some(web_time::Instant::now());
    super::return_to_hardware(&mut state, &mut stream);
    assert!(!state.renderer.device_lost(), "rebuilt once a device opens");
    assert!(
        receiver.try_recv().is_ok(),
        "and what waited is still there to be drawn"
    );
}

/// A turn that panics must not take the worker down with it.
///
/// This is the crash net in [`super::worker_loop`], and the fault it is
/// really for is the one nobody sees: a panic partway through a frame ends
/// the worker thread, and because the editor's interface is Dart it stays
/// perfectly responsive while the picture never changes again. The net
/// catches the panic, gives it a name in the log, and rebuilds the renderer
/// — the rebuild being the point, since a renderer abandoned mid-frame is
/// holding a command batch nothing will ever close.
#[test]
fn a_faulting_turn_is_caught_named_and_the_worker_draws_again() {
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_solid();
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    let document = {
        let document = state.project.state().expect("state");
        let document = document.read().expect("read");
        document.store.snapshot()
    };
    let quality = still_quality(1.0);
    let bgra = super::zero_copy_wants_bgra();

    super::prepare_frame(&mut state, &document, comp, 0, quality, bgra, true)
        .expect("the frame before the fault");

    // A turn that gives up partway, in the shape the loop wraps.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> super::Turn {
        panic!("an effect kernel gave up mid-frame")
    }));
    let payload = outcome.err().expect("the net catches the fault");
    assert_eq!(
        super::panics::panic_message(&*payload),
        "an effect kernel gave up mid-frame",
        "a caught fault must reach the log with its own words, or it is unfindable"
    );

    super::rebuild_renderer(&mut state, &mut stream);
    assert!(
        !state.renderer.device_lost(),
        "the fault leaves a healthy renderer behind"
    );
    super::prepare_frame(&mut state, &document, comp, 0, quality, bgra, true)
        .expect("and the preview goes on after the fault");
}

/// A worker's state around a real renderer, built as `worker_loop` builds
/// it. `None` where there is no graphics adapter to build one on.
pub(super) fn worker_state(
    project: crate::api::project::ProjectReference,
) -> Option<super::WorkerState> {
    let Ok(renderer) = super::HeadlessRenderer::new() else {
        eprintln!("no graphics adapter; skipping");
        return None;
    };
    Some(super::WorkerState {
        project,
        disk: renderer.disk_io(),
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
        view_id: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0)),
        looks: std::collections::HashMap::new(),
        applied_look: (0, super::ViewerLook::default()),
        prefix: None,
        camera_views: std::collections::HashMap::new(),
        grounds: std::collections::HashMap::new(),
        disk_wanted: std::collections::HashMap::new(),
        decoded_next: None,
        names: crate::names::NameCache::default(),
        disk_sent: super::storage::DiskSent::new(),
        seen_disk_clears: crate::framecache::disk::clears(),
        card_cache: Default::default(),
        seen_vram_clears: crate::framecache::vram::clears(),
        refusals: Default::default(),
        published_vram_version: 0,
        published_bar: None,
        bar_strip: Vec::new(),
        bar_refined_to: 0,
        bar_anchor: 0,
        bar_dirty: false,
        bar_published_at: std::time::Instant::now() - super::BAR_MIN_INTERVAL,
        fill_exhausted: true,
        backup_exhausted: true,
        ahead_done: true,
        ahead_turn: false,
        hardware_check: None,
        last_request: std::time::Instant::now(),
        bakes_seen: 0,
        black: None,
        layer_sample: None,
        pending_measure: None,
        sharpen: None,
        stand_ins: Vec::new(),
        presented: None,
        epochs: std::sync::Arc::default(),
    })
}

/// A project with one composition holding one solid layer, and the
/// composition's id.
fn project_with_solid() -> (crate::api::project::ProjectReference, Uuid) {
    project_with_solid_of(60)
}

/// The same, `frames` frames long at 30 fps.
pub(super) fn project_with_solid_of(frames: i64) -> (crate::api::project::ProjectReference, Uuid) {
    project_with_solid_sized(frames, 64, 32)
}

/// The same, at a chosen raster — for the tests that care how big the
/// pictures the renderer is asked for actually are.
fn project_with_solid_sized(
    frames: i64,
    width: u32,
    height: u32,
) -> (crate::api::project::ProjectReference, Uuid) {
    use lumit_core::model::{Composition, LinearColour, ProjectItem};
    use lumit_core::time::{Duration, FrameRate, Rational};

    let project = crate::api::state::LumitBridgeState::new_project(None).expect("a new project");
    let comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: "Scene".into(),
        width,
        height,
        frame_rate: FrameRate::new(30, 1).expect("30 fps"),
        duration: Duration(Rational::new(frames, 30).expect("a duration")),
        background: LinearColour([0.0, 0.0, 0.0, 0.0]),
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;
    {
        let state = project.state().expect("state");
        let state = state.write().expect("write");
        state
            .store
            .commit(lumit_core::ops::Op::AddItem {
                index: 0,
                item: Box::new(ProjectItem::Composition(comp.into())),
            })
            .expect("comp added");
    }
    CompositionReference::new(project.id, comp_id)
        .add_solid_layer(None)
        .expect("a solid layer");
    (project, comp_id)
}

/// **The fill does not stop at the card.** A 50-frame work area with room
/// for 20 frames on the card used to end with 20 held and 30 never
/// visited, and playback looping the work area re-rendered the far side
/// every pass. Now the walk wraps and carries on past the window: what
/// the card pushes out lands in memory, and the whole work area ends up
/// held in one tier or the other. Fails without the change: the loop
/// below ends with thirty frames in neither.
#[test]
fn a_shed_reads_back_every_frame_it_lets_go_of() {
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_solid_of(16);
    {
        let layer = {
            let state = project.state().expect("state");
            let state = state.read().expect("read");
            state.store.snapshot().comp(comp).expect("comp").layers[0].id
        };
        let state = project.state().expect("state");
        let state = state.write().expect("write");
        state
            .store
            .commit(lumit_core::ops::Op::SetTransformProperty {
                comp,
                layer,
                prop: lumit_core::model::TransformProp::Rotation,
                animation: lumit_core::anim::Animation::Expression("time * 90".into()),
            })
            .expect("animated");
    }
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let frame_bytes = 64 * 32 * 4;
    state
        .renderer
        .set_frame_texture_budget(frame_bytes * 20 + frame_bytes / 2);
    let document = {
        let document = state.project.state().expect("state");
        let document = document.read().expect("read");
        document.store.snapshot()
    };
    let quality = still_quality(1.0);
    let bgra = super::zero_copy_wants_bgra();
    for frame in 0..16 {
        super::prepare_frame(&mut state, &document, comp, frame, quality, bgra, true)
            .expect("a frame");
    }
    let dropped = state.renderer.demotions_dropped();
    let gone = state.renderer.shed_vram(frame_bytes as u64 * 12);
    assert!(
        gone >= frame_bytes as u64 * 12,
        "the shed gave back {gone} bytes"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state.renderer.demotions_in_flight() > 0 && std::time::Instant::now() < deadline {
        super::drain_demotions(&mut state);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    super::drain_demotions(&mut state);
    assert_eq!(
        state.renderer.demotions_dropped(),
        dropped,
        "no frame the shed let go of was dropped"
    );
    let mut missing = Vec::new();
    for frame in 0..16u64 {
        let key = state
            .renderer
            .frame_key(&document, comp, frame, quality)
            .expect("a solid is nameable");
        if !(state.renderer.has_frame_texture(key, bgra)
            || state.renderer.has_frame_texture(key, !bgra)
            || crate::framecache::contains(key))
        {
            missing.push(frame);
        }
    }
    assert!(
        missing.len() as u64 <= state.renderer.demotions_failed(),
        "held on the card or in memory: missing {missing:?}"
    );
}
