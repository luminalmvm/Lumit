use super::*;

impl CompositionReference {
    #[frb(sync)]
    pub fn get_model(&self) -> Result<BridgeCompModel, BridgeError> {
        let proj = self.project()?;
        let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        let Some(lumit_core::model::ProjectItem::Composition(comp)) = doc.item(self.id) else {
            return Err(BridgeError::InvalidComp);
        };
        Ok(BridgeCompModel {
            duration_frames: comp
                .frame_rate
                .frame_at(lumit_core::time::CompTime(comp.duration.0)),
            fps: comp.frame_rate.fps(),
            fps_num: comp.frame_rate.num(),
            fps_den: comp.frame_rate.den(),
            start_frame: comp.frame_rate.frame_at(comp.start_timecode()),
            motion_blur_enabled: comp.motion_blur.enabled,
            background: comp.background.0,
            is_node_graph: comp.graph.is_some(),
            graph_boxes: comp
                .graph
                .iter()
                .flat_map(|graph| graph.nodes.iter())
                .filter_map(|node| match node {
                    lumit_core::comp_graph::GraphNode::Fx(instance) => Some(instance),
                    _ => None,
                })
                .map(|instance| {
                    crate::api::effect::read_instance_info(
                        &crate::api::effect::with_live_inputs(instance, &doc),
                        lumit_core::time::Rational::ZERO,
                        false,
                    )
                })
                .collect(),
            layers: comp
                .layers
                .iter()
                .map(|layer| {
                    let read = |layer: &lumit_core::model::Layer| {
                        crate::api::layer::read_layer_info(self.project, &state, &doc, comp, layer)
                    };
                    let cut_info = crate::editorial_placement::layer(layer)?
                        .as_ref()
                        .map(|row| Box::new(read(row)));
                    Ok(BridgeLayerEntry {
                        layer: LayerReference::new(self.project, self.id, layer.id),
                        info: read(layer),
                        cut_info,
                    })
                })
                .collect::<Result<_, BridgeError>>()?,
            groups: groups::read_groups(comp),
        })
    }
}
