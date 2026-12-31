//! Paste attributes, Vegas's Paste Event Attributes: the look of the clip
//! last copied given to other clips, which keep their media and their place.

use super::*;
use lumit_core::anim::{Animation, Keyframe, Property};
use lumit_core::group::retime::moment_shown;
use lumit_core::sequence::Fade;

/// A clip's map `length` long laid along `to`: each key at the same share of
/// the length, keeping its speed, starting from `to`'s own trim or ending
/// there. The map and the source moments it starts and ends on.
#[frb(ignore)]
fn laid(
    map: &Property,
    length: Rational,
    to: &Clip,
    lowest: Rational,
) -> Option<(Option<Property>, Rational, Rational)> {
    let k = to.place_duration.checked_div(length).ok()?;
    let animation = match &map.animation {
        Animation::Layered(_) => {
            let gain = k.to_f64();
            let first = map.value_at(0.0);
            let start = lowest.to_f64() + (first - map.value_at(length.to_f64())).max(0.0) * gain;
            let mut scaled =
                lumit_core::anim::remapped(&map.animation, gain, start - first * gain)?;
            scaled.map_clock(&mut |keys| {
                for key in keys {
                    key.time = key.time.checked_mul(k).ok()?;
                }
                Some(())
            })?;
            scaled
        }
        // A held frame holds `to`'s first.
        Animation::Static(_) => Animation::Static(to.source_in.to_f64()),
        Animation::Keyframed(keys) => {
            let (first, last) = (keys.first()?.value, keys.last()?.value);
            let start = lowest.to_f64() + (first - last).max(0.0) * k.to_f64();
            let mut laid = Vec::with_capacity(keys.len());
            for key in keys {
                laid.push(Keyframe {
                    time: key.time.checked_mul(k).ok()?,
                    // Times and values both scaled by `k`, so speeds stay.
                    value: start + (key.value - first) * k.to_f64(),
                    ..*key
                });
            }
            Animation::Keyframed(laid)
        }
        Animation::Expression(_) => return None,
    };
    let map = Property {
        animation,
        extra: map.extra.clone(),
    };
    let shown = |at: f64| Rational::from_f64_on_grid(map.value_at(at), Rational::FLICK_DEN).ok();
    let (start, end) = (shown(0.0)?, shown(to.place_duration.to_f64())?);
    Some((Some(map), start, end))
}

impl Edit<'_> {
    pub(super) fn nearest_frames(&self, length: Rational) -> Cut<Rational> {
        self.time(
            self.comp
                .frame_rate
                .nearest_frame_at(CompTime(length))
                .max(1),
        )
    }
}

use crate::api::layer::property_edit::PropertyEdit;
use lumit_core::model::{Document, EffectInstance, TextDocument, TransformProp};
use lumit_core::sequence::effect_stack::is_transform_crop;
use lumit_core::sequence::geometry::{PicturePlacement, Sizing};
use std::collections::{HashMap, HashSet};

mod choices;
mod transfer;

#[frb(opaque)]
pub struct AttributeCopy {
    project: Uuid,
    items: Vec<Item>,
}

#[frb(non_opaque)]
#[derive(Clone)]
pub struct BridgeAttributeTargets {
    pub clips: Vec<Uuid>,
    pub layers: Vec<Uuid>,
}

#[frb(non_opaque)]
pub struct BridgeAttributeRow {
    pub key: String,
    pub group: String,
    pub label: String,
    pub section: String,
    pub count: u32,
    pub modified: bool,
    pub animated: bool,
    pub matches: u32,
}

