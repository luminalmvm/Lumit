use super::*;
use lumit_core::model::{EffectInstance, TransformProp};
use lumit_core::preset_parts::{PresetParts, ROWS};
use lumit_core::sequence::effect_stack::is_transform_crop;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Placement {
    #[serde(flatten)]
    parts: PresetParts,
    crop: Option<EffectInstance>,
    width: f64,
    height: f32,
    track_corner: Option<(f64, f64)>,
}

fn start(layer: &Layer) -> Result<Rational, BridgeError> {
    layer
        .in_point
        .0
        .checked_sub(layer.start_offset.0)
        .map_err(|_| BridgeError::InvalidTime)
}

fn track_corner(layer: &Layer, comp: &Composition, text: &TextDocument) -> Option<(f64, f64)> {
    let y = titles::baseline(layer)?;
    if let Some((ax, ay)) = lumit_text::restyle::caption_centre(text) {
        return Some((ax - f64::from(comp.width) * 0.5, ay - y));
    }
    titles::art_corner(layer)
}

pub(crate) fn save(target: &LayerReference) -> Result<String, BridgeError> {
    let layer = target.item()?;
    let comp = target.composition()?;
    let template;
    let text = if let LayerKind::Text { document } = &layer.kind {
        document
    } else {
        template = titles::template(&*target.document()?, &layer).ok_or(BridgeError::NotText)?;
        &template
    };
    let canvas = (f64::from(comp.width), f64::from(comp.height));
    let mut placement = Placement {
        parts: PresetParts::from_transform(&layer.transform, canvas, canvas),
        crop: layer.effects.iter().find(|e| is_transform_crop(e)).cloned(),
        width: text.paragraph.box_width,
        height: text.paragraph.box_height,
        track_corner: track_corner(&layer, &comp, text),
    };
    placement.shift(
        Rational::ZERO
            .checked_sub(start(&layer)?)
            .map_err(|_| BridgeError::InvalidTime)?,
    );
    serde_json::to_string(&placement).map_err(|_| BridgeError::InvalidPreset)
}

impl Placement {
    pub(crate) fn read(json: &str) -> Result<Self, BridgeError> {
        let saved: Self = serde_json::from_str(json).map_err(|_| BridgeError::InvalidPreset)?;
        if saved.crop.as_ref().is_some_and(|e| !is_transform_crop(e))
            || !saved.parts.animators.is_empty()
            || !saved.parts.transform.iter().map(|row| row.prop).eq(ROWS)
            || !matches!(saved.parts.transform_space, Some([(a,b),(w,h)]) if a > 0. && b > 0. && w > 0. && h > 0.)
            || saved.width < 0.
            || saved.height < 0.
            || !saved.height.is_finite()
        {
            return Err(BridgeError::InvalidPreset);
        }
        Ok(saved)
    }

    fn shift(&mut self, delta: Rational) {
        if delta != Rational::ZERO {
            self.parts.shift_keys(delta);
            lumit_core::preset::shift_keys(self.crop.as_mut_slice(), delta);
        }
    }

    pub(super) fn fit(&mut self, comp: &Composition, text: &mut TextDocument) {
        let canvas = (f64::from(comp.width), f64::from(comp.height));
        if let Some([_, (w, h)]) = self.parts.transform_space {
            text.paragraph.box_width = self.width * canvas.0 / w;
            text.paragraph.box_height = (f64::from(self.height) * canvas.1 / h) as f32;
            if let Some((x, y)) = &mut self.track_corner {
                *x *= canvas.0 / w;
                *y *= canvas.1 / h;
            }
        }
        self.parts.fit_transform(canvas, canvas);
    }

    fn offset_anchor(&mut self, offset: (f64, f64)) -> Result<(), BridgeError> {
        for key in &mut self.parts.transform {
            let by = match key.prop {
                TransformProp::AnchorX => offset.0,
                TransformProp::AnchorY => offset.1,
                _ => continue,
            };
            key.animation = lumit_core::anim::remapped(&key.animation, 1., by)
                .ok_or(BridgeError::InvalidPreset)?;
        }
        Ok(())
    }

    fn effects(&mut self, layer: &Layer) -> Option<Vec<EffectInstance>> {
        let old = layer.effects.iter().find(|e| is_transform_crop(e));
        if old.is_none() && self.crop.is_none() {
            return None;
        }
        let mut effects = layer.effects.clone();
        effects.retain(|e| !is_transform_crop(e));
        if let Some(mut crop) = self.crop.take() {
            crop.id = old.map_or_else(Uuid::now_v7, |e| e.id);
            effects.insert(0, crop);
        }
        Some(effects)
    }

    pub(crate) fn edits(
        mut self,
        target: &LayerReference,
        layer: &Layer,
        text: &mut TextDocument,
    ) -> Result<Vec<Op>, BridgeError> {
        let comp = target.composition()?;
        self.fit(&comp, text);
        self.shift(start(layer)?);
        if let Some(corner) = self.track_corner {
            if !titles::is_row(layer) {
                self.offset_anchor(corner)?;
            }
        } else if let Some((mut x, mut y)) = track_corner(layer, &comp, text) {
            if text.paragraph.box_width <= 0. || text.paragraph.box_height <= 0. {
                let before =
                    titles::template(&*target.document()?, layer).ok_or(BridgeError::NotText)?;
                let (dx, dy) = lumit_text::restyle::shift(&before, text);
                x += dx;
                y += dy;
            }
            self.offset_anchor((-x, -y))?;
        }
        let mut ops = Vec::new();
        if let Some(effects) = self.effects(layer) {
            ops.push(lumit_core::fx::effects::depth_points::set_effects(
                &target.document()?,
                &comp,
                layer,
                effects,
            ));
        }
        ops.extend(
            self.parts
                .transform
                .into_iter()
                .map(|row| Op::SetTransformProperty {
                    comp: comp.id,
                    layer: layer.id,
                    prop: row.prop,
                    animation: row.animation,
                }),
        );
        Ok(ops)
    }

    fn initialise(mut self, layer: &mut Layer) -> Result<(), BridgeError> {
        self.shift(start(layer)?);
        if let Some(effects) = self.effects(layer) {
            layer.effects = effects;
        }
        for row in self.parts.transform {
            let property = layer
                .transform
                .get_mut(row.prop)
                .ok_or(BridgeError::InvalidPreset)?;
            property.animation = row.animation;
        }
        Ok(())
    }

    pub(super) fn create(
        self,
        row: &mut Layer,
        items: &mut [lumit_core::model::ProjectItem],
    ) -> Result<(), BridgeError> {
        if self.track_corner.is_some() {
            return self.initialise(row);
        }
        for item in items {
            if let lumit_core::model::ProjectItem::Composition(art) = item {
                let text = Arc::make_mut(art)
                    .layers
                    .first_mut()
                    .ok_or(BridgeError::NotText)?;
                self.clone().initialise(text)?;
            }
        }
        Ok(())
    }
}
