use super::*;

impl CompositionReference {
    #[frb(sync)]
    pub fn render_frame_with_graph_preview(
        &self,
        frame: u64,
        scale: f32,
        instances: Vec<BridgeEffectInstance>,
        within: Option<CompositionReference>,
    ) -> Result<(), BridgeError> {
        let viewer = within.as_ref().unwrap_or(self);
        if viewer.project_id() != self.project_id() {
            return Err(BridgeError::InvalidProject);
        }
        viewer.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            comp: viewer.clone(),
            frame,
            scale,
            layer: None,
            occurrence: None,
            graph_instances: Some((
                self.id(),
                instances.iter().map(|i| i.get_effects()).collect(),
            )),
            effects: None,
            drivers: None,
            transform: None,
            text: None,
            paint: None,
            contents: None,
            masks: None,
            clip_retime: None,
            solid: None,
            retime: None,
        }))
    }
}