#[frb(non_opaque)]
pub struct BridgeAttributeSheet {
    pub rows: Vec<BridgeAttributeRow>,
    pub revision: u64,
    pub total: u32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum AttributeTiming {
    Preserve,
    Fit,
    End,
}
#[derive(Clone, Copy, PartialEq)]
pub enum AttributeMode {
    Append,
    Update,
    Replace,
}

#[frb(non_opaque)]
pub struct BridgeAttributeOptions {
    pub keys: Vec<String>,
    pub timing: AttributeTiming,
    pub animation: bool,
    pub mode: AttributeMode,
    pub matches: HashMap<String, u32>,
}

impl CompositionReference {
    #[frb(sync)]
    pub fn copy_attributes(
        &self,
        targets: BridgeAttributeTargets,
        frame: i64,
    ) -> Result<AttributeCopy, BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.id()).ok_or(BridgeError::InvalidComp)?;
        let clocks = GroupClocks::new(comp);
        let mut items = targets.read(self, &doc)?;
        for item in &mut items {
            item.sample = moment_shown(comp, &clocks, item.layer, frame)
                .ok_or(BridgeError::InvalidTime)?
                .0
                .checked_sub(item.start)
                .map_err(|_| BridgeError::InvalidTime)?;
        }
        Ok(AttributeCopy {
            project: self.project_id(),
            items,
        })
    }

    #[frb(sync)]
    pub fn attribute_sheet(
        &self,
        source: &AttributeCopy,
        targets: BridgeAttributeTargets,
    ) -> Result<BridgeAttributeSheet, BridgeError> {
        let (doc, revision) = self
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot_and_revision();
        let items = targets.read(self, &doc)?;
        Ok(BridgeAttributeSheet {
            rows: source.rows(self, &items)?,
            revision,
            total: items.len() as u32,
        })
    }

    #[frb(sync)]
    pub fn paste_selected_attributes(
        &self,
        source: &AttributeCopy,
        targets: BridgeAttributeTargets,
        revision: u64,
        options: BridgeAttributeOptions,
    ) -> Result<bool, BridgeError> {
        let change =
            ProjectReference::new(self.project_id()).begin_property_edit(Some(revision))?;
        let doc = change.snapshot(self.project_id())?;
        let items = targets.read(self, &doc)?;
        source.apply(self, &change, items, options)?;
        change.finish()
    }
}

type ResultOf<T> = Result<T, BridgeError>;

#[frb(ignore)]
struct Item {
    layer: Uuid,
    clip: Option<Clip>,
    artwork: Option<(Uuid, Uuid)>,
    start: Rational,
    origin: Rational,
    length: Rational,
    sample: Rational,
    sound: bool,
    locked: bool,
    picture: PicturePlacement,
    effects: Vec<EffectInstance>,
    masks: Vec<lumit_core::mask::Mask>,
    text: Option<TextDocument>,
    blend: Option<lumit_core::model::BlendMode>,
    gain: Property,
    volume: Property,
    pan: Property,
    fx: bool,
}

impl BridgeAttributeTargets {
    #[frb(ignore)]
    fn read(&self, host: &CompositionReference, doc: &Document) -> ResultOf<Vec<Item>> {
        let comp = doc.comp(host.id()).ok_or(BridgeError::InvalidComp)?;
        let mut ids: HashSet<_> = self.clips.iter().chain(&self.layers).copied().collect();
        let mut out = Vec::new();
        for layer in &comp.layers {
            if self.layers.contains(&layer.id) && ids.remove(&layer.id) {
                out.push(Item::read(host, doc, comp, layer, None)?);
            }
            if self.clips.is_empty() {
                continue;
            }
            if let LayerKind::Sequence { clips } = &layer.kind {
                for c in clips.iter().filter(|c| ids.remove(&c.id)) {
                    out.push(Item::read(host, doc, comp, layer, Some(c))?);
                }
            } else if ids.remove(&sequence::placement::layer_clip_id(layer.id)) {
                out.push(Item::read(host, doc, comp, layer, None)?);
            }
        }
        if !ids.is_empty() || out.is_empty() {
            return Err(BridgeError::StaleEdit);
        }
        Ok(out)
    }
}

