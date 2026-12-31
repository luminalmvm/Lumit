use super::*;
use crate::mixer::Duck;
use crate::model::{Document, LayerInputSource, LayerKind, MatteChannel, MatteRef};
use crate::routes::AudioSidechain;
use crate::time::Rational;

fn layer(name: &str) -> Layer {
    let ten = Rational::new(10, 1).unwrap();
    crate::edits::base_layer(name.into(), LayerKind::Null, ten, Default::default())
}

fn linked(host: &Layer, buses: [&Layer; 2]) -> Layer {
    let mut layer = layer("Title");
    let compressor = crate::fx::builtins::instantiate("audio_compressor").unwrap();
    layer.parent = Some(host.id);
    layer.duck = Some(Duck::behind(host.id));
    layer.matte = Some(MatteRef {
        layer: host.id,
        channel: MatteChannel::Alpha,
        inverted: false,
        source: LayerInputSource::default(),
    });
    layer.audio_routes.output = Some(buses[0].id);
    layer.audio_routes.sends = buses
        .map(|bus| AudioSend {
            bus: bus.id,
            level_db: Property::zero(),
            pre: false,
            muted: false,
        })
        .into();
    layer.audio_routes.sidechains = vec![AudioSidechain {
        effect: compressor.id,
        source: host.id,
    }];
    layer.effects.push(compressor);
    layer
}

fn set() -> (Document, Uuid, [Uuid; 4]) {
    let (host, mut music, mut speech) = (layer("Host"), layer("Music"), layer("Speech"));
    (music.audio_only, speech.audio_only) = (true, true);
    let title = linked(&host, [&music, &speech]);
    let ids = [host.id, music.id, speech.id, title.id];
    let mut doc = Document::new();
    let (comp, ops) = crate::edits::new_comp_ops(&doc, Default::default(), None);
    for op in ops {
        crate::ops::apply(&mut doc, &op).unwrap();
    }
    doc.comp_mut(comp).unwrap().layers = vec![host, music, speech, title];
    (doc, comp, ids)
}

#[test]
fn deleting_layers_drops_only_the_links_to_them() {
    let (doc, id, [host, music, speech, title]) = set();
    let after = |gone: &[Uuid]| {
        let comp = doc.comp(id).unwrap();
        let rows = comp.layers.iter().enumerate();
        let selection = Selection {
            composition: comp,
            rows: rows.filter(|(_, l)| gone.contains(&l.id)).collect(),
        };
        let mut next = doc.clone();
        let batch = Op::Batch {
            ops: selection.removal(),
        };
        let undo = crate::ops::apply(&mut next, &batch).unwrap();
        let mut undone = next.clone();
        crate::ops::apply(&mut undone, &undo).unwrap();
        assert_eq!(undone, doc);
        let layers = &next.comp(id).unwrap().layers;
        assert_eq!(layers.len(), 4 - gone.len());
        layers.iter().find(|l| l.id == title).unwrap().clone()
    };
    let whole = &doc.comp(id).unwrap().layers[3];

    let mut expected = whole.clone();
    (expected.parent, expected.duck, expected.matte) = (None, None, None);
    expected.audio_routes.sidechains.clear();
    assert_eq!(after(&[host]), expected);

    let mut expected = whole.clone();
    expected.audio_routes.output = None;
    expected.audio_routes.sends.remove(0);
    assert_eq!(after(&[music]), expected);

    expected.audio_routes.sends.clear();
    assert_eq!(after(&[music, speech]), expected);
}

#[test]
fn layers_pasted_elsewhere_keep_only_the_links_that_came_too() {
    let (doc, id, _) = set();
    let layers = &doc.comp(id).unwrap().layers;
    let paste = |picked: &[usize], same: bool| {
        let originals: Vec<_> = picked.iter().map(|&i| &layers[i]).collect();
        copies(&originals, doc.comp(id).unwrap(), same, None).unwrap()
    };
    let links = |l: &Layer| {
        let routes = &l.audio_routes;
        (
            [
                l.parent,
                l.duck.map(|d| d.behind),
                l.matte.as_ref().map(|m| m.layer),
            ],
            routes.output,
            routes.sends.iter().map(|s| s.bus).collect::<Vec<_>>(),
            routes
                .sidechains
                .iter()
                .map(|s| s.source)
                .collect::<Vec<_>>(),
        )
    };
    let pasted = paste(&[0, 2, 3], false);
    let (host, speech, title) = (&pasted[0], &pasted[1], &pasted[2]);
    assert_eq!(
        links(title),
        ([Some(host.id); 3], None, vec![speech.id], vec![host.id])
    );
    assert_eq!(title.audio_routes.sidechains[0].effect, title.effects[0].id);
    assert_eq!(title.name, "Title 2");
    assert!(layers.iter().all(|l| pasted.iter().all(|p| p.id != l.id)));

    assert_eq!(
        links(&paste(&[3], false)[0]),
        ([None; 3], None, vec![], vec![])
    );
    assert_eq!(links(&paste(&[3], true)[0]), links(&layers[3]));
}

#[test]
fn a_freed_layer_is_placed_after_the_rest_of_the_edit() {
    use crate::anim::Animation::Static;
    use crate::model::TransformProp;
    let (doc, id, [host, music, _, title]) = set();
    let doc = Arc::new(doc);
    let comp = doc.comp(id).unwrap();
    let place = |layer, value| Op::SetTransformProperty {
        comp: id,
        layer,
        prop: TransformProp::PositionX,
        animation: Static(value),
    };
    let x = |doc: &Document, layer| {
        let rows = &doc.comp(id).unwrap().layers;
        let row = rows.iter().find(|l| l.id == layer).unwrap();
        row.transform.position_x.value_at(0.0)
    };
    let edit = |gone: &[Uuid]| {
        let mut ops = Selection::resolve(comp, gone).unwrap().removal();
        ops.push(place(title, 7.0));
        stay_put(&doc, Op::Batch { ops }, &|doc, comp, layer| {
            assert_eq!((comp, layer), (id, title));
            let parent = Op::SetLayerParent {
                comp,
                layer,
                parent: None,
            };
            vec![parent, place(layer, x(doc, layer) + 100.0)]
        })
    };
    let after = |gone: &[Uuid]| {
        let mut next = (*doc).clone();
        let undo = crate::ops::apply(&mut next, &edit(gone)).unwrap();
        let mut undone = next.clone();
        crate::ops::apply(&mut undone, &undo).unwrap();
        assert_eq!(undone, *doc);
        x(&next, title)
    };
    assert_eq!(after(&[host]), 107.0);
    assert_eq!(after(&[music]), 7.0);
}

#[test]
fn a_layer_given_another_parent_is_left_to_it() {
    let (doc, id, [host, music, _, title]) = set();
    let doc = Arc::new(doc);
    let comp = doc.comp(id).unwrap();
    let mut ops = Selection::resolve(comp, &[host]).unwrap().removal();
    ops.push(Op::SetLayerParent {
        comp: id,
        layer: title,
        parent: Some(music),
    });
    let op = Op::Batch { ops };
    assert_eq!(stay_put(&doc, op.clone(), &|_, _, _| panic!()), op);
}
