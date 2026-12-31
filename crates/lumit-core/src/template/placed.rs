//! A copy's document: the project with the copy's values written into the
//! template it places.
//!
//! Every reader of a nested composition (the draw builder, the frame key, the
//! decode planner, the mix) asks here for the document to read a copy's
//! template from, and reads the template's composition out of it by id as it
//! always does. A copy that sets nothing gets `None` and reads the project
//! itself, which is every Precomp layer and clip of every composition that is
//! not a template.
//!
//! A made document is kept while its project is, by the values that made it,
//! so a still copy costs one document for as long as nothing is edited and a
//! thousand frames of it share that one.
//!
//! Runs wherever the document is read.

use std::sync::{Arc, Mutex, Weak};

use uuid::Uuid;

use super::{Fit, Picture, Setting, Target, Value};
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::expression::ExpressionContext;
use crate::fx::effects::template::settings_at;
use crate::model::{
    Composition, Document, EffectInstance, EffectValue, Layer, LayerKind, LinearColour, MotionBlur,
    ProjectItem,
};
use crate::sequence::{Clip, ClipSource};
use crate::time::{CompTime, Duration, Rational};

const KEPT: usize = 16;

type Kept = (Weak<Document>, Uuid, Vec<u8>, Arc<Document>);

/// The document the template in composition `nested` is read from for a copy
/// holding `inst`, at the copy's own time `at`.
///
/// `None` when the copy sets nothing, or `nested` is not a template: the
/// project itself is what to read.
#[must_use]
pub fn document(
    doc: &Arc<Document>,
    nested: Uuid,
    inst: Option<&EffectInstance>,
    at: f64,
    context: Option<&Arc<ExpressionContext>>,
    drivers: Option<&crate::fx::drivers::ResolvedDrivers>,
) -> Option<Arc<Document>> {
    let inst = inst?;
    if crate::fx::effects::template::comp_of(inst) != Some(nested) {
        return None;
    }
    let template = doc.comp(nested)?.template()?;
    let settings = crate::fx::effects::template::settings_at(inst, &template, at, context, drivers);
    with(doc, nested, &settings)
}

#[must_use]
pub fn with(doc: &Arc<Document>, comp: Uuid, settings: &[Setting]) -> Option<Arc<Document>> {
    if settings.is_empty() {
        return None;
    }
    let written = serde_json::to_vec(settings).ok()?;
    cached(doc, comp, written, |made| {
        for setting in settings {
            super::rows::write(made, comp, &setting.target, &setting.value);
        }
    })
}

fn cached(
    doc: &Arc<Document>,
    comp: Uuid,
    written: Vec<u8>,
    apply: impl FnOnce(&mut Document),
) -> Option<Arc<Document>> {
    static MEMO: Mutex<Vec<Kept>> = Mutex::new(Vec::new());
    let same = |kept: &Kept| {
        kept.1 == comp && kept.2 == written && std::ptr::eq(kept.0.as_ptr(), Arc::as_ptr(doc))
    };
    if let Ok(mut memo) = MEMO.lock() {
        if let Some(at) = memo.iter().position(same) {
            // The one just asked for goes last, so the one dropped for room
            // is the one asked for longest ago.
            let kept = memo.remove(at);
            let made = kept.3.clone();
            memo.push(kept);
            return Some(made);
        }
    }
    let mut made = Document::clone(doc);
    apply(&mut made);
    let made = Arc::new(made);
    if let Ok(mut memo) = MEMO.lock() {
        memo.retain(|kept| kept.0.strong_count() > 0);
        if memo.len() >= KEPT {
            memo.remove(0);
        }
        memo.push((Arc::downgrade(doc), comp, written, made.clone()));
    }
    Some(made)
}

