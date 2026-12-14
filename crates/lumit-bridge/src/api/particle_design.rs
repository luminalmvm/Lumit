use std::path::Path;
use std::sync::{Arc, OnceLock};

use flutter_rust_bridge::frb;
use lumit_core::anim::{Animation, Property};
use lumit_core::fx::effects::particulate::design;
use lumit_core::model::{Document, EffectInstance, EffectValue, LinearColour};
use lumit_eval::epoch::{Epoch, EpochToken};
use uuid::Uuid;

use crate::api::cache::BridgeFrameOverBudget;
use crate::api::composition::CompositionReference;
use crate::api::effect::BridgeEffectInstance;
use crate::api::layer::LayerReference;
use crate::api::state::BridgeRenderedFrame;
use crate::api::BridgeError;

const MOST_SHOWN: u64 = 200_000;
const MOST_IN_TILE: u64 = 20_000;
const TILE_SECONDS: f64 = 1.0;
const MOST_VARIANTS: u32 = 16;

#[frb(non_opaque)]
#[derive(Clone)]
pub struct BridgeParticlePreview {
    pub still: Option<BridgeRenderedFrame>,
    pub over: Option<BridgeFrameOverBudget>,
    pub amount: f64,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeParticlePreset {
    pub name: String,
    pub group: String,
    pub path: String,
    pub picture: Option<String>,
    pub shipped: bool,
}

#[must_use]
pub fn particle_library() -> Vec<BridgeParticlePreset> {
    let shipped = crate::api::presets::shipped_dir();
    crate::api::effect_presets::list_presets_for("particulate".into())
        .into_iter()
        .map(|p| {
            let path = Path::new(&p.path);
            let picture = path.with_extension("jpg");
            BridgeParticlePreset {
                shipped: shipped.as_ref().is_some_and(|d| path.starts_with(d)),
                picture: picture
                    .is_file()
                    .then(|| picture.to_string_lossy().into_owned()),
                name: p.name,
                group: p.group,
                path: p.path,
            }
        })
        .collect()
}

pub fn set_preset_picture(path: String, still: BridgeRenderedFrame) -> Result<(), BridgeError> {
    let path = Path::new(&path);
    let ours = path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(lumit_core::preset::PRESET_EXTENSION));
    let pixels = (still.width as usize) * (still.height as usize);
    if !ours || still.rgba.len() != pixels * 4 {
        return Err(BridgeError::InvalidPreset);
    }
    let rgb: Vec<u8> = still
        .rgba
        .chunks_exact(4)
        .flat_map(|p| match p {
            [r, g, b, a] => [*r, *g, *b].map(|c| ((u32::from(c) * u32::from(*a)) / 255) as u8),
            _ => [0; 3],
        })
        .collect();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 82)
        .encode(
            &rgb,
            still.width,
            still.height,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|_| BridgeError::WriteFailed)?;
    std::fs::write(path.with_extension("jpg"), bytes).map_err(|_| BridgeError::WriteFailed)
}

impl BridgeEffectInstance {
    #[frb(sync)]
    pub fn copy_particle_rows(&mut self, from: &BridgeEffectInstance, rows: Vec<String>) {
        let all: Vec<&str> = from.effect.params.iter().map(|p| p.id.as_str()).collect();
        let picked: Vec<&str> = rows.iter().map(String::as_str).collect();
        let rows = if picked.is_empty() { all } else { picked };
        design::copy_rows(&from.effect, &mut self.effect, &rows);
    }
}

impl LayerReference {
    #[frb(sync)]
    pub fn particle_variants(
        &self,
        of: &BridgeEffectInstance,
        rows: Vec<String>,
        locked: Vec<String>,
        seed: u32,
        count: u32,
        wide: bool,
    ) -> Result<Vec<BridgeEffectInstance>, BridgeError> {
        let offset = self.item()?.start_offset.0;
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        let locked: Vec<&str> = locked.iter().map(String::as_str).collect();
        Ok((0..count.min(MOST_VARIANTS))
            .map(|i| {
                let e = design::vary(&of.effect, &rows, &locked, seed, i, wide);
                BridgeEffectInstance::new(e, offset)
            })
            .collect())
    }

