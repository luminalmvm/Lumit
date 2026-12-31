use super::*;

/// 0.10.0 comes after 0.9.0, which as text it does not. Got wrong, the
/// day Lumit reaches 0.10.0 everyone on it is told to update to 0.9.0.
#[test]
fn versions_are_held_against_each_other_as_numbers() {
    let stands = |mine, theirs: &str, host| {
        let meta = Meta {
            protocol: PROTOCOL,
            version: theirs.into(),
            schema: SCHEMA_VERSION.into(),
            wrap: String::new(),
            host,
            writable: None,
            looks: false,
            head: None,
            snapshot: None,
        };
        stands(mine, &meta).unwrap()
    };
    let version = || "0.9.0".to_owned();
    let movable = Versions::Movable { version: version() };
    let first = Versions::HostFirst { version: version() };
    assert_eq!(stands("0.10.0", "0.9.0", true), Some(movable));
    assert_eq!(stands("0.10.0", "0.9.0", false), Some(first));
    let version = "0.10.0".to_owned();
    let update = Some(Versions::Update { version });
    assert_eq!(stands("0.9.0", "0.10.0", true), update);
    assert_eq!(stands("0.9.0", "0.9.0", true), None);
}

#[test]
fn a_newer_host_moves_an_older_project_forward() {
    let (a, item) = old_host();
    let (invite, id) = (a.0.invite(), a.0.access().0);
    let (events, heard_b) = hearing();
    let b = joined_as(seat(&invite, "B", OLD, false), events);
    let c = joined_as(seat(&invite, "C", OLD, false), quiet());
    rename(&c.1, item, "renamed on the older Lumit");
    settled(&[&a, &b, &c]);
    let file_a = Document::clone(&a.1.snapshot());
    let file_c = Document::clone(&c.1.snapshot());
    drop((a, c));

    let (events, heard_c) = hearing();
    let (document, resuming) = reopened(&file_c);
    stand().tricks.lock().guests.insert(resuming.seat.token);
    let c = started(document, resuming, events);
    let first = Versions::HostFirst {
        version: OLD.into(),
    };
    until("C is told the host has to open it first", || {
        told(&heard_c, &first)
    });
    assert!(c.0.away() && !c.0.host());
    assert_eq!(c.0.versions().as_ref(), Some(&first));
    let moved = c.0.forward()();
    assert!(matches!(moved, Err(ShareError::Versions(apart)) if apart == first));
    assert_eq!(kept_by(&id), OLD);

    let token = b.0.inner.seat.token;
    stand().tricks.lock().mute.insert(token, 0);
    let late = solid(&b.1, "made on the older Lumit");
    until("it was sent", || {
        stand().tricks.lock().mute.get(&token) > Some(&0)
    });

    let (events, heard_a) = hearing();
    let (document, resuming) = reopened(&file_a);
    let a = started(document, resuming, events);
    let movable = Versions::Movable {
        version: OLD.into(),
    };
    until("A is told it can move the project forward", || {
        told(&heard_a, &movable)
    });
    assert!(a.0.host());
    assert_eq!(a.0.versions(), Some(movable));
    a.0.forward()().unwrap();
    assert_eq!(kept_by(&id), VERSION);
    until("A is back", || !a.0.away());
    assert_eq!(a.0.versions(), None);
    // C asks every so often, and less often as time goes on. That is
    // not waited out here.
    c.0.inner.hurry.store(true, Ordering::Relaxed);
    until("C joined by itself", || !c.0.away());
    let after = settled(&[&a, &c]);
    assert!(after.is_empty(), "what was stored is the head");
    assert_eq!(
        name_of(&a.1, item).as_deref(),
        Some("renamed on the older Lumit")
    );

    let update = Versions::Update {
        version: VERSION.into(),
    };
    until("B is told to update", || told(&heard_b, &update));
    assert!(b.0.away());
    let file_b = Document::clone(&b.1.snapshot());
    drop(b);
    stand().tricks.lock().mute.remove(&token);
    let (document, resuming) = reopened(&file_b);
    assert!(document.item(late).is_some(), "what was kept is on it");
    let b = started(document, resuming, quiet());
    settled(&[&a, &b, &c]);
    assert!(a.1.snapshot().item(late).is_some());
}

