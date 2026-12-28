use super::*;

#[test]
#[cfg_attr(windows, ignore = "stalls after the move on Windows runners")]
fn machines_editing_at_once_end_on_one_document() {
    const EDITS: usize = 300;
    let (events, heard) = hearing();
    let (a, items) = host(1, events);
    let shared = items[0];
    let invite: Invite = a.0.invite().to_string().parse().unwrap();
    assert!(invite.is_online());
    let b = joined(&invite, "B", quiet());
    let busy = |machine: &Machine, who: &'static str| {
        let store = machine.1.clone();
        thread::spawn(move || {
            let mine = solid(&store, who);
            let mut made = vec![mine];
            for n in 1..EDITS {
                match n % 3 {
                    0 => rename(&store, shared, &format!("{who} {n}")),
                    1 => rename(&store, mine, &format!("{who}'s own {n}")),
                    _ => made.push(solid(&store, &format!("{who} {n}"))),
                }
                // Let the others in every so often, so that the edits
                // cross and do not just follow each other.
                if n % 50 == 0 {
                    until("some of it is answered", || store.unanswered() < 25);
                }
            }
            made
        })
    };
    let mut made = Vec::new();
    for work in [busy(&a, "a"), busy(&b, "b")] {
        made.extend(work.join().unwrap());
    }
    assert_eq!(settled(&[&a, &b]).len(), 2 * EDITS);

    let (events, removed) = hearing();
    let c = joined(&invite, "C", events);
    for work in [busy(&a, "a"), busy(&b, "b"), busy(&c, "c")] {
        made.extend(work.join().unwrap());
    }
    assert_eq!(settled(&[&a, &b, &c]).len(), 5 * EDITS, "each edit once");
    let document = a.1.snapshot();
    assert_eq!(document.items.len(), 1 + made.len());
    assert!(made.iter().all(|id| document.item(*id).is_some()));

    until("A sees who is here by name", || {
        let mut names: Vec<String> = a.0.people().into_iter().map(|p| p.name).collect();
        names.sort();
        names == ["A", "B", "C"]
    });
    until("everyone sees who the host is, and no other", || {
        let hosts = |machine: &&Machine| {
            let people = machine.0.people().into_iter();
            let hosts: Vec<String> = people.filter(|p| p.host).map(|p| p.name).collect();
            hosts == ["A"]
        };
        [&a, &b, &c].iter().all(hosts)
    });
    let comp = Some(Uuid::now_v7());
    c.0.set_presence(Presence {
        comp,
        ..Presence::default()
    });
    until("A sees where C is", || {
        a.0.people().iter().any(|p| p.presence.comp == comp)
    });
    // What C is changing is held for it for as long as it says so, which
    // it does again by itself, and is let go of once it says no more, as
    // a machine that has vanished does not.
    let held = vec!["opacity".to_owned()];
    c.0.set_presence(Presence {
        comp,
        changing: held.clone(),
        ..Presence::default()
    });
    let holds = |held: &[String]| {
        let people = a.0.people();
        let c = people.iter().find(|p| p.name == "C");
        c.is_some_and(|p| p.presence.changing == held)
    };
    let last = || a.0.inner.changing.lock().first().map(|(_, at)| *at);
    until("A sees what C is changing", || holds(&held));
    let first = last();
    until("C says so again", || last() > first);
    assert!(holds(&held));
    *c.0.inner.said.lock() = None;
    until("A lets go of it", || holds(&[]));
    let body = serde_json::json!({ "said": "to A alone" });
    let note = Event::Note {
        from: b.0.me(),
        body: body.clone(),
    };
    b.0.note(a.0.me(), body);
    until("A hears B's note", || heard.lock().contains(&note));

    let (old, id) = (a.0.invite(), a.0.access().0);
    let (new, body) = a.0.move_to(Some(c.0.me())).unwrap();
    stand().moved(&id, &body);
    a.0.moved(new.clone());
    until("C hears it was taken out", || {
        removed.lock().contains(&Event::Ended(Ending::Removed))
    });
    until("B was sent the new invite", || b.0.invite().key == new.key);
    rename(&a.1, shared, "after the move, by a");
    rename(&b.1, made[0], "after the move, by b");
    settled(&[&a, &b]);
    assert!(join(old, "C", None).is_err());
}

