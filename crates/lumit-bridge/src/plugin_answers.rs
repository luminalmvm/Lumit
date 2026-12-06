use lumit_core::model::EffectInstance;

pub(crate) fn settle(before: &[EffectInstance], after: &mut [EffectInstance]) {
    #[cfg(not(target_arch = "wasm32"))]
    lumit_ofx::def::settling::in_background(landing::land, || {
        lumit_core::fx::settle::settle(before, after);
    });
    #[cfg(target_arch = "wasm32")]
    lumit_core::fx::settle::settle(before, after);
}

#[cfg(not(target_arch = "wasm32"))]
mod landing {
    use lumit_core::comp_graph::GraphNode;
    use lumit_core::model::{Composition, EffectInstance, ProjectItem};
    use lumit_core::ops::Op;
    use lumit_ofx::def::settling::{Landing, Late};

    pub(super) fn land(late: &Late) -> Landing {
        let projects: Vec<_> = match crate::api::state::PROJECTS.read() {
            Ok(projects) => projects.values().cloned().collect(),
            Err(_) => return Landing::Gone,
        };
        for project in projects {
            let Ok(state) = project.write() else {
                continue;
            };
            let doc = state.store.snapshot();
            let found = doc.items.iter().find_map(|item| match item {
                ProjectItem::Composition(comp) => answered(comp, late),
                _ => None,
            });
            match found {
                Some(Ok(op)) => {
                    return match state.store.commit_into_last(op) {
                        Ok(_) => Landing::Kept,
                        Err(_) => Landing::Gone,
                    };
                }
                Some(Err(landing)) => return landing,
                None => {}
            }
        }
        if late.before.is_none() {
            Landing::NotYet
        } else {
            Landing::Gone
        }
    }

    fn answered(comp: &Composition, late: &Late) -> Option<Result<Op, Landing>> {
        for layer in &comp.layers {
            if let Some(kept) = kept(&layer.effects, late) {
                return Some(kept.map(|effects| Op::SetLayerEffects {
                    comp: comp.id,
                    layer: layer.id,
                    effects,
                }));
            }
        }
        for group in &comp.groups {
            if let Some(kept) = kept(&group.effects, late) {
                return Some(kept.map(|effects| Op::SetGroupEffects {
                    comp: comp.id,
                    group: group.id,
                    effects,
                }));
            }
        }
        let graph = comp.graph.as_ref()?;
        let held = graph.nodes.iter().find_map(|node| match node {
            GraphNode::Fx(fx) if fx.id == late.instance => Some(fx),
            _ => None,
        })?;
        if let Err(landing) = ready(held, late) {
            return Some(Err(landing));
        }
        let mut graph = graph.clone();
        for node in &mut graph.nodes {
            if let GraphNode::Fx(fx) = node {
                keep(fx, late);
            }
        }
        Some(Ok(Op::SetCompGraph {
            comp: comp.id,
            graph: Box::new(graph),
        }))
    }

    fn kept(list: &[EffectInstance], late: &Late) -> Option<Result<Vec<EffectInstance>, Landing>> {
        let held = list.iter().find(|fx| fx.id == late.instance)?;
        if let Err(landing) = ready(held, late) {
            return Some(Err(landing));
        }
        let mut list = list.to_vec();
        for fx in &mut list {
            keep(fx, late);
        }
        Some(Ok(list))
    }

    fn ready(held: &EffectInstance, late: &Late) -> Result<(), Landing> {
        if held.params == late.after {
            Ok(())
        } else if late.before.as_ref() == Some(&held.params) {
            Err(Landing::NotYet)
        } else {
            Err(Landing::Gone)
        }
    }

    fn keep(fx: &mut EffectInstance, late: &Late) {
        if fx.id == late.instance {
            lumit_core::fx::settle::keep(fx, late.answer.clone(), lumit_core::time::Rational::ZERO);
        }
    }
}
