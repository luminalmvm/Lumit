use super::*;

#[test]
fn a_wired_seed_is_the_whole_number_the_wire_holds() {
    let bag = |target: &EffectInstance, graph: &LayerGraph| {
        let drivers = resolve_drivers(graph, 0.5, ctx(), None);
        let stack = crate::fx::resolved::resolve_stack_temporal_named(
            std::slice::from_ref(target),
            &drivers,
            0.5,
            0.5,
            1000.0,
            1.0,
            &MarkerContext::NONE,
            ctx(),
        )
        .1;
        let values: Vec<_> = stack.iter().flat_map(|op| op.params.iter()).collect();
        assert!(!values.is_empty());
        values
    };
    for name in ["shake", "jolt", "energy_line", "noise", "clone_to_points"] {
        let mut target = inst(name);
        let typed = |target: &EffectInstance, to: u32| {
            let mut typed = target.clone();
            let row = typed.params.iter_mut().find(|p| p.id == "seed").unwrap();
            row.value = EffectValue::Seed(to);
            typed
        };
        target = typed(&target, 4_000_000_000);
        for (number, seed) in [(7.6, 8), (-3.0, 0)] {
            let mut sum = inst("math");
            set(&mut sum, "a", number);
            set(&mut sum, "b", 1.0);
            let graph = LayerGraph {
                edges: vec![edge(&sum, "value", NodeRef::Effect(target.id), "seed")],
                nodes: vec![sum],
                ..LayerGraph::default()
            };
            assert_eq!(graph.validate(std::slice::from_ref(&target)), Ok(()));
            assert_eq!(
                bag(&target, &graph),
                bag(&typed(&target, seed), &LayerGraph::default()),
                "{name} on {number}"
            );
        }
    }
}
