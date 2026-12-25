use lumit_core::fx::effects;
use lumit_core::fx::{params::Params, registry::EffectMetadata};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxKind, AuxSlot, GpuEffect};

type Tex = wgpu::Texture;

pub(crate) struct Dof;
impl GpuEffect for Dof {
    fn match_name(&self) -> &'static str {
        "dof"
    }
    /// **Depth of field's matte is its depth pass**: the referenced
    /// layer rendered alone at this raster, arriving on the one matte carriage
    /// every effect's matte uses. It declares no other aux, so this stays
    /// [`AuxKind::None`] — the matte is not an aux kind, it rides beside
    /// whatever kind an effect asks for.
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
        let Some(depth) = aux.matte() else {
            return tex.clone();
        };
        // A slot only ever arrives for an op whose matte row names something
        // (`build.rs`'s `mattes_for` predicate), so a depth pass being *here* is
        // precisely what "a depth layer is bound" meant in the old resolve arm —
        // the fact the bag cannot carry, since a Layer row never reaches it.
        let e = effects::dof::Dof::read(p);
        let d = e.packed(true, effects::dof::Dof::blades_of(p));
        fx.dof(
            ctx,
            tex,
            w,
            h,
            depth,
            &lumit_gpu::fx::dof::DofOp {
                focus: d.focus,
                range: d.range,
                near_aperture: d.near_aperture,
                far_aperture: d.far_aperture,
                blade_normals: d.blade_normals,
                blade_count: d.blade_count,
                apothem2: d.apothem2,
                roundness: d.roundness,
                rim: d.rim,
                aspect_scale: d.aspect_scale,
                reach: lumit_core::fx::cpu::dof_reach(&d),
                threshold: d.threshold,
                bokeh_power: d.bokeh_power,
                repeat_edge: d.repeat_edge,
                depth_bound: true,
                depth_channel: d.depth_channel,
                depth_invert: d.depth_invert,
                use_focus_point: d.use_focus_point,
                focus_point: d.focus_point,
                gamma: d.gamma,
                remove_edge_leak: d.remove_edge_leak,
                detect_edge_threshold: d.detect_edge_threshold,
                display: d.display,
                mix: d.mix,
                zebra: e.zebra,
            },
        )
    }
}

