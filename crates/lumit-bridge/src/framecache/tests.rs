use super::*;

/// Frame names in these tests are arbitrary `u128`s: the cache only ever
/// compares them. What the name MEANS — and the guarantee that an edit which
/// cannot change a pixel produces the same name — is `lumit-render`'s to
/// prove, and it does (`cache::tests`, `headless::tests`).
/// One test at a time through the process-wide cache.
///
/// These tests share the one `CACHE` this module owns — they `clear()` it,
/// put frames in it and read them back — and cargo runs them in parallel
/// threads of one process. Two of them interleaving is a test clearing
/// another's frames out from under it, which shows up as one unrelated case
/// failing every so often and passing on a re-run: the worst kind, because
/// it teaches everybody to re-run rather than to look. Caught on this
/// branch's own suite, pre-existing rather than new.
///
/// The lock is `test_guard` above, the same one the worker thread's fill
/// test holds while it reads the frames these tests clear.
fn cache_test_guard() -> std::sync::MutexGuard<'static, ()> {
    super::test_guard()
}

const A: FrameKey = 1;
const B: FrameKey = 2;
const C: FrameKey = 3;

fn at(comp: uuid::Uuid, frame: u64, scale_q: u16) -> Provenance {
    Provenance {
        comp,
        frame,
        scale_q,
        quality: lumit_render::plan::Quality::default(),
    }
}

fn anything(_key: FrameKey, _quality: lumit_render::plan::Quality) -> bool {
    true
}

/// One entry of `bytes` bytes. The dimensions are nominal — this store only
/// ever compares names and counts bytes — except where a test hands the same
/// frame back out, which is why they are given rather than assumed.
fn sized(width: u32, height: u32, bytes: usize, provenance: Provenance) -> Entry {
    Entry {
        width,
        height,
        bytes: Arc::new(vec![7u8; bytes]),
        bgra: false,
        cost_ms: 1,
        provenance,
        last_used: 0,
    }
}

fn entry(bytes: usize, provenance: Provenance) -> Entry {
    sized(2, 2, bytes, provenance)
}

#[test]
fn the_budget_evicts_least_recently_used() {
    let _guard = cache_test_guard();
    let comp = uuid::Uuid::now_v7();
    let mut cache = Cache::new(32);
    cache.put(A, entry(16, at(comp, 0, 1000)));
    cache.put(B, entry(16, at(comp, 1, 1000)));
    assert!(cache.get(&A).is_some());
    cache.put(C, entry(16, at(comp, 2, 1000)));

    assert!(cache.get(&A).is_some(), "recently used survives");
    assert!(cache.get(&C).is_some(), "the new frame is present");
    assert!(cache.get(&B).is_none(), "the LRU frame was evicted");
    let (used, budget, entries, _, _) = cache.stats();
    assert_eq!(budget, 32);
    assert_eq!(entries, 2);
    assert_eq!(used, 32);
}

#[test]
fn a_trim_gives_back_the_colder_half_and_keeps_the_budget() {
    let _guard = cache_test_guard();
    let comp = uuid::Uuid::now_v7();
    let mut cache = Cache::new(64);
    for (key, frame) in [(A, 0), (B, 1), (C, 2), (4, 3)] {
        cache.put(key, entry(16, at(comp, frame, 1000)));
    }
    assert!(cache.get(&A).is_some());
    assert!(cache.trim_half());
    let (used, budget, entries, _, _) = cache.stats();
    assert_eq!((used, budget, entries), (32, 64, 2));
    assert!(cache.get(&A).is_some(), "the frame just used stays");
    assert!(cache.get(&B).is_none() && cache.get(&C).is_none());
    let mut empty = Cache::new(64);
    assert!(!empty.trim_half(), "nothing held, nothing given back");
}

