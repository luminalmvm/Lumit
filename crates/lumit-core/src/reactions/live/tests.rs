#![allow(clippy::unwrap_used)]
use super::super::tests::scene;
use super::*;
use crate::fx::builtins;

fn wired(reaction: Reaction) -> (Composition, EffectInstance, LayerGraph) {
    let comp = scene();
    let mut transform = builtins::instantiate("transform").unwrap();
    for row in ["scale_x", "scale_y"] {
        set_number(&mut transform, row, 100.0).unwrap();
    }
    let ask = Ask {
        reaction,
        hearing: Hearing::Comp,
        amount: Some(12.0),
        at: 0.0,
    };
    let rows = ["scale_x", "scale_y"];
    let graph = react(&comp, &LayerGraph::default(), &transform, &rows, ask).unwrap();
    (comp, transform, graph)
}

#[test]
fn every_reaction_reads_back_what_it_was_made_with_and_takes_a_new_number() {
    for (name, reaction) in Reaction::ALL {
        let (comp, fx, graph) = wired(reaction);
        let now = live(&graph, fx.id, "scale_y").unwrap();
        assert_eq!(now.reaction, Some(reaction), "{name}");
        assert_eq!(now.rows, ["scale_x", "scale_y"], "{name}");
        assert_eq!((now.amount, now.base), (Some(12.0), None), "{name}");
        assert!(!now.shared, "{name}");
        let dials = [
            (Dial::Amount, Some(12.0), 30.0),
            (Dial::Base, None, 80.0),
            (Dial::Speed, now.speed, 5.0),
            (Dial::Steps, now.steps, 8.0),
            (Dial::Attack, now.attack, 0.2),
            (Dial::Release, now.release, 0.7),
        ];
        let mut tuned = graph;
        for (dial, had, value) in dials {
            let next = tune(&comp, &tuned, fx.id, "scale_x", dial, value);
            assert_eq!(next.is_ok(), had.is_some(), "{name} {dial:?}");
            tuned = next.unwrap_or(tuned);
        }
        let then = live(&tuned, fx.id, "scale_x").unwrap();
        assert_eq!((then.amount, then.base), (Some(30.0), None), "{name}");
        assert_eq!(then.speed, now.speed.map(|_| 5.0), "{name}");
        assert_eq!(then.steps, now.steps.map(|_| 8.0), "{name}");
        assert_eq!(then.attack, now.attack.map(|_| 0.2), "{name}");
        assert_eq!(then.release, now.release.map(|_| 0.7), "{name}");
    }
}

#[test]
fn a_swap_keeps_the_band_the_numbers_and_leaves_nothing_behind() {
    for (name, from) in Reaction::ALL {
        for (other, to) in Reaction::ALL {
            let (comp, fx, graph) = wired(from);
            let band = live(&graph, fx.id, "scale_x").unwrap().band;
            let next = swap(&comp, &graph, (fx.id, Some(&fx)), "scale_x", to, 0.0).unwrap();
            next.validate(std::slice::from_ref(&fx)).unwrap();
            let now = live(&next, fx.id, "scale_x").unwrap();
            assert_eq!((now.reaction, now.band), (Some(to), band), "{name} {other}");
            assert_eq!((now.amount, now.base), (Some(12.0), None));
            assert_eq!(next.nodes.len(), wired(to).2.nodes.len(), "{name} {other}");
            let gone = remove(&next, fx.id, "scale_y").unwrap();
            assert!(gone.nodes.is_empty() && gone.edges.is_empty(), "{other}");
        }
    }
}

#[test]
fn a_shared_band_stays_when_one_of_its_reactions_goes() {
    let (comp, fx, graph) = wired(Reaction::Pulse);
    let band = live(&graph, fx.id, "scale_x").unwrap().band;
    let ask = Ask {
        reaction: Reaction::Bounce,
        hearing: Hearing::Band(band),
        amount: None,
        at: 0.0,
    };
    let both = react(&comp, &graph, &fx, &["rotation"], ask).unwrap();
    assert!(live(&both, fx.id, "rotation").unwrap().shared);
    let left = remove(&both, fx.id, "scale_x").unwrap();
    assert!(live(&left, fx.id, "scale_x").is_none());
    let now = live(&left, fx.id, "rotation").unwrap();
    assert_eq!((now.band, now.shared), (band, false));
}

#[test]
fn a_bent_shape_is_kept_drawn_and_refused_when_it_does_not_start_and_end_in_place() {
    let (_, fx, graph) = wired(Reaction::Shape);
    let curves = |graph: &LayerGraph| live(graph, fx.id, "scale_x").unwrap().curves.unwrap();
    let [attack, mut release] = curves(&graph);
    if let Animation::Keyframed(keys) = &mut release.animation {
        keys[0].interp_out = crate::anim::SideInterp::Hold;
    }
    let bent = bend(&graph, fx.id, "scale_y", Side::Release, &release).unwrap();
    assert_eq!(curves(&bent), [attack.clone(), release]);
    assert!(bend(&graph, fx.id, "scale_x", Side::Release, &attack).is_err());
    let (_, fx, pulse) = wired(Reaction::Pulse);
    assert!(bend(&pulse, fx.id, "scale_x", Side::Attack, &attack).is_err());
}

#[test]
fn a_box_that_feeds_a_second_row_keeps_its_own_number() {
    let (_, fx, mut graph) = wired(Reaction::Pulse);
    let into = |port: &str| InputRef::Param {
        node: NodeRef::Effect(fx.id),
        port: port.to_owned(),
    };
    let wire = graph.edges.iter().find(|e| e.to == into("scale_x"));
    let mut second = wire.unwrap().clone();
    let OutputRef::Driver { node, .. } = second.from.clone() else {
        unreachable!("a driver feeds the row");
    };
    assert!(adds(&graph, graph.node(node).unwrap()));
    second.to = into("rotation");
    graph.edges.push(second);
    assert!(!adds(&graph, graph.node(node).unwrap()));
    assert_eq!(live(&graph, fx.id, "scale_x").unwrap().reaction, None);
}
