use super::{drain_to_newest, DrainClass, Playback};
use crate::api::composition::{BridgePlaybackMode, CompositionReference};
use std::sync::mpsc::channel;
use uuid::Uuid;

pub(super) fn playback(mode: BridgePlaybackMode, last: u64) -> Playback {
    Playback {
        session: 0,
        comp: CompositionReference::new(Uuid::nil(), Uuid::nil()),
        view: 0,
        next: 0,
        last,
        first: 0,
        reverse: false,
        rate: crate::playback::Rate::new(1, 1),
        shuttle: Default::default(),
        slow: 1,
        ended: false,
        pre_rolled: false,
        mode,
        scale: 1.0,
        fps: 60.0,
        from: 0,
        started: std::time::Instant::now(),
        last_presented: None,
        next_present_due: None,
        ring: std::collections::VecDeque::new(),
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        presenter: None,
        revision: 0,
        heard: 0,
        pressure: Default::default(),
        serving_cache: false,
        ahead_cost: std::time::Duration::ZERO,
        costs: crate::playback::CostWindow::default(),
        prefetched_to: None,
        cut_ahead_to: None,
        loops_to: None,
        loop_from: None,
        turn_lined_to: None,
        audio_held_for_picture: false,
        on_time_run: 0,
        catching_up: None,
        held_up: false,
        audio_settles: None,
        pending_audio: None,
        skipped: 0,
        present_costs: crate::playback::CostWindow::default(),
        pace_reported: std::time::Instant::now(),
    }
}

/// **The pacing regression, on the present side.** Renders are free to run
/// ahead into the ring — that is the scheduler's point — so the PRESENT is
/// what paces playback now. Without [`Playback::present_choice`]'s clock
/// gate a comp cheaper than realtime would play as fast as the renderer
/// manages, which is the "plays at several hundred fps" bug the old
/// per-render wait existed for. Fails without the gate.
#[test]
fn adaptive_playback_presents_frames_only_when_the_clock_reaches_them() {
    let mut p = playback(BridgePlaybackMode::Adaptive, 100);
    let queued = [0u64, 1, 2, 3];

    // Frame 0 is due the instant playback starts; nothing beyond it is.
    assert_eq!(
        p.present_choice(&queued),
        Some(0),
        "frame 0 is due at the very start, and only frame 0"
    );

    // Half a second in, the clock has reached frame 30: the ring's newest
    // due entry is presented and everything older is dropped with it —
    // showing frame 1 half a second late is worse than not showing it.
    p.started = std::time::Instant::now() - std::time::Duration::from_millis(500);
    let queued = [28u64, 29, 30, 40];
    let chosen = p.present_choice(&queued).expect("plenty is due by now");
    assert!(
        (1..=2).contains(&chosen),
        "the newest frame the clock has reached, not the oldest queued: {chosen}"
    );

    // And a ring full of the future presents nothing at all.
    assert_eq!(p.present_choice(&[500, 501]), None, "the future can wait");
    // The wait until it is due is bounded by when frame 500 falls due.
    let wait = p.wait_until_present(&[500, 501]).expect("not due yet");
    assert!(wait.as_secs_f64() <= 500.0 / 60.0);
}

/// A reverse leg counts down from where it was asked for and ends after
/// frame zero, which `next` cannot step below to say on its own.
#[test]
fn a_reverse_run_counts_down_and_ends_after_frame_zero() {
    let mut p = playback(BridgePlaybackMode::EveryFrame, 10);
    p.reverse = true;
    p.from = 3;
    p.next = 3;
    for expected in (0..=3).rev() {
        assert_eq!(p.advance(), Some(expected), "counts down one at a time");
    }
    assert_eq!(p.advance(), None, "after frame zero, the leg is over");
    assert!(!p.has_more(), "and it stays over");
    p.yield_frame(0);
    assert_eq!(p.advance(), Some(0));
    assert_eq!(p.advance(), None);

    // A shuttle strides over frames and still shows the end of its leg,
    // backwards and forwards.
    p = playback(BridgePlaybackMode::EveryFrame, 10);
    (p.reverse, p.rate, p.from, p.next) = (true, crate::playback::Rate::new(4, 1), 9, 9);
    let back: Vec<_> = std::iter::from_fn(|| p.advance()).collect();
    assert_eq!(back, [9, 5, 1, 0]);
    p = playback(BridgePlaybackMode::EveryFrame, 10);
    p.rate = crate::playback::Rate::new(4, 1);
    let forward: Vec<_> = std::iter::from_fn(|| p.advance()).collect();
    assert_eq!(forward, [0, 4, 8, 10]);
    p.yield_frame(10);
    assert_eq!(p.advance(), Some(10));
    assert_eq!(p.advance(), None);
    for reverse in [false, true] {
        let mut p = playback(BridgePlaybackMode::EveryFrame, 10);
        p.rate = crate::playback::Rate::new(3, 2);
        p.reverse = reverse;
        p.from = if reverse { 10 } else { 0 };
        p.next = p.from;
        let frames: Vec<_> = std::iter::from_fn(|| p.advance()).collect();
        let expected = [0, 1, 3, 4, 6, 7, 9, 10];
        assert_eq!(frames, expected.map(|n| if reverse { 10 - n } else { n }));
    }
}

