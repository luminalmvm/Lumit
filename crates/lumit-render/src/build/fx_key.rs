use std::collections::HashMap;

use lumit_core::fx::builtins::{LFX_MATCH_PREFIX, OFX_MATCH_PREFIX};
use lumit_core::fx::params::ResolvedStack;

use uuid::Uuid;

use crate::decode::CompLayerPixels;

/// The content name of the picture a layer's effect stack runs on
/// ([`crate::draw::CompLayerDraw::fx_input_key`]): what the source is, then everything
/// `pixels_for` bakes into it before the stack sees it — the paint strokes,
/// the masks at this layer time — and the raster it was made at. Footage and
/// Sequence layers name their source by the decode job's identity
/// ([`CompLayerPixels::source_key`]); a solid by its colour and size; text and
/// shapes by the name their kept raster was made under, found in `names` by
/// layer and layer time. `None` for a kind nothing names, or a layer with a
/// puppet, whose warp is not in the name; either runs uncached.
///
/// The masks and paint go in serialised, as the file format writes them: a
/// keyframed mask is named by its whole animation plus the time it is read
/// at, which is coarser than the evaluated shape but never wrong.
fn fx_input_key(
    doc: &lumit_core::model::Document,
    layer: &lumit_core::model::Layer,
    source: Option<(u128, lumit_media::decode::PixelFormat)>,
    names: &HashMap<(Uuid, u64), u128>,
    lt: f64,
    tex_w: u32,
    tex_h: u32,
) -> Option<u128> {
    use lumit_core::model::LayerKind;
    if super::puppet_warp::active(layer, lt) || super::outlines_only() {
        return None;
    }
    let mut h = blake3::Hasher::new();
    h.update(b"fxinput/1/");
    match &layer.kind {
        LayerKind::Footage { .. } | LayerKind::Sequence { .. } => {
            h.update(b"footage/");
            let (key, format) = source.filter(|(key, _)| *key != 0)?;
            h.update(&key.to_le_bytes());
            h.update(&[format as u8]);
            h.update(&lt.to_le_bytes());
        }
        LayerKind::Solid { def } => {
            let sd = doc.solid(*def)?;
            h.update(b"solid/");
            let own = &layer.transform.own_colour;
            if own.iter().any(|p| p.animation.has_expression()) {
                return None;
            }
            for ch in layer.shaded(sd.colour, &|p| p.value_at(lt)).0 {
                h.update(&ch.to_le_bytes());
            }
            h.update(&sd.width.to_le_bytes());
            h.update(&sd.height.to_le_bytes());
        }
        LayerKind::Text { .. } | LayerKind::Shape { .. } => {
            h.update(b"raster/");
            h.update(&names.get(&(layer.id, lt.to_bits()))?.to_le_bytes());
        }
        _ => return None,
    }
    if !layer.masks.is_empty() || !layer.paint.is_empty() {
        h.update(&bincode::serialize(&layer.masks).ok()?);
        h.update(&bincode::serialize(&layer.paint).ok()?);
        h.update(&lt.to_le_bytes());
    }
    h.update(&tex_w.to_le_bytes());
    h.update(&tex_h.to_le_bytes());
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    Some(u128::from_le_bytes(k))
}

/// [`fx_input_key`] for what reads a picture only when it changes, so with no
/// masks or paint a still is named the same at every moment. Not for the
/// effect cache: a custom shader or a plugin is told the time beside its
/// parameters, so `None` when `stack` holds one.
pub(crate) fn still_input_key(
    doc: &lumit_core::model::Document,
    layer: &lumit_core::model::Layer,
    pixels_by_layer: &HashMap<Uuid, &CompLayerPixels>,
    t_comp: f64,
    (tex_w, tex_h): (u32, u32),
    stack: &ResolvedStack,
) -> Option<u128> {
    if clocked(stack) {
        return None;
    }
    let moves = !layer.masks.is_empty() || !layer.paint.is_empty() || !layer.own_colour_is_plain();
    let lt = match moves {
        true => lumit_core::time::layer_time(t_comp, layer.start_offset.0),
        false => 0.0,
    };
    let own = lumit_core::time::layer_time(t_comp, layer.start_offset.0);
    // No text or shape is named here: their names live in the walk.
    let names = HashMap::new();
    fx_input_key(
        doc,
        layer,
        pixels_by_layer
            .get(&layer.id)
            .map(|p| (averaged(layer, own, p), p.format)),
        &names,
        lt,
        tex_w,
        tex_h,
    )
}

fn averaged(layer: &lumit_core::model::Layer, lt: f64, pixels: &CompLayerPixels) -> u128 {
    let key = pixels.source_key;
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    let (effects, on) = (&layer.effects, layer.switches.fx);
    match lumit_core::fx::temporal::stack_accumulation_mb(effects, on, lt) {
        Some(p) if key != 0 && !layer.is_adjustment() => {
            let rows = [
                f64::from(p.samples),
                p.shutter_angle,
                p.shutter_phase,
                p.mix,
            ];
            let mut over = rows.map(f64::to_le_bytes).concat();
            for (offset, moment) in &pixels.shutter {
                over.extend(offset.to_le_bytes());
                over.extend(moment.as_ref().map_or(0, |m| m.source_key).to_le_bytes());
            }
            crate::cache::folded(b"averaged/", key, &over)
        }
        _ => key,
    }
}

pub(crate) fn clocked(stack: &ResolvedStack) -> bool {
    stack.iter().any(|op| {
        let name = op.def.schema().match_name;
        name == "custom_shader"
            || name.starts_with(OFX_MATCH_PREFIX)
            || name.starts_with(LFX_MATCH_PREFIX)
    })
}

pub(super) fn draw_key(
    doc: &lumit_core::model::Document,
    layer: &lumit_core::model::Layer,
    pixels: &HashMap<Uuid, &CompLayerPixels>,
    names: &HashMap<(Uuid, u64), u128>,
    (lt, sampled): (f64, bool),
    source: &crate::draw::DrawSource,
) -> Option<u128> {
    use crate::draw::DrawSource;
    let (key, w, h) = match source {
        DrawSource::Nested { key, flow, .. } => {
            let key = key.filter(|_| flow.is_none())?;
            if layer.masks.is_empty() && layer.paint.is_empty() {
                return Some(key);
            }
            let over = bincode::serialize(&(&layer.masks, &layer.paint, lt)).ok()?;
            return Some(crate::cache::folded(b"over/", key, &over));
        }
        DrawSource::Video(src, key) => (
            Some((*key, lumit_media::decode::PixelFormat::Srgb8)),
            src.width(),
            src.height(),
        ),
        DrawSource::Resident { texture, .. } => (
            pixels.get(&layer.id).map(|p| (p.source_key, p.format)),
            texture.width(),
            texture.height(),
        ),
        DrawSource::Pixels { tex_w, tex_h, .. } => (
            pixels.get(&layer.id).map(|p| match sampled {
                true => (p.source_key, p.format),
                false => (averaged(layer, lt, p), p.format),
            }),
            *tex_w,
            *tex_h,
        ),
        _ => return None,
    };
    fx_input_key(doc, layer, key, names, lt, w, h)
}
