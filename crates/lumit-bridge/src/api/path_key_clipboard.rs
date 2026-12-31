//! A Path's keys on the clipboard, a mask's or a shape item's, pasted onto either.

use flutter_rust_bridge::frb;
use lumit_core::mask::PathKeyframe;
use lumit_core::model::{Layer, LayerKind};
use lumit_core::shape::modifier::ShapeEntry;
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::api::{effect::BridgeRational, layer::LayerReference, BridgeError};

#[derive(serde::Serialize, serde::Deserialize)]
struct CopiedPath {
    keys: Vec<PathKeyframe>,
    shape_art_corners: Option<Vec<(f64, f64)>>,
}

impl LayerReference {
    /// The Path keys of mask or shape item `id` at `times`, composition time,
    /// as text for [`Self::paste_path_keys`]. Taken at copy time, so an edit
    /// afterwards does not change what pastes.
    #[frb(sync)]
    pub fn copy_path_keys(
        &self,
        id: Uuid,
        times: Vec<BridgeRational>,
    ) -> Result<String, BridgeError> {
        let layer = self.item()?;
        let (keys, art) = match layer.masks.iter().find(|m| m.id == id) {
            Some(mask) => (&mask.path_keys, None),
            None => {
                let contents = shape_contents(&layer)?;
                let item = lumit_core::shape::modifier::items(contents)
                    .into_iter()
                    .find(|i| i.id == id)
                    .ok_or(BridgeError::InvalidItem)?;
                (&item.path_keys, Some(contents))
            }
        };
        let _on = self.at_head(&layer);
        let mut picked = Vec::with_capacity(times.len());
        let mut corners = Vec::with_capacity(times.len());
        for key in keys {
            let time = key
                .time
                .checked_add(layer.start_offset.0)
                .map_err(|_| BridgeError::InvalidKeyframes)?;
            if times
                .iter()
                .any(|t| Rational::new(t.num, t.den).is_ok_and(|t| t == time))
            {
                picked.push(PathKeyframe {
                    time,
                    ..key.clone()
                });
                if let Some(contents) = art {
                    corners.push(art_corner(contents, key.time.to_f64()));
                }
            }
        }
        let copied = CopiedPath {
            keys: picked,
            shape_art_corners: art.map(|_| corners),
        };
        serde_json::to_string(&copied).map_err(|_| BridgeError::InvalidKeyframes)
    }

    /// Put the keys [`Self::copy_path_keys`] gave as `copied` onto mask or
    /// shape item `id`, where they were on the picture. `times` names the
    /// copied keys and `to` where each lands, both composition time. A key on a
    /// landing time is replaced, and `false` means nothing landed: a time
    /// `copied` does not hold is passed over, and a parametric shape takes none.
    #[frb(sync)]
    pub fn paste_path_keys(
        &self,
        id: Uuid,
        copied: String,
        times: Vec<BridgeRational>,
        to: Vec<BridgeRational>,
    ) -> Result<bool, BridgeError> {
        let copied: CopiedPath =
            serde_json::from_str(&copied).map_err(|_| BridgeError::InvalidKeyframes)?;
        let layer = self.item()?;
        let offset = layer.start_offset.0;
        let mut masks = layer.masks.clone();
        if let Some(mask) = masks.iter_mut().find(|m| m.id == id) {
            let corners = copied.shape_art_corners.as_deref().unwrap_or_default();
            let shift = |k: usize, _| corners.get(k).copied().unwrap_or((0.0, 0.0));
            if !land(
                &mut mask.path_keys,
                &copied.keys,
                shift,
                &times,
                &to,
                offset,
            )? {
                return Ok(false);
            }
            self.commit_masks(masks)?;
            return Ok(true);
        }
        let _on = self.at_head(&layer);
        let before = shape_contents(&layer)?;
        let from_mask = copied.shape_art_corners.is_none();
        let shift = |_, at: Rational| {
            if !from_mask {
                return (0.0, 0.0);
            }
            let (x, y) = art_corner(before, at.to_f64());
            (-x, -y)
        };
        let mut items = before.to_vec();
        let item = lumit_core::shape::modifier::item_mut(&mut items, id)
            .ok_or(BridgeError::InvalidItem)?;
        if item.primitive.is_some()
            || !land(
                &mut item.path_keys,
                &copied.keys,
                shift,
                &times,
                &to,
                offset,
            )?
        {
            return Ok(false);
        }
        self.commit_shape_items(&layer, before, items)?;
        Ok(true)
    }
}

fn shape_contents(layer: &Layer) -> Result<&[ShapeEntry], BridgeError> {
    match &layer.kind {
        LayerKind::Shape { contents } => Ok(contents.as_slice()),
        _ => Err(BridgeError::NoSuchMask),
    }
}

fn art_corner(contents: &[ShapeEntry], lt: f64) -> (f64, f64) {
    lumit_core::shape::contents_bounds(contents, lt).map_or((0.0, 0.0), |(x, y, ..)| (x, y))
}

fn land(
    keys: &mut Vec<PathKeyframe>,
    copied: &[PathKeyframe],
    shift: impl Fn(usize, Rational) -> (f64, f64),
    times: &[BridgeRational],
    to: &[BridgeRational],
    offset: Rational,
) -> Result<bool, BridgeError> {
    let local = |t: &BridgeRational, offset: Rational| -> Result<Rational, BridgeError> {
        Rational::new(t.num, t.den)
            .map_err(|_| BridgeError::InvalidKeyframes)?
            .checked_sub(offset)
            .map_err(|_| BridgeError::InvalidKeyframes)
    };
    let mut pasted = false;
    for (time, at) in times.iter().zip(to) {
        let time = local(time, Rational::ZERO)?;
        let Some((k, key)) = copied.iter().enumerate().find(|(_, k)| k.time == time) else {
            continue;
        };
        let at = local(at, offset)?;
        let mut landed = PathKeyframe {
            time: at,
            ..key.clone()
        };
        lumit_core::shape::path_on_art(&mut landed.path, shift(k, at));
        keys.retain(|k| k.time != at);
        let slot = keys.iter().position(|k| k.time > at).unwrap_or(keys.len());
        keys.insert(slot, landed);
        pasted = true;
    }
    Ok(pasted)
}
