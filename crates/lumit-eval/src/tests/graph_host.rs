use super::*;

#[test]
fn a_graph_on_a_layer_is_named_by_the_layers_sound_and_masks() {
    use lumit_core::comp_graph::{CompGraph, GraphNode};
    use lumit_core::model::EffectValue;
    struct Mix(u64);
    impl SourceStamper for Mix {
        fn stamp(&self, item: Uuid, lt: f64, native: bool) -> Option<(String, u64)> {
            StubStamper.stamp(item, lt, native)
        }
        fn mix_fingerprint(&self, _: &Arc<Document>, comp: &Composition) -> Option<u64> {
            Some(if comp.graph.is_some() { 0 } else { self.0 })
        }
        fn heard_fingerprint(
            &self,
            doc: &Arc<Document>,
            comp: &Composition,
            _: Option<Uuid>,
        ) -> Option<u64> {
            self.mix_fingerprint(doc, comp)
        }
    }
    let masks = vec![
        lumit_core::mask::Mask::ellipse(8.0, 8.0, 4.0, 4.0),
        lumit_core::mask::Mask::ellipse(9.0, 9.0, 4.0, 4.0),
    ];
    let host_of = |name: &str, mask: Option<Uuid>, nested: bool| {
        let mut doc = Document::new();
        let mut inst = lumit_core::fx::builtins::instantiate(name).unwrap();
        for p in &mut inst.params {
            if p.id == "path" {
                p.value = EffectValue::MaskPath(mask);
            }
        }
        for _ in 0..=usize::from(nested) {
            let mut inner = comp_with(Vec::new());
            let graph = CompGraph {
                nodes: vec![GraphNode::Fx(inst)],
                ..CompGraph::new_with_output()
            };
            inst = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
            lumit_core::fx::effects::node_graph::bind(&mut inst, inner.id, &graph);
            inner.graph = Some(graph);
            doc.items.push(ProjectItem::Composition(inner.into()));
        }
        let mut host = text_layer("host", 0.0, 5.0, 0.0);
        host.masks = masks.clone();
        host.effects = vec![inst];
        (doc, comp_with(vec![host]))
    };
    let named = |(doc, comp): &(Document, Composition), mix: u64, t: f64| {
        comp_frame_key(
            &Arc::new(doc.clone()),
            comp,
            t,
            Quality::default(),
            &Mix(mix),
        )
        .unwrap()
    };
    for nested in [false, true] {
        let loud = host_of("audio_spectrum", None, nested);
        assert_ne!(named(&loud, 1, 1.0), named(&loud, 2, 1.0), "the mix");
        let mut slid = loud.clone();
        slid.1.layers[0].start_offset = secs(1.0);
        assert_ne!(named(&loud, 1, 1.0), named(&slid, 1, 2.0), "the moment");
        for name in lumit_core::fx::drivers::audio_level::LISTENERS {
            let driven = host_of(name, None, nested);
            assert_ne!(named(&driven, 1, 1.0), named(&driven, 2, 1.0), "{name}");
        }
        let quiet = host_of("blur", None, nested);
        assert_eq!(named(&quiet, 1, 1.0), named(&quiet, 2, 1.0));

        let mut other = loud.clone();
        for item in &mut other.0.items {
            let ProjectItem::Composition(c) = item else {
                continue;
            };
            let graph = Arc::make_mut(c).graph.as_mut().unwrap();
            for node in &mut graph.nodes {
                let GraphNode::Fx(e) = node else { continue };
                for p in e.params.iter_mut().filter(|p| p.id == "path") {
                    p.value = EffectValue::MaskPath(Some(masks[1].id));
                }
            }
        }
        assert_ne!(named(&loud, 1, 1.0), named(&other, 1, 1.0), "the mask");
    }
}

#[test]
fn a_spectrum_is_named_by_its_comps_frame_rate_and_moment() {
    use lumit_core::comp_graph::GraphNode;
    let (doc, mut comp, ..) = node_graph_doc();
    let doc = Arc::new(doc);
    let named = |comp: &Composition, t: f64| {
        comp_frame_key(&doc, comp, t, Quality::default(), &StubStamper).unwrap()
    };
    let slower = |comp: &Composition| {
        let mut comp = comp.clone();
        comp.frame_rate = FrameRate::new(30, 1).unwrap();
        comp
    };
    assert_eq!(named(&comp, 1.0), named(&slower(&comp), 1.0));
    let spectrum = lumit_core::fx::builtins::instantiate("audio_spectrum").unwrap();
    let mut layer = text_layer("host", 0.0, 5.0, 0.0);
    layer.effects = vec![spectrum.clone()];
    for node in &mut comp.graph.as_mut().unwrap().nodes {
        if let GraphNode::Fx(e) = node {
            let id = e.id;
            *e = spectrum.clone();
            e.id = id;
        }
    }
    let stacked = comp_with(vec![layer]);
    for comp in [&comp, &stacked] {
        assert_ne!(named(comp, 1.0), named(&slower(comp), 1.0));
    }
    let mut slid = stacked.clone();
    slid.layers[0].start_offset = secs(1.0);
    assert_ne!(named(&stacked, 1.0), named(&slid, 2.0));
}
