use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::mask::{cut_path_keys, path_at, BezierPath, PathKeyframe};
use crate::model::{Composition, Layer, LayerKind, TransformProp};
use crate::ops::Op;
use crate::sequence::transfer;
use crate::shape::animation::Visitor;
use crate::time::{Rational, TimeError};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Default)]
pub struct Ripple {
    changes: BTreeMap<Uuid, Vec<(Rational, Rational)>>,
}

impl Ripple {
    pub fn record(&mut self, layer: Uuid, edge: Rational, delta: Rational) {
        if !delta.is_zero() {
            self.changes.entry(layer).or_default().push((edge, delta));
        }
    }

    pub(super) fn append(mut self, comp: &Composition, ops: &mut Vec<Op>) -> Result<(), TimeError> {
        if self.changes.is_empty() {
            return Ok(());
        }
        let mut offsets = BTreeMap::new();
        let mut converted = BTreeSet::new();
        let mut effects = BTreeMap::new();
        let mut graphs = BTreeMap::new();
        let mut moved = BTreeMap::new();
        for (index, op) in ops.iter().enumerate() {
            match op {
                Op::RemoveLayer { comp: c, layer } if *c == comp.id => {
                    self.changes.remove(layer);
                }
                Op::SetLayerSpan {
                    comp: c,
                    layer,
                    start_offset,
                    ..
                } if *c == comp.id => {
                    offsets.insert(*layer, start_offset.0);
                }
                Op::SetLayerKind { comp: c, layer, .. } if *c == comp.id => {
                    converted.insert(*layer);
                }
                Op::SetLayerEffects { comp: c, layer, .. } if *c == comp.id => {
                    effects.insert(*layer, index);
                }
                Op::SetLayerGraph { comp: c, layer, .. } if *c == comp.id => {
                    graphs.insert(*layer, index);
                }
                Op::MoveLayerKeys { comp: c, layer, by } if *c == comp.id => {
                    moved.insert(*layer, *by);
                }
                _ => {}
            }
        }
        for layer in &comp.layers {
            let Some(changes) = self.changes.remove(&layer.id) else {
                continue;
            };
            let old = layer.start_offset.0;
            let row = matches!(layer.kind, LayerKind::Sequence { .. })
                || crate::sequence::placement::from_layer(layer)?.is_some();
            let new = if row {
                offsets.get(&layer.id).copied().unwrap_or(old)
            } else {
                old
            };
            let frame = comp.frame_rate.frame_duration()?.0;
            let map = TimeMap::new(changes, old, new, frame)?;
            let mut next = layer.clone();
            if let Some(Op::SetLayerEffects { effects, .. }) =
                effects.get(&layer.id).and_then(|i| ops.get(*i))
            {
                next.effects.clone_from(effects);
            }
            if let Some(Op::SetLayerGraph { graph, .. }) =
                graphs.get(&layer.id).and_then(|i| ops.get(*i))
            {
                next.graph.clone_from(graph);
            }
            let mut before = layer.clone();
            if let Some(by) = moved.get(&layer.id) {
                crate::ops::keys::moved(&mut before, *by).map_err(|_| TimeError::Overflow)?;
            }
            let clock = Clock(&map);
            clock
                .retime(&mut next, converted.contains(&layer.id))
                .ok_or(TimeError::Overflow)?;
            write(comp.id, &before, next, ops);
        }
        Ok(())
    }
}

struct TimeMap {
    old: Rational,
    new: Rational,
    frame: Rational,
    steps: Vec<(Rational, Rational, Rational)>,
}

trait Cuttable: Sized {
    fn time(&self) -> Rational;
    fn sides(&mut self) -> (&mut SideInterp, &mut SideInterp);
    fn cut(keys: &mut Vec<Self>, at: Rational);
    fn same(keys: &[Self], a: Rational, b: Rational) -> bool;
}

impl Cuttable for Keyframe {
    fn time(&self) -> Rational {
        self.time
    }

    fn sides(&mut self) -> (&mut SideInterp, &mut SideInterp) {
        (&mut self.interp_in, &mut self.interp_out)
    }

    fn cut(keys: &mut Vec<Self>, at: Rational) {
        let mut curve = Property {
            animation: Animation::Keyframed(std::mem::take(keys)),
            ..Property::zero()
        };
        curve.cut_preserving_shape(at);
        if let Animation::Keyframed(cut) = curve.animation {
            *keys = cut;
        }
    }

    fn same(keys: &[Self], a: Rational, b: Rational) -> bool {
        let at = |t: Rational| crate::anim::evaluate(keys, t.to_f64()).unwrap_or(0.0);
        (at(a) - at(b)).abs() < 1e-9
    }
}

