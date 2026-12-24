use super::still_quality;
use crate::api::composition::{BridgePlaybackMode, CompositionReference};
use uuid::Uuid;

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
/// The measured composite waits for the card at every layer and every
/// effect, and the project's read guard used to stay alive across all of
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

    super::prepare_frame(&mut state, &document, comp, 0, quality, bgra, true)
        .expect("the frame before the loss");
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
    assert_eq!(
        state.applied_vram_budget, 0,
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
    feature = "shared-texture",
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
    let (project, _comp) = project_with_solid();
    let Some(mut state) = worker_state(project) else {
        return;
    };
    if state.renderer.software() || !lumit_gpu::device::hardware_adapter_ready() {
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
        disk: lumit_render::diskio::spawn(),
        disk_wanted: std::collections::HashMap::new(),
        names: crate::names::NameCache::default(),
        applied_disk_budget: 0,
        applied_disk_room: u64::MAX,
        disk_room_asked: std::time::Instant::now() - super::DISK_ROOM_EVERY,
        seen_disk_clears: crate::framecache::disk::clears(),
        seen_disk_location: (u64::MAX, None),
        applied_vram_budget: 0,
        seen_vram_clears: crate::framecache::vram::clears(),
        refusals: Default::default(),
        published_vram: (0, 0),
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
        decoded_next: None,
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

fn project_with_turning_solid(frames: i64) -> (crate::api::project::ProjectReference, Uuid) {
    let (project, comp) = project_with_solid_of(frames);
    // A still solid names every frame the same (content keying), so the
    // solid turns.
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
    (project, comp)
}

#[test]
fn a_frame_on_the_card_and_the_disk_is_not_held_in_memory_too() {
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_turning_solid(50);
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let dir = tempfile::tempdir().expect("a folder for the disk tier");
    let root = Some(dir.path().to_path_buf());
    state.seen_disk_location.1 = root.clone();
    state
        .disk
        .tx
        .send(lumit_render::diskio::Cmd::SetRoot(root))
        .expect("the disk thread");
    let twenty = 64 * 32 * 4 * 20;
    crate::framecache::clear();
    crate::framecache::set_budget(twenty);
    state.renderer.set_frame_texture_budget(twenty);
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    state.last_shown = Some((0, CompositionReference::new(state.project.id, comp), 7, 1.0));
    state.fill_exhausted = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut quiet = 0;
    while quiet < 50 && std::time::Instant::now() < deadline {
        super::idle_fill(&mut state, &mut stream);
        state.backup_exhausted = false;
        super::idle_backup(&mut state);
        super::drain_demotions(&mut state);
        std::thread::sleep(std::time::Duration::from_millis(2));
        let settled = state.fill_exhausted && state.renderer.demotions_in_flight() == 0;
        quiet = if settled { quiet + 1 } else { 0 };
    }
    let document = state.project.state().expect("state");
    let document = document.read().expect("read").store.snapshot();
    let held = (0..50u64)
        .filter(|&frame| {
            let key = state
                .renderer
                .frame_key(&document, comp, frame, still_quality(1.0))
                .expect("nameable");
            state
                .renderer
                .has_frame_texture(key, super::zero_copy_wants_bgra())
                || crate::framecache::contains(key)
        })
        .count();
    crate::framecache::clear();
    crate::framecache::set_budget(crate::framecache::DEFAULT_BUDGET_BYTES);
    let lost = state.renderer.demotions_failed() + state.renderer.demotions_dropped();
    assert!(held as u64 + lost >= 38, "{held} of 50 held, {lost} let go");
}

#[test]
fn the_fill_keeps_going_into_memory_once_the_card_is_full() {
    // "Held in memory" is a claim about the process-wide cache, and a test
    // clearing it two threads over made frame 7 vanish between the fill
    // and the assertion.
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_turning_solid(50);
    let Some(mut state) = worker_state(project) else {
        return;
    };
    // Room for twenty 64x32 frames, and a little slack.
    let frame_bytes = 64 * 32 * 4;
    state
        .renderer
        .set_frame_texture_budget(frame_bytes * 20 + frame_bytes / 2);
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    // The user is looking at frame 7; that is the fill's anchor.
    let document = {
        let document = state.project.state().expect("state");
        let document = document.read().expect("read");
        document.store.snapshot()
    };
    let quality = still_quality(1.0);
    let bgra = super::zero_copy_wants_bgra();
    super::prepare_frame(&mut state, &document, comp, 7, quality, bgra, true)
        .expect("the shown frame");
    state.last_shown = Some((0, CompositionReference::new(state.project.id, comp), 7, 1.0));
    state.fill_exhausted = false;
    // Idle turns until the fill has nothing left; each turn also collects
    // what the card handed back, as the worker loop does. With every
    // read-back slot taken the fill makes nothing and waits, so the loop
    // gives the card its clock rather than spinning through its turns
    // before a single read-back has landed, which is what the macOS
    // runner's software device did with a fixed count of turns.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !state.fill_exhausted && std::time::Instant::now() < deadline {
        super::idle_fill(&mut state, &mut stream);
        super::drain_demotions(&mut state);
        if state.renderer.demotions_saturated() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    assert!(state.fill_exhausted, "the fill terminates");
    // Read-backs still in flight land over the next few turns — of the
    // card's clock, not this loop's. Two hundred bare polls were enough on
    // a real driver and not on the macOS runner's software Metal, which
    // is why frame 7 read as held nowhere three runs running.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state.renderer.demotions_in_flight() > 0 && std::time::Instant::now() < deadline {
        super::drain_demotions(&mut state);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    super::drain_demotions(&mut state);
    assert_eq!(
        state.renderer.demotions_in_flight(),
        0,
        "every read-back landed or was refused inside the ceiling"
    );
    let mut on_card = 0;
    let mut missing = Vec::new();
    for frame in 0..50u64 {
        let key = state
            .renderer
            .frame_key(&document, comp, frame, quality)
            .expect("a solid is nameable");
        // Either byte order counts as held. What this asserts is that the
        // fill kept the frame, not which order the platform's zero-copy
        // path asked for it in - and the shown frame is stored by whichever
        // road drew it, which is not the same road on every desktop.
        if state.renderer.has_frame_texture(key, bgra)
            || state.renderer.has_frame_texture(key, !bgra)
        {
            on_card += 1;
        } else if !crate::framecache::contains(key) {
            missing.push(frame);
        }
    }
    // A read-back the card refuses is dropped on purpose — the frame is
    // re-rendered if it is wanted, which is what a miss always costs — so
    // a frame in neither tier is a fault only when no read-back failed for
    // it. Real drivers refuse none; the runner's software device has.
    // And an eviction past the in-flight ceiling never starts a read-back
    // at all; on a software device whose read-backs are slow the ceiling
    // fills while the fill is still evicting, and the oldest texture on
    // the card is the shown frame.
    let refused = state.renderer.demotions_failed();
    let dropped = state.renderer.demotions_dropped();
    assert!(
        missing.len() as u64 <= refused + dropped,
        "held on the card or in memory: missing {missing:?}, with {refused}              read-back(s) refused by the card and {dropped} eviction(s) let go              before a read-back"
    );
    assert!(
        on_card <= 20,
        "the card's window is still the card's budget, got {on_card}"
    );

    // **A full card climbs nothing from disk either.** Move the frames the
    // card pushed out down to disk and out of memory, then run the fill
    // again: they must stay on disk. Before the guard covered disk as well
    // as memory, the fill uploaded one, the card pushed another frame down,
    // memory pushed a third onto disk, and the next turn found that one
    // and started again - an idle loop with no fixed point.
    //
    // **Every** frame below the card goes down, not one of them, and that is
    // what keeps this half honest under load. [`DiskIo`]'s mirrors answer
    // "no" rather than block when they are contended, deliberately (the
    // render path must never wait on the IO thread's bookkeeping) - and the
    // IO thread holds `known` while it rebuilds it after every single write.
    // Leave the other frames held nowhere and this pass has twenty-nine of
    // them to composite, each eviction another write, each write another
    // rebuild: a "no" then lands on the parked frame's own turn, the fill
    // reads it as "not on disk" and composites the frame it was supposed to
    // leave alone. With everything below already on disk the pass has
    // nothing to make, the IO thread sits still, and the mirror answers what
    // it knows.
    let keys: Vec<_> = (0..50u64)
        .map(|f| {
            state
                .renderer
                .frame_key(&document, comp, f, quality)
                .expect("nameable")
        })
        .collect();
    // The same "held on the card" test as above, in either byte order, and
    // only the frames memory actually holds: a frame a refused or dropped
    // read-back left held nowhere has nothing to park, and the tolerance
    // above has already counted it.
    let below: Vec<_> = keys
        .into_iter()
        .filter(|k| {
            !state.renderer.has_frame_texture(*k, bgra)
                && !state.renderer.has_frame_texture(*k, !bgra)
                && crate::framecache::contains(*k)
        })
        .collect();
    // The disk tier parks nothing until it has a folder.
    let dir = tempfile::tempdir().expect("a folder for the disk tier");
    state
        .disk
        .tx
        .send(lumit_render::diskio::Cmd::SetRoot(Some(
            dir.path().to_path_buf(),
        )))
        .expect("the disk thread");
    for &key in &below {
        let held = crate::framecache::held(key).expect("its bytes");
        let (w, h, bytes) = (held.width, held.height, held.bytes);
        // A refused park is "the queue is busy, offer it again", not a
        // failure: `park` declines while its own lock is contended and while
        // the write-behind queue is full.
        let mut taken = false;
        for _ in 0..500 {
            if state.disk.park(key, w, h, bgra, bytes.clone(), 1, 1000) {
                taken = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(taken, "the disk tier took the frame");
    }
    // Wait for the writes to land AND the queue to empty, so the IO thread is
    // idle for the pass below rather than still rebuilding its mirror.
    for _ in 0..1_000 {
        if state.disk.pending_parks() == 0 && below.iter().all(|k| state.disk.contains(*k)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let parked = *below.first().expect("frames below the card");
    assert!(state.disk.contains(parked), "the parks landed");
    crate::framecache::clear();
    let card_before = state.renderer.frame_texture_stats().0;
    state.fill_exhausted = false;
    // Asking the disk for a frame costs the fill nothing and finishes the
    // walk, so "exhausted" is not the end of the pass: the copy arrives on a
    // later turn and `collect_disk_loads` puts it on the card and sets the
    // fill going again. The pass is over when the fill has stayed exhausted
    // with nothing coming up for a spell - anything less and a climb that
    // was asked for is simply never observed.
    let mut quiet = 0;
    for _ in 0..1_000 {
        if state.fill_exhausted {
            if quiet > 20 {
                break;
            }
            quiet += 1;
            std::thread::sleep(std::time::Duration::from_millis(5));
        } else {
            quiet = 0;
            super::idle_fill(&mut state, &mut stream);
        }
        super::collect_disk_loads(&mut state);
        super::drain_demotions(&mut state);
    }
    assert!(state.fill_exhausted, "the second pass terminates");
    let climbed: Vec<_> = below
        .iter()
        .filter(|k| state.renderer.has_frame_texture(**k, bgra))
        .collect();
    assert!(
        climbed.is_empty(),
        "a disk-held frame is not climbed onto a full card: {} of {} came up",
        climbed.len(),
        below.len()
    );
    assert_eq!(
        state.renderer.frame_texture_stats().0,
        card_before,
        "the card is untouched"
    );
}
