use super::{Clip, Rational};
use crate::anim::Property;
use crate::mask::{BezierPath, Mask, PathKeyframe};
use crate::model::{Document, EffectInstance, Layer, LayerKind};
use crate::shape::animation::Visitor;
use std::cell::RefCell;

#[derive(Default)]
struct Times(Vec<Rational>);

impl Times {
    fn add(&mut self, p: &Property) {
        p.animation.visit_times(&mut |t| self.0.push(t));
        if let Some(keys) = p.keys_under_expression() {
            self.0.extend(keys.into_iter().map(|k| k.time));
        }
    }

    fn controls(
        &mut self,
        effects: &[EffectInstance],
        masks: &[Mask],
        paint: &[crate::paint::PaintStroke],
        puppet: Option<&crate::puppet::PuppetBlock>,
    ) {
        for effect in effects {
            for param in &effect.params {
                param.for_each_property(|p| self.add(p));
            }
        }
        for mask in masks {
            self.0.extend(mask.path_keys.iter().map(|k| k.time));
            for p in [&mask.opacity, &mask.feather, &mask.expansion]
                .into_iter()
                .chain(&mask.vertex_feather)
            {
                self.add(p);
            }
        }
        for stroke in paint {
            self.add(&stroke.start);
            self.add(&stroke.end);
        }
        if let Some(block) = puppet {
            for pin in &block.pins {
                for p in [&pin.x, &pin.y, &pin.rotation, &pin.scale, &pin.amount] {
                    self.add(p);
                }
            }
        }
    }

    fn artwork(layer: &Layer) -> Vec<Rational> {
        let mut times = Self::default();
        for channel in crate::sequence::transfer::channels() {
            if let Some(p) = layer.transform.get(channel) {
                times.add(p);
            }
        }
        times.controls(
            &layer.effects,
            &layer.masks,
            &layer.paint,
            layer.puppet.as_ref(),
        );
        match &layer.kind {
            LayerKind::Text { document } => {
                times.add(&document.path_offset);
                if let Some(keys) = &document.keys {
                    times.add(&keys.index);
                }
                if let Some(number) = &document.number {
                    times.add(&number.value);
                }
                for animator in &document.animators {
                    for p in crate::preset_parts::animator_values(animator) {
                        times.add(p);
                    }
                }
            }
            LayerKind::Shape { contents } => {
                let collector = RefCell::new(times);
                let _ = (&collector).visit(&mut contents.clone());
                times = collector.into_inner();
            }
            _ => {}
        }
        let mut out = times.sorted();
        if !layer.start_offset.0.is_zero() {
            out.retain_mut(|t| match t.checked_add(layer.start_offset.0) {
                Ok(v) => {
                    *t = v;
                    true
                }
                Err(_) => false,
            });
        }
        out
    }

    fn sorted(mut self) -> Vec<Rational> {
        self.0.sort_unstable();
        self.0.dedup();
        self.0
    }
}

impl Visitor for &RefCell<Times> {
    fn property(self, p: &mut Property) -> Option<()> {
        self.borrow_mut().add(p);
        Some(())
    }
    fn path_keys(self, _: &mut BezierPath, keys: &mut Vec<PathKeyframe>) -> Option<()> {
        self.borrow_mut().0.extend(keys.iter().map(|key| key.time));
        Some(())
    }
}

impl Clip {
    pub fn strip_keys(
        &self,
        doc: &Document,
        stack: &[EffectInstance],
    ) -> (Vec<Rational>, Vec<Rational>) {
        let mut local = Times::default();
        local.controls(stack, &self.masks, &self.paint, self.puppet.as_deref());
        let source = match self.source {
            crate::sequence::ClipSource::Comp(id) if self.angle.is_none() => Some(id),
            crate::sequence::ClipSource::Adjustment => self.adjustment_coverage,
            _ => None,
        };
        let Some(layer) = source
            .and_then(|id| doc.comp(id))
            .and_then(crate::sequence::ownership::artwork_layer)
        else {
            return (local.sorted(), vec![]);
        };
        let keys = Times::artwork(layer);
        if self.retime.is_none() {
            local.0.extend(
                keys.into_iter()
                    .filter_map(|t| t.checked_sub(self.source_in).ok()),
            );
        } else if !keys.is_empty() {
            let Some(visits) = self.source_visits(&keys) else {
                return (local.sorted(), keys);
            };
            for visit in visits {
                local.0.push(visit.first);
                if !visit.end_exclusive && visit.last != visit.first {
                    local.0.push(visit.last);
                }
            }
        }
        (local.sorted(), vec![])
    }
}
