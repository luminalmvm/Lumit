//! What Particulate's simulation and Trails read from the document.
//!
//! Both are drawn on the graphics card, every frame from the layer's in point
//! (`lumit-render`'s `sim` and `trails`). Here are the names their kept states
//! are found by, the rows a step reads and what a particle can hit.

pub mod collider;
pub mod sim;
#[cfg(test)]
mod tests;

use std::cell::Cell;

use crate::fx::effects::particulate::Particulate;
use crate::mask::MaskPolyline;
use crate::model::{Composition, Document, EffectInstance, EffectValue, Layer, LayerKind};

thread_local! {
    /// This thread's stop check, put here by the renderer, which holds the token.
    static STOP: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    static WAITS: Cell<bool> = const { Cell::new(false) };
}

/// Makes `check` this thread's stop check, and hands back the one before.
pub fn stop_when(check: Option<fn() -> bool>) -> Option<fn() -> bool> {
    STOP.with(|stop| stop.replace(check))
}

/// Whether the frame this thread is drawing is no longer wanted, as OFX asks too.
pub fn stopping() -> bool {
    STOP.with(|stop| stop.get().is_some_and(|check| check()))
}

pub fn wait_for_plugins(waits: bool) -> bool {
    WAITS.with(|now| now.replace(waits))
}

pub fn waits_for_plugins() -> bool {
    WAITS.with(Cell::get)
}

pub struct Inputs {
    /// Particulate's rows at this time, in px@comp.
    pub rows: Particulate,
    /// The polyline a Mask path emitter walks, px@comp.
    path: MaskPolyline,
    frame: [f32; 2],
}

impl Inputs {
    /// The polyline a Mask path emitter walks, px@comp.
    #[must_use]
    pub fn path(&self) -> &MaskPolyline {
        &self.path
    }

    /// The layer's picture size, px@comp, that the Edge row acts at.
    #[must_use]
    pub fn frame(&self) -> [f32; 2] {
        self.frame
    }

    /// `frame` is the layer's picture size, px@comp, for the Edge row.
    #[must_use]
    pub fn new(rows: Particulate, frame: [f32; 2], path: MaskPolyline) -> Self {
        Inputs { rows, path, frame }
    }
}

/// Everything a walk reads, as one name: its kept states are found by it.
///
/// `layer` is the layer Particulate is on and `target` the one it collides
/// with, if any. Their tracks, masks, shapes, wires and parents are read
/// whole, and so are the effects above `inst`, which can feed its Points, so
/// an edit at any time renames every frame. So does any layer an expression
/// or a node could read.
#[must_use]
pub fn definition(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    inst: &EffectInstance,
    target: Option<&Layer>,
) -> [u8; 32] {
    if sim::wanted(inst) {
        return sim::definition(doc, comp, layer, inst);
    }
    // Named afresh when the walk itself moves particles differently.
    let mut h = blake3::Hasher::new_derive_key("lumit walk 2");
    crate::feed_json::feed_json(&mut h, &inst.params);
    for above in layer.effects.iter().take_while(|e| e.id != inst.id) {
        crate::feed_json::feed_json(&mut h, above);
    }
    crate::feed_json::feed_json(&mut h, &layer.graph);
    crate::feed_json::feed_json(&mut h, &layer.masks);
    crate::feed_json::feed_json(&mut h, &layer.kind);
    crate::feed_json::feed_json(&mut h, &target);
    let mut placed = crate::expression::content::expressed(&(&layer.masks, &layer.kind));
    for one in std::iter::once(layer).chain(target) {
        // A solid's size is the frame Edge acts at, and the rectangle a
        // layer with no shapes is hit at.
        if let LayerKind::Solid { def } = one.kind {
            if let Some(solid) = doc.solid(def) {
                h.update(&solid.width.to_le_bytes());
                h.update(&solid.height.to_le_bytes());
            }
        }
        placed |= crate::fx::effects::particulate::stays::expressed(comp, one);
        h.update(&[u8::from(one.switches.three_d)]);
        crate::group::retime::feed_beyond(comp, layer.id, one.id, &mut h);
        crate::tracking::feed(comp, one, &mut h);
        crate::feed_json::feed_json(&mut h, &one.transform);
        crate::feed_json::feed_json(&mut h, &one.start_offset);
        for id in crate::model::layer_parent_chain(comp, one.id) {
            if let Some(parent) = comp.layers.iter().find(|l| l.id == id) {
                // A parent is placed in 3D by its switch, and a camera or a
                // light by its aim too.
                h.update(&[u8::from(parent.switches.three_d)]);
                if matches!(
                    parent.kind,
                    LayerKind::Camera { .. } | LayerKind::Light { .. }
                ) {
                    crate::feed_json::feed_json(&mut h, &parent.kind);
                }
                crate::feed_json::feed_json(&mut h, &parent.transform);
                crate::feed_json::feed_json(&mut h, &parent.start_offset);
            }
        }
    }
    crate::feed_json::feed_json(&mut h, &comp.frame_rate);
    sim::feed_expressed((doc, comp), layer, inst, (sim::LOOK_ROWS, placed), &mut h);
    *h.finalize().as_bytes()
}

#[must_use]
pub fn target<'a>(comp: &'a Composition, inst: &EffectInstance) -> Option<&'a Layer> {
    let id = inst.layer_ref("collide_with")?;
    comp.layers.iter().find(|l| l.id == id)
}

/// Whether Particulate `inst` keeps a picture between frames: Persistence is
/// above nought, at some time.
#[must_use]
pub fn trails(comp: &Composition, inst: &EffectInstance) -> bool {
    crate::fx::effects::particulate::rows::on_its_layer(inst) && above(comp, inst, "persistence")
}

/// Whether Particulate `inst` is drawn on the card from the document, at every
/// frame from the in point: its Trails, or its simulation.
#[must_use]
pub fn carried(comp: &Composition, inst: &EffectInstance) -> bool {
    sim::wanted(inst) || trails(comp, inst)
}

/// Whether row `id` is above nought, or keyed, an expression or wired, as it
/// may be at some time.
fn above(comp: &Composition, inst: &EffectInstance, id: &str) -> bool {
    use crate::anim::Animation;
    use crate::graph::{InputRef, NodeRef};
    let on = match inst.param(id) {
        Some(EffectValue::Float(track)) => {
            !matches!(track.animation, Animation::Static(v) if v <= 0.0)
        }
        _ => false,
    };
    on || comp
        .layers
        .iter()
        .find(|l| l.effects.iter().any(|e| e.id == inst.id))
        .is_some_and(|l| {
            l.graph.edges.iter().any(|e| {
                matches!(&e.to, InputRef::Param { node: NodeRef::Effect(n), port }
                    if *n == inst.id && port == id)
            })
        })
}

/// How many particles the burst on frame `f` throws, read at that frame, with
/// `high` carrying whether Trigger was over a half on the frame before.
pub(super) fn burst_at(rows: &Particulate, f: i64, high: &mut bool) -> u32 {
    let e = &rows.emitter;
    let above = e.trigger > 0.5;
    let rising = above && !*high;
    *high = above;
    super::burst_count(e.burst, e.burst_count, e.burst_interval, f, rising)
}
