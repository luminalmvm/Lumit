use super::{Op, OpError};
use crate::anim::Animation;
use crate::comp_graph::GraphNode;
use crate::edits::comp_settings::through_lock;
use crate::model::{
    Composition, Document, EffectInstance, EffectValue, Layer, LayerKind, TransformProp,
};
use crate::time::{CompTime, Duration, Rational};
use crate::tracking::{set_through_lock, source_of};
use uuid::Uuid;

/// The batch [`Op::TrimCompToWorkArea`] applies.
///
/// # In plain terms
///
/// You marked a stretch of the timeline as the bit you are working on. This
/// makes the composition *be* that stretch: it becomes as long as the work
/// area, and every layer and every marker slides back by however far the work
/// area started in, so what was under the work area is now the whole comp.
/// Nothing is thrown away — a layer that fell outside now hangs off the end and
/// can be slid back in.
///
/// **The work area is cleared first, and that ordering matters.** A batch's
/// inverse is its members' inverses in reverse, so clearing first means the old
/// work area is put back *last* on undo — after the comp is long again, and so
/// without [`Op::SetWorkArea`]'s clamp cutting it down to the shortened comp.
pub(super) fn trim_comp_to_work_area(doc: &Document, comp: Uuid) -> Result<Op, OpError> {
    let c = doc.comp(comp).ok_or(OpError::UnknownComp)?;
    // No work area is the whole comp, so there is nothing to trim to.
    let Some((start, end)) = c.work_area else {
        return Ok(Op::Batch { ops: vec![] });
    };
    let duration = end.delta(start).map_err(|_| OpError::InvalidSpan)?;
    let back = Duration(start.0);
    let shift = |t: CompTime| t.sub_dur(back).map_err(|_| OpError::InvalidSpan);

    let mut ops = vec![
        Op::SetAutomaticDuration {
            comp,
            fixed: Some(c.duration),
        },
        Op::SetWorkArea {
            comp,
            work_area: None,
        },
        Op::SetCompSettings {
            comp,
            name: c.name.clone(),
            width: c.width,
            height: c.height,
            frame_rate: c.frame_rate,
            duration,
            background: c.background,
        },
        // The clock keeps reading what it read: the comp's first frame is
        // now the work area's, so the Start timecode moves on by as much.
        Op::SetCompStart {
            comp,
            start: c
                .start_timecode()
                .add_dur(back)
                .map_err(|_| OpError::InvalidSpan)?,
            trimmed: Some(
                c.trimmed()
                    .add_dur(back)
                    .map_err(|_| OpError::InvalidSpan)?,
            ),
        },
    ];
    for l in &c.layers {
        ops.extend(through_lock(
            comp,
            l,
            vec![Op::SetLayerSpan {
                comp,
                layer: l.id,
                in_point: shift(l.in_point)?,
                out_point: shift(l.out_point)?,
                start_offset: shift(l.start_offset)?,
            }],
        ));
    }
    // Comp markers are on the comp's own clock, so they travel with the
    // picture. A layer's markers are in layer time (§11) and move with
    // their layer for free.
    if !c.markers.is_empty() {
        let mut markers = c.markers.clone();
        for m in &mut markers {
            m.time = shift(m.time)?;
        }
        ops.push(Op::SetCompMarkers { comp, markers });
    }
    ops.extend(comp_clock_moved_back(c, start.0, duration.0)?);
    Ok(Op::Batch { ops })
}

fn comp_clock_moved_back(
    c: &Composition,
    back: Rational,
    length: Rational,
) -> Result<Vec<Op>, OpError> {
    let comp = c.id;
    let shift = |t: Rational| t.checked_sub(back).map_err(|_| OpError::InvalidSpan);
    let keys_back = |animation: &Animation| -> Result<Animation, OpError> {
        let mut animation = animation.clone();
        if let Animation::Keyframed(keys) = &mut animation {
            for key in keys {
                key.time = shift(key.time)?;
            }
        }
        Ok(animation)
    };
    let stack_back = |effects: &[EffectInstance]| -> Result<_, OpError> {
        let mut moved = effects.to_vec();
        crate::preset::shift_keys(&mut moved, shift(Rational::ZERO)?);
        Ok((moved != effects).then_some(moved))
    };
    let mut ops = Vec::new();
    if let Some(keys) = &c.master_keys {
        ops.push(Op::SetMasterAutomation {
            comp,
            keys: Some(keys_back(keys)?),
        });
    }
    if let Some(mut grid) = c.beat_grid {
        grid.phase = shift(grid.phase)?;
        ops.push(Op::SetBeatGrid {
            comp,
            grid: Some(grid),
        });
    }
    for group in &c.groups {
        if let Some(effects) = stack_back(&group.effects)? {
            ops.push(Op::SetGroupEffects {
                comp,
                group: group.id,
                effects,
            });
        }
        if let Some(mut retime) = group.retime.clone() {
            if let Some(shown) =
                crate::anim::remapped(&keys_back(&retime.animation)?, 1.0, -back.to_f64())
            {
                retime.animation = shown;
                ops.push(Op::SetGroupRetime {
                    comp,
                    group: group.id,
                    retime: Some(retime),
                });
            }
        }
    }
    ops.extend(graph_moved_back(c, stack_back)?);
    if let Some(mut template) = c.template().map(|t| (*t).clone()) {
        let was = (template.poster, template.intro, template.outro);
        for t in [
            &mut template.poster,
            &mut template.intro,
            &mut template.outro,
        ] {
            *t = t
                .map(shift)
                .transpose()?
                .filter(|t| (Rational::ZERO..=length).contains(t));
        }
        if was != (template.poster, template.intro, template.outro) {
            ops.push(Op::SetCompTemplate {
                comp,
                template: Some(Box::new(template)),
            });
        }
    }
    Ok(ops)
}