#[test]
fn a_machine_that_was_away_merges_on_the_way_back() {
    let (a, items) = host(3, quiet());
    let (x, y, z) = (items[0], items[1], items[2]);
    let (events, heard) = hearing();
    let b = joined(&a.0.invite(), "B", events);
    let gone = comp(&a.1, "Titles");
    settled(&[&a, &b]);

    let token = b.0.inner.seat.token;
    stand().shut(token, true);
    until("B misses the server", || {
        heard.lock().contains(&Event::Away)
    });
    mix(&b.1, gone, true);
    a.1.commit(Op::RemoveItem { id: gone }).unwrap();
    rename(&b.1, x, "b's x");
    rename(&b.1, y, "b's y");
    rename(&b.1, z, "b's z");
    let apart = solid(&b.1, "made away");
    rename(&a.1, x, "a's x");
    rename(&a.1, y, "a's y");
    let meanwhile = solid(&a.1, "made meanwhile");
    until("the server has what A did", || a.1.unanswered() == 0);

    stand().shut(token, false);
    b.0.reinvite(b.0.invite());
    let back = Event::Back {
        held: 2,
        refused: 1,
        dropped: vec![crate::Dropped {
            step: "Sound mix".into(),
            item: Some("Titles".into()),
            layer: None,
        }],
    };
    let Event::Back { dropped, .. } = &back else {
        unreachable!()
    };
    until("B is back with two edits held and one dropped", || {
        heard.lock().contains(&back)
    });
    let copy = b.1.snapshot().id;
    let before = crate::kept::before_returns(copy);
    assert_eq!(before.len(), 1, "B has a way back");
    assert!(before[0].refused == 1 && before[0].dropped == *dropped);
    assert!(before[0].at > 0);
    let (mine, _) = lumit_project::open(&before[0].path).unwrap();
    assert_ne!(mine.id, copy, "nobody's copy of the shared project");
    let named = |id| mine.item(id).map(|item| item.name().to_owned());
    assert_eq!(named(x).as_deref(), Some("b's x"));
    assert_eq!(named(y).as_deref(), Some("b's y"));
    assert!(mine.item(apart).is_some() && mine.item(meanwhile).is_none());
    assert!(mine.comp(gone).is_some_and(|comp| comp.sound_mix));
    settled(&[&a, &b]);
    for store in [&a.1, &b.1] {
        assert_eq!(name_of(store, x).as_deref(), Some("a's x"));
        assert_eq!(name_of(store, y).as_deref(), Some("a's y"));
        assert_eq!(name_of(store, z).as_deref(), Some("b's z"));
        let document = store.snapshot();
        assert!(document.item(apart).is_some() && document.item(meanwhile).is_some());
    }

    assert_eq!(b.0.conflicts().len(), 2);
    assert_eq!(b.0.resolve(0, true), 0);
    assert_eq!(b.0.resolve(0, false), 0);
    assert!(b.0.conflicts().is_empty());
    settled(&[&a, &b]);
    for store in [&a.1, &b.1] {
        assert_eq!(name_of(store, x).as_deref(), Some("b's x"), "mine kept");
        assert_eq!(name_of(store, y).as_deref(), Some("a's y"), "theirs kept");
    }

    let id = a.0.access().0;
    let freeze = |frozen: bool| {
        stand().projects.lock().get_mut(&id).unwrap().frozen = frozen;
    };
    heard.lock().clear();
    freeze(true);
    rename(&b.1, z, "made while nothing was taken");
    until("B is told its edit was not taken", || {
        heard.lock().contains(&Event::Writable(false)) && b.0.away()
    });
    until("its edits are kept as edits made away are", || {
        b.1.saving_apart().is_some()
    });
    freeze(false);
    b.0.reinvite(b.0.invite());
    until("B is told edits are taken again", || {
        heard.lock().contains(&Event::Writable(true))
    });
    settled(&[&a, &b]);
    assert_eq!(
        name_of(&a.1, z).as_deref(),
        Some("made while nothing was taken")
    );
    assert!(crate::kept::before_returns(copy) == before);
    assert!(lumit_project::open(&before[0].path).unwrap().0 == mine);

    let again = comp(&a.1, "Credits");
    settled(&[&a, &b]);
    heard.lock().clear();
    stand().shut(token, true);
    until("B misses the server again", || {
        heard.lock().contains(&Event::Away)
    });
    mix(&b.1, again, true);
    a.1.commit(Op::RemoveItem { id: again }).unwrap();
    until("the server has that", || a.1.unanswered() == 0);
    stand().shut(token, false);
    b.0.reinvite(b.0.invite());
    until("B is back with that edit dropped", || {
        let back = |event: &Event| matches!(event, Event::Back { refused: 1, .. });
        heard.lock().iter().any(back)
    });
    let both = crate::kept::before_returns(copy);
    assert_eq!(both.len(), 2);
    assert!(both[1] == before[0], "newest first");
    assert!(lumit_project::open(&both[1].path).unwrap().0 == mine);
    let named = |kept: &crate::kept::BeforeReturn| {
        let items = kept.dropped.iter();
        items
            .map(|dropped| dropped.item.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(named(&both[0]), [Some("Credits".to_owned())]);
    assert_eq!(named(&both[1]), [Some("Titles".to_owned())]);
    let (latest, _) = lumit_project::open(&both[0].path).unwrap();
    assert!(latest.comp(again).is_some_and(|comp| comp.sound_mix));
    assert!(latest.comp(gone).is_none(), "which only the first has");
    crate::kept::forget_before_return(copy);
    assert!(crate::kept::before_returns(copy).is_empty());
}

/// A copy that closes is still a member when it is opened again, in a
/// store of its own from what was kept on disk. Closed in step, it
/// takes the server's document with nothing to merge. Closed with an
/// edit the server took and never got to answer, that edit is not made
/// a second time: made again it would land on top of what someone else
/// has since done to the same thing, and come back as a conflict. The
/// edit made after it goes in. Closed with an edit that never reached
/// the server, that edit goes in, once.
#[test]
fn a_copy_closed_and_opened_again_carries_on() {
    let (a, items) = host(2, quiet());
    let (x, y) = (items[0], items[1]);
    let id = a.0.access().0;
    let b = joined(&a.0.invite(), "B", quiet());
    let before = solid(&b.1, "made before it closed");
    settled(&[&a, &b]);
    let (file, first) = (Document::clone(&b.1.snapshot()), b.0.inner.seat.token);
    drop(b);
    rename(&a.1, x, "renamed while it was closed");
    until("the server has it", || a.1.unanswered() == 0);

    let (events, heard) = hearing();
    let (document, resuming) = reopened(&file);
    assert!(resuming.left.is_none(), "it closed in step");
    assert_ne!(resuming.seat.token, first, "nothing was in doubt");
    let b = started(document, resuming, events);
    let merged = Event::Back {
        held: 0,
        refused: 0,
        dropped: Vec::new(),
    };
    until("it has the server's document", || {
        heard.lock().contains(&merged)
    });
    settled(&[&a, &b]);
    assert_eq!(
        name_of(&b.1, x).as_deref(),
        Some("renamed while it was closed")
    );
    assert!(b.1.snapshot().item(before).is_some());

    let token = b.0.inner.seat.token;
    let taken = renamed(y, "taken and never answered");
    stand().tricks.lock().deaf.insert(token);
    b.1.commit(taken.clone()).unwrap();
    let heard_of = || {
        let projects = stand().projects.lock();
        projects[&id].heard.get(&token).copied()
    };
    until("the server has taken it", || heard_of() == Some(1));
    let after = solid(&b.1, "made after it");
    let file = Document::clone(&b.1.snapshot());
    drop(b);
    stand().tricks.lock().deaf.remove(&token);
    rename(&a.1, y, "renamed after it");
    until("the server has that too", || a.1.unanswered() == 0);

    let (events, heard) = hearing();
    let (document, resuming) = reopened(&file);
    assert_eq!(resuming.seat.token, token, "the server is asked by it");
    assert!(document.item(after).is_some(), "what was kept is on it");
    let b = started(document, resuming, events);
    until("it is back with nothing held", || {
        heard.lock().contains(&merged)
    });
    let edits = settled(&[&a, &b]);
    let times = |op: &Op| edits.iter().filter(|edit| *edit == op).count();
    assert_eq!(times(&taken), 1, "not made a second time");
    assert!(a.1.snapshot().item(after).is_some());
    assert_eq!(name_of(&b.1, y).as_deref(), Some("renamed after it"));

    let lost = renamed(y, "never arrived");
    stand().tricks.lock().mute.insert(token, 0);
    b.1.commit(lost.clone()).unwrap();
    until("it was sent", || {
        stand().tricks.lock().mute.get(&token) > Some(&0)
    });
    let file = Document::clone(&b.1.snapshot());
    drop(b);
    stand().tricks.lock().mute.remove(&token);

    let (events, heard) = hearing();
    let (document, resuming) = reopened(&file);
    assert_eq!(resuming.seat.token, token);
    let b = started(document, resuming, events);
    until("it is back again", || heard.lock().contains(&merged));
    let edits = settled(&[&a, &b]);
    assert_eq!(edits.iter().filter(|edit| **edit == lost).count(), 1);
    assert_eq!(name_of(&a.1, y).as_deref(), Some("never arrived"));
}

/// Once the head has run far enough past the snapshot a machine stores
/// a new one, and the server drops what is under it. A machine that
/// joins after that, from the new snapshot and the entries since, has
/// the document of the one that was there for every edit. It also has
/// who made those edits, which only the snapshot could have told it:
/// the entries they were in are gone.
#[test]
fn a_machine_that_joins_after_a_new_snapshot_has_the_same_document() {
    let (a, items) = host(1, quiet());
    let id = a.0.access().0;
    for n in 0..=COMPACT_EDITS {
        rename(&a.1, items[0], &format!("name {n}"));
    }
    let stored = || {
        let projects = stand().projects.lock();
        let (seq, _) = projects[&id].snapshot.as_ref().unwrap();
        (
            *seq,
            projects[&id].entries.iter().map(|entry| entry.0).min(),
        )
    };
    until("a new snapshot is stored", || stored().0 > COMPACT_EDITS);
    let late = solid(&a.1, "made after the snapshot");
    settled(&[&a]);
    let (seq, oldest) = stored();
    assert!(oldest.is_some_and(|first| first > seq), "only what follows");

    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    assert!(b.1.snapshot().item(late).is_some());
    let told = b.0.activity();
    assert_eq!(changes(&b), changes(&a));
    assert_eq!(told.len(), 1, "one sitting, all of it A's");
    assert_eq!(u64::from(told[0].edits), COMPACT_EDITS + 2);
    assert!(told[0].new && told[0].who == a.0.who());
}

#[test]
fn what_was_changed_cut_short_or_moved_does_not_open() {
    let key: Key = random().unwrap();
    let sealed = seal(&key, b"note", b"said").unwrap();
    assert_eq!(open(&key, b"note", &sealed).as_deref(), Some(&b"said"[..]));
    assert!(
        open(&key, b"name", &sealed).is_none(),
        "not as anything else"
    );
    let mut flipped = sealed.clone();
    flipped[NONCE] ^= 1;
    assert!(open(&key, b"note", &flipped).is_none());

    let seat = Seat::new(Invite::online(key, None), None, "A", 1, None);
    let ops = vec![Op::Batch { ops: Vec::new() }];
    let plain = serde_json::to_vec(&serde_json::json!({ "ops": ops })).unwrap();
    let packed = miniz_oxide::deflate::compress_to_vec(&plain, 6);
    let sealed = seal(&key, &batch_data(4, 1), &packed).unwrap();
    let at = |first: u64| {
        let header = [&first.to_le_bytes()[..], &1u32.to_le_bytes(), &[0; 4]];
        [&header.concat()[..], &sealed].concat()
    };
    assert_eq!(entry(&key, &seat, &at(5), 4).unwrap().ops, ops);
    let moved = entry(&key, &seat, &at(6), 5);
    assert!(matches!(moved, Err(ShareError::Unsafe)), "one place along");

    let folder = std::env::temp_dir().join(format!("lumit-online-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let (source, sealed, out) = (folder.join("in"), folder.join("sealed"), folder.join("out"));
    let (mine, other) = (Seal { key }, Seal { key: [7; 32] });
    let go = AtomicBool::new(false);
    let big: Vec<u8> = (0..(2 * PIECE + PIECE / 2) as u32)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    for bytes in [&[][..], &big[..]] {
        fs::write(&source, bytes).unwrap();
        let mut told = (0, 0);
        let mut hear = |done, total| told = (done, total);
        mine.seal_file(&source, &sealed, &go, &mut hear).unwrap();
        assert_eq!(told, (bytes.len() as u64, bytes.len() as u64));
        mine.open_file(&sealed, &out, &go, &mut |_, _| {}).unwrap();
        assert!(fs::read(&out).unwrap() == bytes);
        fs::remove_file(&out).unwrap();
    }

    let whole = fs::read(&sealed).unwrap();
    let (head, piece) = (SEALED.len() + 8, PIECE + TAG);
    let refused = |bytes: &[u8], seal: &Seal| {
        fs::write(&sealed, bytes).unwrap();
        let opened = seal.open_file(&sealed, &out, &go, &mut |_, _| {});
        opened.is_err() && !out.exists()
    };
    assert!(refused(&whole, &other), "another project's key");
    let mut flipped = whole.clone();
    flipped[head + piece + 5] ^= 1;
    assert!(refused(&flipped, &mine), "a bit flipped");
    assert!(
        refused(&whole[..head + 2 * piece], &mine),
        "its last piece gone"
    );
    assert!(
        refused(&whole[..whole.len() - 1], &mine),
        "cut short by a byte"
    );
    assert!(refused(&whole[..head], &mine), "nothing in it at all");
    let (first, second) = (
        &whole[head..head + piece],
        &whole[head + piece..head + 2 * piece],
    );
    let swapped = [&whole[..head], second, first, &whole[head + 2 * piece..]].concat();
    assert!(refused(&swapped, &mine), "two pieces swapped");

    fs::remove_file(&sealed).unwrap();
    let stop = AtomicBool::new(true);
    assert!(mine
        .seal_file(&source, &sealed, &stop, &mut |_, _| {})
        .is_err());
    assert!(!sealed.exists(), "stopped, and nothing left");
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_machine_is_told_who_changed_what_while_it_was_not_there() {
    let (events, heard) = hearing();
    let (a, items) = host(1, events);
    let (main, titles) = (comp(&a.1, "Main"), comp(&a.1, "Titles"));
    let b = joined(&a.0.invite(), "B", quiet());
    mix(&a.1, main, true);
    mix(&a.1, main, false);
    settled(&[&a, &b]);
    mix(&b.1, main, true);
    mix(&b.1, titles, true);
    rename(&b.1, items[0], "by b");
    settled(&[&a, &b]);
    assert!(heard.lock().contains(&Event::Activity));
    assert!(a.0.activity().iter().all(|sitting| !sitting.new));

    let c = joined(&a.0.invite(), "C", quiet());
    settled(&[&a, &b, &c]);
    let told = |sitting: &Sitting| {
        let (name, comps) = (sitting.name.clone(), sitting.comps.clone());
        (name, sitting.edits, comps, sitting.new)
    };
    let told: Vec<_> = c.0.activity().iter().map(told).collect();
    let expected = [
        ("A".to_owned(), 4, vec![main], true),
        ("B".to_owned(), 3, vec![main, titles], true),
    ];
    assert_eq!(told, expected);
    assert_eq!(changes(&c), changes(&a));
    assert_eq!(changes(&b), changes(&a));

    c.0.seen();
    mix(&c.1, main, false);
    mix(&a.1, titles, false);
    settled(&[&a, &b, &c]);
    let told = c.0.activity();
    assert!(
        told.iter().all(|sitting| !sitting.new),
        "watched as it went"
    );
    assert_eq!((told[0].edits, &told[0].comps), (5, &vec![main, titles]));
    assert_eq!((told[2].who, told[2].edits), (c.0.who(), 1));

    a.0.seen();
    b.0.seen();
    let token = b.0.inner.seat.token;
    stand().shut(token, true);
    until("B misses the server", || b.0.away());
    mix(&b.1, titles, true);
    mix(&b.1, titles, false);
    mix(&a.1, main, true);
    until("the server has what A did", || a.1.unanswered() == 0);
    stand().shut(token, false);
    b.0.reinvite(b.0.invite());
    settled(&[&a, &b, &c]);
    let told = b.0.activity();
    let by = |who: Uuid| told.iter().find(|sitting| sitting.who == who).unwrap();
    assert!(by(a.0.who()).new, "what A did while B was away");
    assert!(!by(c.0.who()).new, "C did nothing meanwhile");
    assert!(
        !by(b.0.who()).new,
        "its own, though it went in on the way back"
    );
    assert_eq!(by(b.0.who()).edits, 5);
    assert!(a.0.activity().iter().all(|sitting| !sitting.new));
    assert_eq!(changes(&b), changes(&a));
}

/// Someone with the key sends a batch that says of itself what it
/// likes: a name a megabyte long, a time in the year 9999, a count of
/// five for one edit, nobody for who. The edit is made, since edits are
/// what the order is for, and the list takes it for what it is: one
/// edit, by a name cut to length, no later than now. Honest edits go on
/// after it. Hundreds of sittings, each claimed to be someone new, do
/// not make the list longer than it is kept, and one edit across more
/// compositions than a sitting lists does not make it list more.
#[test]
fn a_batch_that_lies_about_itself_does_not_spoil_the_list() {
    let (a, items) = host(1, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    let (id, key) = (a.0.access().0, *a.0.inner.seal.get().unwrap());
    let forge = |batch: Value, count: u32| {
        let plain = serde_json::to_vec(&batch).unwrap();
        let packed = miniz_oxide::deflate::compress_to_vec(&plain, 6);
        let sealed = |base| seal(&key, &batch_data(base, count), &packed).unwrap();
        stand().forge(&id, count, sealed);
    };
    forge(
        serde_json::json!({
            "who": "nobody",
            "name": "x".repeat(1 << 20),
            "at": 253_402_300_799u64,
            "ops": [renamed(items[0], "forged")],
        }),
        5,
    );
    rename(&a.1, items[0], "honest, after it");
    settled(&[&a, &b]);
    for machine in [&a, &b] {
        let told = machine.0.activity();
        let forged = told.iter().find(|sitting| sitting.who.is_nil()).unwrap();
        assert_eq!(forged.name, "x".repeat(64));
        assert_eq!(forged.edits, 1);
        assert!(forged.began <= forged.ended && forged.ended <= activity::now());
    }

    // One person by their own account: twice more than ten minutes
    // after the time before, which is a new sitting each, and then ten
    // minutes to the second, which is not.
    let who = Uuid::now_v7();
    let one = |who: Uuid, at: u64| {
        let ops = [renamed(items[0], &format!("forged at {at}"))];
        serde_json::json!({ "who": who, "name": "n", "at": at, "ops": ops })
    };
    for at in [0, 601, 1202, 1802] {
        forge(one(who, at), 1);
    }
    settled(&[&a, &b]);
    let told = b.0.activity();
    let theirs = told.iter().filter(|sitting| sitting.who == who);
    let theirs: Vec<u32> = theirs.map(|sitting| sitting.edits).collect();
    assert_eq!(theirs, [1, 1, 2]);

    for _ in 0..250 {
        forge(one(Uuid::now_v7(), 0), 1);
    }
    settled(&[&a, &b]);
    let told = a.0.activity();
    assert_eq!(told.len(), 200);
    assert_eq!(changes(&b), changes(&a));

    let comps: Vec<Uuid> = (0..40).map(|n| comp(&a.1, &format!("{n}"))).collect();
    let ops = comps.iter().map(|comp| Op::SetSoundMix {
        comp: *comp,
        on: true,
    });
    let ops = ops.collect();
    a.1.commit(Op::Batch { ops }).unwrap();
    settled(&[&a, &b]);
    let told = b.0.activity();
    let last = told.last().unwrap();
    assert_eq!((last.who, last.edits), (a.0.who(), 41));
    assert_eq!(last.comps, comps[..32]);
    assert_eq!(told.len(), 200);

    let c = joined(&a.0.invite(), "C", quiet());
    settled(&[&a, &b, &c]);
    assert_eq!(changes(&c), changes(&a));
}

/// One machine has an edit to send at every chance, so every append of
/// another's races one of its. The other still gets each of its edits
/// in within a few rounds, because whoever just had an append go in
/// rests a beat and whoever was told theirs was stale does not.
#[test]
fn a_machine_that_never_stops_editing_does_not_shut_another_out() {
    /// The most times in a row the other machine may be told its append
    /// was stale. Measured at 1 in every one of thirty runs. With no
    /// rest it was between 5 and 28, and grew for as long as the first
    /// machine went on.
    const ROUNDS: u32 = 4;
    let (a, items) = host(2, quiet());
    let b = joined(&a.0.invite(), "B", quiet());
    settled(&[&a, &b]);
    let stop = Arc::new(AtomicBool::new(false));
    let (store, stopping, x) = (a.1.clone(), stop.clone(), items[0]);
    let storm = thread::spawn(move || {
        for n in 0u64.. {
            if stopping.load(Ordering::Relaxed) {
                break;
            }
            // Always something waiting to be sent, without making edits
            // faster than anyone could apply them.
            if store.unanswered() < 16 {
                rename(&store, x, &format!("storm {n}"));
            } else {
                thread::yield_now();
            }
        }
    });
    for n in 0..20 {
        rename(&b.1, items[1], &format!("b {n}"));
        until("B's edit goes in", || b.1.unanswered() == 0);
    }
    stop.store(true, Ordering::Relaxed);
    storm.join().unwrap();
    settled(&[&a, &b]);
    let token = b.0.inner.seat.token;
    let worst = stand()
        .tricks
        .lock()
        .stale
        .get(&token)
        .map_or(0, |run| run.1);
    assert!(
        worst <= ROUNDS,
        "told {worst} times in a row that it was stale"
    );
}