/// **The cached-playback regression, on the present side.** Every-frame is
/// allowed to fall behind — a comp too heavy to render in realtime plays
/// slow rather than dropping frames — but it must never run *ahead*. Once a
/// span is cached, renders cost almost nothing and the RING fills instantly;
/// without the present gate the mode replayed cached spans many times
/// faster than realtime: "it zooms through those parts". Fails without the
/// per-present pacing.
///
/// The gate is the present GRID (`next_present_due`), not a stopwatch from
/// the last actual present — the stopwatch added every scrap of loop
/// lateness to every frame, and a 60 fps comp could never actually play at
/// 60 (the drift itself is pinned in `crate::playback`'s tests).
#[test]
fn every_frame_playback_never_presents_faster_than_realtime() {
    let mut p = playback(BridgePlaybackMode::EveryFrame, 100);
    let queued = [0u64, 1, 2];

    // The first frame of a run is due immediately — nothing has been shown
    // yet, so there is no grid to be early against. And it is the FRONT:
    // every-frame shows every frame, in order, never the newest.
    assert_eq!(p.present_choice(&queued), Some(0));

    // The next present is not due for ten milliseconds, however full of
    // cached frames the ring already is.
    p.next_present_due = Some(std::time::Instant::now() + std::time::Duration::from_millis(10));
    assert_eq!(
        p.present_choice(&queued),
        None,
        "a full ring is not a licence to run ahead of the comp's rate"
    );
    let wait = p
        .wait_until_present(&queued)
        .expect("not due yet means there is a wait to sit out");
    assert!(
        wait.as_secs_f64() > 0.005 && wait.as_secs_f64() <= 0.010 + 1e-6,
        "waits out the rest of the schedule, no more: {wait:?}"
    );

    // A present that is already overdue happens now. Late is allowed;
    // making it later is not.
    p.next_present_due = Some(std::time::Instant::now() - std::time::Duration::from_millis(50));
    assert_eq!(
        p.present_choice(&queued),
        Some(0),
        "already behind, so the front goes out immediately — it never \
         tries to catch up and never adds to the delay"
    );
    assert_eq!(
        p.wait_until_present(&queued),
        None,
        "an overdue present has no wait left"
    );
}

/// Adaptive skips frames the clock has already gone past, rather than
/// falling further behind. Driven by moving the start time into the past,
/// which is what a slow render does to the wall clock.
#[test]
fn adaptive_playback_skips_frames_the_clock_has_passed() {
    let mut p = playback(BridgePlaybackMode::Adaptive, 100);
    p.started = std::time::Instant::now() - std::time::Duration::from_millis(500);

    let frame = p.advance().expect("still inside the composition");
    assert!(
        frame >= 29,
        "half a second at 60 fps is about frame 30, not frame 0: got {frame}"
    );
}

/// The requests these tests queue: an adaptive picture (newest wins), an
/// every-frame picture (all kept, in order), and a scope trace with its
/// lane. Standing in for `WorkerRequest`, which needs a live project.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Req {
    /// A picture, with the view that asked for it — several Viewer views
    /// can be asking at once and only the newest of *each* survives.
    Adaptive(u32, u32),
    // Kept-in-order requests — standing in for the transport commands
    // (Play, Stop), the only keep-all class since scrubs became
    // newest-wins in every mode.
    EveryFrame(u32),
    Scope(u32, u64),
}

fn classify(r: &Req) -> DrainClass {
    match r {
        Req::Adaptive(_, view) => DrainClass::PictureNewestWins(*view),
        Req::EveryFrame(_) => DrainClass::PictureKeepAll,
        Req::Scope(_, lane) => DrainClass::Scope(*lane),
    }
}

