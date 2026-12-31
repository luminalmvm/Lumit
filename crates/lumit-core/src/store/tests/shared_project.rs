use super::*;
use crate::captions::{Captions, CaptionsEdit};

enum Heard {
    Local(u64, Op, Box<Op>),
    Remote(RemoteTag, Op, bool),
}

struct End {
    store: DocumentStore,
    heard: Arc<Mutex<Vec<Heard>>>,
}

fn end(doc: &Document, guest: bool) -> End {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let store = DocumentStore::new(doc.clone());
    let sink = heard.clone();
    store.share(
        guest,
        Arc::new(move |moved| {
            sink.lock().push(match moved {
                Moved::Local { id, op, was } => Heard::Local(id, op.clone(), Box::new(was.clone())),
                Moved::Remote {
                    tag, op, as_sent, ..
                } => Heard::Remote(tag, op.clone(), as_sent),
            });
        }),
    );
    End { store, heard }
}

enum Wire {
    Applied(RemoteTag, Box<Op>),
    Accepted(u64),
    Rejected(u64),
}

/// Carry edits the way sharing does: the host's own first, then each
/// guest's in the order given, every one answered to every guest.
fn deliver(host: &End, guests: &[&End], order: &[usize]) {
    let mut wires: Vec<Vec<Wire>> = guests.iter().map(|_| Vec::new()).collect();
    let broadcast = |wires: &mut Vec<Vec<Wire>>| {
        for heard in host.heard.lock().drain(..) {
            let (tag, op, as_sent) = match heard {
                Heard::Local(id, op, _) => (RemoteTag { peer: 0, id }, op, false),
                Heard::Remote(tag, op, as_sent) => (tag, op, as_sent),
            };
            for (g, wire) in wires.iter_mut().enumerate() {
                // Its author is not sent an edit back that went in as sent.
                wire.push(if as_sent && tag.peer == g as u32 + 1 {
                    Wire::Accepted(tag.id)
                } else {
                    Wire::Applied(tag, Box::new(op.clone()))
                });
            }
        }
    };
    broadcast(&mut wires);
    for &g in order {
        let sent: Vec<_> = guests[g].heard.lock().drain(..).collect();
        for heard in sent {
            let Heard::Local(id, op, was) = heard else {
                continue;
            };
            let tag = RemoteTag {
                peer: g as u32 + 1,
                id,
            };
            match host.store.commit_remote(&op, Some(&was), tag) {
                Ok(()) => broadcast(&mut wires),
                Err(_) => wires[g].push(Wire::Rejected(id)),
            }
        }
    }
    for (g, wire) in wires.into_iter().enumerate() {
        let guest = &guests[g].store;
        for message in wire {
            match message {
                Wire::Applied(tag, op) if tag.peer == g as u32 + 1 => {
                    guest.commit_answer(tag.id, &op).unwrap();
                }
                Wire::Applied(tag, op) => guest.commit_remote(&op, None, tag).unwrap(),
                Wire::Accepted(id) => assert!(guest.acknowledge(id), "in step with the host"),
                Wire::Rejected(id) => guest.reject(id).unwrap(),
            }
        }
        guests[g].heard.lock().clear();
    }
}

fn rename(id: Uuid, name: &str) -> Op {
    Op::RenameItem {
        id,
        name: name.into(),
    }
}

fn name_of(store: &DocumentStore, id: Uuid) -> Option<String> {
    match store.snapshot().item(id)? {
        ProjectItem::Solid(s) => Some(s.name.clone()),
        _ => None,
    }
}

fn two_solids() -> (Document, Uuid, Uuid) {
    let seed = DocumentStore::new(Document::new());
    let (x, y) = (loose_item(&seed), loose_item(&seed));
    (Document::clone(&seed.snapshot()), x, y)
}

