use super::*;

#[test]
fn a_note_reaches_everyone_once() {
    let (a, _) = host(1, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    let words = |machine: &Machine| -> Vec<String> {
        let notes = machine.0.notes().into_iter();
        notes.map(|note| note.text).collect()
    };
    let comp = Some(Uuid::now_v7());
    assert!(a.0.write_note("  the logo is early  ", comp, None, None));
    assert!(!a.0.write_note("   ", None, None, None), "no words");
    until("B has it", || words(&b) == ["the logo is early"]);
    settled(&[&a, &b]);
    assert!(a.0.notes() == b.0.notes());
    let note = b.0.notes().remove(0);
    assert!(note.comp == comp && note.name == "A" && note.last > 0 && !note.new);
    assert!(a.0.activity().is_empty() && b.0.activity().is_empty());

    let token = b.0.inner.seat.token;
    stand().shut(token, true);
    until("B misses the server", || b.0.away());
    assert!(b.0.write_note("written while away", None, None, None));
    assert_eq!(b.0.notes().last().map(|note| note.last), Some(0));
    assert!(a.0.write_note("written meanwhile", None, None, None));
    until("the server has A's", || {
        a.0.notes().iter().all(|note| note.last > 0)
    });
    let file = Document::clone(&b.1.snapshot());
    drop(b);
    stand().shut(token, false);
    let (document, resuming) = reopened(&file);
    assert_eq!(resuming.notes.len(), 1, "kept with the copy");
    let b = started(document, resuming, quiet());
    until("each has all three", || {
        words(&a).len() == 3 && words(&b) == words(&a)
    });
    settled(&[&a, &b]);
    let said = [
        "the logo is early",
        "written meanwhile",
        "written while away",
    ];
    assert_eq!(words(&a), said);
    assert!(a.0.notes().iter().all(|note| note.last > 0));
    let new: Vec<bool> = b.0.notes().iter().map(|note| note.new).collect();
    assert_eq!(new, [false, true, false], "what A said while B was away");
    b.0.seen();
    assert!(b.0.notes().iter().all(|note| !note.new));

    let (id, head) = (a.0.access().0, a.0.inner.line.lock().head);
    a.0.inner.compact(head);
    until("the snapshot is stored", || {
        let projects = stand().projects.lock();
        let stored = projects[&id].snapshot.as_ref();
        stored.is_some_and(|(seq, _)| *seq == head) && projects[&id].entries.is_empty()
    });
    let c = joined(&a.0.invite(), "C", quiet());
    assert_eq!(words(&c), said);
    assert!(c.0.notes().iter().all(|note| note.new));

    stand().looked(&id, &a.0.look_body(true).unwrap());
    let d = joined_as(seat(&a.0.look_invite(), "D", VERSION, false), quiet());
    assert_eq!(words(&d), said);
    assert!(!d.0.write_note("from someone looking", None, None, None));
    assert_eq!(words(&d), said);
}

#[test]
fn an_edit_turned_away_for_room_goes_in_after_a_new_snapshot() {
    let (a, _) = host(1, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    let id = a.0.access().0;
    stand().looked(&id, &a.0.look_body(true).unwrap());
    let d = joined_as(seat(&a.0.look_invite(), "D", VERSION, false), quiet());
    settled(&[&a, &b, &d]);
    // Room for one batch past a snapshot, so every batch after the
    // first is turned away until a new one is stored.
    stand().projects.lock().get_mut(&id).unwrap().room = Some(0);
    let mut made = Vec::new();
    for n in 0..8 {
        made.push(solid(&a.1, &format!("A's {n}")));
        made.push(solid(&b.1, &format!("B's {n}")));
    }
    // Each machine's document is held against the server's here, which
    // is its newest snapshot with the entries after it: so a snapshot
    // stored from under a waiting edit was the order's own document.
    settled(&[&a, &b, &d]);
    let (turned, snapshot) = {
        let projects = stand().projects.lock();
        let stored = &projects[&id];
        (stored.turned, stored.snapshot.as_ref().map(|at| at.0))
    };
    assert!(turned > 0, "the server did turn some away");
    assert!(snapshot > Some(0), "and a new snapshot was stored for it");
    let c = joined(&a.0.invite(), "C", quiet());
    for machine in [&a, &b, &d, &c] {
        let document = machine.1.snapshot();
        assert_eq!(document.items.len(), 1 + made.len(), "each edit once");
        assert!(made.iter().all(|id| document.item(*id).is_some()));
    }
}

#[test]
fn a_project_too_large_to_store_keeps_its_edits_and_says_why() {
    let (events, heard) = hearing();
    let (a, _) = host(1, events);
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    let id = a.0.access().0;
    let tight = |tight: bool| {
        let mut projects = stand().projects.lock();
        let stored = projects.get_mut(&id).unwrap();
        (stored.room, stored.tight) = (Some(0), tight);
    };
    tight(true);
    solid(&a.1, "goes in");
    until("the server has that", || a.1.unanswered() == 0);
    let mine = solid(&a.1, "turned away");
    until("A says why, and that nothing is taken", || {
        let heard = heard.lock();
        heard.contains(&Event::TooLarge(true)) && heard.contains(&Event::Writable(false))
    });
    until("A is away", || a.0.away());
    assert!(a.0.too_large() && !a.0.writable());
    assert_eq!(a.1.unanswered(), 1, "the edit is kept, not taken back");
    assert!(a.1.snapshot().item(mine).is_some());
    let theirs = solid(&b.1, "B's, turned away");
    until("B is told too", || b.0.too_large() && b.0.away());
    let file = Document::clone(&b.1.snapshot());
    drop(b);
    a.0.reinvite(a.0.invite());
    thread::sleep(Duration::from_millis(500));
    let back = |event: &Event| matches!(event, Event::Back { .. });
    assert!(a.0.away() && !heard.lock().iter().any(back));

    tight(false);
    let (document, resuming) = reopened(&file);
    let b = started(document, resuming, quiet());
    until("B's edit is in", || !b.0.away() && b.1.unanswered() == 0);
    a.0.reinvite(a.0.invite());
    until("A says it fits again", || {
        heard.lock().contains(&Event::TooLarge(false))
    });
    settled(&[&a, &b]);
    for machine in [&a, &b] {
        let document = machine.1.snapshot();
        assert!(document.item(mine).is_some() && document.item(theirs).is_some());
    }
    assert!(!a.0.too_large() && a.0.writable());
}

/// A batch that takes long to cross a slow line misses its place for as
/// long as anyone else is at work: by the time it is there the head has
/// moved on, and the turn the server then keeps for it is over before
/// all of it has gone up again. A machine told so sends half as much the
/// next time, so what it made goes in a piece at a time while the other
/// never stops, and none of it waits for them to.
#[test]
fn a_big_batch_from_a_slow_line_goes_in_while_another_keeps_editing() {
    let (a, items) = host(2, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    // All B is about to make takes longer to arrive than a turn lasts.
    // Half of it does not. The names are noise, which deflating makes
    // no shorter.
    let slow = Duration::from_millis(8);
    stand()
        .tricks
        .lock()
        .slow
        .insert(b.0.inner.seat.token, slow);
    let stop = Arc::new(AtomicBool::new(false));
    let (store, stopping, x) = (a.1.clone(), stop.clone(), items[0]);
    let storm = thread::spawn(move || {
        for n in 0u64.. {
            if stopping.load(Ordering::Relaxed) {
                break;
            }
            if store.unanswered() < 16 {
                rename(&store, x, &format!("storm {n}"));
            } else {
                thread::yield_now();
            }
        }
    });
    let noise = || hex::encode(random::<256>().unwrap());
    let made: Vec<Uuid> = (0..700).map(|_| solid(&b.1, &noise())).collect();
    until("all of it goes in while A is still at work", || {
        b.1.unanswered() == 0
    });
    stop.store(true, Ordering::Relaxed);
    storm.join().unwrap();
    settled(&[&a, &b]);
    let document = a.1.snapshot();
    assert!(made.iter().all(|id| document.item(*id).is_some()));
}

#[test]
fn a_note_taken_down_stays_down() {
    let (a, _) = host(1, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    let c = joined(&a.0.invite(), "C", quiet());
    settled(&[&a, &b, &c]);
    let words = |machine: &Machine| -> Vec<String> {
        let notes = machine.0.notes().into_iter();
        notes.map(|note| note.text).collect()
    };
    let id = |machine: &Machine, text: &str| {
        let mut notes = machine.0.notes().into_iter();
        notes.find(|note| note.text == text).map(|note| note.id)
    };
    assert!(a.0.write_note("the host's", None, None, None));
    assert!(b.0.write_note("B's own", None, None, None));
    assert!(b.0.write_note("B's, for the host", None, None, None));
    until("everyone has the three", || {
        [&a, &b, &c].iter().all(|machine| words(machine).len() == 3)
    });
    settled(&[&a, &b, &c]);
    let own = id(&b, "B's own").unwrap();
    assert!(!c.0.take_note_down(own), "it is not C's");
    assert!(!b.0.take_note_down(id(&b, "the host's").unwrap()));
    assert!(b.0.take_note_down(own));
    assert!(!b.0.take_note_down(own), "it is down already");
    assert!(a.0.take_note_down(id(&a, "B's, for the host").unwrap()));
    until("everyone has the one left", || {
        [&a, &b, &c]
            .iter()
            .all(|machine| words(machine) == ["the host's"])
    });
    settled(&[&a, &b, &c]);

    let token = b.0.inner.seat.token;
    stand().tricks.lock().deaf.insert(token);
    assert!(b.0.write_note("in doubt", None, None, None));
    until("the others have it", || {
        [&a, &c].iter().all(|machine| words(machine).len() == 2)
    });
    stand().shut(token, true);
    until("B misses the server", || b.0.away());
    stand().tricks.lock().deaf.remove(&token);
    assert!(a.0.take_note_down(id(&a, "in doubt").unwrap()));
    until("C loses it", || words(&c) == ["the host's"]);
    assert_eq!(words(&b).len(), 2, "B has not heard yet");
    stand().shut(token, false);
    b.0.reinvite(b.0.invite());
    until("B is back without it", || {
        !b.0.away() && words(&b) == ["the host's"]
    });
    settled(&[&a, &b, &c]);
    for machine in [&a, &b, &c] {
        assert_eq!(words(machine), ["the host's"]);
    }
    let waits = b.0.inner.activity.lock().waiting.clone();
    assert!(waits.is_empty(), "still to send: {waits:?}");

    let (project, head) = (a.0.access().0, a.0.inner.line.lock().head);
    a.0.inner.compact(head);
    until("the snapshot is stored", || {
        let projects = stand().projects.lock();
        let stored = projects[&project].snapshot.as_ref();
        stored.is_some_and(|(seq, _)| *seq == head) && projects[&project].entries.is_empty()
    });
    let d = joined(&a.0.invite(), "D", quiet());
    assert_eq!(words(&d), ["the host's"]);

    stand().looked(&project, &a.0.look_body(true).unwrap());
    let e = joined_as(seat(&a.0.look_invite(), "E", VERSION, false), quiet());
    assert!(!e.0.take_note_down(id(&e, "the host's").unwrap()));
    assert_eq!(words(&e), ["the host's"]);
}

#[test]
fn a_machine_that_comes_back_fetches_only_what_it_has_not_got() {
    let (a, items) = host(2, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    let token = b.0.inner.seat.token;
    let fetched = || {
        let tricks = stand().tricks.lock();
        tricks.fetched.get(&token).copied().unwrap_or(0)
    };
    assert_eq!(fetched(), 1, "once, to join");
    let away = |mine: &str, theirs: &str| {
        stand().shut(token, true);
        until("B misses the server", || b.0.away());
        rename(&b.1, items[0], mine);
        rename(&a.1, items[1], theirs);
        until("the server has A's", || a.1.unanswered() == 0);
    };
    let back = |mine: &str, theirs: &str| {
        stand().shut(token, false);
        b.0.reinvite(b.0.invite());
        until("B is back", || !b.0.away());
        settled(&[&a, &b]);
        for store in [&a.1, &b.1] {
            assert_eq!(name_of(store, items[0]).as_deref(), Some(mine));
            assert_eq!(name_of(store, items[1]).as_deref(), Some(theirs));
        }
    };

    away("B's, away", "A's, meanwhile");
    back("B's, away", "A's, meanwhile");
    assert_eq!(fetched(), 1, "only what came after what it had");

    away("B's, away again", "A's, under a new snapshot");
    let (id, head) = (a.0.access().0, a.0.inner.line.lock().head);
    a.0.inner.compact(head);
    until("the snapshot is stored", || {
        let projects = stand().projects.lock();
        let stored = projects[&id].snapshot.as_ref();
        stored.is_some_and(|(seq, _)| *seq == head)
    });
    back("B's, away again", "A's, under a new snapshot");
    assert_eq!(fetched(), 2, "the snapshot had passed it");
}

#[test]
fn a_far_machine_gets_its_turn_while_a_near_one_never_stops() {
    let (a, items) = host(2, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    // Each of B's batches is a fifth of a second in coming: four times
    // what A leaves between two of its own.
    let far = Duration::from_millis(200);
    stand().tricks.lock().far.insert(b.0.inner.seat.token, far);
    let stop = Arc::new(AtomicBool::new(false));
    let (store, stopping, x) = (a.1.clone(), stop.clone(), items[0]);
    let storm = thread::spawn(move || {
        for n in 0u64.. {
            if stopping.load(Ordering::Relaxed) {
                break;
            }
            if store.unanswered() < 16 {
                rename(&store, x, &format!("storm {n}"));
            } else {
                thread::yield_now();
            }
        }
    });
    for n in 0..8 {
        let began = Instant::now();
        rename(&b.1, items[1], &format!("b {n}"));
        until("B's edit goes in", || b.1.unanswered() == 0);
        let took = began.elapsed();
        assert!(took < Duration::from_secs(2), "edit {n} waited {took:?}");
    }
    stop.store(true, Ordering::Relaxed);
    storm.join().unwrap();
    settled(&[&a, &b]);
}

#[test]
fn a_machine_away_when_its_way_in_was_shut_is_told_why() {
    let away = |events: Events| {
        let (a, items) = host(1, quiet());
        let b = joined(&a.0.invite(), "B", events);
        settled(&[&a, &b]);
        stand().shut(b.0.inner.seat.token, true);
        until("B is away", || b.0.away());
        (a, b, items[0])
    };
    let endings = [
        ("closed", Ending::Closed),
        ("removed", Ending::Removed),
        ("look_off", Ending::Removed),
    ];
    for (why, ending) in endings {
        let (events, heard) = hearing();
        let (_a, b, _) = away(events);
        stand().tricks.lock().gone.insert(b.0.access().1, why);
        stand().shut(b.0.inner.seat.token, false);
        let ended = Event::Ended(ending);
        until(why, || heard.lock().contains(&ended));
    }

    let (events, heard) = hearing();
    let (a, b, x) = away(events);
    rename(&b.1, x, "made while away");
    let (old, id) = (b.0.access().1, a.0.access().0);
    let (new, body) = a.0.move_to(None).unwrap();
    stand().moved(&id, &body);
    a.0.moved(new.clone());
    stand().tricks.lock().gone.insert(old, "moved");
    stand().shut(b.0.inner.seat.token, false);
    let told = || {
        let heard = heard.lock();
        heard.iter().filter(|e| **e == Event::Replaced).count()
    };
    until("B is told its invite was replaced", || told() == 1);
    assert!(b.0.away());
    b.0.reinvite(new);
    settled(&[&a, &b]);
    assert_eq!(name_of(&a.1, x).as_deref(), Some("made while away"));
    assert_eq!(told(), 1);
}

#[test]
fn an_edit_too_large_to_share_is_said_to_be_dropped() {
    let (events, heard) = hearing();
    let (a, items) = host(1, events);
    settled(&[&a]);
    rename(&a.1, items[0], &"a".repeat(BATCH_PLAIN));
    until("the person is told", || {
        let one = |event: &Event| matches!(event, Event::Dropped(what) if what.len() == 1);
        heard.lock().iter().any(one)
    });
    assert_eq!(name_of(&a.1, items[0]).unwrap(), "solid 0");
    assert_eq!(kept::before_returns(a.1.snapshot().id).len(), 1);
}

/// A batch too big for the socket is stored whole by a call of its own,
/// and a line that drops under it has all of it to send again. A machine
/// that loses one that way sends half as much the next time, and comes
/// back knowing it. So what it made goes in a piece at a time, down a
/// line that never carries the whole.
#[test]
fn a_big_batch_lost_with_the_line_goes_in_smaller() {
    let (a, _) = host(1, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    let token = b.0.inner.seat.token;
    // Away, B makes more than one socket message carries. Its names are
    // noise, which deflating makes no shorter. Back, all of it is one
    // batch, and nothing over 400 KiB crosses B's line in one piece.
    stand().shut(token, true);
    until("B is away", || b.0.away());
    let noise = || hex::encode(random::<1100>().unwrap());
    let made: Vec<Uuid> = (0..550).map(|_| solid(&b.1, &noise())).collect();
    stand().tricks.lock().cut.insert(token, 400 << 10);
    stand().shut(token, false);
    until("all of it goes in", || !b.0.away() && b.1.unanswered() == 0);
    settled(&[&a, &b]);
    let document = a.1.snapshot();
    assert!(made.iter().all(|id| document.item(*id).is_some()));
}

/// A snapshot that a newer one replaces while it is being fetched starts
/// clean: what came of the first is thrown away, and the machine joins
/// by the newer. Kept, the two would be one snapshot that does not open.
/// A part with nothing in it, which is the door saying it is still
/// asking, changes nothing.
#[test]
fn a_snapshot_replaced_while_it_was_fetched_starts_clean() {
    let (a, items) = host(1, quiet());
    let seat = seat(&a.0.invite(), "B", VERSION, false);
    stand().tricks.lock().again.insert(seat.token);
    let b = joined_as(seat, quiet());
    settled(&[&a, &b]);
    assert!(b.1.snapshot().item(items[0]).is_some());
}

#[test]
fn a_snapshot_fetched_is_kept_when_the_line_goes_before_it_is_live() {
    let (a, items) = host(1, quiet());
    let seat = seat(&a.0.invite(), "B", VERSION, false);
    let token = seat.token;
    stand().tricks.lock().lost.insert(token);
    let b = joined_as(seat, quiet());
    settled(&[&a, &b]);
    assert!(b.1.snapshot().item(items[0]).is_some());
    assert_eq!(stand().tricks.lock().fetched[&token], 1);
}

/// A machine is removed while it cannot hear, and its copy is closed
/// before it can. Opened again the copy goes by a new token, and the
/// server knows the machine it removed by the old one. It is still told
/// that it was removed, and not only that its invite was replaced. So
/// is a copy closed a second time before it found the server.
#[test]
fn a_copy_removed_while_closed_is_told_so_when_it_is_opened_again() {
    let (a, _) = host(1, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    let (file, was, access) = (
        Document::clone(&b.1.snapshot()),
        b.0.inner.seat.token,
        b.0.access().1,
    );
    drop(b);
    {
        let mut tricks = stand().tricks.lock();
        tricks.gone.insert(access, "moved");
        tricks.removed.insert(was);
    }
    let (document, resuming) = reopened(&file);
    let again = resuming.seat.token;
    assert_ne!(again, was, "it goes by a new token");
    stand().shut(again, true);
    let b = started(document, resuming, quiet());
    until("B is looking for the server", || b.0.away());
    drop(b);

    let (events, heard) = hearing();
    let (document, resuming) = reopened(&file);
    let _b = started(document, resuming, events);
    until("B is told it was removed", || {
        heard.lock().contains(&Event::Ended(Ending::Removed))
    });
    assert!(!heard.lock().contains(&Event::Replaced));
}
