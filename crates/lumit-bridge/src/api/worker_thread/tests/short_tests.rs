use super::super::{collect_disk_loads, drain_demotions, idle_fill, play_one_frame, still_quality};
use super::fill_tests::project_with_turning_solid;
use super::worker_state;
use crate::api::composition::{BridgePlaybackMode, CompositionReference};
use lumit_budget::{Ledger, Tier};
use std::time::{Duration, Instant};

const FRAMES: u64 = 8;

fn pressed(ledger: &Ledger, on: bool) {
    for tier in [Tier::Ram, Tier::Vram] {
        ledger.leave_caches(tier, if on { 0 } else { u64::MAX });
    }
}

fn full(ledger: &Ledger, on: bool) {
    for tier in [Tier::Ram, Tier::Vram] {
        let most = ledger.budget(tier) / 10 * 9;
        ledger.set_outside(tier, if on { most } else { 0 });
    }
}

#[test]
fn playback_goes_on_under_memory_pressure() {
    plays_to_the_end(pressed);
}

#[test]
fn playback_goes_on_at_the_memory_limit() {
    plays_to_the_end(full);
}

fn plays_to_the_end(short: fn(&Ledger, bool)) {
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_turning_solid(FRAMES as i64);
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let (vram, ram) = lumit_budget::budgets_for(0, 8 << 30, true);
    state.renderer.set_memory_budgets(vram, ram);
    state.renderer.ledger().join_process();
    crate::framecache::account::account_against(state.renderer.ledger());
    crate::framecache::clear();
    let dir = tempfile::tempdir().expect("a folder for the disk tier");
    let root = Some(dir.path().to_path_buf());
    state.disk_sent.location.1 = root.clone();
    assert!(state.disk.set_root(root), "the disk thread");
    short(state.renderer.ledger(), true);
    for tier in [Tier::Ram, Tier::Vram] {
        assert_eq!(state.renderer.ledger().spare(tier), 0);
    }

    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    let comp_ref = CompositionReference::new(state.project.id, comp);
    let document = state.project.state().expect("state");
    let document = document.read().expect("read").store.snapshot();
    let keys: Vec<u128> = (1..FRAMES)
        .map(|frame| {
            state
                .renderer
                .frame_key(&document, comp, frame, still_quality(1.0))
                .expect("nameable")
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(20);
    state.last_shown = Some((0, comp_ref.clone(), 0, 1.0));
    while !keys.iter().all(|key| state.disk.contains(*key)) && Instant::now() < deadline {
        state.fill_exhausted = false;
        idle_fill(&mut state, &mut stream);
        drain_demotions(&mut state);
        std::thread::sleep(Duration::from_millis(2));
    }
    let on_disk = keys.iter().filter(|key| state.disk.contains(**key)).count();
    crate::framecache::clear();
    state.renderer.shed_vram(u64::MAX);

    let mut playback =
        super::super::schedule_tests::playback(BridgePlaybackMode::EveryFrame, FRAMES - 1);
    playback.comp = comp_ref;
    state.last_shown = None;
    state.playback = Some(playback);
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.playback.is_some() && Instant::now() < deadline {
        collect_disk_loads(&mut state);
        drain_demotions(&mut state);
        state.renderer.reclaim_gpu();
        play_one_frame(&mut state, &mut stream);
    }
    let shown = state.last_shown.as_ref().map(|shown| shown.2);
    let ended = state.playback.is_none();
    short(state.renderer.ledger(), false);
    crate::framecache::clear();
    assert_eq!(on_disk, keys.len(), "the disk holds what the fill made");
    assert!(ended, "stopped at {shown:?}");
    assert_eq!(shown, Some(FRAMES - 1));
}