#[test]
fn a_newer_guest_alone_cannot_move_a_project_forward() {
    let (a, item) = old_host();
    let (invite, id) = (a.0.invite(), a.0.access().0);
    let guest = || seat(&invite, "B", VERSION, false);
    let first = Versions::HostFirst {
        version: OLD.into(),
    };
    let refused = |answer: Result<(), ShareError>| {
        assert!(matches!(answer, Err(ShareError::Versions(apart)) if apart == first));
    };
    refused(join_as(guest()).map(drop));
    let stop = AtomicBool::new(false);
    refused(carry_forward(&guest(), &stop));

    let key = a.0.inner.seal.get().unwrap();
    let sealed = sealed_snapshot(key, &guest(), &a.1.snapshot(), (&[], &[]), 0).unwrap();
    let door = &mut dial(&guest()).unwrap();
    let put = put_snapshot(door, 0, &sealed, Some(VERSION), &stop);
    assert!(matches!(put, Err(ShareError::Server(code)) if code == "forbidden"));

    assert_eq!(kept_by(&id), OLD);
    rename(&a.1, item, "still the older Lumit's");
    settled(&[&a]);
}

#[test]
fn a_project_this_lumit_cannot_read_is_not_moved() {
    let (a, _) = old_host();
    let (invite, id) = (a.0.invite(), a.0.access().0);
    let key = *a.0.inner.seal.get().unwrap();
    drop(a);
    let ops = [renamed(Uuid::now_v7(), "nothing by that id")];
    let batch = serde_json::json!({ "who": Uuid::nil(), "name": "A", "at": 0, "ops": ops });
    let plain = serde_json::to_vec(&batch).unwrap();
    let packed = miniz_oxide::deflate::compress_to_vec(&plain, 6);
    stand().forge(&id, 1, |base| {
        seal(&key, &batch_data(base, 1), &packed).unwrap()
    });
    let stored = || {
        let projects = stand().projects.lock();
        let stored = &projects[&id];
        let (snapshot, entries) = (stored.snapshot.clone(), stored.entries.clone());
        (stored.made.clone(), snapshot, entries, stored.head)
    };
    let before = stored();
    let host = seat(&invite, "A", VERSION, true);
    let moved = carry_forward(&host, &AtomicBool::new(false));
    assert!(matches!(moved, Err(ShareError::Unsafe)));
    assert_eq!(stored(), before);
}