/// **The Scopes were showing the picture a frame used to be.** Reported on
/// 0.2.0: retime a footage layer and the scope jumps and flickers and
/// matches nothing in the Viewer.
///
/// The edit renames every frame it touches, so the comp renders frame 5 to
/// a new name — and the entry made before it is still in the map, still
/// saying it is a picture of frame 5, because provenance records where a
/// frame *came from* and that never stops being true. Whichever of the two
/// was made at the finer scale won, and which one that was flipped as the
/// tiers churned under playback: hence the flicker, and hence a scope that
/// disagreed with the picture beside it. A candidate whose name is no
/// longer this position's name is now passed over.
#[test]
fn a_frame_the_edit_orphaned_is_not_served_positionally() {
    let _guard = cache_test_guard();
    let comp = uuid::Uuid::now_v7();
    clear();
    // 1 is what frame 5 shows now; 2 is what it showed before the retime,
    // and it is the finer of the two — so it wins on scale alone.
    with_cache(|c| {
        c.put(1, sized(4, 4, 64, at(comp, 5, 250)));
        c.put(2, sized(8, 8, 256, at(comp, 5, 1000)));
    });
    let current = |key: FrameKey, _q: lumit_render::plan::Quality| key == 1;

    let (_, _, bytes) = best_frame(comp, 5, current).expect("the current frame is held");
    assert_eq!(
        bytes.len(),
        64,
        "the picture frame 5 shows now, not the finer one it used to show"
    );

    // The stale entry is passed over, not evicted: its name is still valid
    // content, so an undo that brings it back must find it there.
    assert!(contains(2), "a stale position does not retire the frame");

    with_cache(|c| {
        c.map.remove(&1);
    });
    assert!(
        best_frame(comp, 5, current).is_none(),
        "no current picture is answered with none, never with the old one"
    );
    clear();
}

/// A frame that came down off the card in BGRA is handed to the Scopes as
/// RGBA — they bin channels by name, so the swap would show as a
/// blue-and-red-swapped picture. The bytes themselves stay in the order they
/// arrived, so the trip back up the ladder is still conversion-free.
#[test]
fn a_demoted_bgra_frame_reaches_the_scopes_as_rgba() {
    let _guard = cache_test_guard();
    let comp = uuid::Uuid::now_v7();
    clear();
    with_cache(|c| {
        c.put(
            A,
            Entry {
                width: 1,
                height: 1,
                bytes: Arc::new(vec![1, 2, 3, 4]),
                bgra: true,
                cost_ms: 9,
                provenance: at(comp, 0, 1000),
                last_used: 0,
            },
        );
    });

    let (_, _, bytes) = best_frame(comp, 0, anything).unwrap();
    assert_eq!(bytes, vec![3, 2, 1, 4], "given to the Scopes as RGBA");
    let (_, _, bytes) = get(A).unwrap();
    assert_eq!(bytes, vec![3, 2, 1, 4], "and to a reader that has its name");
    let up = held(A).expect("still held for promotion");
    assert_eq!(*up.bytes, vec![1, 2, 3, 4], "and kept as it came down");
    assert!(up.bgra);
    assert_eq!(up.cost_ms, 9, "with the cost that earned it its place");
    clear();
}

/// The bar is a mirror: it says what it is drawing, and reads what the
/// worker published for exactly that composition and scale. A strip for
/// another composition — or the same one at another scale — must never be
/// handed over, or the bar would promise frames that do not exist.
#[test]
fn the_bar_reads_only_the_strip_it_asked_for() {
    let _guard = cache_test_guard();
    let comp = uuid::Uuid::now_v7();
    let other = uuid::Uuid::now_v7();
    bar::publish(comp, 1000, vec![2, 2, 1, 4, 0]);

    assert_eq!(bar::read(comp, 5, 1000), vec![2, 2, 1, 4, 0]);
    assert_eq!(
        bar::read(comp, 3, 1000),
        vec![2, 2, 1],
        "trimmed to the frames asked for"
    );
    assert_eq!(
        bar::read(comp, 7, 1000),
        vec![2, 2, 1, 4, 0, 0, 0],
        "and padded past what was published"
    );
    assert_eq!(
        bar::read(comp, 5, 500),
        vec![0; 5],
        "another scale is not this strip"
    );
    assert_eq!(
        bar::read(other, 5, 1000),
        vec![0; 5],
        "and neither is another composition"
    );

    bar::publish(other, 1000, vec![4, 4, 4]);
    assert_eq!(bar::read(other, 3, 1000), vec![4, 4, 4]);
    assert_eq!(
        bar::read(comp, 5, 1000),
        vec![2, 2, 1, 4, 0],
        "the first composition's strip is still there"
    );

    // Reading records what to compute next, so the worker follows the bar.
    assert_eq!(bar::read(other, 4, 250).len(), 4);
    assert_eq!(bar::wanted(), Some((other, 4, 250)));

    bar::invalidate();
    assert_eq!(bar::read(comp, 5, 1000), vec![0; 5], "cleared means blank");
}