impl Cuttable for PathKeyframe {
    fn time(&self) -> Rational {
        self.time
    }

    fn sides(&mut self) -> (&mut SideInterp, &mut SideInterp) {
        (&mut self.interp_in, &mut self.interp_out)
    }

    fn cut(keys: &mut Vec<Self>, at: Rational) {
        cut_path_keys(keys, at);
    }

    fn same(keys: &[Self], a: Rational, b: Rational) -> bool {
        let Some(first) = keys.first() else {
            return true;
        };
        path_at(keys, &first.path, a.to_f64()) == path_at(keys, &first.path, b.to_f64())
    }
}

impl TimeMap {
    fn new(
        changes: Vec<(Rational, Rational)>,
        old: Rational,
        new: Rational,
        frame: Rational,
    ) -> Result<Self, TimeError> {
        let mut kept = vec![(None, None, Rational::ZERO)];
        for (edge, delta) in changes {
            let start = edge.checked_add(delta.min(Rational::ZERO))?;
            let mut next = Vec::with_capacity(kept.len() + 1);
            for (from, to, shift) in kept {
                let (cut, on) = (start.checked_sub(shift)?, edge.checked_sub(shift)?);
                let end = to.map_or(cut, |to: Rational| to.min(cut));
                if from.is_none_or(|from| from < end) {
                    next.push((from, Some(end), shift));
                }
                let begin = from.map_or(on, |from: Rational| from.max(on));
                if to.is_none_or(|to| begin < to) {
                    next.push((Some(begin), to, shift.checked_add(delta)?));
                }
            }
            kept = next;
        }
        let steps = kept
            .windows(2)
            .filter_map(|w| Some((w[0].1?, w[1].0?, w[1].2)));
        let steps = steps.collect();
        Ok(Self {
            old,
            new,
            frame,
            steps,
        })
    }

    fn key(&self, time: Rational) -> Result<Option<Rational>, TimeError> {
        let at = time.checked_add(self.old)?;
        let n = self.steps.partition_point(|(start, _, _)| *start <= at);
        let shift = if n == 0 {
            Rational::ZERO
        } else {
            let (_, end, shift) = self.steps[n - 1];
            if at < end {
                return Ok(None);
            }
            shift
        };
        Ok(Some(at.checked_add(shift)?.checked_sub(self.new)?))
    }

    fn edges<T: Cuttable>(&self, keys: &mut Vec<T>) -> Result<(), TimeError> {
        for &(start, end, _) in &self.steps {
            let from = start.checked_sub(self.old)?;
            let to = end.checked_sub(self.old)?;
            if !keys.iter().any(|k| from <= k.time() && k.time() < to) {
                continue;
            }
            let same = T::same(keys, from, to);
            let last = if same {
                from
            } else {
                from.checked_sub(self.frame)?
            };
            T::cut(keys, to);
            T::cut(keys, last);
            let before = keys.iter_mut().find(|k| k.time() == last);
            let arriving = before.map(|key| {
                let (arriving, leaving) = key.sides();
                if !same {
                    *leaving = SideInterp::Hold;
                }
                *arriving
            });
            let after = keys.iter_mut().find(|k| k.time() == to);
            if let (true, Some(arriving), Some(key)) = (same, arriving, after) {
                *key.sides().0 = arriving;
            }
        }
        Ok(())
    }

    fn keys<T: Cuttable>(
        &self,
        keys: &mut Vec<T>,
        time: impl Fn(&mut T) -> &mut Rational,
    ) -> Option<()> {
        self.edges(keys).ok()?;
        let mut valid = true;
        keys.retain_mut(|key| {
            let t = time(key);
            match self.key(*t) {
                Ok(Some(next)) => {
                    *t = next;
                    true
                }
                Ok(None) => false,
                Err(_) => {
                    valid = false;
                    false
                }
            }
        });
        valid.then_some(())
    }
}

#[derive(Clone, Copy)]
struct Clock<'a>(&'a TimeMap);

impl Visitor for Clock<'_> {
    fn property(self, p: &mut Property) -> Option<()> {
        p.animation
            .map_clock(&mut |keys| self.0.keys(keys, |k| &mut k.time))?;
        if let Some(mut keys) = p.keys_under_expression() {
            self.0.keys(&mut keys, |k| &mut k.time)?;
            p.set_keys_under_expression(&keys);
        }
        Some(())
    }

    fn path_keys(self, path: &mut BezierPath, keys: &mut Vec<PathKeyframe>) -> Option<()> {
        if let Some(last) = keys.last() {
            let last = last.path.clone();
            self.0.keys(keys, |k| &mut k.time)?;
            if keys.is_empty() {
                *path = last;
            }
        }
        Some(())
    }
}

