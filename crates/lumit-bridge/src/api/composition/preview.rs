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
            solid: None,
            retime: None,
        }
    }

    #[frb(sync)]
    pub fn render_frame_with_preview(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        effects: Vec<BridgeEffectInstance>,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            effects: Some(effects.iter().map(|i| i.get_effects()).collect()),
            ..self.preview_frame(frame, scale, layer)
        }))
    }

    #[frb(sync)]
    pub fn render_frame_with_driver_preview(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        drivers: Vec<BridgeEffectInstance>,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            drivers: Some(drivers.iter().map(|i| i.get_effects()).collect()),
            ..self.preview_frame(frame, scale, layer)
        }))
    }

    #[frb(sync)]
    pub fn render_frame_with_clip_retime(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        clip: Uuid,
        retime: crate::api::effect::BridgeScalar,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            clip_retime: Some((clip, retime)),
            ..self.preview_frame(frame, scale, layer)
        }))
    }

    #[frb(sync)]
    pub fn render_frame_with_retime(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        retime: crate::api::effect::BridgeScalar,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            retime: Some(retime),
            ..self.preview_frame(frame, scale, layer)
        }))
    }

    #[frb(sync)]
    pub fn render_frame_with_transform_preview(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        transform: crate::api::layer::BridgeTransform,
        clip: Option<Uuid>,
    ) -> Result<(), BridgeError> {
        if let Some(clip) = clip {
            let staged = layer.placement_preview(clip, &transform)?;
            return self.render_frame_with_preview(frame, scale, layer, staged);
        }
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            transform: Some(transform),
            ..self.preview_frame(frame, scale, layer)
        }))
    }

    #[frb(sync)]
    pub fn render_frame_with_text_preview(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        document: crate::api::assets::BridgeTextDocument,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            text: Some(document),
            ..self.preview_frame(frame, scale, layer)
        }))
    }

    #[frb(sync)]
    pub fn render_frame_with_paint_preview(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        strokes: Vec<crate::api::layer::BridgeStroke>,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            paint: Some(strokes),
            ..self.preview_frame(frame, scale, layer)
        }))
    }

    #[frb(sync)]
    pub fn render_frame_with_shape_preview(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        contents: Vec<crate::api::shape::BridgeShapeEntry>,
        transform: Option<crate::api::layer::BridgeTransform>,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            transform,
            contents: Some(contents),
            ..self.preview_frame(frame, scale, layer)
        }))
    }

    #[frb(sync)]
    pub fn render_frame_with_mask_preview(
        &self,
        frame: u64,
        scale: f32,
        layer: LayerReference,
        masks: Vec<crate::api::layer::BridgeMask>,
    ) -> Result<(), BridgeError> {
        self.dispatch(RenderCompWithPreview(RenderCompRequestWithPreview {
            masks: Some(masks),
            ..self.preview_frame(frame, scale, layer)
        }))
    }
}
