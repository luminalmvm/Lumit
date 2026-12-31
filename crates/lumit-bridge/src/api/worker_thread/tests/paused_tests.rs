use super::super::{
    collect_disk_loads, drain_demotions, idle_fill, render_comp, sharpen, still_quality,
    zero_copy_wants_bgra, RenderCompRequest, WorkerState,
};
use super::fill_tests::project_with_turning_solid;
use super::worker_state;
use crate::api::composition::{BridgePlaybackMode, CompositionReference};
use crate::api::state::WorkerResponseStream;
use std::time::{Duration, Instant};
use uuid::Uuid;

const FRAMES: u64 = 12;
const PLAYS: f32 = 0.25;

fn pause(
    state: &mut WorkerState,
    stream: &mut WorkerResponseStream,
    comp: Uuid,
    view: u32,
    frame: u64,
) {
    let comp = CompositionReference::new(state.project.id, comp);
    render_comp(
        RenderCompRequest {
            comp,
            frame,
            view,
            active: view == 0,
            prefix: None,
            mode: BridgePlaybackMode::EveryFrame,
            scale: 1.0,
            play_scale: PLAYS,
        },
        state,
        stream,
    )
    .expect("the paused frame");
}

fn held(state: &mut WorkerState, comp: Uuid, scale: f32) -> Vec<u64> {
    let document = state.project.state().expect("state");
    let document = document.read().expect("read").store.snapshot();
    let bgra = zero_copy_wants_bgra();
    (0..FRAMES)
        .filter(|&frame| {
            let key = state
                .renderer
                .frame_key(&document, comp, frame, still_quality(scale))
                .expect("a solid is nameable");
            state.renderer.has_frame_texture(key, bgra)
                || state.renderer.has_frame_texture(key, !bgra)
                || crate::framecache::contains(key)
        })
        .collect()
}

fn fill(state: &mut WorkerState, stream: &mut WorkerResponseStream) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !state.fill_exhausted && Instant::now() < deadline {
        idle_fill(state, stream);
        collect_disk_loads(state);
        drain_demotions(state);
        if state.renderer.demotions_saturated() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(state.fill_exhausted, "the fill terminates");
}

#[test]
fn a_full_pause_keeps_the_frames_playback_reads() {
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_turning_solid(FRAMES as i64);
    let Some(mut state) = worker_state(project) else {
        return;
    };
    crate::framecache::clear();
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    state.renderer.set_frame_texture_budget(64 * 32 * 4 * 100);

    crate::preview_size::observe_still(comp, 0, 1.0, 0.001);
    pause(&mut state, &mut stream, comp, 0, 3);
    while sharpen::run(&mut state, &mut stream) {}
    fill(&mut state, &mut stream);
    let all: Vec<u64> = (0..FRAMES).collect();
    assert_eq!(held(&mut state, comp, PLAYS), all, "ready to play");

    for frame in [8, 2] {
        pause(&mut state, &mut stream, comp, 0, frame);
        while sharpen::run(&mut state, &mut stream) {}
        fill(&mut state, &mut stream);
    }
    assert_eq!(held(&mut state, comp, PLAYS), all, "still ready to play");
    assert!(
        held(&mut state, comp, 1.0).len() <= 3,
        "only the frames stopped on are drawn at full size"
    );
}

#[test]
fn a_slow_pause_shows_the_playing_size_until_the_full_frame_is_ready() {
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_turning_solid(FRAMES as i64);
    let Some(mut state) = worker_state(project) else {
        return;
    };
    crate::framecache::clear();
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());

    pause(&mut state, &mut stream, comp, 0, 5);
    assert!(held(&mut state, comp, 1.0).is_empty(), "not drawn yet");
    pause(&mut state, &mut stream, comp, 1, 6);
    assert!(sharpen::run(&mut state, &mut stream), "the active view");
    assert!(sharpen::run(&mut state, &mut stream), "the one beside it");
    assert!(sharpen::none(&state));

    crate::preview_size::observe_still(comp, 0, 1.0, 100.0);
    pause(&mut state, &mut stream, comp, 0, 9);
    pause(&mut state, &mut stream, comp, 0, 10);
    assert!(
        !sharpen::run(&mut state, &mut stream),
        "quick steps wait for a rest"
    );
    std::thread::sleep(sharpen::REST);
    assert!(sharpen::run(&mut state, &mut stream), "the newest frame");
    assert!(sharpen::none(&state));
    assert!(
        !held(&mut state, comp, 1.0).contains(&9),
        "the frame left behind is not drawn"
    );
}
