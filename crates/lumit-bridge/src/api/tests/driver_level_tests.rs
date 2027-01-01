use super::*;
use crate::api::drive::driver_levels;

fn wired(layer: &LayerReference, drivers: Vec<BridgeEffectInstance>, edges: Vec<BridgeGraphEdge>) {
    layer
        .set_graph(
            drivers,
            BridgeGraphWiring {
                out_unwired: false,
                edges,
                layout: Vec::new(),
                exposed: Vec::new(),
                groups: Vec::new(),
            },
        )
        .expect("wired");
}

#[test]
fn every_driver_with_a_level_is_read_in_one_call() {
    let (_project, layer) = layer_to_wire();
    assert_eq!(driver_levels(layer.clone(), 0).expect("read"), Vec::new());

    let swing = layer.new_driver("oscillator".into()).expect("a driver");
    let cycle = layer.new_driver("colour_cycle".into()).expect("a driver");
    let tap = layer.new_driver("layer_points".into()).expect("a driver");
    let (swing_id, cycle_id) = (swing.id(), cycle.id());
    wired(&layer, vec![swing, cycle, tap], Vec::new());

    let at = |frame| driver_levels(layer.clone(), frame).expect("read");
    let first = at(0);
    let shown: Vec<_> = first.iter().map(|l| l.driver).collect();
    assert_eq!(shown, [swing_id, cycle_id]);
    assert!(first[0].colour.is_none());
    assert!(first[1].colour.is_some());
    let fills: Vec<f64> = (0..60).map(|f| at(f)[0].fill).collect();
    assert!(fills.iter().all(|f| (0.0..=1.0).contains(f)), "{fills:?}");
    assert!(fills.iter().any(|f| *f > 0.9), "{fills:?}");
    assert!(fills.iter().any(|f| *f < 0.1), "{fills:?}");

    let mut off = layer.get_graph_drivers().expect("drivers");
    layer
        .set_effect_enabled(&off.remove(0), false)
        .expect("switched off");
    assert!((0..60).all(|f| at(f)[0].fill == 0.0));
}