#[must_use]
pub fn for_layer(
    doc: &Arc<Document>,
    owner: &Composition,
    layer: &Layer,
    lt: f64,
    comp_time: f64,
    drivers: Option<&crate::fx::drivers::ResolvedDrivers>,
) -> Option<Arc<Document>> {
    if let Some(clip) = crate::sequence::placement::collapsed(layer, lt) {
        return for_clip(doc, owner, layer, clip, lt, comp_time);
    }
    let LayerKind::Precomp { comp: nested } = &layer.kind else {
        return None;
    };
    let copy = layer.graph_inputs.as_ref().and_then(|inst| {
        let context = context_of(doc, owner, layer, comp_time);
        document(doc, *nested, Some(inst), lt, Some(&context), drivers)
    });
    if !layer.extra.contains_key(crate::precomp_camera::FIELD) {
        return copy;
    }
    let source = copy.as_ref().unwrap_or(doc);
    let Some(camera) = source
        .comp(*nested)
        .and_then(|comp| crate::precomp_camera::chosen(comp, layer))
    else {
        return copy;
    };
    let id = camera.id;
    cached(
        source,
        *nested,
        format!("camera/{id}").into_bytes(),
        |made| {
            if let Some(comp) = made.comp_mut(*nested) {
                crate::precomp_camera::apply(comp, id);
            }
        },
    )
}

/// The document a `clip` on Sequence `layer` reads its composition from at
/// layer time `lt`, when the clip is a copy of a template that sets
/// something. A clip's values are keyed on the clip's own clock, as its
/// effects are.
#[must_use]
pub fn for_clip(
    doc: &Arc<Document>,
    owner: &Composition,
    layer: &Layer,
    clip: &Clip,
    lt: f64,
    comp_time: f64,
) -> Option<Arc<Document>> {
    let inst = clip.inputs.as_ref()?;
    let ClipSource::Comp(nested) = clip.source else {
        return None;
    };
    let context = context_of(doc, owner, layer, comp_time);
    let at = crate::time::layer_time(lt, clip.place_start);
    document(doc, nested, Some(inst), at, Some(&context), None)
}

/// The context a copy's own rows are read under: the composition and the
/// layer placing it, so an expression on a copy's row reads what any row of
/// that layer would.
fn context_of(
    doc: &Arc<Document>,
    owner: &Composition,
    layer: &Layer,
    comp_time: f64,
) -> Arc<ExpressionContext> {
    Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(owner.id),
        layer: Some(layer.id),
        comp_time,
        current_depth: 0,
        inputs: None,
    })
}

/// An id made from other ids, the same every time. A copy's picture is
/// fitted inside a composition and a layer the project never held, and they
/// must be the same two for every frame and for every reader, or the decoded
/// picture and the layer asking for it would not meet.
fn made_id(tag: &[u8], parts: &[Uuid], fit: Fit) -> Uuid {
    let mut hasher = blake3::Hasher::new();
    hasher.update(tag);
    for part in parts {
        hasher.update(part.as_bytes());
    }
    hasher.update(&fit.to_choice().to_le_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&hasher.finalize().as_bytes()[..16]);
    Uuid::from_bytes(bytes)
}

