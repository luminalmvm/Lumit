use flutter_rust_bridge::frb;
use lumit_core::anim::Property;
use lumit_core::fx::phys::wires::Wires;
use lumit_core::model::{Document, EffectValue, Layer, LayerKind};
use lumit_core::planes::sources;
use std::sync::Arc;
use uuid::Uuid;

use crate::api::effect::BridgeEffectInstance;
use crate::api::{layer::LayerReference, BridgeError};

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParticleHandle {
    pub id: u32,
    pub at: Vec<f64>,
    pub axis: Vec<f64>,
    pub rows: Vec<String>,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParticleWires {
    pub lines: Vec<f64>,
    pub faint: Vec<f64>,
    pub arrows: Vec<Vec<f64>>,
    pub handles: Vec<BridgeParticleHandle>,
    pub flat: bool,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParticleValue {
    pub row: String,
    pub value: f64,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParticleDrag {
    pub values: Vec<BridgeParticleValue>,
    pub wires: BridgeParticleWires,
}

fn bridged(w: &Wires, flat: bool) -> BridgeParticleWires {
    let flatten = |lines: &[[[f32; 3]; 2]]| {
        lines
            .iter()
            .flatten()
            .flatten()
            .map(|v| f64::from(*v))
            .collect()
    };
    BridgeParticleWires {
        lines: flatten(&w.lines),
        faint: flatten(&w.faint),
        arrows: w
            .arrows
            .iter()
            .map(|a| a.iter().flatten().copied().map(f64::from).collect())
            .collect(),
        handles: w
            .handles
            .iter()
            .enumerate()
            .map(|(id, h)| BridgeParticleHandle {
                id: id as u32,
                at: h.at.map(f64::from).to_vec(),
                axis: h
                    .axis
                    .map(|a| a.map(f64::from).to_vec())
                    .unwrap_or_default(),
                rows: h.rows(flat).into_iter().map(str::to_owned).collect(),
            })
            .collect(),
        flat,
    }
}

impl LayerReference {
    #[frb(sync)]
    pub fn get_particle_wires(
        &self,
        effect: Uuid,
        at_frame: i64,
        staged: Vec<BridgeEffectInstance>,
    ) -> Result<Option<BridgeParticleWires>, BridgeError> {
        let doc = self.staged(&staged)?;
        let frame = self.own_frame(&doc, at_frame);
        Ok(
            lumit_render::sim::phys_box::wires(&doc, self.comp_id, self.layer_id, effect, frame)
                .map(|(w, flat)| bridged(&w, flat)),
        )
    }

    pub(crate) fn own_frame(&self, doc: &Document, frame: i64) -> i64 {
        doc.comp(self.comp_id).map_or(frame, |comp| {
            lumit_core::group::retime::shown_frame(comp, self.layer_id, frame)
        })
    }

    pub(crate) fn wear(&self, layer: &mut Layer, staged: &[BridgeEffectInstance]) {
        let list = staged
            .iter()
            .map(BridgeEffectInstance::get_effects)
            .collect();
        if let (Some(id), LayerKind::Sequence { clips }) = (self.graph_clip, &mut layer.kind) {
            if let Some(clip) = clips.iter_mut().find(|c| c.id == id) {
                return clip.set_control_stack(list);
            }
        }
        layer.effects = list;
    }

    fn staged(&self, staged: &[BridgeEffectInstance]) -> Result<Arc<Document>, BridgeError> {
        let mut doc = self.snapshot()?;
        if !staged.is_empty() {
            if let Some(l) = Arc::make_mut(&mut doc)
                .comp_mut(self.comp_id)
                .and_then(|c| c.layers.iter_mut().find(|l| l.id == self.layer_id))
            {
                self.wear(l, staged);
            }
        }
        Ok(doc)
    }

    #[frb(sync)]
    pub fn drag_particle_handle(
        &self,
        effect: Uuid,
        at_frame: i64,
        handle: u32,
        to: Vec<f64>,
        staged: Vec<BridgeEffectInstance>,
    ) -> Result<Option<BridgeParticleDrag>, BridgeError> {
        let Ok([x, y, z]) = <[f64; 3]>::try_from(to) else {
            return Ok(None);
        };
        let mut doc = self.staged(&staged)?;
        let frame = self.own_frame(&doc, at_frame);
        let wires = |doc: &Arc<Document>| {
            lumit_render::sim::phys_box::wires(doc, self.comp_id, self.layer_id, effect, frame)
        };
        let Some((w, flat)) = wires(&doc) else {
            return Ok(None);
        };
        let Some(h) = w.handles.get(handle as usize) else {
            return Ok(None);
        };
        let values = h.drag([x, y, z].map(|v| v as f32), flat);
        if let Some(inst) = Arc::make_mut(&mut doc)
            .comp_mut(self.comp_id)
            .and_then(|c| c.layers.iter_mut().find(|l| l.id == self.layer_id))
            .and_then(|l| {
                let mut stack = sources::stack_mut(l, effect).iter_mut();
                stack.find(|e| e.id == effect)
            })
        {
            for p in &mut inst.params {
                if let Some((_, v)) = values.iter().find(|(row, _)| *row == p.id) {
                    p.value = EffectValue::Float(Property::fixed(f64::from(*v)));
                }
            }
        }
        let after = wires(&doc).map_or(w, |(w, _)| w);
        Ok(Some(BridgeParticleDrag {
            values: values
                .into_iter()
                .map(|(row, value)| BridgeParticleValue {
                    row: row.to_owned(),
                    value: f64::from(value),
                })
                .collect(),
            wires: bridged(&after, flat),
        }))
    }
}
