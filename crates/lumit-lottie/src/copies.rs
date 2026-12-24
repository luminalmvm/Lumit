use std::sync::Arc;

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::fx::effects::template;
use lumit_core::model::{
    Composition, Document, EffectInstance, EffectValue, Layer, LayerKind, ProjectItem,
};
use lumit_core::template::placed;
use lumit_core::template::time::{copy_map, copy_time, Ends, Timing};
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::check::{arg, Issue, Place, Report};

pub(crate) struct Copies {
    pub doc: Arc<Document>,
    made: Vec<(Uuid, Uuid)>,
    seen: Vec<Uuid>,
    report: Report,
}

pub(crate) fn written(doc: &Arc<Document>, comp: &Composition) -> Copies {
    let mut copies = Copies {
        doc: doc.clone(),
        made: Vec::new(),
        seen: Vec::new(),
        report: Report::default(),
    };
    copies.walk(
        comp.id,
        &mut vec![comp.id],
        &Place::comp(comp.id, &comp.name),
    );
    copies
}

impl Copies {
    pub fn issues(self, mut found: Vec<Issue>) -> Vec<Issue> {
        for issue in &mut found {
            if let Some((_, from)) = self.made.iter().find(|(made, _)| *made == issue.comp) {
                issue.comp = *from;
            }
        }
        found.extend(self.report.finish());
        found.sort_by_key(|issue| issue.outcome);
        found
    }

    fn walk(&mut self, id: Uuid, above: &mut Vec<Uuid>, at: &Place) {
        if self.seen.contains(&id) {
            return;
        }
        self.seen.push(id);
        let count = self.doc.comp(id).map_or(0, |c| c.layers.len());
        for i in 0..count {
            let doc = self.doc.clone();
            let Some((comp, layer)) = doc.comp(id).and_then(|c| Some((c, c.layers.get(i)?))) else {
                continue;
            };
            let LayerKind::Precomp { comp: nested } = layer.kind else {
                continue;
            };
            if above.contains(&nested) {
                continue;
            }
            let place = at.layer(layer.id, &layer.name);
            let inner = self.write(&doc, comp, i, layer, &place).unwrap_or(nested);
            above.push(nested);
            self.walk(inner, above, &place.inside(nested));
            above.pop();
        }
    }

    fn write(
        &mut self,
        doc: &Arc<Document>,
        comp: &Composition,
        i: usize,
        layer: &Layer,
        place: &Place,
    ) -> Option<Uuid> {
        let LayerKind::Precomp { comp: nested } = layer.kind else {
            return None;
        };
        let timing = doc.comp(nested)?.template_timing();
        let timing = timing.filter(|_| layer.retime.is_none());
        let inst = layer.graph_inputs.as_ref();
        let (from, to) = (layer.in_point.0.to_f64(), layer.out_point.0.to_f64());
        let start = from - layer.start_offset.0.to_f64();
        let filled = inst.and_then(|_| placed::for_layer(doc, comp, layer, start, from, None));
        if timing.is_none() && filled.is_none() {
            return None;
        }
        let mut next = Document::clone(doc);
        let mut inner = nested;
        if let Some(filled) = filled {
            for item in &filled.items {
                if matches!(item, ProjectItem::Composition(c) if doc.comp(c.id).is_none()) {
                    next.items.push(item.clone());
                }
            }
            let mut made = filled.comp(nested)?.clone();
            inner = Uuid::now_v7();
            made.id = inner;
            next.items.push(ProjectItem::Composition(made.into()));
            self.made.push((inner, nested));
            if let Some(inst) = inst.filter(|_| layer.switches.visible) {
                self.moving(inst, place);
            }
        }
        let ends = inst.map_or(Ends::BOTH, template::ends);
        let held = next.comp_mut(comp.id)?.layers.get_mut(i)?;
        held.kind = LayerKind::Precomp { comp: inner };
        held.graph_inputs = None;
        if let Some(timing) = timing {
            held.retime = clock(timing, ends, start, to - from);
        }
        self.doc = Arc::new(next);
        Some(inner)
    }

    fn moving(&mut self, inst: &EffectInstance, place: &Place) {
        let still = |p: &Property| matches!(p.animation, Animation::Static(_));
        let held = template::held(inst);
        for param in inst.params.iter().filter(|p| held.has(&p.id)) {
            let moves = match &param.value {
                EffectValue::Float(p) => !still(p),
                EffectValue::Colour(c) => !c.iter().all(still),
                _ => false,
            };
            if !moves {
                continue;
            }
            let label = (held.controls.iter())
                .filter(|c| param.id.starts_with(&c.id))
                .max_by_key(|c| c.id.len())
                .map_or(&param.id, |c| &c.label);
            self.report.left_out(
                &place.part(label),
                "effect",
                format!("{label} is left out"),
                vec![arg("label", label.clone())],
            );
        }
    }
}

fn clock(timing: Timing, ends: Ends, start: f64, length: f64) -> Option<Property> {
    const STEP: f64 = 1e-4;
    let duration = timing.duration.max(0.0);
    let intro = timing.intro.clamp(0.0, duration);
    let outro = timing.outro.clamp(intro, duration);
    let head = if ends.intro { intro } else { 0.0 };
    let tail = if ends.outro { duration - outro } else { 0.0 };
    if head + tail < length || length.is_nan() || length <= 0.0 {
        return copy_map(timing, ends, start, length);
    }
    let cut = head * length / (head + tail);
    let mut keys: Vec<Keyframe> = Vec::new();
    for at in [0.0, cut - STEP, cut, length - STEP] {
        let time = Rational::from_f64_on_grid(start + at.max(0.0), Rational::FLICK_DEN).ok()?;
        if keys.last().is_some_and(|k| k.time >= time) {
            continue;
        }
        keys.push(Keyframe {
            time,
            value: copy_time(timing, ends, length, at.max(0.0)),
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        });
    }
    Some(Property {
        animation: Animation::Keyframed(keys),
        extra: serde_json::Map::new(),
    })
}
