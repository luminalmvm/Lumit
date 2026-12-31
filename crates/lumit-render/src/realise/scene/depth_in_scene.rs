use super::{join, FRAMES};
use crate::gpufx::{AuxSlot, GpuEffect};
use lumit_core::fx::effects::depth_in_scene::{DepthInScene, DEPTH_IN_SCENE, KIND_METRES};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::phys_map::OwnLight;

const FAR_PX: f64 = 1e7;

pub(crate) struct Plate;

impl GpuEffect for Plate {
    fn match_name(&self) -> &'static str {
        DEPTH_IN_SCENE
    }

    fn run(
        &self,
        fx: &lumit_gpu::fx::FxEngine,
        ctx: &lumit_gpu::GpuContext,
        tex: &wgpu::Texture,
        _w: u32,
        _h: u32,
        params: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> wgpu::Texture {
        let Some(input) = aux.layer_inputs().first().and_then(Option::as_ref) else {
            return tex.clone();
        };
        let Some(frame) = FRAMES.with(|f| f.borrow().last().cloned()) else {
            return tex.clone();
        };
        let p = DepthInScene::read(params);
        let ppm = params
            .float(DepthInScene::DERIVED_PX_PER_METRE, 1000.0)
            .max(1e-6);
        let r = frame.render_scale.max(1e-6);
        let (cw, ch) = frame.comp;
        let target = lumit_gpu::composite::scaled_size(cw, ch, r);
        let (colour, inv_w) = fx.depth_in_scene(
            ctx,
            tex,
            &input.tex,
            &lumit_gpu::fx::depth_in_scene::DepthInSceneOp {
                target,
                render_scale: r,
                comp: (cw, ch),
                zoom: frame.camera.zoom.max(1.0) as f32,
                px_per_metre: ppm,
                kind: if input.depth {
                    KIND_METRES
                } else {
                    p.depth_is.min(4)
                },
                channel: p.depth_channel.min(4),
                invert: p.depth_invert,
                from_point: !input.depth && p.depth_from_point,
                near_m: p.near_m.max(0.01),
                far_m: p.far_m.max(0.02),
            },
        );
        let eye = frame.camera.position;
        let ahead = lumit_core::camera::forward(frame.camera.rotation_deg);
        let middle = glam::Vec3::new(
            (eye.0 + ahead.0 * FAR_PX) as f32,
            (eye.1 + ahead.1 * FAR_PX) as f32,
            (eye.2 + ahead.2 * FAR_PX) as f32,
        );
        join(inv_w, middle, None, OwnLight::None);
        colour
    }
}
