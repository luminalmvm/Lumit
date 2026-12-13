use super::super::*;
use lumit_core::anim::Property;
use lumit_core::model::{Document, LinearColour, TransformGroup};
use lumit_core::shape::{modifier::ShapeEntry, primitive::ShapePrimitive, ShapeItem};
use lumit_core::template::{author, ShapeRow, Target, Template};

pub(crate) mod native;

#[frb(non_opaque)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BridgeGraphic {
    Title,
    Rectangle,
}

#[frb(non_opaque)]
#[derive(Clone)]
pub struct BridgeGraphicPlacement {
    pub layer: LayerReference,
    pub clip: Uuid,
}

fn rectangle(comp: &Composition, name: &str) -> (Layer, Uuid) {
    let (w, h) = (f64::from(comp.width) * 0.5, f64::from(comp.height) * 0.2);
    let zero = Property::zero;
    let primitive = ShapePrimitive {
        kind: 0,
        width: Property::fixed(w),
        height: Property::fixed(h),
        position_x: zero(),
        position_y: zero(),
        roundness: zero(),
        points: Property::fixed(5.0),
        rotation: zero(),
        outer_radius: zero(),
        inner_radius: zero(),
        outer_roundness: zero(),
        inner_roundness: zero(),
        extra: Default::default(),
    };
    let mut item = ShapeItem::filled(name, primitive.path_at(0.0), LinearColour([1.0; 4]));
    item.primitive = Some(primitive);
    let id = item.id;
    let layer = crate::edits::base_layer(
        name.into(),
        LayerKind::Shape {
            contents: vec![ShapeEntry::Item(item)],
        },
        comp.duration.0,
        TransformGroup {
            position_x: Property::fixed(f64::from(comp.width) * 0.5 - w * 0.5),
            position_y: Property::fixed(f64::from(comp.height) * 0.5 - h * 0.5),
            ..Default::default()
        },
    );
    (layer, id)
}

fn graphic_source(
    doc: &Document,
    host: &Composition,
    mut settings: BridgeCompSettings,
    graphic: BridgeGraphic,
    name: String,
    length: Rational,
) -> Result<(Uuid, Vec<Op>), BridgeError> {
    let tag = match graphic {
        BridgeGraphic::Title => "title",
        BridgeGraphic::Rectangle => "rectangle",
    };
    for item in &doc.items {
        let ProjectItem::Composition(c) = item else {
            continue;
        };
        if c.id != host.id
            && c.extra.get("cut_graphic").and_then(|v| v.as_str()) == Some(tag)
            && c.width == host.width
            && c.height == host.height
            && c.frame_rate == host.frame_rate
            && c.duration.0 >= length
            && c.is_template()
        {
            return Ok((c.id, Vec::new()));
        }
    }
    let duration = host.duration.0.max(length);
    settings.duration = BridgeRational {
        num: duration.num(),
        den: duration.den(),
    };
    settings.background = [0.0; 4];
    let (id, mut ops) = ProjectReference::new_comp_ops(doc, name.clone(), Some(settings), None)?;
    let source = ops
        .iter_mut()
        .find_map(|op| match op {
            Op::AddItem { item, .. } => match item.as_mut() {
                ProjectItem::Composition(c) if c.id == id => Some(c),
                _ => None,
            },
            _ => None,
        })
        .ok_or(BridgeError::InvalidComp)?;
    let controls = match graphic {
        BridgeGraphic::Title => {
            let layer = crate::api::composition::text::starter(source, name);
            let id = layer.id;
            source.layers.push(layer);
            vec![("Text", Target::Text { layer: id })]
        }
        BridgeGraphic::Rectangle => {
            let (layer, item) = rectangle(source, &name);
            let id = layer.id;
            source.layers.push(layer);
            [
                ("Fill", ShapeRow::Fill),
                ("Width", ShapeRow::Width),
                ("Height", ShapeRow::Height),
                ("Roundness", ShapeRow::Roundness),
            ]
            .into_iter()
            .map(|(label, value)| {
                (
                    label,
                    Target::Shape {
                        layer: id,
                        item,
                        value,
                    },
                )
            })
            .collect()
        }
    };
    let mut template = Template::default();
    for (label, target) in controls {
        let mut control =
            author::control_for(doc, source, target, label).ok_or(BridgeError::InvalidLayer)?;
        control.id = template.free_id(label);
        if graphic == BridgeGraphic::Title {
            control.font = true;
            control.size = true;
            control.colour = true;
        }
        template.controls.push(control);
    }
    source.set_template(Some(&template));
    source.extra.insert("cut_graphic".into(), tag.into());
    Ok((id, ops))
}

