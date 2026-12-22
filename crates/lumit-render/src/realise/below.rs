use lumit_core::fx::effects::dof_pro::DofPro;
use lumit_core::fx::effects::particulate::rows_lens::{DOF_CAMERA, DOF_OWN};
use lumit_core::fx::effects::particulate::Particulate;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::CameraPose;
use lumit_gpu::composite::{Blend, CompositeLayer, Cut};
use lumit_gpu::mesh::ModelPicture;

use super::Realiser;
use crate::draw::{CompLayerDraw, LayerInputDraw};

pub(crate) struct Scene<'a> {
    pub metres_per_w: f32,
    pub depth: &'a mut Option<wgpu::Texture>,
    pub particles: &'a mut Option<wgpu::Texture>,
    pub exclude: bool,
}

pub(crate) fn lifts(e: &lumit_core::model::EffectInstance) -> bool {
    e.effect.match_name == DofPro::SCHEMA.match_name && e.effect.version >= 3
}

pub(super) fn px_per_metre(slots: &[LayerInputDraw]) -> Option<f64> {
    slots.iter().find_map(|s| match s {
        LayerInputDraw::Below(ppm, _) => Some(*ppm),
        LayerInputDraw::Several(list) => px_per_metre(list),
        _ => None,
    })
}

fn wants_lift(slots: &[LayerInputDraw]) -> bool {
    slots.iter().any(|s| match s {
        LayerInputDraw::Below(_, lift) => *lift,
        LayerInputDraw::Several(list) => wants_lift(list),
        _ => false,
    })
}

fn own_lens(l: &CompLayerDraw, camera: Option<CameraPose>) -> bool {
    let name = <Particulate as EffectMetadata>::SCHEMA.match_name;
    l.fx.iter()
        .filter(|op| op.def.schema().match_name == name)
        .map(|op| Particulate::read(op.params))
        .any(|p| {
            p.in_scene
                && match p.physical_lens.depth_of_field {
                    DOF_OWN => true,
                    DOF_CAMERA => camera.is_some_and(|c| c.dof.is_some()),
                    _ => false,
                }
        })
}

pub(super) fn exclude(adjustment: &CompLayerDraw) -> bool {
    wants_lift(&adjustment.dof_inputs)
        && adjustment.accumulation_below.is_none()
        && adjustment.temporal_below.is_none()
        && adjustment.opacity > 0.0
        && adjustment.fx.len() == 1
        && adjustment.fx.iter().any(|op| {
            let p = DofPro::read(op.params);
            p.display == 0 && p.mix > 0.0
        })
}

impl Realiser<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn separate_particles(
        &self,
        scene: &mut Scene<'_>,
        drawn: &mut Vec<(usize, Option<Cut>)>,
        models: &[ModelPicture],
        all: &[CompositeLayer<'_>],
        layers: &[CompLayerDraw],
        camera: Option<CameraPose>,
        (width, height): (u32, u32),
    ) {
        if !scene.exclude || models.is_empty() {
            return;
        }
        let start = layers
            .iter()
            .rposition(|l| !l.three_d || l.ends_run)
            .map_or(0, |i| i + 1);
        let lifted: Vec<_> = layers
            .iter()
            .enumerate()
            .skip(start)
            .filter(|(i, l)| {
                l.matte.is_none()
                    && l.blend == Blend::Normal
                    && l.mask_cov.is_none()
                    && l.mb.is_empty()
                    && models.iter().any(|m| &m.colour == all[*i].texture)
                    && own_lens(l, camera)
            })
            .map(|(i, _)| i)
            .collect();
        if lifted.is_empty() {
            return;
        }
        let run = &drawn[drawn.partition_point(|(i, _)| *i < start)..];
        let display = layers.iter().any(|l| l.display_blend);
        let drawn_layers: Vec<CompositeLayer<'_>> = run
            .iter()
            .map(|&(i, _)| CompositeLayer {
                blend: if lifted.contains(&i) {
                    Blend::Normal
                } else {
                    Blend::Erase
                },
                ..all[i].clone()
            })
            .collect();
        let cuts: Vec<Option<Cut>> = run.iter().map(|&(_, c)| c).collect();
        let colour = self.compositor.composite_joined(
            &self.ctx,
            width,
            height,
            [0.0; 4],
            &drawn_layers,
            camera.map(|pose| crate::export::camera_mat(width, height, pose)),
            None,
            self.render_scale,
            self.samples,
            None,
            &cuts,
            models,
            display,
        );
        *scene.particles = Some(colour);
        drawn.retain(|(i, _)| !lifted.contains(i));
    }

    pub(super) fn overlay(
        &self,
        onto: &wgpu::Texture,
        colour: &wgpu::Texture,
        blend: Blend,
        display: bool,
        (width, height): (u32, u32),
    ) -> wgpu::Texture {
        let over = CompositeLayer {
            texture: colour,
            size: (width as f32, height as f32),
            position: (0.0, 0.0),
            anchor: (0.0, 0.0),
            scale: (100.0, 100.0),
            rotation_deg: 0.0,
            opacity: 100.0,
            matte: None,
            blend,
            z: 0.0,
            rotation_x_deg: 0.0,
            rotation_y_deg: 0.0,
            three_d: false,
            layer_mask: None,
            pre: None,
            premultiplied: true,
        };
        self.compositor.composite_joined(
            &self.ctx,
            width,
            height,
            [0.0; 4],
            &[over],
            None,
            Some(onto),
            self.render_scale,
            1,
            None,
            &[],
            &[],
            display,
        )
    }
}
