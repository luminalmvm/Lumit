use super::*;

fn chain(long: usize, reads: usize, changed: Option<usize>) -> (Document, Composition) {
    let id = |at: usize| Uuid::from_u128(1_000 + at as u128);
    let mut doc = Document::new();
    let mut comps = Vec::new();
    for at in 0..long {
        let words = if changed == Some(at) {
            "changed"
        } else {
            "plain"
        };
        let mut layers = vec![text_layer(words, 0.0, 10.0, 0.0)];
        if at + 1 < long {
            layers.extend((0..reads).map(|_| precomp_layer(id(at + 1))));
        }
        for (n, layer) in layers.iter_mut().enumerate() {
            layer.id = Uuid::from_u128(1_000_000 + (at * 10 + n) as u128);
        }
        let mut comp = comp_with(layers);
        comp.id = id(at);
        comps.push(comp);
    }
    let first = comps[0].clone();
    doc.items.extend(
        comps
            .into_iter()
            .map(|comp| ProjectItem::Composition(comp.into())),
    );
    (doc, first)
}

fn with_room(work: fn()) {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(work)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_frame_is_named_by_two_hundred_nested_comps_and_no_more() {
    with_room(|| {
        let named = |changed| {
            let (doc, comp) = chain(250, 1, changed);
            key(&doc, &comp, 1.0)
        };
        let plain = named(None);
        assert_eq!(plain, named(None));
        assert_ne!(plain, named(Some(199)), "the last comp that is drawn");
        assert_eq!(plain, named(Some(200)), "the first that is not");
    });
}

#[test]
fn comps_that_hold_the_next_one_twice_are_named_once_a_level() {
    with_room(|| {
        let (doc, comp) = chain(250, 1, None);
        let alone = key(&doc, &comp, 1.0);
        let _memo = crate::key_memo::KeyMemo::enter();
        assert_eq!(alone, key(&doc, &comp, 1.0));
        let (doc, comp) = chain(250, 2, None);
        assert_ne!(alone, key(&doc, &comp, 1.0));
    });
}