/// The whole point of the host ordering edits: three people edit the same
/// things at once, and whichever guest's edits arrive first, everyone ends
/// on the same document. One run has a rename refused because the item was
/// deleted, and an insert moved because the list got shorter.
#[test]
fn a_shared_project_converges_whichever_order_edits_arrive_in() {
    for order in [[0, 1], [1, 0]] {
        let (doc, x, y) = two_solids();
        let host = end(&doc, false);
        let (a, b) = (end(&doc, true), end(&doc, true));

        a.store.commit(rename(x, "a first")).unwrap();
        let added = loose_item(&a.store);
        a.store.commit(rename(x, "a second")).unwrap();
        b.store.commit(Op::RemoveItem { id: x }).unwrap();
        b.store.commit(rename(y, "b")).unwrap();
        host.store.commit(rename(y, "host")).unwrap();

        deliver(&host, &[&a, &b], &order);

        let settled = host.store.snapshot();
        assert_eq!(*a.store.snapshot(), *settled, "guest a, order {order:?}");
        assert_eq!(*b.store.snapshot(), *settled, "guest b, order {order:?}");
        assert!(settled.item(added).is_some(), "the new item survives");
        assert_eq!(name_of(&host.store, y).as_deref(), Some("b"));
    }
}

/// Undo in a shared project is each person's own. A step someone else has
/// since written over is skipped rather than taking their change away, and
/// the step before it is undone instead.
#[test]
fn undo_leaves_what_someone_else_has_since_changed() {
    let (doc, x, y) = two_solids();
    let host = end(&doc, false);
    host.store.commit(rename(y, "mine")).unwrap();
    host.store.commit(rename(x, "mine")).unwrap();
    let tag = RemoteTag { peer: 1, id: 1 };
    let theirs = rename(x, "theirs");
    host.store.commit_remote(&theirs, None, tag).unwrap();

    host.store.undo().unwrap();

    assert_eq!(name_of(&host.store, x).as_deref(), Some("theirs"));
    assert_eq!(name_of(&host.store, y).as_deref(), Some("White solid"));
    assert!(!host.store.can_undo());
}

/// Edits made while the host was away come back onto the host's document.
/// The ones that touch nothing the host's side changed are applied and
/// sent. The one that does is held back with the host's version in place.
#[test]
fn edits_made_apart_are_merged_and_a_collision_is_held_back() {
    let (doc, x, y) = two_solids();
    let guest = end(&doc, true);
    guest.store.cast_adrift();
    guest.store.commit(rename(x, "mine")).unwrap();
    guest.store.commit(rename(y, "mine")).unwrap();
    let added = loose_item(&guest.store);
    assert!(guest.heard.lock().is_empty(), "nothing is sent while away");

    let mut theirs = doc.clone();
    apply(&mut theirs, &rename(x, "theirs")).unwrap();
    let (conflicts, refused, _) = guest.store.rejoin(theirs, 0, &[]);

    assert!(refused.is_empty());
    assert_eq!(conflicts.len(), 1);
    let held: Vec<&Op> = conflicts[0].ops.iter().map(|(op, _)| op).collect();
    assert_eq!(held, vec![&rename(x, "mine")]);
    assert_eq!(name_of(&guest.store, x).as_deref(), Some("theirs"));
    assert_eq!(name_of(&guest.store, y).as_deref(), Some("mine"));
    assert!(guest.store.snapshot().item(added).is_some());
    assert_eq!(guest.heard.lock().len(), 2, "the clean edits are sent");
}

/// A batch that stops landing part-way leaves the document as it was:
/// what landed of it is taken back, however batches sit inside it. A
/// guest lands every unanswered edit again whenever someone else's goes
/// in underneath, and one that no longer lands must leave nothing behind
/// for the next to land on.
#[test]
fn a_batch_that_stops_landing_part_way_leaves_nothing_behind() {
    let (doc, x, y) = two_solids();
    let inner = vec![rename(y, "of it"), rename(Uuid::now_v7(), "nothing")];
    let ops = vec![rename(x, "half"), Op::Batch { ops: inner }];
    let mut landed = doc.clone();
    assert!(land(&mut landed, &Op::Batch { ops }, None).is_err());
    assert_eq!(json(&landed), json(&doc));
}