impl Item {
    fn read(
        host: &CompositionReference,
        doc: &Document,
        comp: &Composition,
        layer: &Layer,
        clip: Option<&Clip>,
    ) -> ResultOf<Self> {
        let art = clip
            .and_then(Clip::artwork_source)
            .and_then(|id| doc.comp(id))
            .and_then(|c| Some((c, sequence::ownership::artwork_layer(c)?)));
        let native = art.map_or(layer, |(_, l)| l);
        let canvas = (comp.width as f64, comp.height as f64);
        let mut picture = if let Some(p) = clip
            .filter(|_| art.is_none())
            .and_then(|c| c.placement.as_deref())
        {
            p.clone()
        } else {
            let mut p = PicturePlacement::new(canvas, canvas, Sizing::Original);
            if let Some(c) = clip.filter(|c| {
                art.is_none() && !layer.audio_only && c.source != sequence::ClipSource::Adjustment
            }) {
                let size = LayerReference::new(host.project_id(), comp.id, layer.id)
                    .clip_picture_size(c.id)?;
                p = PicturePlacement::new(size, size, Sizing::Original);
            }
            if clip.is_none() || art.is_some() {
                if clip.is_none() && !matches!(layer.kind, LayerKind::Sequence { .. }) {
                    if let Some((w, h)) =
                        LayerReference::new(host.project_id(), comp.id, layer.id).source_size(layer)
                    {
                        p.source = (w as f64, h as f64);
                    }
                }
                p.transform = native.transform.clone();
            }
            p
        };
        if let Some(c) = clip.filter(|c| c.opacity != 1.) {
            picture.transform.opacity.animation.scale_values(c.opacity);
        }
        let (start, origin, length) = if let Some(c) = clip {
            let start = layer
                .start_offset
                .0
                .checked_add(c.place_start)
                .map_err(|_| BridgeError::InvalidTime)?;
            let origin = if art.is_some() {
                c.source_in
                    .checked_sub(native.start_offset.0)
                    .map_err(|_| BridgeError::InvalidTime)?
            } else {
                Rational::ZERO
            };
            (start, origin, c.place_duration)
        } else {
            (
                layer.in_point.0,
                layer
                    .in_point
                    .0
                    .checked_sub(layer.start_offset.0)
                    .map_err(|_| BridgeError::InvalidTime)?,
                layer
                    .out_point
                    .0
                    .checked_sub(layer.in_point.0)
                    .map_err(|_| BridgeError::InvalidTime)?,
            )
        };
        let text = match &native.kind {
            LayerKind::Text { document, .. } if clip.is_none() || art.is_some() => {
                Some(document.clone())
            }
            _ => None,
        };
        Ok(Self {
            layer: layer.id,
            clip: clip.cloned(),
            artwork: art.map(|(c, l)| (c.id, l.id)),
            start,
            origin,
            length,
            sample: Rational::ZERO,
            sound: layer.audio_only,
            locked: layer.switches.locked || native.switches.locked,
            picture,
            text,
            effects: clip.map_or(&layer.effects, |c| &c.effects).clone(),
            masks: clip.map_or(&layer.masks, |c| &c.masks).clone(),
            blend: clip.map_or(Some(layer.blend), |c| c.blend),
            fx: clip.map_or(layer.switches.fx, |c| c.fx),
            gain: clip.map_or_else(
                || Property::fixed(layer.audio_gain_db),
                |c| c.gain_db.clone(),
            ),
            volume: layer.volume_db.clone(),
            pan: layer.pan.clone(),
        })
    }
    fn has_transform(&self) -> bool {
        !self.sound
            && (self
                .clip
                .as_ref()
                .is_none_or(|c| c.source != sequence::ClipSource::Adjustment))
    }
    fn prefix(&self) -> &'static str {
        if self.sound {
            "audio"
        } else {
            "video"
        }
    }
    fn local(&self) -> Rational {
        if self.clip.is_some() {
            Rational::ZERO
        } else {
            self.origin
        }
    }
    fn stack(&self) -> impl Iterator<Item = &EffectInstance> {
        self.effects
            .iter()
            .filter(|f| !is_transform_crop(f) && !sequence::effect_stack::is_intrinsic(f))
    }
}

const TRANSFORM: [(&str, &[TransformProp]); 5] = {
    use TransformProp::*;
    [
        ("anchor", &[AnchorX, AnchorY]),
        ("position", &[PositionX, PositionY]),
        ("scale", &[ScaleX, ScaleY]),
        ("rotation", &[Rotation]),
        ("opacity", &[Opacity]),
    ]
};

