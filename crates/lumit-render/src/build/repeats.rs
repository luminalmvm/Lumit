//! Which of a rebuilt layer's neighbours are its own picture again.
//!
//! A Precomp or adjustment layer has no decoded frames, so its neighbours are
//! its picture built again a frame away. Over a still, a freeze frame or
//! footage slower than the comp that is the same picture, and Denoise must not
//! count the same noise twice. Pictures are told apart by name: the nested
//! comp's frame name, or for an adjustment layer the name the layers below it
//! would have as a comp of their own. A picture with no name is kept, as it
//! always was. Runs on the render thread.

use std::sync::Arc;

use lumit_core::fx::temporal::{leave_out_repeats, FlowWant};
use lumit_core::model::{Composition, Document, Layer, LayerKind};

use crate::cache::NestedKeyer;

type Offsets = [(i32, Vec<(i32, FlowWant)>)];

pub(super) fn in_nested(
    doc: &Arc<Document>,
    offsets: &mut Offsets,
    keys: Option<&dyn NestedKeyer>,
    layer: &Layer,
    nested: &Composition,
    at: impl Fn(i32) -> Option<f64>,
) {
    let Some(keys) = keys.filter(|_| wants_some(offsets)) else {
        return;
    };
    // A template's copy is named by its document alone.
    let inputs = layer
        .graph_inputs
        .as_ref()
        .filter(|i| lumit_core::fx::effects::template::comp_of(i).is_none());
    leave_out_repeats(offsets, |o| {
        at(o).and_then(|at| keys.nested_key_with(doc, nested, at, inputs))
    });
}

pub(super) fn name(
    keys: &dyn NestedKeyer,
    (doc, comp): (&Arc<Document>, &Composition),
    layer: &Layer,
    nested: uuid::Uuid,
    (at, nt): (f64, f64),
) -> Option<u128> {
    use lumit_core::fx::effects::template::comp_of;
    let lt = lumit_core::group::retime::GroupClocks::new(comp).local_time(layer, at);
    let placed = lumit_core::template::placed::for_layer(doc, comp, layer, lt, at, None);
    let doc = placed.as_ref().unwrap_or(doc);
    let inputs = layer.graph_inputs.as_ref().filter(|i| comp_of(i).is_none());
    let nested = doc.comp(nested)?;
    let key = keys.nested_key_with(doc, nested, nt, inputs)?;
    let between = keys.between(doc, nested, nt)?;
    Some(crate::cache::folded(
        b"between/",
        key,
        &between.to_le_bytes(),
    ))
}

pub(super) fn clip_name(
    keys: &dyn NestedKeyer,
    (doc, comp): (&Arc<Document>, &Composition),
    (layer, clips): (&Layer, &[lumit_core::sequence::Clip]),
    (at, lt): (f64, f64),
) -> Option<u128> {
    use lumit_core::sequence::{shown_at, Shown};
    let Shown::One { clip, gain } = shown_at(clips, lt) else {
        return None;
    };
    let placed = lumit_core::template::placed::for_clip(doc, comp, layer, clip, lt, at);
    let doc = placed.as_ref().unwrap_or(doc);
    let nested = lumit_core::multicam::nested_for(doc, clip)?;
    let nt = clip.nested_time(&nested, lt);
    let key = keys.nested_key_with(doc, &nested, nt, None)?;
    let between = keys.between(doc, &nested, nt)?;
    let key = crate::cache::folded(b"between/", key, &between.to_le_bytes());
    Some(crate::cache::folded(b"gain/", key, &gain.to_le_bytes()))
}

pub(super) fn below(
    doc: &Arc<Document>,
    offsets: &mut Offsets,
    keys: Option<&dyn NestedKeyer>,
    comp: &Composition,
    idx: usize,
    at: impl Fn(i32) -> f64,
) {
    let Some(keys) = keys.filter(|_| wants_some(offsets)) else {
        return;
    };
    // The adjustment and every layer above it are switched off rather than
    // taken out, so the layers below keep their parents. Cameras and lights
    // still frame and light them.
    let mut alone = comp.clone();
    for l in alone.layers.iter_mut().take(idx + 1) {
        if !matches!(l.kind, LayerKind::Camera { .. } | LayerKind::Light { .. }) {
            l.switches.visible = false;
            l.switches.solo = false;
        }
    }
    leave_out_repeats(offsets, |o| keys.nested_key(doc, &alone, at(o)));
}

fn wants_some(offsets: &Offsets) -> bool {
    offsets
        .iter()
        .any(|(_, m)| m.iter().any(|(_, w)| *w != FlowWant::Full))
}