pub(crate) struct DofPro;
impl GpuEffect for DofPro {
    fn match_name(&self) -> &'static str {
        "dof_pro"
    }
    /// A lens kept in the effect, on the flare's lens carriage.
    fn aux(&self) -> AuxKind {
        AuxKind::LensFile
    }
    /// The depth is the Depth row: metres from a 3D precomp or a Depth wire,
    /// otherwise a 0..1 pass. Unset, the whole frame sits at the far distance.
    /// The Matte is the generic dissolve, run beside this. The lens is traced
    /// in lumit-core only when no table for these optics is kept.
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
        use lumit_core::fx::lens_blur;
        let e = effects::dof_pro::DofPro::read(p);
        let custom = aux.lens_file();
        let [_, _, fw, fh] = effects::vignette::frame_in(p, w, h);
        let mut optics = e.bake_inputs(fw as u32, fh as u32);
        optics.sensor_w_mm = effects::dof_pro::DofPro::sensor_in(p);
        let text = custom.map(|(_, text)| text.clone());
        let ray_text = text.clone();
        let picture = aux.layer_inputs().first().and_then(Option::as_ref);
        let depth = picture.map(|p| &p.tex);
        let aperture = <effects::dof_pro::DofPro as EffectMetadata>::SCHEMA
            .layer_inputs()
            .position(|row| row == "aperture")
            .and_then(|at| aux.layer_inputs().get(at)?.as_ref())
            .map(|l| &l.tex)
            .filter(|_| e.method == effects::dof_pro::METHOD_SHAPES);
        if aperture.is_some() {
            optics.aperture.shape = 1;
        }
        fx.lens_blur(
            ctx,
            tex,
            w,
            h,
            depth,
            &lumit_gpu::fx::lens_blur::LensBlurOp {
                bake_key: lens_blur::bake_key(&optics, custom.map(|(hash, _)| *hash)),
                depth_bound: depth.is_some(),
                depth_metres: picture.is_some_and(|p| p.depth),
                display_depth: e.display == 1,
                depth_channel: e
                    .depth_channel
                    .min(lumit_core::fx::builtins::CHANNEL_OPTIONS.len() as u32 - 1),
                depth_invert: e.depth_invert,
                focus_m: e.focus_m.max(0.01),
                use_focus_point: e.use_focus_point,
                focus_point: [e.focus_point_x, e.focus_point_y],
                near_m: e.near_m.max(0.01),
                far_m: e.far_m.max(0.01),
                sensor_w_mm: optics.sensor_w_mm,
                frame: [fw, fh],
                size: e.size.max(0.0),
                blades: optics.blades,
                rotation_deg: e.rotation,
                threshold: e.threshold.max(0.0),
                boost: e.boost,
                mix: (e.mix / 100.0).clamp(0.0, 1.0),
                max_span_px: e.max_blur.clamp(0.0, lens_blur::MAX_SPAN_PX),
                zebra: e.zebra,
                rays: if e.method == effects::dof_pro::METHOD_RAYS {
                    e.rays.clamp(3, 16384) as u32
                } else {
                    0
                },
                quality: e.quality.min(2),
                prep: lumit_gpu::fx::lens_blur_depth::LensBlurPrep {
                    kind: e.depth_is.min(4),
                    from_point: e.depth_from_point,
                    despeckle: e.despeckle,
                    edge_px: e.edge_fix.max(0.0),
                    edge_mode: e.edge_mode.min(2),
                    focus_range: e.focus_range.max(0.0),
                    range_edge: e.range_edge,
                    near_blur: e.near_blur.max(0.0),
                    far_blur: e.far_blur.max(0.0),
                    field_curvature: e.field_curvature.clamp(-4.0, 4.0),
                    flat_middle: (e.flat_middle / 100.0).clamp(0.0, 0.95),
                    tilt_deg: e.tilt.clamp(-60.0, 60.0),
                    swing_deg: e.swing.clamp(-60.0, 60.0),
                    miniature: e.miniature.max(0.01),
                    squeeze: e.squeeze.clamp(1.0, 4.0),
                    cats_eye: e.cats_eye.clamp(0.0, 4.0),
                },
            },
            &(std::sync::Arc::new(move || {
                let b = lens_blur::bake(&optics, text.as_deref())?;
                Some(lumit_gpu::fx::lens_blur::LensBlurBakeData {
                    kernels: b.kernels,
                    span_mm: b.span_mm,
                    dz_max_mm: b.dz_max_mm,
                    field_max_mm: b.field_max_mm,
                    focal_mm: b.focal_mm,
                    field_bins: lens_blur::FIELD_BINS as u32,
                    defocus_bins: lens_blur::DEFOCUS_BINS as u32,
                    azimuth_bins: lens_blur::AZIMUTH_BINS as u32,
                    kernel_res: lens_blur::KERNEL_RES as u32,
                })
            }) as lumit_gpu::fx::lens_blur::LensBlurBake),
            &move || {
                let r = lens_blur::ray_lens(&optics, ray_text.as_deref())?;
                Some(lumit_gpu::fx::lens_blur_rays::RayLensData {
                    surfaces: r.surfaces,
                    stop_r: r.stop_r,
                    sensor_z: r.sensor_z,
                    focal: r.focal,
                    ep_r: r.ep_r,
                    ep_z: r.ep_z,
                    roundness: r.roundness,
                    inf_cross_z: r.inf_cross_z,
                    focus_h: r.focus_h,
                    fringing: r.fringing,
                    glass: r.glass,
                })
            },
            picture.and_then(|p| p.scene.as_deref()),
            aperture,
        )
    }
}
