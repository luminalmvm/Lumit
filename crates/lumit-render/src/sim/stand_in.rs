use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};

use lumit_core::edits::base_layer;
use lumit_core::fx::points::trails::Trails;
use lumit_core::graph::LayerGraph;
use lumit_core::model::{Composition, Document, EffectInstance, Layer, LayerKind};
use uuid::Uuid;

struct Made {
    from: Weak<Document>,
    comp: Uuid,
    layer: Uuid,
    doc: Arc<Document>,
}

impl Made {
    fn held(&self) -> Option<(&Composition, &Layer)> {
        let comp = self.doc.comp(self.comp)?;
        Some((comp, comp.layers.iter().find(|l| l.id == self.layer)?))
    }
}

const KEPT: usize = 8;

static MADE: Mutex<VecDeque<Made>> = Mutex::new(VecDeque::new());

fn with_layer(
    doc: &Arc<Document>,
    comp: Uuid,
    (effects, graph): (&[EffectInstance], &LayerGraph),
) -> Option<Made> {
    let mut out = Document::clone(doc);
    let to = out.comp_mut(comp)?;
    let mut layer = base_layer(
        String::new(),
        LayerKind::Adjustment,
        to.duration.0,
        Default::default(),
    );
    layer.id = effects.first()?.id;
    layer.effects = effects.to_vec();
    layer.graph = graph.clone();
    let id = layer.id;
    to.layers.insert(0, layer);
    Some(Made {
        from: Arc::downgrade(doc),
        comp,
        layer: id,
        doc: Arc::new(out),
    })
}

pub(crate) fn carriage(
    doc: &Arc<Document>,
    comp: &Composition,
    (effects, graph): (&[EffectInstance], &LayerGraph),
    e: &EffectInstance,
    clone: (u32, u32),
) -> Option<Trails> {
    let mut kept = MADE.lock().ok()?;
    kept.retain(|m| m.from.strong_count() > 0);
    let known = kept.iter().position(|m| {
        m.comp == comp.id
            && std::ptr::eq(m.from.as_ptr(), Arc::as_ptr(doc))
            && m.held()
                .is_some_and(|(_, l)| l.effects == effects && l.graph == *graph)
    });
    let made = match known {
        Some(at) => kept.remove(at)?,
        None => with_layer(doc, comp.id, (effects, graph))?,
    };
    let out = made.held().and_then(|(comp, layer)| {
        let e = layer.effects.iter().find(|own| own.id == e.id)?;
        let inset = [0.0; 2];
        Some(crate::trails::carriage(
            &made.doc, comp, layer, e, clone, inset,
        ))
    });
    kept.push_front(made);
    kept.truncate(KEPT);
    out
}
