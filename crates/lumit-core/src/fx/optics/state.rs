use std::sync::Arc;

use crate::expression::ExpressionContext;
use crate::fx::lens_flare::grid;
use crate::fx::optics::{
    profile::{self, Look},
    seidel, vignette,
};
use crate::fx::registry::EffectDef;
use crate::model::{Composition, Document, EffectInstance, LayerKind};

pub const IGNORE_ROW: &str = "ignore_camera";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LensRole {
    Lens,
    FocalMm,
    FStop,
    FocusM,
    Sensor(&'static [f32]),
    When(f64),
    K1,
    K2,
    K3,
    K1Vertical,
    Independent,
    Squeeze,
    Breathing,
    Natural,
    Falloff,
    Aspect,
    Clip,
    Fringe,
    Spherical,
    Coma,
    Astigmatism,
    FieldCurvature,
    BokehSqueeze,
    Stretch,
    BloomSqueeze,
    Blades,
    Roundness,
    RoundStops,
    IrisRotation,
    Wear,
    RoundnessNow,
    RoundnessShare,
    EdgeSquash,
    Swirl,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensState {
    pub lens: Option<u32>,
    pub focal_mm: f32,
    pub fstop: Option<f32>,
    pub focus_m: f32,
    pub sensor_w_mm: f32,
    pub character: f32,
    pub diag_px: f32,
    pub widest: f32,
    pub look: Option<Look>,
}

impl LensState {
    pub fn at(doc: &Arc<Document>, comp: &Composition, t: f64) -> Option<Self> {
        let comp = &*crate::group::retime::stilled(comp, t);
        let camera = comp.active_camera(t)?;
        let LayerKind::Camera { zoom, options, .. } = &camera.kind else {
            return None;
        };
        let lens = options.lens.as_deref().filter(|l| l.drives)?;
        let context = crate::model::comp_context(doc, comp, t);
        let read = crate::model::context_reader(&context, t);
        let zoom = crate::track::active_camera_pose(doc, comp, t)
            .map_or_else(|| read(camera, zoom), |pose| pose.zoom);
        let library = crate::fx::lens_flare::coating::lens_entry(lens.lens_model);
        let table = profile::preset(lens.lens_model).filter(|_| lens.kept.is_none());
        let traced = match table {
            Some(_) => None,
            None => profile::traced(lens.kept.as_ref().map_or(library.text, |(_, t)| t)),
        };
        let chosen = table.or(traced.as_deref());
        let widest = match (&lens.kept, table, chosen) {
            (None, None, _) => library.native_fstop,
            (_, _, Some(p)) => p.wide_open_fstop,
            _ => 0.0,
        };
        let fstop = crate::camera::f_stop(zoom, read(camera, &options.aperture)) as f32;
        let focal_mm =
            crate::camera::focal_mm(zoom, options.film_size_mm, f64::from(comp.width)) as f32;
        Some(Self {
            lens: table.is_none().then_some(lens.lens_model),
            focal_mm,
            fstop: (fstop > 0.0).then(|| fstop.max(widest)),
            focus_m: (read(camera, &options.focus_distance) / options.px_per_metre.max(1e-6))
                as f32,
            sensor_w_mm: options.film_size_mm as f32,
            character: lens.character.max(0.0),
            diag_px: f64::from(comp.width).hypot(f64::from(comp.height)) as f32,
            widest,
            look: chosen.and_then(|p| p.at(focal_mm)),
        })
    }

    pub fn value(&self, role: LensRole) -> Option<f64> {
        match role {
            LensRole::Lens => self.lens.map(f64::from),
            LensRole::FocalMm => Some(f64::from(self.focal_mm)),
            LensRole::FStop => self.fstop.map(f64::from),
            LensRole::FocusM => Some(f64::from(self.focus_m)),
            LensRole::Sensor(widths) => widths
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    (a.1 - self.sensor_w_mm)
                        .abs()
                        .total_cmp(&(b.1 - self.sensor_w_mm).abs())
                })
                .map(|(i, _)| i as f64),
            LensRole::When(v) => self.look.map(|_| v),
            role => self.character_value(role).map(f64::from),
        }
    }

    fn character_value(&self, role: LensRole) -> Option<f32> {
        let l = self.look?;
        let c = self.character;
        let size = self.sensor_w_mm / profile::FULL_FRAME_MM;
        let f = self.fstop.unwrap_or(l.reference_fstop);
        let authored = f * vignette::AUTHORED_FSTOP / l.reference_fstop.max(0.1);
        let at = |i: usize| seidel::fstop_scales(authored)[i] / seidel::fstop_scales(f)[i];
        let open = (l.reference_fstop / f.max(0.1)).clamp(0.0, 1.0);
        Some(match role {
            LensRole::K1 => l.k1 * c * size.powi(2),
            LensRole::K2 => l.k2 * c * size.powi(4),
            LensRole::K3 => l.k3 * c * size.powi(6),
            LensRole::K1Vertical => l.k1_vertical * c * size.powi(2),
            LensRole::Independent => f32::from(u8::from(
                (l.squeeze - 1.0).abs() > 1e-6 || (l.k1_vertical - l.k1).abs() > 1e-9,
            )),
            LensRole::Squeeze => l.squeeze,
            LensRole::Breathing => l.breathing * c,
            LensRole::Natural => l.natural * c,
            LensRole::Falloff => l.falloff * size,
            LensRole::Aspect => l.aspect,
            LensRole::Clip => {
                l.clip * c * vignette::clip_at_fstop(1.0, authored)
                    / vignette::clip_at_fstop(1.0, f)
            }
            LensRole::Fringe => 0.5 * l.fringe * c * self.diag_px,
            LensRole::Spherical => l.spherical * c * at(0),
            LensRole::Coma => l.coma * c * at(1),
            LensRole::Astigmatism => l.astigmatism * c * at(2),
            LensRole::FieldCurvature => l.field_curvature * c,
            LensRole::BokehSqueeze => l.bokeh_squeeze.clamp(1.0, 2.0),
            LensRole::Stretch => l.stretch,
            LensRole::BloomSqueeze => l.bloom_squeeze,
            LensRole::Blades => l.iris?.blades,
            LensRole::Roundness => l.iris.map(|_| 0.0)?,
            LensRole::RoundStops => {
                let r = l.iris?.roundness;
                if r >= 0.999 {
                    16.0
                } else {
                    (1.5 * r.max(0.0) / (1.0 - r)).min(16.0)
                }
            }
            LensRole::IrisRotation => l.iris?.rotation,
            LensRole::Wear => l.iris?.wear,
            LensRole::RoundnessNow => {
                l.iris?;
                let stops = self.character_value(LensRole::RoundStops)?;
                let round = grid::round_to(self.widest.max(0.7), stops);
                100.0 * grid::effective_roundness(0.0, f, round)
            }
            LensRole::RoundnessShare => self.character_value(LensRole::RoundnessNow)? / 100.0,
            LensRole::EdgeSquash => {
                let clip = self.character_value(LensRole::Clip)?;
                let clipped = 70.0 * vignette::clip_at_fstop(clip, f);
                clipped.max(100.0 * l.cat_eye * c * open).clamp(0.0, 100.0)
            }
            LensRole::Swirl => (100.0 * l.swirl * c * open).clamp(0.0, 100.0),
            _ => return None,
        })
    }
}