/// Put a copy's `picture` in the place of what `layer` of composition `comp`
/// shows, fitted into `frame`, the size of the picture it replaces.
///
/// The layer keeps everything it has: its transform, masks, effects and
/// place in the stack were all made for a picture of that size. Its source
/// becomes a composition of that size holding the copy's picture filled,
/// fitted or stretched, so nothing on the layer needs to know the picture
/// changed, and one that covers more than the frame is cut at it.
///
/// Answers whether the layer was there and the picture is something a layer
/// can show.
pub(crate) fn fitted(
    doc: &mut Document,
    comp: Uuid,
    layer: Uuid,
    frame: (u32, u32),
    picture: &Picture,
) -> bool {
    let (fw, fh) = (f64::from(frame.0), f64::from(frame.1));
    let (pw, ph) = (f64::from(picture.size.0), f64::from(picture.size.1));
    if fw <= 0.0 || fh <= 0.0 || pw <= 0.0 || ph <= 0.0 {
        return false;
    }
    let kind = match doc.item(picture.item) {
        Some(ProjectItem::Footage(item)) => LayerKind::Footage { item: item.id },
        Some(ProjectItem::Composition(c)) if c.id != comp => LayerKind::Precomp { comp: c.id },
        _ => return false,
    };
    let Some(owner) = doc.comp(comp) else {
        return false;
    };
    let Some(slot) = owner.layers.iter().find(|l| l.id == layer) else {
        return false;
    };
    if pictured(doc, slot).is_none() {
        return false;
    }
    // As long as the slot ever reads: its own out point on its own clock, and
    // never shorter than the template.
    let read_to = match &slot.kind {
        LayerKind::Sequence { clips } => {
            let latest = |c: &Clip| c.source_bounds().map_or(c.source_out, |b| b.1);
            clips.iter().map(latest).max()
        }
        _ => slot.out_point.0.checked_sub(slot.start_offset.0).ok(),
    };
    let reach = read_to
        .filter(|r| *r > owner.duration.0)
        .unwrap_or(owner.duration.0);
    let (sx, sy) = match picture.fit {
        Fit::Stretch => (fw / pw, fh / ph),
        Fit::Fit => {
            let s = (fw / pw).min(fh / ph);
            (s, s)
        }
        Fit::Fill => {
            let s = (fw / pw).max(fh / ph);
            (s, s)
        }
    };
    let mut transform = crate::edits::centred_transform(pw, ph, frame.0, frame.1);
    transform.scale_x = crate::anim::Property::fixed(sx * 100.0);
    transform.scale_y = crate::anim::Property::fixed(sy * 100.0);
    let parts = [layer, picture.item];
    let mut inner = crate::edits::base_layer(slot.name.clone(), kind, reach, transform);
    inner.id = made_id(b"template-picture-layer/", &parts, picture.fit);
    inner.in_point = CompTime(Rational::ZERO);
    let made = Composition {
        id: made_id(b"template-picture/", &parts, picture.fit),
        name: slot.name.clone(),
        width: frame.0,
        height: frame.1,
        frame_rate: owner.frame_rate,
        duration: Duration(reach),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![inner],
        groups: Vec::new(),
        markers: Vec::new(),
        motion_blur: MotionBlur::default(),
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        beat_grid: None,
        graph: None,
        extra: serde_json::Map::new(),
    };
    let made_id = made.id;
    if doc.comp(made_id).is_none() {
        doc.items.push(ProjectItem::Composition(made.into()));
    }
    let Some(slot) = doc
        .comp_mut(comp)
        .and_then(|c| c.layers.iter_mut().find(|l| l.id == layer))
    else {
        return false;
    };
    if let LayerKind::Sequence { clips } = &mut slot.kind {
        for clip in clips.iter_mut() {
            clip.source = ClipSource::Comp(made_id);
            clip.inputs = None;
        }
        return true;
    }
    slot.kind = LayerKind::Precomp { comp: made_id };
    // Values a Precomp layer kept for the composition it showed before are
    // not this one's.
    slot.graph_inputs = None;
    true
}

#[must_use]
pub fn pictured(doc: &Document, layer: &Layer) -> Option<Uuid> {
    crate::planes::sources::item(doc, layer).filter(|id| doc.solid(*id).is_none())
}

const HEARD_STEP_S: f64 = 0.01;

type Heard = (Weak<Document>, Uuid, Option<Uuid>, [u64; 2], Arc<Document>);
type Moments = Vec<(f64, usize, f64)>;