fn graph_moved_back(
    c: &Composition,
    stack_back: impl Fn(&[EffectInstance]) -> Result<Option<Vec<EffectInstance>>, OpError>,
) -> Result<Option<Op>, OpError> {
    let Some(mut graph) = c.graph.clone() else {
        return Ok(None);
    };
    let mut moved = false;
    for node in &mut graph.nodes {
        if let GraphNode::Fx(effect) = node {
            let shifted = stack_back(std::slice::from_ref(effect))?;
            if let Some(shifted) = shifted.and_then(|e| e.into_iter().next()) {
                *effect = shifted;
                moved = true;
            }
        }
    }
    Ok(moved.then(|| Op::SetCompGraph {
        comp: c.id,
        graph: Box::new(graph),
    }))
}

/// The batch [`Op::CropCompToRegion`] applies.
///
/// # In plain terms
///
/// You swept a rectangle on the picture; this makes the composition that
/// rectangle. The frame becomes the rectangle's size, and every layer that is
/// not parented to another moves back by the rectangle's top-left corner, so
/// the picture inside the rectangle stays exactly where it was. Parented layers
/// need no move of their own — they travel with the parent they hang from.
///
/// **A position driven by an expression is left alone**, because there is no
/// number to move: the expression decides where the layer goes on every frame,
/// and rewriting its text is not this command's business.
pub(super) fn crop_comp_to_region(
    doc: &Document,
    comp: Uuid,
    x: f64,
    y: f64,
    width: u32,
    height: u32,
) -> Result<Op, OpError> {
    let c = doc.comp(comp).ok_or(OpError::UnknownComp)?;
    if width == 0 || height == 0 {
        return Err(OpError::InvalidSpan);
    }
    let mut ops = vec![Op::SetCompSettings {
        comp,
        name: c.name.clone(),
        width,
        height,
        frame_rate: c.frame_rate,
        duration: c.duration,
        background: c.background,
    }];
    crate::edits::comp_settings::FrameChange {
        canvas: (width, height),
        offset: (-x, -y),
        gain: 1.0,
    }
    .apply(c, &mut ops);
    let corner = (x, y);
    ops.extend(pictures_moved_back(c, corner, Layer::is_adjustment));
    for group in &c.groups {
        if let Some(effects) = effect_points_moved_back(&group.effects, corner) {
            ops.push(Op::SetGroupEffects {
                comp,
                group: group.id,
                effects,
            });
        }
    }
    let graph = graph_moved_back(c, |e| Ok(effect_points_moved_back(e, corner)))?;
    ops.extend(graph);
    for parent in doc.comps() {
        ops.extend(pictures_moved_back(parent, corner, |l| {
            !l.is_adjustment() && matches!(l.kind,LayerKind::Precomp {comp:id} if id==comp)
        }));
        ops.extend(tracks_moved_back(parent, comp, corner));
    }
    Ok(Op::Batch { ops })
}

const POSITION: [TransformProp; 4] = [
    TransformProp::PositionX,
    TransformProp::PositionY,
    TransformProp::PoiX,
    TransformProp::PoiY,
];
const ANCHOR: [TransformProp; 2] = [TransformProp::AnchorX, TransformProp::AnchorY];

