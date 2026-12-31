use super::*;

impl BridgeTextDocument {
    #[frb(ignore)]
    pub(crate) fn read(
        document: &lumit_core::model::TextDocument,
        offset: lumit_core::time::Rational,
    ) -> Self {
        BridgeTextDocument {
            text: document.text.clone(),
            expression: document.expression.clone(),
            keys: crate::api::text_keys::read(document.keys.as_deref(), offset),
            number: crate::api::text_keys::read_number(document.number.as_deref(), offset),
            size: document.size,
            fill: colour_of(document.fill),
            path: document.path,
            path_offset: BridgeScalar::read_at(&document.path_offset, offset),
            animators: document
                .animators
                .iter()
                .map(|a| animators::read_animator(a, offset))
                .collect(),
            style: read_style(&document.style),
            paragraph: read_paragraph(&document.paragraph),
        }
    }
}

impl LayerReference {
    #[frb(sync)]
    pub fn get_text(&self) -> Result<Option<BridgeTextDocument>, BridgeError> {
        let layer = self.item()?;
        let offset = layer.start_offset.0;
        if lumit_core::captions::titles::is_row(&layer) {
            let text = lumit_core::captions::titles::template(&*self.document()?, &layer)
                .ok_or(BridgeError::NotCaptions)?;
            return Ok(Some(BridgeTextDocument::read(&text, offset)));
        }
        let lumit_core::model::LayerKind::Text { document } = layer.kind else {
            return Ok(None);
        };
        Ok(Some(BridgeTextDocument::read(&document, offset)))
    }

    #[frb(sync)]
    pub fn save_text_placement(&self) -> Result<String, BridgeError> {
        crate::captioning::placement::save(self)
    }

    #[frb(sync)]
    pub fn apply_text_placement(
        &self,
        document: BridgeTextDocument,
        placement: String,
    ) -> Result<(), BridgeError> {
        let offset = self.item()?.start_offset.0;
        let text = text_document_of(document, offset)?;
        self.write_text(
            text,
            Some(crate::captioning::placement::Placement::read(&placement)?),
        )
    }

    #[frb(sync)]
    pub fn set_text(&self, document: BridgeTextDocument) -> Result<(), BridgeError> {
        let offset = self.item()?.start_offset.0;
        self.put_text_held(text_document_of(document, offset)?)
    }

    #[frb(ignore)]
    pub(crate) fn put_text_held(
        &self,
        after: lumit_core::model::TextDocument,
    ) -> Result<(), BridgeError> {
        self.write_text(after, None)
    }

    #[frb(ignore)]
    fn write_text(
        &self,
        mut after: lumit_core::model::TextDocument,
        placement: Option<crate::captioning::placement::Placement>,
    ) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let placement_ops = placement
            .map(|p| p.edits(self, &layer, &mut after))
            .transpose()?;
        if lumit_core::captions::titles::is_row(&layer) {
            use crate::captioning::titles_edit::{style_with, Scope};
            return style_with(
                self,
                Some(after),
                Scope::Defaults,
                placement_ops.unwrap_or_default(),
            );
        }
        let lumit_core::model::LayerKind::Text { document: before } = &layer.kind else {
            return Err(BridgeError::NotText);
        };
        after.extra.clone_from(&before.extra);
        let after = crate::expr_notes::keep(before, after);
        let mut ops = if let Some(ops) = placement_ops {
            ops
        } else {
            let shift = lumit_text::restyle::shift(before, &after);
            let comp = self.composition()?;
            lumit_text::restyle::moves(&comp, self.layer_id, shift)
                .into_iter()
                .map(
                    |(layer, prop, p)| lumit_core::ops::Op::SetTransformProperty {
                        comp: self.comp_id,
                        layer,
                        prop,
                        animation: p.animation,
                    },
                )
                .collect()
        };
        let set = lumit_core::ops::Op::SetTextDocument {
            comp: self.comp_id,
            layer: self.layer_id,
            document: after,
            graph: None,
        };
        if ops.is_empty() {
            return self.commit(set);
        }
        ops.insert(0, set);
        self.commit(lumit_core::ops::Op::Batch { ops })
    }

    #[frb(sync)]
    pub fn set_text_placed(
        &self,
        document: BridgeTextDocument,
        anchor_x: f64,
        anchor_y: f64,
        position_x: f64,
        position_y: f64,
    ) -> Result<(), BridgeError> {
        use lumit_core::model::TransformProp;
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Text { document: before } = layer.kind else {
            return Err(BridgeError::NotText);
        };
        let offset = layer.start_offset.0;
        let mut after = text_document_of(document, offset)?;
        after.extra.clone_from(&before.extra);
        let after = crate::expr_notes::keep(&before, after);
        let mut ops = vec![lumit_core::ops::Op::SetTextDocument {
            comp: self.comp_id,
            layer: self.layer_id,
            document: after,
            graph: None,
        }];
        for (prop, value) in [
            (TransformProp::AnchorX, anchor_x),
            (TransformProp::AnchorY, anchor_y),
            (TransformProp::PositionX, position_x),
            (TransformProp::PositionY, position_y),
        ] {
            ops.push(lumit_core::ops::Op::SetTransformProperty {
                comp: self.comp_id,
                layer: self.layer_id,
                prop,
                animation: BridgeScalar::Static(value).animation_at(offset)?,
            });
        }
        self.commit(lumit_core::ops::Op::Batch { ops })
    }

    #[frb(sync)]
    pub fn create_points_from_text(&self) -> Result<LayerReference, BridgeError> {
        let comp = self.composition()?;
        let layer = self.item()?;
        let lumit_core::model::LayerKind::Text { .. } = layer.kind else {
            return Err(BridgeError::NotText);
        };
        let index = comp
            .layers
            .iter()
            .position(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;

        let mut instance = lumit_core::fx::builtins::instantiate_for_raster(
            "emit_from_image",
            f64::from(comp.width),
            f64::from(comp.height),
        )
        .ok_or(BridgeError::UnknownEffectName)?;

        let mut copy = layer.clone();
        copy.id = Uuid::now_v7();
        copy.name = format!("{} points", layer.name);
        for effect in &mut copy.effects {
            effect.id = Uuid::now_v7();
        }
        lumit_core::grade::versions::respawn(&mut copy.grade_versions);

        lumit_core::fx::builtins::point_self_layer_params_at(&mut instance, copy.id);
        copy.effects.push(instance);
        crate::edits::solo_on_arrival(&mut copy, comp.layers.iter());

        let new_id = copy.id;
        self.commit(lumit_core::ops::Op::AddLayer {
            comp: self.comp_id,
            index,
            layer: Box::new(copy),
        })?;
        Ok(LayerReference::new(self.project_id, self.comp_id, new_id))
    }
}