/// Two people who file things into one folder both keep theirs, whatever
/// else either did to its list: the edit lands cut down to what its
/// author changed. Every solid and every imported file goes into a
/// folder with the others of its kind, so this is how most unanswered
/// edits land once someone else has made one of their own.
#[test]
fn a_folders_children_merge_by_what_each_person_changed() {
    let seed = DocumentStore::new(Document::new());
    let folder = make_folder(&seed, "Solids");
    let [a, b, c, m, t] = std::array::from_fn(|_| Uuid::now_v7());
    let set = |children: &[Uuid]| Op::SetFolderChildren {
        folder,
        children: children.to_vec(),
    };
    // What the list was where the edit was made, what the edit made it,
    // what it is here now, and what it has to come to.
    let cases: [[&[Uuid]; 4]; 3] = [
        [&[a, b], &[a, b, m], &[a, b, t], &[a, b, m, t]],
        [&[a, b, c], &[a, c], &[a, b, c, t], &[a, c, t]],
        [&[a, b, c], &[c, a, b, m], &[a, c, t], &[c, t, a, m]],
    ];
    for [was, mine, now, merged] in cases {
        let mut doc = Document::clone(&seed.snapshot());
        apply(&mut doc, &set(now)).unwrap();
        land(&mut doc, &set(mine), Some(&set(was))).unwrap();
        assert_eq!(doc.folder(folder).unwrap().children, merged);
    }
}

/// The host took one of this guest's edits before it was lost, and never
/// got to answer it. That edit is the guest's own doing: what the guest
/// went on to do to the same thing is not held back as if someone else
/// had been at it. When someone else has, it still is.
#[test]
fn an_edit_the_host_took_is_not_held_against_the_guest_that_made_it() {
    let (doc, x, y) = two_solids();
    for theirs_too in [false, true] {
        let guest = end(&doc, true);
        guest.store.commit(rename(x, "first")).unwrap();
        guest.store.cast_adrift();
        guest.store.commit(rename(x, "second")).unwrap();
        guest.store.commit(rename(y, "mine")).unwrap();

        let mut theirs = doc.clone();
        apply(&mut theirs, &rename(x, "first")).unwrap();
        if theirs_too {
            apply(&mut theirs, &rename(x, "theirs")).unwrap();
        }
        let (conflicts, refused, _) = guest.store.rejoin(theirs, 1, &[]);

        assert!(refused.is_empty());
        let name = name_of(&guest.store, x);
        if theirs_too {
            assert_eq!(conflicts.len(), 1, "someone else changed it since");
            assert_eq!(name.as_deref(), Some("theirs"));
        } else {
            assert!(conflicts.is_empty(), "nobody else touched it");
            assert_eq!(name.as_deref(), Some("second"));
        }
        assert_eq!(name_of(&guest.store, y).as_deref(), Some("mine"));
    }
}

