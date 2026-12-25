use lumit_core::fx::effects::camera_sensor::CameraSensor as Row;
use lumit_core::fx::optics::sensor::{self, AP1_TO_REC709, REC709_TO_AP1};
use lumit_core::fx::params::Params;
use lumit_gpu::fx::camera_sensor::CameraSensorOp;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

pub(crate) struct CameraSensor;
impl GpuEffect for CameraSensor {
    fn match_name(&self) -> &'static str {
        "camera_sensor"
    }
    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
        w: u32,
        h: u32,
        p: Params<'_>,
        _aux: AuxSlot<'_>,
    ) -> wgpu::Texture {
        let s = Row::packed_in(p, w, h);
        fx.camera_sensor(
            ctx,
            tex,
            w,
            h,
            &CameraSensorOp {
                to_ap1: REC709_TO_AP1,
                from_ap1: AP1_TO_REC709,
                gains: s.gains,
                clip: s.clip,
                hue_path: s.hue_path,
                purity: s.purity,
                shot: s.shot,
                read: s.read,
                chroma: s.chroma,
                inv_size: s.inv_size,
                inv_chroma_size: s.inv_chroma_size,
                seed: s.seed,
                tick: s.tick,
                low_pass: s.low_pass,
                dust: s.dust,
                dust_depth: s.dust_depth,
                origin: s.origin,
                debayer: s.debayer,
                kernel: sensor::kernel(s.model),
                mix: s.mix,
            },
        )
    }
}