    #[frb(sync)]
    pub fn particle_preset_systems(
        &self,
        text: String,
        at_frame: i64,
    ) -> Result<Vec<BridgeEffectInstance>, BridgeError> {
        let offset = self.item()?.start_offset.0;
        Ok(self
            .systems_from(&text, at_frame)?
            .into_iter()
            .map(|e| BridgeEffectInstance::new(e, offset))
            .collect())
    }
}

fn newest(tile: bool) -> EpochToken {
    static LANES: OnceLock<[Epoch; 2]> = OnceLock::new();
    let [main, tiles] = LANES.get_or_init(|| [Epoch::new(), Epoch::new()]);
    let epoch = if tile { tiles } else { main };
    epoch.bump();
    epoch.token()
}

fn physical(e: &EffectInstance) -> bool {
    e.enabled && e.effect.match_name == "particulate"
}

fn scaled(p: &mut Property, by: f64) {
    match &mut p.animation {
        Animation::Static(v) => *v *= by,
        Animation::Keyframed(keys) => keys.iter_mut().for_each(|k| k.value *= by),
        Animation::Expression(_) => {}
    }
}

fn cap(doc: &mut Arc<Document>, at: (Uuid, Uuid), frame: u64, tile: bool) -> f64 {
    let ids: Vec<Uuid> = doc
        .comp(at.0)
        .and_then(|c| c.layers.iter().find(|l| l.id == at.1))
        .map(|l| {
            l.effects
                .iter()
                .filter(|e| physical(e))
                .map(|e| e.id)
                .collect()
        })
        .unwrap_or_default();
    let frame = i64::try_from(frame).unwrap_or(i64::MAX);
    let counts: Vec<(Uuid, u64)> = ids
        .into_iter()
        .filter_map(|id| {
            lumit_render::sim::phys_box::most_alive(doc, at.0, at.1, id, frame)
                .map(|n| (id, u64::from(n)))
        })
        .collect();
    let all: u64 = counts.iter().map(|(_, n)| n).sum();
    let most = if tile { MOST_IN_TILE } else { MOST_SHOWN };
    let by = (most as f64 / all.max(1) as f64).min(1.0);
    if by >= 1.0 && !tile {
        return 1.0;
    }
    let Some(layer) = Arc::make_mut(doc)
        .comp_mut(at.0)
        .and_then(|c| c.layers.iter_mut().find(|l| l.id == at.1))
    else {
        return 1.0;
    };
    for e in &mut layer.effects {
        let Some(n) = counts.iter().find(|(id, _)| *id == e.id).map(|(_, n)| *n) else {
            continue;
        };
        for p in &mut e.params {
            match (p.id.as_str(), &mut p.value) {
                ("overall_amount", EffectValue::Float(v)) if by < 1.0 => scaled(v, by),
                ("physical_max_particles", EffectValue::Float(v)) => {
                    *v = Property::fixed((n as f64 * by).ceil().max(1000.0));
                }
                _ => {}
            }
        }
    }
    by
}

fn tile_frame(l: &lumit_core::model::Layer, rate: lumit_core::time::FrameRate, frame: u64) -> u64 {
    let begins = l
        .effects
        .iter()
        .filter(|e| physical(e))
        .filter_map(|e| e.float_at("begin_at", 0.0))
        .fold(f64::INFINITY, f64::min);
    let begins = if begins.is_finite() {
        begins.max(0.0)
    } else {
        0.0
    };
    let last = (l.start_offset.0.to_f64() + begins + TILE_SECONDS) * rate.fps();
    if last.is_finite() && last >= 0.0 {
        frame.min(last.ceil() as u64)
    } else {
        frame
    }
}

fn lighter_air(e: &mut EffectInstance) {
    for p in &mut e.params {
        match (p.id.as_str(), &mut p.value) {
            ("atmosphere_detail", EffectValue::Choice(n @ 1..=3)) => *n -= 1,
            ("atmosphere_cells", EffectValue::Float(v)) => scaled(v, 0.625),
            _ => {}
        }
    }
}

fn machine() -> (u64, u64) {
    static READ: OnceLock<(u64, u64)> = OnceLock::new();
    *READ.get_or_init(|| {
        (
            crate::api::system::video_memory_bytes(),
            crate::api::system::system_memory_bytes(),
        )
    })
}