fn following(e: &EffectInstance, context: &ExpressionContext) -> Option<LensState> {
    if e.bool_of(IGNORE_ROW).unwrap_or(false) {
        return None;
    }
    let comp = context.comp.and_then(|id| context.document.comp(id))?;
    LensState::at(&context.document, comp, context.comp_time)
}

pub fn sensor_mm(e: &EffectInstance, context: &ExpressionContext) -> Option<f32> {
    following(e, context).map(|s| s.sensor_w_mm)
}

pub fn camera_lens_text(comp: &Composition, t: f64) -> Option<Option<&str>> {
    let LayerKind::Camera { options, .. } = &comp.active_camera(t)?.kind else {
        return None;
    };
    let lens = options.lens.as_deref().filter(|l| l.drives)?;
    if lens.kept.is_none() && profile::preset(lens.lens_model).is_some() {
        return None;
    }
    Some(lens.kept.as_ref().map(|(_, text)| text.as_str()))
}

pub fn driven_rows(
    def: &dyn EffectDef,
    e: &EffectInstance,
    context: &ExpressionContext,
) -> Vec<(&'static str, f64)> {
    let table = def.follows_lens(e);
    let Some(state) = (!table.is_empty()).then(|| following(e, context)).flatten() else {
        return Vec::new();
    };
    table
        .iter()
        .filter_map(|(row, role)| state.value(*role).map(|v| (*row, v)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::effects::dof_pro::DofPro;
    use crate::fx::registry::EffectMetadata;

    fn fstop_of(inst: &EffectInstance, cx: Arc<ExpressionContext>) -> f32 {
        let stack = crate::fx::resolved::resolve_instance(
            inst,
            crate::fx::drivers::ResolvedDrivers::NONE,
            0.5,
            2202.9,
            1.0,
            &crate::fx::markers::MarkerContext::NONE,
            cx,
        );
        let op = stack.get(0).unwrap_or_else(|| unreachable!());
        <DofPro as EffectMetadata>::read(op.params).fstop
    }

    #[test]
    fn a_camera_lens_drives_the_fstop_unless_ignored() {
        let (mut doc, comp_id) = crate::fx::tests::lit_document(0);
        let comp = doc.comp_mut(comp_id).unwrap_or_else(|| unreachable!());
        let mut camera = crate::edits::fresh_camera(comp, "Camera".into(), None);
        if let LayerKind::Camera { zoom, options, .. } = &mut camera.kind {
            let aperture = crate::camera::aperture_for_f_stop(4.0, zoom.value_at(0.0));
            options.aperture = crate::anim::Property::fixed(aperture);
            options.lens = Some(Box::new(crate::camera_lens::CameraLens {
                drives: true,
                lens_model: 17,
                kept: None,
                character: 1.0,
            }));
        }
        comp.layers.push(camera);
        let cx = Arc::new(ExpressionContext {
            document: Arc::new(doc),
            comp: Some(comp_id),
            comp_time: 0.5,
            ..ExpressionContext::detached()
        });
        let mut inst =
            crate::fx::builtins::instantiate("dof_pro").unwrap_or_else(|| unreachable!());
        assert!((fstop_of(&inst, cx.clone()) - 4.0).abs() < 1e-3);
        for p in &mut inst.params {
            if p.id == IGNORE_ROW {
                p.value = crate::model::EffectValue::Bool(true);
            }
        }
        assert!((fstop_of(&inst, cx) - 1.4).abs() < 1e-3);
    }
}