/// **The playhead-drag regression.** A scrub render is newest-wins in
/// EVERY transport mode: since playback moved into the worker,
/// a RenderComp only ever means "show the frame under the playhead", and
/// classifying every-frame scrubs as keep-all made a drag render every
/// frame it crossed, in order, long after the pointer had let go.
#[test]
fn a_scrub_supersedes_whatever_the_transport_mode() {
    let comp = CompositionReference::new(Uuid::nil(), Uuid::nil());
    let scrub = |frame: u64, mode: BridgePlaybackMode| {
        super::WorkerRequest::RenderComp(super::RenderCompRequest {
            comp: comp.clone(),
            frame,
            mode,
            scale: 1.0,
            play_scale: 1.0,
            prefix: None,
            view: 0,
            active: true,
        })
    };
    assert!(matches!(
        super::classify_request(&scrub(5, BridgePlaybackMode::EveryFrame)),
        DrainClass::PictureNewestWins(0)
    ));
    assert!(matches!(
        super::classify_request(&scrub(5, BridgePlaybackMode::Adaptive)),
        DrainClass::PictureNewestWins(0)
    ));
    // The transport commands stay keep-all: superseding a Stop would leave
    // playback running with nothing left to stop it.
    assert!(matches!(
        super::classify_request(&super::WorkerRequest::StopPlayback),
        DrainClass::PictureKeepAll
    ));

    let (tx, _rx) = channel();
    let worker = super::WorkerSender::new(tx);
    let playing = worker.epochs.transport.token();
    assert!(worker
        .send(scrub(5, BridgePlaybackMode::EveryFrame))
        .is_ok());
    assert!(!playing.cancelled());
    assert!(worker.send(super::WorkerRequest::StopPlayback).is_ok());
    assert!(playing.cancelled());
    assert!(!worker.epochs.transport.token().cancelled());
}

/// **The multi-viewer regression** (docs/impl/multi-viewer.md §2.4 rule 2).
/// Collapsing every queued picture to one newest starves every Viewer view
/// but whichever asked last: two views both scrubbing meant one of them
/// never drew again. The newest survives *per view*.
#[test]
fn each_view_keeps_its_own_newest_picture() {
    let (tx, rx) = channel();
    // Two views, interleaved, each asking three times.
    for frame in 1..=3 {
        tx.send(Req::Adaptive(frame, 0)).unwrap();
        tx.send(Req::Adaptive(frame + 10, 1)).unwrap();
    }
    drop(tx);

    let (pictures, _, _, superseded) = drain_to_newest(Req::Adaptive(0, 0), &rx, classify, 0);
    assert_eq!(
        pictures,
        vec![Req::Adaptive(3, 0), Req::Adaptive(13, 1)],
        "each view keeps its newest, in the order the views first asked"
    );
    assert_eq!(superseded, 5);
}

/// **A drag's last preview never lands on the frame it ended on.** The
/// active view's picture runs first, so a preview queued before it ran
/// after it and left the drag's reduced picture on screen.
#[test]
fn the_active_views_frame_supersedes_an_older_drag_preview() {
    let (tx, rx) = channel();
    tx.send(Req::Adaptive(2, super::PREVIEW_LANE)).unwrap();
    tx.send(Req::Adaptive(3, 0)).unwrap();
    drop(tx);
    let (pictures, _, _, superseded) =
        drain_to_newest(Req::Adaptive(1, super::PREVIEW_LANE), &rx, classify, 0);
    assert_eq!(pictures, vec![Req::Adaptive(3, 0)]);
    assert_eq!(superseded, 2);
    // A preview asked after the frame is newer, and still runs.
    let (tx, rx) = channel();
    tx.send(Req::Adaptive(5, super::PREVIEW_LANE)).unwrap();
    drop(tx);
    let (pictures, _, _, _) = drain_to_newest(Req::Adaptive(4, 0), &rx, classify, 0);
    assert_eq!(
        pictures,
        vec![Req::Adaptive(4, 0), Req::Adaptive(5, super::PREVIEW_LANE)]
    );
}