impl LayerReference {
    #[frb(ignore)]
    pub(crate) fn preset_picture(&self) -> ResultOf<PicturePlacement> {
        let host = CompositionReference::new(self.project_id(), self.comp_id());
        let doc = host.document()?;
        let targets = BridgeAttributeTargets {
            clips: self.graph_clip.into_iter().collect(),
            layers: self
                .graph_clip
                .is_none()
                .then_some(self.id())
                .into_iter()
                .collect(),
        };
        let item = targets
            .read(&host, &doc)?
            .pop()
            .ok_or(BridgeError::InvalidLayer)?;
        if !item.has_transform() {
            return Err(BridgeError::InvalidLayer);
        }
        Ok(item.picture)
    }

    #[frb(sync)]
    pub fn save_transform_preset(&self, name: String) -> Result<String, BridgeError> {
        let picture = self.preset_picture()?;
        let parts = lumit_core::preset_parts::PresetParts {
            transform_space: Some([picture.source, picture.canvas]),
            transform: lumit_core::preset_parts::transform_rows(&picture.transform, false),
            animators: Vec::new(),
        };
        let preset =
            lumit_core::preset::to_json(&name, &[]).map_err(|_| BridgeError::InvalidPreset)?;
        parts
            .written_into(&preset)
            .map_err(|_| BridgeError::InvalidPreset)
    }
}

#[frb(ignore)]
pub(crate) fn picture_level(doc: &Document, layer: &Layer, clip: &Clip) -> f64 {
    if layer.audio_only {
        return clip.opacity;
    }
    let prop = if let Some(native) = clip
        .artwork_source()
        .and_then(|id| doc.comp(id))
        .and_then(sequence::ownership::artwork_layer)
    {
        &native.transform.opacity
    } else if let Some(p) = &clip.placement {
        &p.transform.opacity
    } else if !matches!(layer.kind, LayerKind::Sequence { .. }) {
        &layer.transform.opacity
    } else {
        return clip.opacity;
    };
    let level = match prop.animation.base() {
        Animation::Static(v) => *v,
        Animation::Keyframed(k) => k.first().map_or(100., |k| k.value),
        _ => 100.,
    };
    (clip.opacity * level / 100.).clamp(0., 1.)
}

impl LayerReference {
    #[frb(sync)]
    pub fn set_clip_opacity(&self, clip: Uuid, opacity: f64) -> Result<(), BridgeError> {
        if !opacity.is_finite() {
            return Err(BridgeError::InvalidTime);
        }
        let host = CompositionReference::new(self.project_id(), self.comp_id());
        let targets = || BridgeAttributeTargets {
            clips: vec![clip],
            layers: vec![],
        };
        let revision = host.document_revision()?;
        let mut source = host.copy_attributes(targets(), 0)?;
        let item = source.items.first_mut().ok_or(BridgeError::InvalidItem)?;
        if item.locked || item.sound {
            return Err(BridgeError::InvalidLayer);
        }
        let level = opacity.clamp(0., 1.);
        if !item.has_transform() {
            let (mut clips, index) = self.clips_and_index(clip)?;
            clips[index].opacity = level;
            return self.commit_clips(clips);
        }
        let prop = &mut item.picture.transform.opacity;
        let old = match prop.animation.base() {
            Animation::Static(v) => *v,
            Animation::Keyframed(keys) => keys.first().map_or(100., |k| k.value),
            _ => return Err(BridgeError::InvalidKeyframes),
        };
        *prop = sequence::clip_gain::raised(prop, level * 100. - old);
        host.paste_selected_attributes(
            &source,
            targets(),
            revision,
            BridgeAttributeOptions {
                keys: vec!["transform/opacity".into()],
                animation: true,
                timing: AttributeTiming::Preserve,
                mode: AttributeMode::Update,
                matches: HashMap::new(),
            },
        )?;
        Ok(())
    }
}