fn extra_channels() -> impl Iterator<Item = TransformProp> {
    use TransformProp::*;
    [
        PoiX,
        PoiY,
        PoiZ,
        Zoom,
        FocusDistance,
        Aperture,
        BlurLevel,
        LightIntensity,
        LightColourR,
        LightColourG,
        LightColourB,
        ConeAngle,
        ConeFeather,
        LightRadius,
        FalloffDistance,
        LightWidth,
        LightHeight,
        ShadowDarkness,
        ShadowDiffusion,
        HazeAmount,
        HazeDensity,
        HazeColourR,
        HazeColourG,
        HazeColourB,
        HazeFalloff,
        HazeScatter,
        HazeNoise,
        HazeNoiseSize,
        HazeNoiseSpeed,
        BackgroundBlur,
    ]
    .into_iter()
}

impl Clock<'_> {
    fn retime(self, layer: &mut Layer, converted: bool) -> Option<()> {
        if converted {
            layer.graph_inputs = None;
        }
        transfer::visit_attributes(self, layer)?;
        if let Some(block) = &mut layer.puppet {
            if let Some(time) = self.0.key(block.reference_time).ok()? {
                block.reference_time = time;
            }
        }
        for prop in extra_channels() {
            if let Some(p) = layer.prop_mut(prop) {
                self.property(p)?;
            }
        }
        match &mut layer.kind {
            LayerKind::Shape { contents } => self.visit(contents)?,
            LayerKind::Text { document } => {
                self.property(&mut document.path_offset)?;
                if let Some(keys) = &mut document.keys {
                    self.property(&mut keys.index)?;
                }
                if let Some(number) = &mut document.number {
                    self.property(&mut number.value)?;
                }
                for animator in &mut document.animators {
                    self.properties(crate::preset_parts::animator_rows(animator))?;
                }
            }
            _ => {}
        }
        Some(())
    }
}