#[test]
fn a_proxy_attached_while_away_is_still_there_after_the_return() {
    let seed = DocumentStore::new(Document::new());
    let (ops, _) = scripted_ops(&seed.snapshot());
    let Op::AddItem { item, .. } = &ops[0] else {
        panic!("the footage");
    };
    let id = item.id();
    seed.commit(ops[0].clone()).unwrap();
    let doc = Document::clone(&seed.snapshot());
    let guest = end(&doc, true);
    guest.store.cast_adrift();
    let proxy = |here: &str| crate::model::ProxyRef {
        media: MediaRef {
            relative_path: "capture_proxy.mov".into(),
            absolute_path: here.into(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        enabled: true,
        extra: serde_json::Map::new(),
    };
    let attach = Op::SetItemProxy {
        id,
        proxy: Some(Box::new(proxy("/tmp/capture_proxy.mov"))),
    };
    guest.store.commit(attach).unwrap();

    let (conflicts, refused, _) = guest.store.rejoin(doc.clone(), 0, &[]);

    assert!(conflicts.is_empty() && refused.is_empty());
    let back = guest.store.snapshot();
    assert!(back.proxy(id).is_some(), "the proxy is still attached");
    assert_eq!(guest.heard.lock().len(), 1, "and the host is sent it");

    let mut elsewhere = Document::clone(&back);
    elsewhere
        .proxies
        .insert(id, proxy("/home/capture_proxy.mov"));
    let there = elsewhere.proxies.get_mut(&id).unwrap();
    there.media.relative_path = "media/capture_proxy.mov".into();
    there
        .media
        .extra
        .insert(MediaRef::SENT_BY_NAME.into(), true.into());
    let differs = crate::shared::footprint(&back, &elsewhere);
    assert!(
        differs.is_empty(),
        "a file kept in another place is no change"
    );
    let switch = Op::SetItemProxy {
        id,
        proxy: Some(Box::new(crate::model::ProxyRef {
            enabled: false,
            ..back.proxy(id).unwrap().clone()
        })),
    };
    let was = apply(&mut Document::clone(&back), &switch).unwrap();
    let there = elsewhere.proxies.get_mut(&id).unwrap();
    there.media.relative_path = "different.mov".into();
    there.media.absolute_path = "/home/different.mov".into();
    crate::shared::land(&mut elsewhere, &switch, Some(&was)).unwrap();
    let result = elsewhere.proxy(id).unwrap();
    assert!(!result.enabled);
    assert_eq!(result.media.on_disk(), "/home/different.mov");

    let mut host = Document::clone(&back);
    let current = host.proxies.get_mut(&id).unwrap();
    current.media.relative_path = "media/capture_proxy.mov".into();
    current.enabled = false;
    let mut sent = proxy("");
    sent.media
        .extra
        .insert(MediaRef::SENT_BY_NAME.into(), true.into());
    let set = |proxy| Op::SetItemProxy {
        id,
        proxy: Some(Box::new(proxy)),
    };
    let mut replacement = proxy("/local/replacement.mov");
    replacement.media.relative_path = "replacement.mov".into();
    land(&mut host, &set(replacement.clone()), Some(&set(sent))).unwrap();
    let replaced = host.proxy(id).unwrap();
    assert!(!replaced.enabled);
    assert_eq!(replaced.media, replacement.media);
}

/// An edit made on top of a held one is held with it. Deleting an item
/// the host's side renamed and then undoing the delete comes to nothing,
/// so the undo is not judged on the host's document, where the item was
/// never gone. Keeping mine puts my item back, and does not take it out.
#[test]
fn an_edit_made_on_top_of_a_held_one_is_held_with_it() {
    let (doc, x, _) = two_solids();
    let guest = end(&doc, true);
    guest.store.cast_adrift();
    guest.store.commit(Op::RemoveItem { id: x }).unwrap();
    guest.store.undo().unwrap();

    let mut theirs = doc.clone();
    apply(&mut theirs, &rename(x, "theirs")).unwrap();
    let (conflicts, refused, _) = guest.store.rejoin(theirs, 0, &[]);

    assert_eq!((conflicts.len(), refused.len()), (1, 0));
    assert_eq!(conflicts[0].ops.len(), 2, "the delete and its undo");
    assert_eq!(name_of(&guest.store, x).as_deref(), Some("theirs"));
    for (op, was) in &conflicts[0].ops {
        guest.store.commit_over(op.clone(), was).unwrap();
    }
    assert_eq!(name_of(&guest.store, x).as_deref(), Some("White solid"));
}

/// An op writes a layer's whole effect stack, and here two people each
/// change a different effect on one layer. Both changes stand: at the
/// same moment, through an undo, and when one was made while the host was
/// away. Only the same parameter changed by both is a collision.
#[test]
fn two_people_can_change_different_effects_on_one_layer() {
    use crate::anim::Property;
    let (seed, comp, layer) = doc_with_layer();
    let blur = || crate::fx::builtins::instantiate("blur").expect("the catalogue knows it");
    let stack = vec![blur(), blur()];
    let (first, second) = (stack[0].id, stack[1].id);
    let write = |store: &DocumentStore, effects: Vec<EffectInstance>| {
        let op = Op::SetLayerEffects {
            comp,
            layer,
            effects,
        };
        store.commit(op).unwrap();
    };
    write(&seed, stack.clone());
    let doc = Document::clone(&seed.snapshot());

    let read = |store: &DocumentStore| -> Vec<EffectInstance> {
        let doc = store.snapshot();
        let layers = &doc.comp(comp).unwrap().layers;
        layers
            .iter()
            .find(|l| l.id == layer)
            .unwrap()
            .effects
            .clone()
    };
    let with = |mut effects: Vec<EffectInstance>, effect: Uuid, radius: f64| {
        let on = effects.iter_mut().find(|e| e.id == effect).unwrap();
        let param = on.params.iter_mut().find(|p| p.id == "radius").unwrap();
        param.value = EffectValue::Float(Property::fixed(radius));
        effects
    };
    let set = |store: &DocumentStore, effect: Uuid, radius: f64| {
        write(store, with(read(store), effect, radius));
    };

    let (host, guest) = (end(&doc, false), end(&doc, true));
    set(&host.store, first, 3.0);
    set(&guest.store, second, 7.0);
    deliver(&host, &[&guest], &[0]);
    let both = with(with(stack.clone(), first, 3.0), second, 7.0);
    assert_eq!(read(&host.store), both);
    assert_eq!(read(&guest.store), both);

    guest.store.undo().unwrap();
    deliver(&host, &[&guest], &[0]);
    let hosts = with(stack.clone(), first, 3.0);
    assert_eq!(read(&host.store), hosts, "undo takes back the guest's own");
    assert_eq!(read(&guest.store), hosts);

    let away = end(&doc, true);
    away.store.cast_adrift();
    set(&away.store, second, 7.0);
    set(&away.store, first, 5.0);
    let theirs = Document::clone(&host.store.snapshot());
    let (conflicts, refused, _) = away.store.rejoin(theirs, 0, &[]);
    assert_eq!((conflicts.len(), refused.len()), (1, 0));
    assert_eq!(
        read(&away.store),
        both,
        "the host's stands where both changed"
    );

    let (op, was) = conflicts[0].ops[0].clone();
    away.store.commit_over(op, &was).unwrap();
    let mine = with(with(stack, first, 5.0), second, 7.0);
    assert_eq!(read(&away.store), mine, "keeping mine leaves the rest");
}

#[test]
fn a_projects_own_settings_changed_apart_are_merged_too() {
    let (seed, comp, _) = doc_with_layer();
    let doc = Document::clone(&seed.snapshot());
    let guest = end(&doc, true);
    guest.store.cast_adrift();
    let target = Some(crate::mixer::LoudnessTarget {
        lufs: -14.0,
        true_peak_db: -1.0,
    });
    let loud = Op::SetLoudnessTarget { comp, target };
    let proxies = Op::SetUseProxies {
        use_proxies: !doc.use_proxies,
    };
    guest.store.commit(loud).unwrap();
    guest.store.commit(proxies).unwrap();
    let (conflicts, refused, _) = guest.store.rejoin(doc.clone(), 0, &[]);
    assert_eq!((conflicts.len(), refused.len()), (0, 0));
    let after = guest.store.snapshot();
    assert_ne!(after.use_proxies, doc.use_proxies);
    assert_eq!(after.comp(comp).unwrap().loudness_target, target);
}

#[test]
fn an_edit_made_apart_is_a_step_of_its_own_before_the_open_group() {
    let (doc, x, y) = two_solids();
    let store = DocumentStore::new(doc);
    let names = || [x, y].map(|id| name_of(&store, id).unwrap());
    let was = names();
    let commit = |id, name: &str| store.commit(rename(id, name)).unwrap();

    store.begin_undo_group();
    commit(x, "one");
    store.commit_apart(rename(y, "apart")).unwrap();
    commit(x, "two");
    store.abandon_undo_group().unwrap();
    assert_eq!(names(), [was[0].as_str(), "apart"]);
    store.undo().unwrap();
    assert_eq!(names(), was);
    assert!(!store.can_undo());

    store.begin_undo_group();
    commit(x, "one");
    store.commit_apart(rename(y, "apart")).unwrap();
    assert!(!store.can_redo());
    store.end_undo_group();
    store.undo().unwrap();
    assert_eq!(names(), [was[0].as_str(), "apart"]);
    store.undo().unwrap();
    assert_eq!(names(), was);
}

#[test]
fn a_step_left_open_while_the_host_was_away_is_not_undone_over_theirs() {
    for cancelled in [false, true] {
        let (doc, x, y) = two_solids();
        let was = name_of(&DocumentStore::new(doc.clone()), y);
        let guest = end(&doc, true);
        guest.store.cast_adrift();
        guest.store.begin_undo_group();
        guest.store.commit(rename(x, "mine")).unwrap();
        guest.store.commit(rename(y, "mine too")).unwrap();

        let mut theirs = doc.clone();
        apply(&mut theirs, &rename(x, "theirs")).unwrap();
        let (conflicts, _, _) = guest.store.rejoin(theirs, 0, &[]);
        assert_eq!(conflicts.len(), 1, "the edit is held back");
        if cancelled {
            guest.store.abandon_undo_group().unwrap();
            assert_eq!(name_of(&guest.store, y), was);
        } else {
            guest.store.end_undo_group();
            guest.store.undo().unwrap();
        }
        assert_eq!(name_of(&guest.store, x).as_deref(), Some("theirs"));
    }
}

fn captioned(lines: &[&str], timed: bool) -> (Document, Uuid, Uuid) {
    use serde_json::json;
    let second = |n: usize| Rational::new(n as i64, 1).unwrap();
    let cue = |(n, line): (usize, &&str)| {
        let word = |text| json!({ "text": text, "start": second(n), "end": second(n + 1) });
        let words: Vec<_> = line.split(' ').map(word).collect();
        json!({ "start": second(n), "end": second(n + 1), "words": words })
    };
    let cues: Vec<_> = lines.iter().enumerate().map(cue).collect();
    let mut captions = json!({ "cues": cues });
    if timed {
        captions["timed_title"] = true.into();
    }
    let document = json!({
        "text": lines[0], "size": 72.0, "fill": LinearColour([1.0; 4]), "captions": captions,
    });
    let mut layer = test_layer(Uuid::now_v7());
    layer.kind = LayerKind::Text {
        document: serde_json::from_value(document).unwrap(),
    };
    let mut comp = test_comp();
    let ids = (comp.id, layer.id);
    comp.layers = vec![layer];
    let mut doc = Document::new();
    doc.items = vec![ProjectItem::Composition(comp.into())];
    (doc, ids.0, ids.1)
}

fn words_of(store: &DocumentStore, comp: Uuid) -> (TextDocument, Vec<String>) {
    let doc = store.snapshot();
    let LayerKind::Text { document } = &doc.comp(comp).unwrap().layers[0].kind else {
        panic!("a text layer");
    };
    let cues = &document.captions.as_ref().unwrap().cues;
    let lines = cues.iter().map(|cue| cue.text()).collect();
    (document.clone(), lines)
}

fn change_captions(store: &DocumentStore, comp: Uuid, layer: Uuid, change: &dyn Fn(&mut Captions)) {
    let mut next = Captions::clone(words_of(store, comp).0.captions.as_ref().unwrap());
    change(&mut next);
    let edit = Box::new(CaptionsEdit::Set(Some(Arc::new(next))));
    store
        .commit(Op::EditCaptions { comp, layer, edit })
        .unwrap();
}

#[test]
fn changing_every_caption_keeps_a_correction_made_at_the_same_time() {
    let (doc, comp, layer) = captioned(&["one", "too", "three", "four"], false);
    let change = |store: &DocumentStore, change: &dyn Fn(&mut Captions)| {
        change_captions(store, comp, layer, change);
    };
    let correct = |c: &mut Captions| c.cues[1].words[0].text = "two".into();
    let every = |c: &mut Captions| {
        c.cues[0].words[0].text = "One".into();
        c.cues
            .iter_mut()
            .for_each(|c| c.label = Some("Anna:".into()));
        c.cues.remove(3);
    };
    let changes: [&dyn Fn(&mut Captions); 2] = [&correct, &every];
    for (hosts, guests) in [(0, 1), (1, 0)] {
        let (host, guest) = (end(&doc, false), end(&doc, true));
        change(&host.store, changes[hosts]);
        change(&guest.store, changes[guests]);
        deliver(&host, &[&guest], &[0]);
        assert_eq!(*host.store.snapshot(), *guest.store.snapshot());
        let said = words_of(&host.store, comp).1;
        assert_eq!(said, ["Anna: One", "Anna: two", "Anna: three"]);
    }

    let (host, guest) = (end(&doc, false), end(&doc, true));
    change(&host.store, &correct);
    change(&guest.store, &|c| {
        let gone = c.cues.remove(1);
        c.cues[0].end = gone.end;
        c.cues[0].words.extend(gone.words);
    });
    deliver(&host, &[&guest], &[0]);
    assert_eq!(*host.store.snapshot(), *guest.store.snapshot());
    let said = words_of(&host.store, comp).1;
    assert_eq!(said, ["one", "two", "three", "four"], "the join is refused");
}

#[test]
fn carrying_a_word_to_the_next_caption_never_doubles_it() {
    let (doc, comp, layer) = captioned(&["one two", "three"], false);
    let half = Rational::new(1, 2).unwrap();
    let carry = |c: &mut Captions| {
        let word = c.cues[0].words.pop().unwrap();
        c.cues[1].words.insert(0, word);
        c.cues[1].words[0].start = half;
        (c.cues[0].end, c.cues[1].start) = (half, half);
    };
    let stress = |c: &mut Captions| c.cues[0].words[1].emphasis = true;
    let changes: [&dyn Fn(&mut Captions); 2] = [&carry, &stress];
    for (hosts, guests) in [(0, 1), (1, 0)] {
        let (host, guest) = (end(&doc, false), end(&doc, true));
        change_captions(&host.store, comp, layer, changes[hosts]);
        change_captions(&guest.store, comp, layer, changes[guests]);
        deliver(&host, &[&guest], &[0]);
        assert_eq!(*host.store.snapshot(), *guest.store.snapshot());
        let said = words_of(&host.store, comp).1;
        assert_eq!(said.join(" "), "one two three");
    }

    let host = end(&doc, false);
    change_captions(&host.store, comp, layer, &|c| c.cues[0].end = half);
    let guest = end(&host.store.snapshot(), true);
    guest.store.cast_adrift();
    let longer = |c: &mut Captions| c.cues[0].end = c.cues[1].start;
    change_captions(&guest.store, comp, layer, &longer);
    change_captions(&host.store, comp, layer, &|c| c.cues[1].start = half);
    let theirs = Document::clone(&host.store.snapshot());
    let (conflicts, refused, _) = guest.store.rejoin(theirs, 0, &[]);
    assert_eq!((conflicts.len(), refused.len()), (1, 0));
}

#[test]
fn moving_a_caption_title_keeps_a_correction_made_at_the_same_time() {
    let (doc, comp, layer) = captioned(&["hear we go"], true);
    let change = |store: &DocumentStore, change: &dyn Fn(&mut TextDocument)| {
        let mut document = words_of(store, comp).0;
        change(&mut document);
        let graph = None;
        let op = Op::SetTextDocument {
            comp,
            layer,
            document,
            graph,
        };
        store.commit(op).unwrap();
    };
    let cue = |text: &mut TextDocument, change: &dyn Fn(&mut crate::captions::cues::Cue)| {
        change(&mut Arc::make_mut(text.captions.as_mut().unwrap()).cues[0]);
    };
    let correct = |text: &mut TextDocument| {
        cue(text, &|c| c.words[0].text = "here".into());
        text.text = "here we go".into();
    };
    let restyle = |text: &mut TextDocument| {
        cue(text, &|c| c.offset = Some([0.0, 40.0]));
        text.size = 90.0;
    };
    let changes: [&dyn Fn(&mut TextDocument); 2] = [&correct, &restyle];
    for (hosts, guests) in [(0, 1), (1, 0)] {
        let (host, guest) = (end(&doc, false), end(&doc, true));
        change(&host.store, changes[hosts]);
        change(&guest.store, changes[guests]);
        deliver(&host, &[&guest], &[0]);
        assert_eq!(*host.store.snapshot(), *guest.store.snapshot());
        let (text, said) = words_of(&host.store, comp);
        assert_eq!(
            (said[0].as_str(), text.text.as_str()),
            ("here we go", "here we go")
        );
        assert_eq!(text.size, 90.0);
        assert_eq!(text.captions.unwrap().cues[0].offset, Some([0.0, 40.0]));
    }
}

#[test]
fn an_edit_that_stopped_landing_is_kept_when_the_host_is_lost() {
    let (doc, x, _) = two_solids();
    let guest = end(&doc, true);
    guest.store.commit(rename(x, "mine")).unwrap();
    let tag = RemoteTag { peer: 0, id: 1 };
    let gone = Op::RemoveItem { id: x };
    guest.store.commit_remote(&gone, None, tag).unwrap();
    let kept = guest.store.cast_adrift();
    let named = |doc: &Arc<Document>| doc.item(x).map(|item| item.name().to_owned());
    assert_eq!(
        kept.iter().map(named).collect::<Vec<_>>(),
        [Some("mine".into())]
    );
}

#[test]
fn an_edit_the_host_refused_is_not_taken_for_one_it_took() {
    let (doc, x, y) = two_solids();
    let guest = end(&doc, true);
    guest.store.commit(rename(x, "refused")).unwrap();
    guest.store.commit(rename(y, "taken")).unwrap();
    let ids: Vec<u64> = guest.store.pending().iter().map(|(id, _)| *id).collect();
    guest.store.cast_adrift();
    let host = end(&doc, false);
    host.store.commit(rename(y, "taken")).unwrap();
    host.store.commit(Op::RemoveItem { id: x }).unwrap();
    let theirs = Document::clone(&host.store.snapshot());
    let (_, refused, _) = guest.store.rejoin(theirs, ids[1], &ids[..1]);
    assert_eq!(refused, [rename(x, "refused")]);
}