fn pictures_moved_back(
    parent: &Composition,
    corner: (f64, f64),
    moves: impl Fn(&Layer) -> bool,
) -> Vec<Op> {
    let comp = parent.id;
    let mut ops = Vec::new();
    for l in &parent.layers {
        if !moves(l) {
            continue;
        }
        let mut moves = moved_back(comp, l, ANCHOR, corner);
        if let Some(masks) = crate::shape::masks_on_art(&l.masks, corner) {
            moves.push(Op::SetLayerMasks {
                comp,
                layer: l.id,
                masks,
            });
        }
        if let Some(strokes) = crate::shape::paint_on_art(&l.paint, corner) {
            moves.push(Op::SetLayerPaint {
                comp,
                layer: l.id,
                strokes,
            });
        }
        if let Some(puppet) = crate::shape::puppet_on_art(l.puppet.as_ref(), corner) {
            moves.push(Op::SetLayerPuppet {
                comp,
                layer: l.id,
                puppet: Some(puppet),
            });
        }
        if let Some(effects) = effect_points_moved_back(&l.effects, corner) {
            moves.push(Op::SetLayerEffects {
                comp,
                layer: l.id,
                effects,
            });
        }
        ops.extend(through_lock(comp, l, moves));
        ops.extend(children_moved_back(parent, l.id, corner));
    }
    ops
}

#[must_use]
pub fn children_moved_back(comp: &Composition, parent: Uuid, corner: (f64, f64)) -> Vec<Op> {
    let children = comp.layers.iter().filter(|c| c.parent == Some(parent));
    let free = children.filter(|c| c.pin_fit().is_none());
    free.flat_map(|c| through_lock(comp.id, c, moved_back(comp.id, c, POSITION, corner)))
        .collect()
}

fn tracks_moved_back(comp: &Composition, source: Uuid, corner: (f64, f64)) -> Vec<Op> {
    let by = [-corner.0, -corner.1];
    let mut ops = Vec::new();
    for layer in &comp.layers {
        let mut tracking = layer.tracking.clone();
        for point in &mut tracking.points {
            if source_of(layer, point) == source {
                point.path.shift(by);
            }
        }
        let parent = comp.parent_of(layer);
        if let Some((on, follow)) = parent.zip(tracking.follows.as_mut()) {
            let first = follow.points.iter().find_map(|id| on.tracking.point(*id));
            if first.is_some_and(|point| source_of(on, point) == source) {
                follow.was.iter_mut().for_each(|m| *m = m.shifted(by));
            }
        }
        if tracking != layer.tracking {
            ops.extend(set_through_lock(comp.id, layer, tracking));
        }
    }
    ops
}

fn moved_back<const N: usize>(
    comp: Uuid,
    layer: &Layer,
    props: [TransformProp; N],
    corner: (f64, f64),
) -> Vec<Op> {
    props
        .into_iter()
        .zip([corner.0, corner.1].into_iter().cycle())
        .filter_map(|(prop, delta)| {
            let animation = shifted(&layer.prop(prop)?.animation, -delta)?;
            Some(Op::SetTransformProperty {
                comp,
                layer: layer.id,
                prop,
                animation,
            })
        })
        .collect()
}

pub(crate) fn effect_points_moved_back(
    effects: &[EffectInstance],
    corner: (f64, f64),
) -> Option<Vec<EffectInstance>> {
    let mut out = effects.to_vec();
    let mut moved = false;
    for effect in &mut out {
        let Some(def) = crate::fx::builtins::def(&effect.effect.match_name) else {
            continue;
        };
        for pair in def.schema().place_pairs() {
            for (id, delta) in [(pair.x, corner.0), (pair.y, corner.1)] {
                let param = effect.params.iter_mut().find(|p| p.id == id);
                if let Some(EffectValue::Float(property)) = param.map(|p| &mut p.value) {
                    if let Some(animation) = shifted(&property.animation, -delta) {
                        property.animation = animation;
                        moved = true;
                    }
                }
            }
        }
    }
    moved.then_some(out)
}

/// `ops` for one layer, with the lock lifted around them when the layer has one.
///
/// **A comp-level reshape moves the whole world, and a locked layer rides with
/// it** — which is what After Effects does, and the only behaviour that keeps
/// the picture together: a locked layer left where it was would sit at the
/// wrong time, or in the wrong place, beside everything that moved. Without
/// this the whole command would refuse, because the lock guard reads
/// each member of the batch on its own way through [`apply`] and a span or a
/// position is exactly what a lock protects.
///
/// The lock comes off and goes back on **inside the same batch**, so it is one
/// undo step and the journal holds no unlocked moment anyone can stop at — and
/// the batch's own reversal puts the switch back the same way.
fn shifted(animation: &Animation, delta: f64) -> Option<Animation> {
    if delta == 0.0 {
        return None;
    }
    crate::anim::remapped(animation, 1.0, delta)
}
