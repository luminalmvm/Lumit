use super::*;

#[test]
fn a_number_too_wide_for_an_effect_still_crosses_a_wire() {
    let wide = expression("1000000.0 * 1000000.0");
    let mut narrow = expression("input_1 / 1000000000.0");
    expression::add_input(&mut narrow);
    let target = inst("blur");
    let graph = LayerGraph {
        edges: vec![
            edge(&wide, "value", NodeRef::Driver(narrow.id), "input_1"),
            edge(&narrow, "value", NodeRef::Effect(target.id), "radius"),
        ],
        nodes: vec![wide, narrow],
        ..LayerGraph::default()
    };
    assert_eq!(graph.validate(std::slice::from_ref(&target)), Ok(()));
    let read = resolve_drivers(&graph, 0.0, ctx(), None)
        .param(NodeRef::Effect(target.id), ParamId::new("radius"));
    assert!(
        matches!(read, Some(Value::Float(v)) if (v - 1000.0).abs() < 0.01),
        "{read:?}"
    );
}