/// A project stored at an older schema is brought up to this Lumit's on
/// the way forward, by the migrations a file of that schema is opened
/// through. Here a camera's position was the point it looked at, and
/// comes out as the eye, its zoom behind that point.
#[test]
fn a_snapshot_at_an_older_schema_is_migrated_as_a_file_is() {
    use lumit_core::anim::Property;
    use lumit_core::model::{LayerKind, TransformGroup};
    stand();
    let transform = TransformGroup {
        position_x: Property::fixed(960.0),
        position_y: Property::fixed(540.0),
        position_z: Property::fixed(0.0),
        ..TransformGroup::default()
    };
    let zoom = Property::fixed(1000.0);
    let kind = serde_json::json!({ "Camera": { "zoom": zoom } });
    let kind: LayerKind = serde_json::from_value(kind).unwrap();
    let length = lumit_core::time::Rational::new(30, 1).unwrap();
    let camera = lumit_core::edits::base_layer("Camera".into(), kind, length, transform);
    let store = Arc::new(DocumentStore::new(Document::new()));
    let comp = comp(&store, "Main");
    let layer = Box::new(camera);
    let index = 0;
    store.commit(Op::AddLayer { comp, index, layer }).unwrap();
    let invite = Invite::online(random().unwrap(), None);
    let a = share_as(store, seat(&invite, "A", OLD, true), quiet()).unwrap();
    let id = a.access().0;
    drop(a);
    stand().projects.lock().get_mut(&id).unwrap().made["schema"] = "0.2.0".into();

    let host = || seat(&invite, "A", VERSION, true);
    carry_forward(&host(), &AtomicBool::new(false)).unwrap();
    let made = stand().projects.lock()[&id].made.clone();
    assert_eq!(made["version"], VERSION);
    assert_eq!(made["schema"], SCHEMA_VERSION);
    let (document, _) = join_as(host()).unwrap();
    let ProjectItem::Composition(comp) = &document.items[0] else {
        panic!("a composition");
    };
    let camera = &comp.layers[0];
    let LayerKind::Camera { options, .. } = &camera.kind else {
        panic!("a camera");
    };
    assert!((camera.transform.position_z.value_at(0.0) + 1000.0).abs() < 1e-9);
    assert_eq!(options.point_of_interest[0].value_at(0.0), 960.0);
    assert_eq!(options.point_of_interest[2].value_at(0.0), 0.0);
}

