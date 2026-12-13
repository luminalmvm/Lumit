use super::*;

impl CompositionReference {
    #[frb(ignore)]
    pub(super) fn preview_frame(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
    ) -> RenderCompRequestWithPreview {
        RenderCompRequestWithPreview {
            comp: self.clone(),
            frame,
            scale,
            layer: Some(layer),
            graph_instances: None,
            effects: None,
            drivers: None,
            transform: None,
            text: None,
            paint: None,
            contents: None,
            masks: None,
            clip_retime: None,
            clip_span: None,
            solid: None,
            retime: None,
        }
    }
}
