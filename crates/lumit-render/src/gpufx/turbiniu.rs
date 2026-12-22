use lumit_core::fx::{
    effects::turbiniu::Turbiniu as Controls, params::Params, registry::EffectMetadata,
};
use lumit_core::mask::MaskPolyline;
use lumit_gpu::{fx::FxEngine, GpuContext};

use super::{AuxSlot, GpuEffect, Tex};

pub(super) struct Turbiniu;

impl GpuEffect for Turbiniu {
    fn match_name(&self) -> &'static str {
        "turbiniu"
    }

    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &Tex,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> Tex {
        let controls = Controls::read(p);
        let scale = p.float(Controls::PX_SCALE, 1.0);
        let empty = MaskPolyline::default();
        let first = aux.mask_path_n(0).unwrap_or(&empty);
        let second = aux.mask_path_n(1).unwrap_or(&empty);
        if controls.mix <= 0.0 || first.length() <= 0.0 || second.length() <= 0.0 {
            return tex.clone();
        }
        let frame = lumit_core::fx::schema::frame_rect(p)
            .map_or([w, h], |[_, _, w, h]| [w as u32, h as u32]);
        let vertices = controls.geometry(first, second, scale, frame);
        if vertices.is_empty() {
            return tex.clone();
        }
        fx.turbiniu(
            ctx,
            tex,
            &vertices,
            controls.blending == 1,
            (controls.mix / 100.0).clamp(0.0, 1.0),
            &lumit_gpu::fx::turbiniu::TurbiniuStyle {
                five_samples: controls.multisampling == 1,
                soft: controls.edge == 1,
                add_up_to: controls.add_up_to / 100.0,
                core_colour: [
                    controls.core_colour[0],
                    controls.core_colour[1],
                    controls.core_colour[2],
                ],
                core_width: controls.core_width / 100.0,
                core_strength: controls.core_strength / 100.0
                    * controls.core_colour[3].clamp(0.0, 1.0),
                core_mixing: p.choice(Controls::CORE_MIXING, lumit_core::oklab::OKLAB),
            },
        )
    }
}