#[test]
#[cfg_attr(windows, ignore = "stalls after the move on Windows runners")]
fn the_invite_that_can_only_look_changes_nothing() {
    let (events, told) = hearing();
    let (a, items) = host(1, events);
    let x = items[0];
    let look = a.0.look_invite();
    assert!(look.look && look.to_string().parse::<Invite>().unwrap() == look);
    let (edits, looks) = (a.0.inner.seat.keys(), keys(&look.key, &look.link, true));
    assert!(edits.id == looks.id && edits.name == looks.name);
    assert!(edits.look_wrap == looks.wrap && edits.wrap != looks.wrap);
    assert!(edits.look == looks.access && edits.access != looks.access);
    assert!(looks.told.is_none());

    assert!(!a.0.looks() && join(look.clone(), "C", None).is_err());
    let turn = |on: bool| {
        let body = a.0.look_body(on).unwrap();
        stand().looked(&a.0.access().0, &body);
        until("the host is told", || {
            let said = |event: &Event| match event {
                Event::LookInvite(on) => Some(*on),
                _ => None,
            };
            a.0.looks() == on && told.lock().iter().rev().find_map(said) == Some(on)
        });
    };
    turn(true);

    let b = joined(&a.0.invite(), "B", quiet());
    let (events, heard) = hearing();
    let c = joined_as(seat(&look, "C", VERSION, false), events);
    assert!(c.0.look() && !b.0.look() && b.0.looks() && c.0.looks());
    assert!(
        c.0.look_invite() == look,
        "what it hands on is what it holds"
    );
    assert!(matches!(c.0.look_body(false), Err(ShareError::Unreachable)));
    settled(&[&a, &b, &c]);
    until("everyone sees who can only look", || {
        let looking = |machine: &&Machine| {
            let people = machine.0.people().into_iter();
            let looking: Vec<String> = people.filter(|p| p.look).map(|p| p.name).collect();
            looking == ["C"]
        };
        [&a, &b, &c].iter().all(looking)
    });

    rename(&c.1, x, "by someone who can only look");
    until("it is taken back", || c.1.unanswered() == 0);
    let made = solid(&c.1, "made by someone who can only look");
    until("and the next", || c.1.unanswered() == 0);
    let said = |event: &&Event| **event == Event::LookOnly;
    assert_eq!(heard.lock().iter().filter(said).count(), 1, "for the two");
    rename(&a.1, x, "by the host");
    let edits = settled(&[&a, &b, &c]);
    assert_eq!(edits, [renamed(x, "by the host")]);
    assert!(c.1.snapshot().item(made).is_none());

    let stop = AtomicBool::new(false);
    let (key, head) = (*c.0.inner.seal.get().unwrap(), c.0.inner.line.lock().head);
    let sealed = sealed_snapshot(&key, &c.0.inner.seat, &c.1.snapshot(), (&[], &[]), head).unwrap();
    let door = &mut dial(&c.0.inner.seat).unwrap();
    let put = put_snapshot(door, head, &sealed, None, &stop);
    assert!(matches!(put, Err(ShareError::Server(code)) if code == "look_only"));

    let (invite, body) = a.0.move_to(None).unwrap();
    stand().moved(&a.0.access().0, &body);
    a.0.moved(invite);
    until("each was sent the new invite of its kind", || {
        let (edit, look) = (a.0.inner.seat.channel(), a.0.look_invite());
        let (b, c) = (b.0.invite(), c.0.invite());
        !b.look && b.key == edit && c.look && c.key == look.key
    });
    rename(&a.1, x, "after the move");
    settled(&[&a, &b, &c]);
    assert!(a.0.looks() && c.0.looks());
    assert!(matches!(c.0.move_to(None), Err(ShareError::Unreachable)));
    assert!(join(look, "D", None).is_err());

    turn(false);
    until("C is put out", || {
        heard.lock().contains(&Event::Ended(Ending::Removed))
    });
    until("B is told", || !b.0.looks());
    let look = a.0.look_invite();
    assert!(join(look.clone(), "D", None).is_err());
    rename(&a.1, x, "with nobody looking");
    settled(&[&a, &b]);
    let (invite, body) = a.0.move_to(None).unwrap();
    assert!(!body.contains("look"));
    stand().moved(&a.0.access().0, &body);
    a.0.moved(invite);
    until("B was sent the new invite", || {
        b.0.invite().key == a.0.inner.seat.channel()
    });
    settled(&[&a, &b]);
    assert!(join(a.0.look_invite(), "D", None).is_err());
    turn(true);
    assert!(join(a.0.look_invite(), "D", None).is_ok());

    // A password guards editing and nothing else. Nothing of it is in
    // the invite that can only look, which is worked out from the link
    // alone: whoever holds both invites holds no more than the link,
    // and has nothing to try a password against.
    let lock = Lock::new("correct horse").unwrap();
    let invite = Invite::online(random().unwrap(), Some(&lock));
    let store = Arc::new(DocumentStore::new(Document::new()));
    let seat = Seat::new(invite.clone(), Some(lock), "A", token(), None);
    let locked = share_as(store, seat, quiet()).unwrap();
    let look = locked.look_invite();
    assert!(look.look && !look.locked);
    assert!(look.key == keys(&invite.link, &invite.link, false).read);
    let wrong = invite.clone().unlocked("wrong");
    let (right, guess) = (
        locked.inner.seat.keys(),
        keys(&wrong.key, &wrong.link, false),
    );
    assert!(right.read == guess.read && right.id == guess.id && right.look == guess.look);
    assert!(right.look_wrap == guess.look_wrap && right.name == guess.name);
    assert!(right.access != guess.access && right.wrap != guess.wrap);
    assert!(right.told != guess.told);

    let guesses = || {
        [
            Invite::online(invite.link, None),
            Invite::looking(invite.link),
            wrong.clone(),
            look.clone(),
        ]
    };
    let alone = join(invite.clone(), "C", None);
    assert!(matches!(alone, Err(ShareError::Locked)));
    assert!(guesses()
        .into_iter()
        .all(|guess| join(guess, "C", None).is_err()));
    let body = locked.look_body(true).unwrap();
    stand().looked(&locked.access().0, &body);
    let (_, looker) = join(look.clone(), "C", None).unwrap();
    assert!(looker.seat.look());
    for guess in guesses() {
        let opens = join(guess.clone(), "C", None).is_ok();
        assert_eq!(opens, guess == look);
    }
}