fn write(comp: Uuid, before: &Layer, next: Layer, ops: &mut Vec<Op>) {
    let layer = before.id;
    for prop in transfer::channels().chain(extra_channels()) {
        let (Some(a), Some(b)) = (before.prop(prop), next.prop(prop)) else {
            continue;
        };
        if a.animation != b.animation {
            ops.push(Op::SetTransformProperty {
                comp,
                layer,
                prop,
                animation: b.animation.clone(),
            });
        }
        if a.extra != b.extra {
            ops.push(Op::SetTransformExpressionSlot {
                comp,
                layer,
                prop,
                slot: b.extra.get(crate::expression::script::SLOT_KEY).cloned(),
            });
        }
    }
    if before.volume_db != next.volume_db {
        ops.push(Op::SetLayerVolume {
            comp,
            layer,
            animation: next.volume_db.animation,
            slot: next
                .volume_db
                .extra
                .get(crate::expression::script::SLOT_KEY)
                .cloned(),
        });
    }
    if before.pan != next.pan {
        ops.push(Op::SetLayerPan {
            comp,
            layer,
            animation: next.pan.animation,
            slot: next
                .pan
                .extra
                .get(crate::expression::script::SLOT_KEY)
                .cloned(),
        });
    }
    if before.audio_routes != next.audio_routes {
        ops.push(Op::SetLayerRoutes {
            comp,
            layer,
            routes: next.audio_routes,
        });
    }
    if before.masks != next.masks {
        ops.push(Op::SetLayerMasks {
            comp,
            layer,
            masks: next.masks,
        });
    }
    if before.paint != next.paint {
        ops.push(Op::SetLayerPaint {
            comp,
            layer,
            strokes: next.paint,
        });
    }
    if before.puppet != next.puppet {
        ops.push(Op::SetLayerPuppet {
            comp,
            layer,
            puppet: next.puppet,
        });
    }
    if before.effects != next.effects {
        ops.push(Op::SetLayerEffects {
            comp,
            layer,
            effects: next.effects,
        });
    }
    if before.styles != next.styles {
        ops.push(Op::SetLayerStyles {
            comp,
            layer,
            styles: next.styles,
        });
    }
    if before.grade_versions != next.grade_versions {
        ops.push(Op::SetLayerGradeVersions {
            comp,
            layer,
            versions: next.grade_versions.map(Box::new),
        });
    }
    if before.graph != next.graph {
        ops.push(Op::SetLayerGraph {
            comp,
            layer,
            graph: Box::new(next.graph),
        });
    }
    if next.graph_inputs.is_some() && before.graph_inputs != next.graph_inputs {
        ops.push(Op::SetLayerGraphInputs {
            comp,
            layer,
            inputs: next.graph_inputs.map(Box::new),
        });
    }
    if before.transform.material.geometry != next.transform.material.geometry {
        ops.push(Op::SetLayerGeometry {
            comp,
            layer,
            geometry: next.transform.material.geometry,
        });
    }
    match next.kind {
        LayerKind::Shape { contents } if !matches!(&before.kind,LayerKind::Shape{contents:old} if *old==contents) => {
            ops.push(Op::SetShapeContents {
                comp,
                layer,
                contents,
            })
        }
        LayerKind::Text { document } if !matches!(&before.kind,LayerKind::Text{document:old} if *old==document) => {
            ops.push(Op::SetTextDocument {
                comp,
                layer,
                document,
                graph: None,
            })
        }
        kind @ LayerKind::Model { .. } if kind != before.kind => ops.push(Op::SetLayerKind {
            comp,
            layer,
            kind: Box::new(kind),
        }),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t: i64, value: f64) -> Keyframe {
        Keyframe {
            time: Rational::new(t, 1).unwrap_or(Rational::ZERO),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        }
    }

    #[test]
    fn keys_follow_changes_made_in_any_order() -> Result<(), TimeError> {
        let s = |n: i64| Rational::new(n, 1);
        let moved = |changes: &[(i64, i64)], keys: [i64; 5]| {
            let changes = changes.iter().map(|&(a, b)| Ok((s(a)?, s(b)?)));
            let changes = changes.collect::<Result<Vec<_>, TimeError>>()?;
            let map = TimeMap::new(changes, Rational::ZERO, Rational::ZERO, s(1)?)?;
            keys.iter()
                .map(|&k| Ok(map.key(s(k)?)?.map(|t| t.num())))
                .collect::<Result<Vec<_>, TimeError>>()
        };
        let all = [0, 2, 4, 6, 8];
        let two_in = moved(&[(0, 1), (1, 3)], all)?;
        assert_eq!(two_in, [4, 6, 8, 10, 12].map(Some));
        let taken_then_put = moved(&[(3, -2), (5, 2)], all)?;
        assert_eq!(taken_then_put, [Some(0), None, Some(2), Some(4), Some(8)]);
        let latest_first = moved(&[(7, -2), (3, -2)], all)?;
        assert_eq!(latest_first, [Some(0), None, Some(2), None, Some(4)]);
        let across = moved(&[(3, -2), (4, -3)], all)?;
        assert_eq!(across, [Some(0), None, None, Some(1), Some(3)]);
        Ok(())
    }

    #[test]
    fn what_follows_time_taken_out_keeps_its_level() -> Result<(), TimeError> {
        let frame = Rational::new(1, 10)?;
        let gone = vec![(Rational::new(13, 1)?, Rational::new(-2, 1)?)];
        let map = TimeMap::new(gone, Rational::ZERO, Rational::ZERO, frame)?;
        let level = |keys: Vec<Keyframe>, t: f64| {
            let mut p = Property {
                animation: Animation::Keyframed(keys),
                ..Property::zero()
            };
            Clock(&map).property(&mut p);
            p.value_at(t)
        };
        let fade = vec![at(10, 0.0), at(12, -20.0)];
        assert!((level(fade.clone(), 10.5) + 5.0).abs() < 1e-9);
        assert!((level(fade.clone(), 10.9) + 9.0).abs() < 1e-9);
        assert_eq!(level(fade.clone(), 11.0), -20.0);
        assert_eq!(level(fade, 20.0), -20.0);
        let mut layer = crate::edits::base_layer(
            "Sound".into(),
            LayerKind::Null,
            Rational::new(20, 1)?,
            Default::default(),
        );
        layer.volume_db.animation = Animation::Expression("value".into());
        layer
            .volume_db
            .set_keys_under_expression(&[at(10, 0.0), at(12, -20.0)]);
        layer.pan = layer.volume_db.clone();
        let mut next = layer.clone();
        let clock = Clock(&map);
        assert!(clock.property(&mut next.volume_db).is_some());
        assert!(clock.property(&mut next.pan).is_some());
        assert_eq!(next.pan.underneath(11.0), Some(-20.0));
        let mut ops = Vec::new();
        write(Uuid::nil(), &layer, next, &mut ops);
        assert!(matches!(
            &ops[..],
            [
                Op::SetLayerVolume { slot: Some(_), .. },
                Op::SetLayerPan { slot: Some(_), .. }
            ]
        ));
        let dip = vec![at(10, 0.0), at(12, -20.0), at(14, 0.0)];
        assert!((level(dip.clone(), 10.95) + 9.5).abs() < 1e-9);
        assert!((level(dip.clone(), 11.5) + 5.0).abs() < 1e-9);
        assert_eq!(level(dip, 12.0), 0.0);
        Ok(())
    }
}