#[must_use]
pub fn heard(
    made: Arc<Document>,
    doc: &Arc<Document>,
    owner: &Composition,
    layer: &Layer,
    clip: Option<&Clip>,
    span: (f64, f64),
    template_at: impl Fn(f64) -> f64,
) -> Arc<Document> {
    let inst = match clip {
        Some(clip) => clip.inputs.as_ref(),
        None => layer.graph_inputs.as_ref(),
    };
    let Some(inst) = inst else {
        return made;
    };
    let moves = inst.params.iter().any(|p| {
        matches!(&p.value, EffectValue::Float(v) if !matches!(v.animation, Animation::Static(_)))
    });
    let nested = crate::fx::effects::template::comp_of(inst);
    let template = nested.and_then(|id| doc.comp(id)?.template());
    let (true, Some(nested), Some(template)) = (moves, nested, template) else {
        return made;
    };
    let sounds = |target: &Target| {
        matches!(
            target,
            Target::Volume { .. } | Target::Param { .. } | Target::Copy { .. }
        )
    };
    if !template.controls.iter().any(|c| sounds(&c.target)) {
        return made;
    }

    static MEMO: Mutex<Vec<Heard>> = Mutex::new(Vec::new());
    let clip_id = clip.map(|c| c.id);
    let bits = [span.0.to_bits(), span.1.to_bits()];
    if let Ok(memo) = MEMO.lock() {
        if let Some(kept) = memo.iter().find(|k| {
            std::ptr::eq(k.0.as_ptr(), Arc::as_ptr(&made))
                && (k.1, k.2, k.3) == (layer.id, clip_id, bits)
        }) {
            return kept.4.clone();
        }
    }

    let starts = layer.start_offset.0.to_f64() + clip.map_or(0.0, |c| c.place_start.to_f64());
    let steps = ((span.1 - span.0) / HEARD_STEP_S).ceil().max(0.0) as usize;
    let mut rows: Vec<(Target, Moments)> = Vec::new();
    for i in 0..=steps {
        let c = (span.0 + i as f64 * HEARD_STEP_S).min(span.1);
        let context = context_of(doc, owner, layer, starts + c);
        let at = template_at(c);
        for setting in settings_at(inst, &template, c, Some(&context), None) {
            let (true, Value::Number(v)) = (sounds(&setting.target), setting.value) else {
                continue;
            };
            let index = match rows.iter().position(|(t, _)| *t == setting.target) {
                Some(index) => index,
                None => {
                    rows.push((setting.target, Vec::new()));
                    rows.len() - 1
                }
            };
            let Some((_, seen)) = rows.get_mut(index) else {
                continue;
            };
            match seen.last_mut() {
                Some(last) if last.1 == i => last.2 = v,
                _ => seen.push((at, i, v)),
            }
        }
    }
    rows.retain(|(_, seen)| seen.windows(2).any(|w| w[0].2 != w[1].2));

    let mut out = Arc::clone(&made);
    for (target, mut seen) in rows {
        seen.sort_by(|a, b| a.0.total_cmp(&b.0));
        seen.dedup_by(|later, first| later.0 == first.0);
        let Some(row_layer) = Arc::make_mut(&mut out)
            .comp_mut(nested)
            .and_then(|c| c.layers.iter_mut().find(|l| l.id == target.layer()))
        else {
            continue;
        };
        let offset = row_layer.start_offset.0.to_f64();
        let keys = keys_of(seen.iter().map(|&(at, _, v)| (at - offset, v)));
        if let Some(row) = row_mut(row_layer, &target) {
            row.animation = Animation::Keyframed(keys);
        }
    }
    if let Ok(mut memo) = MEMO.lock() {
        memo.retain(|k| k.0.strong_count() > 0);
        if memo.len() >= KEPT {
            memo.remove(0);
        }
        memo.push((Arc::downgrade(&made), layer.id, clip_id, bits, out.clone()));
    }
    out
}

fn keys_of(points: impl Iterator<Item = (f64, f64)>) -> Vec<Keyframe> {
    let mut kept: Vec<(f64, f64)> = Vec::new();
    for (t, v) in points {
        if let [.., (t0, v0), (t1, v1)] = kept[..] {
            let on_the_line = v0 + (v - v0) * (t1 - t0) / (t - t0);
            if (on_the_line - v1).abs() < 1e-9 {
                kept.pop();
            }
        }
        kept.push((t, v));
    }
    let mut keys: Vec<Keyframe> = Vec::with_capacity(kept.len());
    for (t, value) in kept {
        let Ok(time) = Rational::from_f64_on_grid(t, Rational::FLICK_DEN) else {
            continue;
        };
        if keys.last().is_some_and(|k| k.time >= time) {
            continue;
        }
        keys.push(Keyframe {
            time,
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        });
    }
    keys
}

fn row_mut<'a>(layer: &'a mut Layer, target: &Target) -> Option<&'a mut Property> {
    let (inst, row) = match target {
        Target::Volume { .. } => return Some(&mut layer.volume_db),
        Target::Param { effect, param, .. } => {
            (layer.effects.iter_mut().find(|e| e.id == *effect)?, param)
        }
        Target::Copy { control, .. } => (layer.graph_inputs.as_mut()?, control),
        _ => return None,
    };
    match &mut inst.params.iter_mut().find(|p| p.id == *row)?.value {
        EffectValue::Float(property) => Some(property),
        _ => None,
    }
}
