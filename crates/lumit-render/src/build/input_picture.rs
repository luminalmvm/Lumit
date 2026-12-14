use lumit_core::model::{Composition, Document, Layer, LayerInputSource, LayerKind};
use lumit_core::sequence::{shown_at, transition, Shown};
use std::cell::OnceCell;
use std::collections::HashMap;
use uuid::Uuid;

pub(super) struct Sources<'a> {
    doc: &'a Document,
    comp: &'a Composition,
    time: f64,
    by_id: OnceCell<HashMap<Uuid, Source<'a>>>,
}

struct Source<'a> {
    layer: &'a Layer,
    active: OnceCell<Option<Box<Layer>>>,
}

impl<'a> Sources<'a> {
    pub(super) fn new(doc: &'a Document, comp: &'a Composition, time: f64) -> Self {
        Self {
            doc,
            comp,
            time,
            by_id: OnceCell::new(),
        }
    }

    pub(super) fn layer(&self, id: Uuid, mode: LayerInputSource) -> Option<&Layer> {
        let layers = self.by_id.get_or_init(|| {
            self.comp
                .layers
                .iter()
                .map(|layer| {
                    (
                        layer.id,
                        Source {
                            layer,
                            active: OnceCell::new(),
                        },
                    )
                })
                .collect()
        });
        let source = layers.get(&id)?;
        let base = source.layer;
        if !mode.folds_effects()
            || (!base.switches.fx
                && !matches!(base.kind, lumit_core::model::LayerKind::Sequence { .. }))
        {
            return Some(base);
        }
        let effective = source.active.get_or_init(|| {
            let lt = lumit_core::time::layer_time(self.time, base.start_offset.0);
            lumit_core::grade::groups::worn_at(self.doc, base, lt).map(Box::new)
        });
        Some(effective.as_deref().unwrap_or(base))
    }
}

pub(super) fn isolated(
    doc: &Document,
    comp: &Composition,
    src: &Layer,
    mode: LayerInputSource,
    lt: f64,
    decoded: Option<&crate::decode::CompLayerPixels>,
) -> Option<Composition> {
    let LayerKind::Sequence { clips } = &src.kind else {
        return None;
    };
    let picture = shown_at(clips, lt);
    let (size, separate) = match picture {
        Shown::One { clip, .. } if crate::overlap::plays(clip) => {
            (crate::overlap::natural(doc, clip, decoded)?, false)
        }
        Shown::Two {
            outgoing, incoming, ..
        } => {
            let split = transition::drawn_apart(doc, src, outgoing, incoming);
            if !split && !crate::overlap::plays(outgoing) && !crate::overlap::plays(incoming) {
                return None;
            }
            (crate::overlap::natural(doc, incoming, decoded)?, split)
        }
        _ => return None,
    };
    let mut alone = src.clone();
    alone.kind = LayerKind::Sequence {
        clips: clips.for_picture(picture, mode.folds_effects() && separate),
    };
    alone.effects.clear();
    alone.styles.clear();
    if !mode.applies_masks() {
        alone.masks.clear();
    }
    (alone.transform, alone.matte, alone.parent) = (Default::default(), None, None);
    (alone.blend, alone.puppet) = (Default::default(), None);
    alone.switches.visible = true;
    (alone.switches.solo, alone.switches.three_d) = (false, false);
    Some(Composition {
        id: comp.id,
        name: comp.name.clone(),
        width: size.0,
        height: size.1,
        frame_rate: comp.frame_rate,
        duration: comp.duration,
        background: comp.background,
        work_area: comp.work_area,
        layers: vec![alone],
        groups: Vec::new(),
        markers: comp.markers.clone(),
        motion_blur: comp.motion_blur,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: comp.lighting,
        blending: comp.blending,
        sound_mix: false,
        beat_grid: None,
        graph: None,
        extra: comp.extra.clone(),
    })
}
