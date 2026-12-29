use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::fx::phys::prepared::Prepared;
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::phys::{emit_plan, twin};
use lumit_gpu::fx::lighting::LightingKind;
use lumit_gpu::fx::phys_draw::Pose;
use lumit_gpu::fx::phys_lit::{Beam, LitKind, LitLight, LitScene, MOST_LIGHTS};

use crate::sim::Source;

const BEAM_SALT: u32 = 0xA8BE_B101;
const LIT: u32 = 1;

fn metres(p: [f32; 3], ppm: f32) -> [f32; 3] {
    let k = 1.0 / ppm.max(1e-3);
    [p[0] * k, -p[1] * k, -p[2] * k]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 {
        v.map(|c| c / l)
    } else {
        [0.0, -1.0, 0.0]
    }
}

fn comp_lights(
    src: &Source<'_>,
    t: f64,
    ppm: f32,
    gain: f32,
    from_comp: glam::Mat4,
) -> Vec<LitLight> {
    let tc = t + src.layer.start_offset.0.to_f64();
    let context = Arc::new(ExpressionContext {
        document: Arc::clone(src.doc),
        comp: Some(src.comp.id),
        layer: Some(src.layer.id),
        comp_time: tc,
        current_depth: 0,
        inputs: None,
    });
    let read = lumit_core::model::context_reader(&context, tc);
    src.on_own_clock()
        .lights_at(
            tc,
            &read,
            crate::track::solves_for(src.doc),
            src.doc.colour_mixing,
        )
        .iter()
        .take(MOST_LIGHTS)
        .map(|l| {
            let g = crate::build::shading::lighting_light(l, false);
            let centre: [f32; 3] =
                std::array::from_fn(|k| g.corners.iter().map(|c| c[k]).sum::<f32>() * 0.25);
            let centre = from_comp.transform_point3(centre.into()).to_array();
            let axis = [g.axis[0], g.axis[1], g.axis[2]];
            let axis = from_comp.transform_vector3(axis.into()).to_array();
            let kind = match g.kind {
                LightingKind::Ambient => LitKind::Ambient,
                LightingKind::Parallel => LitKind::Parallel,
                _ if g.cone_cos >= -1.0 => LitKind::Spot,
                _ => LitKind::Point,
            };
            LitLight {
                kind,
                pos: metres(centre, ppm),
                dir: unit([axis[0], -axis[1], -axis[2]]),
                colour: g.colour.map(|c| c * gain),
                cos_outer: g.cone_cos,
                cos_inner: g.cone_inner,
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn scene(
    src: &Source<'_>,
    s: &Settings,
    d: &Prepared,
    albedo_luma: f32,
    pose: &Pose,
    (t, at): (f64, f64),
    ppm: f32,
    comp_lit: Option<glam::Mat4>,
) -> LitScene {
    let centre = emit_plan::pose(s, at).pos;
    let lit = s.glow_kind == LIT;
    LitScene {
        tint: s.lit_tint,
        sun: [d.lit_direction[0], d.lit_direction[1], d.lit_direction[2]],
        beam: Beam {
            width: s.beam_width,
            soft: s.beam_edge,
            rays: s.beam_streaks,
            lamp: s.beam_lamp,
            centre: std::array::from_fn(|k| centre[k] + s.beam_at[k]),
            seed: twin::mix32(s.seed as u32) ^ BEAM_SALT,
        },
        forward: pose.fwd,
        lights: match comp_lit.filter(|_| lit) {
            Some(from_comp) => comp_lights(src, t, ppm, d.lux_over_pi, from_comp),
            None => Vec::new(),
        },
        shadow: if lit { s.self_shadowing.max(0.0) } else { 0.0 },
        albedo_luma,
    }
}
