use super::super::*;

#[test]
fn a_nested_graphs_mix_and_blend_work_as_an_effects_do() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut draw = |nested: bool, mix: f64, blend: u32| {
        let mut doc = Document::new();
        let grey = Uuid::now_v7();
        let fill = solid(grey, "grey", [0.3, 0.4, 0.2, 1.0], COMP, COMP);
        doc.items.push(fill);
        let through = |name: &str, source: GraphNode, fx: EffectInstance| {
            let (fx, o) = (GraphNode::Fx(fx), output());
            let (from, at, to) = (source.id(), fx.id(), o.id());
            let wires = vec![
                wire(from, "output", at, "input"),
                wire(at, "output", to, "input"),
            ];
            graph_comp(name, vec![source, fx, o], wires)
        };
        let mut fx = effect("exposure", &[("stops", 1.0)]);
        if nested {
            let inner = through("inner", picture_input("src"), fx);
            fx = node_graph_effect(&inner);
            doc.items.push(ProjectItem::Composition(inner.into()));
        }
        set_float(&mut fx, "mix", mix);
        set_value(&mut fx, "blend", EffectValue::Choice(blend));
        let outer = through("outer", read(grey), fx);
        let id = outer.id;
        doc.items.push(ProjectItem::Composition(outer.into()));
        let (made, w, _) = r.render_rgba(&Arc::new(doc), id, 0, 1.0).unwrap();
        rgb(&made, w, 32, 32)
    };
    let whole = draw(true, 100.0, 0);
    for (mix, blend) in [(100.0, 0), (50.0, 0), (0.0, 0), (100.0, 2), (40.0, 2)] {
        let (box_, plain) = (draw(true, mix, blend), draw(false, mix, blend));
        for (a, b) in box_.iter().zip(plain) {
            assert!(a.abs_diff(b) <= 1, "{mix} {blend}: {box_:?} {plain:?}");
        }
        assert_eq!(box_ == whole, (mix, blend) == (100.0, 0), "{mix} {blend}");
    }
}