/// The bug this policy exists to fix: during playback the Viewer asks for a
/// frame every tick and the Scopes panel asks for a trace every 120 ms.
/// Draining to the single newest request of *any* kind meant one trace threw
/// away every frame queued behind it, so the picture froze on its first
/// frame while the scopes carried on updating.
#[test]
fn a_scope_trace_does_not_supersede_a_frame() {
    let (tx, rx) = channel();
    for frame in 1..=3 {
        tx.send(Req::Adaptive(frame, 0)).unwrap();
    }
    // The traces arrive last, which is what used to win outright. Two
    // askers (two Scopes panels, or a panel and the Levels row) each keep
    // their newest.
    tx.send(Req::Scope(8, 1)).unwrap();
    tx.send(Req::Scope(7, 2)).unwrap();
    tx.send(Req::Scope(9, 1)).unwrap();
    drop(tx);

    let (pictures, scopes, _, superseded) = drain_to_newest(Req::Adaptive(0, 0), &rx, classify, 0);
    assert_eq!(
        pictures,
        vec![Req::Adaptive(3, 0)],
        "the newest frame survives a trace queued behind it"
    );
    assert_eq!(
        scopes,
        vec![Req::Scope(9, 1), Req::Scope(7, 2)],
        "and each asker's newest trace is served too"
    );
    assert_eq!(
        superseded, 4,
        "the three older frames and one trace were dropped"
    );
}

/// The keep-all class's contract: nothing dropped, order preserved — what
/// keeps a Play or a Stop from vanishing under a backlog of pictures.
#[test]
fn every_frame_requests_all_survive_in_order() {
    let (tx, rx) = channel();
    for frame in 2..=4 {
        tx.send(Req::EveryFrame(frame)).unwrap();
    }
    // An adaptive scrub and a trace land in the middle of the backlog.
    tx.send(Req::Adaptive(9, 0)).unwrap();
    tx.send(Req::Scope(1, 0)).unwrap();
    drop(tx);

    let (pictures, scope, _, superseded) = drain_to_newest(Req::EveryFrame(1), &rx, classify, 0);
    assert_eq!(
        pictures,
        vec![
            Req::EveryFrame(1),
            Req::EveryFrame(2),
            Req::EveryFrame(3),
            Req::EveryFrame(4),
            Req::Adaptive(9, 0),
        ],
        "every-frame requests all survive, in order, before the adaptive one"
    );
    assert_eq!(scope, vec![Req::Scope(1, 0)]);
    assert_eq!(superseded, 0, "nothing every-frame was thrown away");
}

/// The window is always exactly `window × window`, odd, and centred on the
/// pixel the fraction names — including hard against an edge, where the
/// picture runs out and the edge pixel repeats. A ragged square would leave
/// the magnifier drawing whatever was in memory next, and the frontend
/// indexes this square without a border case.
#[test]
fn a_window_is_square_odd_and_clamped_to_the_picture() {
    // 2×2: red, green / blue, white.
    let rgba = vec![
        255, 0, 0, 255, 0, 255, 0, 255, //
        0, 0, 255, 255, 255, 255, 255, 255,
    ];
    let patch = super::cut_patch(&rgba, 2, 2, 0.0, 0.0, 3).expect("a picture to read");
    assert_eq!(patch.window, 3);
    assert_eq!(patch.rgba.len(), 3 * 3 * 4);
    assert_eq!((patch.x, patch.y), (0, 0), "the top-left pixel");
    // The centre cell is the pixel asked for; the row above repeats it,
    // because there is no row above.
    assert_eq!(
        &patch.rgba[16..20],
        &[255, 0, 0, 255],
        "centre is the red pixel"
    );
    assert_eq!(
        &patch.rgba[0..4],
        &[255, 0, 0, 255],
        "off the top-left, the edge repeats"
    );
    assert_eq!(
        &patch.rgba[20..24],
        &[0, 255, 0, 255],
        "and the neighbour is the green one"
    );

    // An even window is forced odd, and one past the cap is capped, so the
    // centre cell always means one pixel and the payload stays a reading.
    assert_eq!(
        super::cut_patch(&rgba, 2, 2, 0.5, 0.5, 4)
            .expect("cut")
            .window,
        5
    );
    assert_eq!(
        super::cut_patch(&rgba, 2, 2, 0.5, 0.5, 9999)
            .expect("cut")
            .window,
        super::MAX_WINDOW
    );
    // And the cap really is a cap on the payload: the biggest reply the
    // dropper can ask for stays two orders of magnitude below a frame
    // (8 MiB at 1080p), which is what keeps this a reading.
    let biggest = super::cut_patch(&rgba, 2, 2, 0.5, 0.5, u32::MAX).expect("cut");
    assert_eq!(biggest.window, super::MAX_WINDOW);
    assert!(biggest.rgba.len() < 100_000, "{}", biggest.rgba.len());

    // A picture with fewer bytes than it claims is refused rather than read
    // past the end of.
    assert!(super::cut_patch(&[0, 0, 0, 255], 2, 2, 0.0, 0.0, 1).is_none());
    assert!(super::cut_patch(&rgba, 0, 0, 0.0, 0.0, 1).is_none());
}
