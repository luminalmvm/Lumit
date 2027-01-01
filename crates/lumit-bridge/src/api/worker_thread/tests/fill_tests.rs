use super::super::{
    collect_disk_loads, drain_demotions, idle_backup, idle_fill, prepare_frame, still_quality,
    zero_copy_wants_bgra,
};
use super::{project_with_solid_of, worker_state};
use crate::api::composition::CompositionReference;
use uuid::Uuid;

pub(super) fn project_with_turning_solid(
    frames: i64,
) -> (crate::api::project::ProjectReference, Uuid) {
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
    state.disk_sent.location.1 = root.clone();
    assert!(state.disk.set_root(root), "the disk thread");
    let twenty = 64 * 32 * 4 * 20;
    crate::framecache::clear();
    crate::framecache::set_budget(twenty);
    state
        .card_cache
        .sync(&mut state.renderer, None, std::time::Duration::ZERO, true);
    assert!(!state.renderer.ram_preview());
    state.renderer.set_frame_texture_budget(twenty);
    let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
    state.last_shown = Some((0, CompositionReference::new(state.project.id, comp), 7, 1.0));
    state.fill_exhausted = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut quiet = 0;
    while quiet < 50 && std::time::Instant::now() < deadline {
        idle_fill(&mut state, &mut stream);
        state.backup_exhausted = false;
        idle_backup(&mut state);
        drain_demotions(&mut state);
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
                .has_frame_texture(key, zero_copy_wants_bgra())
                || crate::framecache::contains(key)
        })
        .count();
    crate::framecache::clear();
    crate::framecache::set_budget(crate::framecache::DEFAULT_BUDGET_BYTES);
    let lost = state.renderer.demotions_failed() + state.renderer.demotions_dropped();
    assert!(held as u64 + lost >= 38, "{held} of 50 held, {lost} let go");
}

#[test]
fn only_frames_no_edit_has_replaced_are_written_to_disk() {
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_turning_solid(4);
    let Some(mut state) = worker_state(project) else {
        return;
    };
    let dir = tempfile::tempdir().expect("a folder for the disk tier");
    let root = Some(dir.path().to_path_buf());
    state.disk_sent.location.1 = root.clone();
    assert!(state.disk.set_root(root), "the disk thread");
    state.renderer.set_frame_texture_budget(64 * 32 * 4 * 20);
    let document = state.project.state().expect("state");
    let document = document.read().expect("read").store.snapshot();
    let (quality, bgra) = (still_quality(1.0), zero_copy_wants_bgra());
    let mut keys = Vec::new();
    for frame in 0..4u64 {
        prepare_frame(&mut state, &document, comp, frame, quality, bgra, true).expect("drawn");
        let key = state.renderer.frame_key(&document, comp, frame, quality);
        keys.push(key.expect("nameable"));
    }
    let named = (1, state.view_id(), comp, crate::names::tag(quality));
    state.names.learn(named, 0, keys[0]);
    state.names.learn(named, 1, keys[1] ^ 1);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let written =
        |state: &super::super::WorkerState, frame: usize| state.disk.contains(keys[frame]);
    while !(written(&state, 0) && written(&state, 2) && written(&state, 3))
        && std::time::Instant::now() < deadline
    {
        idle_backup(&mut state);
        drain_demotions(&mut state);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    if state.renderer.demotions_failed() == 0 {
        assert_eq!(
            [0, 1, 2, 3].map(|frame| written(&state, frame)),
            [true, false, true, true]
        );
    }
}

#[test]
fn the_fill_keeps_going_into_memory_once_the_card_is_full() {
    exercise_fill(None);
}

#[test]
fn the_fill_saves_the_whole_range_in_ram_before_the_viewer_window_moves() {
    exercise_fill(Some(usize::MAX));
}

fn exercise_fill(slots: Option<usize>) {
    // "Held in memory" is a claim about the process-wide cache, and a test
    // clearing it two threads over made frame 7 vanish between the fill
    // and the assertion.
    let _cache = crate::framecache::test_guard();
    let (project, comp) = project_with_turning_solid(50);
    let Some(mut state) = worker_state(project) else {
        return;
    };
    state.renderer.set_preview_slots(slots);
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
    let bgra = zero_copy_wants_bgra();
    prepare_frame(&mut state, &document, comp, 7, quality, bgra, true).expect("the shown frame");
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
        idle_fill(&mut state, &mut stream);
        drain_demotions(&mut state);
        if state.renderer.demotions_saturated() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    assert!(state.fill_exhausted, "the fill terminates");
    // Read-backs still in flight land over the next few turns — of the
    // card's clock, not this loop's. Two hundred bare polls were enough on
    // a real driver and not on the macOS runner's software Metal, which
    // is why frame 7 read as held nowhere three runs running.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while state.renderer.demotions_in_flight() > 0 && std::time::Instant::now() < deadline {
        drain_demotions(&mut state);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    drain_demotions(&mut state);
    assert_eq!(
        state.renderer.demotions_in_flight(),
        0,
        "every read-back landed or was refused inside the ceiling"
    );
    let mut on_card = 0;
    let mut missing = Vec::new();
    let mut saved = 0;
    for frame in 0..50u64 {
        let key = state
            .renderer
            .frame_key(&document, comp, frame, quality)
            .expect("a solid is nameable");
        saved += usize::from(crate::framecache::contains(key));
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
        (10..=20).contains(&on_card),
        "the card holds what its budget has room for, got {on_card}"
    );

    if slots.is_some() {
        assert_eq!(dropped, 0);
        assert!(saved as u64 + refused >= 50, "only {saved} frames in RAM");
    }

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
    assert!(state.disk.set_root(Some(dir.path().to_path_buf())));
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
            idle_fill(&mut state, &mut stream);
        }
        collect_disk_loads(&mut state);
        drain_demotions(&mut state);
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
