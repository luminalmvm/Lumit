use super::Pass;
use crate::comp_graph::CompGraph;
use crate::fx::effects::template::{self, Held};
use crate::graph::{InputRef, NodeRef, OutputRef};
use crate::model::{Composition, EffectInstance, Layer};
use crate::reactions::retime::relink;
use crate::template::{Control, Target};

impl Pass<'_> {
    pub(super) fn connections(&self, layer: &mut Layer) {
        self.reference(&mut layer.parent);
        if let Some(matte) = &mut layer.matte {
            self.link(&mut matte.layer);
        }
        if let Some(duck) = &mut layer.duck {
            self.link(&mut duck.behind);
        }
        self.reference(&mut layer.audio_routes.output);
        for send in &mut layer.audio_routes.sends {
            self.link(&mut send.bus);
        }
        for side in &mut layer.audio_routes.sidechains {
            self.link(&mut side.source);
            self.link(&mut side.effect);
        }

        self.stack_connections(&mut layer.graph);
        relink(layer.retime.as_mut(), &mut |value| self.value(value));
    }

    pub(super) fn stack_connections(&self, graph: &mut crate::graph::LayerGraph) {
        let endpoint = |node: &mut NodeRef| match node {
            NodeRef::Driver(id) | NodeRef::Effect(id) => self.link(id),
            NodeRef::Source | NodeRef::Out => {}
        };
        for edge in &mut graph.edges {
            match &mut edge.from {
                OutputRef::Driver { node, .. } => self.link(node),
                OutputRef::EffectData { effect, .. }
                | OutputRef::EffectOutput { effect }
                | OutputRef::EffectKey { effect } => self.link(effect),
                OutputRef::SourceMatte => {}
            }
            match &mut edge.to {
                InputRef::Param {
                    node: NodeRef::Source,
                    port,
                } => crate::reactions::shapes::relink(port, |id| self.link(id)),
                InputRef::Param { node, .. } => endpoint(node),
                InputRef::Matte { effect } => self.link(effect),
            }
        }
        for node in graph
            .layout
            .iter_mut()
            .map(|pair| &mut pair.0)
            .chain(graph.widths.iter_mut().map(|pair| &mut pair.0))
            .chain(&mut graph.exposed)
            .chain(graph.groups.iter_mut().flat_map(|group| &mut group.members))
            .chain(&mut graph.looks.collapsed)
            .chain(graph.looks.colours.iter_mut().map(|pair| &mut pair.0))
        {
            endpoint(node);
        }
        for tie in &mut graph.ties {
            tie.retarget(|id| self.link(id));
        }
    }

    pub(super) fn graph(&self, graph: &mut CompGraph) {
        for edge in &mut graph.edges {
            self.link(&mut edge.from);
            self.link(&mut edge.to);
        }
        for id in graph
            .layout
            .iter_mut()
            .map(|pair| &mut pair.0)
            .chain(graph.widths.iter_mut().map(|pair| &mut pair.0))
            .chain(&mut graph.exposed)
            .chain(graph.groups.iter_mut().flat_map(|group| &mut group.members))
            .chain(&mut graph.looks.collapsed)
            .chain(graph.looks.colours.iter_mut().map(|pair| &mut pair.0))
        {
            self.link(id);
        }
        for tie in &mut graph.ties {
            tie.retarget(|id| self.link(id));
        }
    }

    fn target(&self, target: &mut Target) {
        let layer = match target {
            Target::Param { layer, effect, .. }
            | Target::ParamPoint { layer, effect, .. }
            | Target::EffectOn { layer, effect } => {
                self.link(effect);
                layer
            }
            Target::Shape { layer, item, .. } => {
                self.link(item);
                layer
            }
            Target::Mask { layer, mask, .. } => {
                self.link(mask);
                layer
            }
            Target::Transform { layer, .. }
            | Target::Text { layer }
            | Target::Font { layer }
            | Target::TextRow { layer, .. }
            | Target::Visible { layer }
            | Target::Volume { layer }
            | Target::Source { layer, .. }
            | Target::Copy { layer, .. } => layer,
        };
        self.link(layer);
    }

    fn control(&self, control: &mut Control) {
        self.target(&mut control.target);
        for setting in control.looks.iter_mut().flatten() {
            self.target(&mut setting.target);
        }
    }

    pub(super) fn controls(&self, comp: &mut Composition) {
        if let Some(mut angles) = comp.multicam() {
            self.reference(&mut angles.picture);
            self.reference(&mut angles.sound);
            comp.set_multicam(Some(&angles));
        }
        if let Some(mut template) = comp.template() {
            for c in &mut std::sync::Arc::make_mut(&mut template).controls {
                self.control(c);
            }
            comp.set_template(Some(&template));
        }
    }

    pub(super) fn bound_controls(&self, fx: &mut EffectInstance) {
        if fx.effect.match_name != template::MATCH_NAME {
            return;
        }
        let Some(value) = fx.extra.get(template::EXTRA_KEY) else {
            return;
        };
        let Ok(mut held) = serde_json::from_value::<Held>(value.clone()) else {
            return;
        };
        for control in &mut held.controls {
            self.control(control);
        }
        for (_, value) in &mut held.live {
            self.value(value);
        }
        template::set_held(fx, &held);
    }
}