impl Edit<'_> {
    pub(super) fn overlay_row(
        &mut self,
        target: Option<Uuid>,
        at: Rational,
        end: Rational,
    ) -> Result<usize, BridgeError> {
        self.overlay_row_for_size(target, at, end, self.comp.width, self.comp.height)
    }

    pub(in crate::api::cut) fn overlay_row_for_size(
        &mut self,
        target: Option<Uuid>,
        at: Rational,
        end: Rational,
        width: u32,
        height: u32,
    ) -> Result<usize, BridgeError> {
        let target_index = match target {
            Some(id) => self
                .comp
                .layers
                .iter()
                .position(|l| l.id == id)
                .ok_or(BridgeError::InvalidLayer)?,
            None => 0,
        };
        let target_index = if self
            .comp
            .layers
            .get(target_index)
            .is_some_and(|l| l.audio_only)
        {
            self.comp
                .layers
                .iter()
                .position(|l| !l.audio_only)
                .unwrap_or(0)
        } else {
            target_index
        };
        let vacant = |r: usize| {
            let row = &self.rows[r];
            !row.audio_only && !row.locked && !row.clips.iter().any(|c| covers(c, at, end))
        };
        if let Some(row) = target.and_then(|id| self.row_of(id)).filter(|&r| vacant(r)) {
            return Ok(row);
        }
        let available = self
            .comp
            .layers
            .iter()
            .take(target_index.saturating_add(1))
            .rev()
            .filter(|layer| {
                layer.switches.visible && !layer.is_adjustment() && layer.matte.is_none()
            })
            .filter_map(|l| self.row_of(l.id))
            .find(|&r| vacant(r));
        if let Some(r) = available {
            return Ok(r);
        }
        let r = self.add_row(None, false, f64::from(width), f64::from(height));
        self.rows[r].at = target_index;
        Ok(r)
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_insert_graphic(
        &self,
        graphic: BridgeGraphic,
        name: String,
        target: Option<Uuid>,
        start_frame: i64,
        end_frame: Option<i64>,
        template: Option<Uuid>,
    ) -> Result<BridgeGraphicPlacement, BridgeError> {
        let settings = self.get_settings()?;
        let mut made = None;
        let result = cut(self, |mut edit| {
            if edit.comp.graph.is_some() {
                return Err(BridgeError::InvalidComp.into());
            }
            let at = edit.time(start_frame.max(0))?;
            let doc = self.document()?;
            let default_end = at.checked_add(Rational::new(5, 1)?)?;
            let mut end = match end_frame {
                Some(frame) => edit.time(frame)?,
                None => edit.time(edit.comp.frame_rate.nearest_frame_at(CompTime(default_end)))?,
            };
            let source = if let Some(id) = template {
                let inner = doc
                    .comp(id)
                    .filter(|c| c.is_template() && c.id != edit.comp.id)
                    .ok_or(BridgeError::InvalidComp)?;
                if end_frame.is_none() && inner.template_timing().is_none() {
                    end = at.checked_add(inner.duration.0)?;
                }
                id
            } else {
                let length = end.checked_sub(at)?;
                let (id, ops) = graphic_source(&doc, &edit.comp, settings, graphic, name, length)?;
                edit.first = ops;
                id
            };
            let length = end.checked_sub(at)?;
            if length <= Rational::ZERO {
                return Err(BridgeError::InvalidTime.into());
            }
            let r = edit.overlay_row(target, at, end)?;
            let mut clip = Clip::new(ClipSource::Comp(source), Rational::ZERO, length, at, length);
            if let Some(inner) = template.and_then(|id| doc.comp(id)) {
                if inner.template_timing().is_none() && inner.duration.0 != length {
                    let original = Clip::new(
                        ClipSource::Comp(source),
                        Rational::ZERO,
                        inner.duration.0,
                        at,
                        inner.duration.0,
                    );
                    clip = original
                        .stretched(at, end)
                        .ok_or(BridgeError::InvalidTime)?;
                }
            }
            made = Some(BridgeGraphicPlacement {
                layer: LayerReference::new(self.project_id(), self.id(), edit.rows[r].id),
                clip: clip.id,
            });
            edit.rows[r].clips.push(clip);
            edit.commit()
        })?;
        made.filter(|_| result == BridgeCutResult::Done)
            .ok_or(BridgeError::InvalidLayer)
    }
}
