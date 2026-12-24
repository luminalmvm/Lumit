use super::*;

#[test]
fn a_keyed_seed_keys_the_seed_each_frame_shows() {
    let mut doc = Document::new();
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "s".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    }));
    let mut l = text_layer("x", 0.0, 10.0, 0.0);
    l.kind = LayerKind::Solid { def };
    l.effects
        .push(lumit_core::fx::builtins::instantiate("shake").unwrap());
    let shaken = comp_with(vec![l]);
    let old = f64::from(shaken.layers[0].effects[0].seed_at("seed", 0.0).unwrap());
    let with = |animation| {
        let mut c = shaken.clone();
        let mut rows = c.layers[0].effects[0].params.iter_mut();
        let seed = rows.find(|p| p.id == "seed").unwrap();
        assert!(seed.set_seed(animation));
        c
    };
    let json = |c: &Composition| serde_json::to_string(c).unwrap();
    assert_eq!(json(&with(Animation::Static(old))), json(&shaken));

    let reseeded = with(Animation::Static(old + 1.0));
    let key_at = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let keyed = with(Animation::Keyframed(vec![
        key_at(0, old),
        key_at(2, old + 1.0),
    ]));
    assert_eq!(key(&doc, &keyed, 1.0), key(&doc, &shaken, 1.0));
    assert_eq!(key(&doc, &keyed, 3.0), key(&doc, &reseeded, 3.0));
    assert_ne!(key(&doc, &keyed, 1.0), key(&doc, &keyed, 3.0));
}

#[test]
fn a_wired_seed_names_its_own_frames() {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
    use lumit_core::model::EffectValue;

    let doc = Document::new();
    let mut l = text_layer("x", 0.0, 10.0, 0.0);
    let shake = lumit_core::fx::builtins::instantiate("shake").unwrap();
    let to = NodeRef::Effect(shake.id);
    l.effects.push(shake);
    let plain = comp_with(vec![l]);
    let wired = |a: f64| {
        let mut sum = lumit_core::fx::builtins::instantiate("math").unwrap();
        sum.id = Uuid::nil();
        let row = sum.params.iter_mut().find(|p| p.id == "a").unwrap();
        row.value = EffectValue::Float(lumit_core::anim::Property::fixed(a));
        let mut c = plain.clone();
        c.layers[0].graph = LayerGraph {
            edges: vec![Edge {
                from: OutputRef::Driver {
                    node: sum.id,
                    port: "value".into(),
                },
                to: InputRef::Param {
                    node: to,
                    port: "seed".into(),
                },
            }],
            nodes: vec![sum],
            ..LayerGraph::default()
        };
        c
    };
    assert_ne!(key(&doc, &plain, 1.0), key(&doc, &wired(3.0), 1.0));
    assert_ne!(key(&doc, &wired(3.0), 1.0), key(&doc, &wired(4.0), 1.0));
    assert_eq!(key(&doc, &wired(3.0), 1.0), key(&doc, &wired(3.0), 1.0));
}