impl CompositionReference {
    #[allow(clippy::too_many_arguments)]
    pub fn still_with_effects(
        &self,
        frame: u64,
        max_edge: u32,
        layer: LayerReference,
        staged: Vec<BridgeEffectInstance>,
        solo: bool,
        dragging: bool,
        tile: bool,
    ) -> Result<BridgeParticlePreview, BridgeError> {
        let token = newest(tile);
        let mut document = {
            let proj = self.project()?;
            let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            (*proj.store.snapshot()).clone()
        };
        let comp = document.comp_mut(self.id).ok_or(BridgeError::InvalidComp)?;
        let longest = comp.width.max(comp.height).max(1);
        let rate = comp.frame_rate;
        let mut frame = frame;
        if solo {
            comp.background = LinearColour::BLACK;
        }
        let mut found = false;
        for l in &mut comp.layers {
            let ours = l.id == layer.layer_id;
            found |= ours;
            if solo {
                l.switches.solo = ours;
            }
            if !ours {
                continue;
            }
            l.effects = staged
                .iter()
                .map(BridgeEffectInstance::get_effects)
                .collect();
            for e in l.effects.iter_mut().filter(|e| physical(e)) {
                if dragging || tile {
                    lighter_air(e);
                }
            }
            if tile {
                frame = tile_frame(l, rate, frame);
            }
            if let Some(head) = l.effects.iter_mut().find(|e| physical(e)).filter(|_| solo) {
                for p in &mut head.params {
                    if p.id == "composite_on_original" {
                        p.value = EffectValue::Bool(false);
                    }
                }
            }
        }
        if !found {
            return Err(BridgeError::InvalidLayer);
        }
        let mut document = Arc::new(document);
        let amount = cap(&mut document, (self.id, layer.layer_id), frame, tile);
        let scale = (f64::from(max_edge.max(1)) / f64::from(longest)).clamp(1e-4, 1.0) as f32;
        let (card, ram) = machine();
        let drawn = crate::render::with_ready(|r| {
            let _stop = lumit_render::cancel::Scope::new(token);
            let (vram, ram) = lumit_budget::budgets_for(card, ram, r.unified_memory());
            r.set_memory_budgets(vram, ram);
            let was = r.refuses_frames_over_budget();
            r.refuse_frames_over_budget(card != 0 && !(cfg!(windows) && r.unified_memory()));
            r.sync_colour(&document);
            let before = r.frames_over_budget();
            let out = r.render_preview(
                &document,
                self.id,
                frame,
                crate::render::quality_for(scale),
                scale,
            );
            let over = (r.frames_over_budget() != before)
                .then(|| r.over_budget())
                .flatten();
            r.refuse_frames_over_budget(was);
            (out.ok(), over)
        });
        let (still, over) = drawn.unwrap_or((None, None));
        Ok(BridgeParticlePreview {
            still: still.map(|(rgba, width, height)| BridgeRenderedFrame {
                frame,
                width,
                height,
                rgba,
            }),
            over: over.map(|o| BridgeFrameOverBudget {
                wanted: o.wanted,
                budget: o.budget,
                undoable: false,
            }),
            amount,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_of_a_staged_copy_leaves_the_effect_alone() {
        let project = crate::api::state::LumitBridgeState::new_project(None).expect("project");
        let comp = project.new_composition("Scene".into(), None).expect("comp");
        let layer = comp.add_solid_layer(None).expect("layer");
        layer.add_effect("particulate".into()).expect("added");
        let stack = || -> Vec<EffectInstance> {
            let staged = layer.get_effects().expect("stack");
            staged
                .iter()
                .map(BridgeEffectInstance::get_effects)
                .collect()
        };
        let before = stack();
        let mut staged = layer.get_effects().expect("stack");
        for p in staged.iter_mut().flat_map(|e| e.effect.params.iter_mut()) {
            if p.id == "overall_amount" {
                p.value = EffectValue::Float(Property::fixed(5.0));
            }
        }
        comp.still_with_effects(0, 64, layer, staged, true, true, false)
            .expect("a preview");
        assert_eq!(stack(), before);
    }
}
