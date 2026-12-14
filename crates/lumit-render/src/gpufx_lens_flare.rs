use lumit_core::fx::effects;
use lumit_core::fx::{params::Params, registry::EffectMetadata};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxKind, AuxSlot, GpuEffect};

type Tex = wgpu::Texture;

pub(crate) struct LensDirt;
impl GpuEffect for LensDirt {
    fn match_name(&self) -> &'static str {
        "lens_dirt"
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
        let e = effects::lens_dirt::LensDirt::read(p);
        fx.lens_dirt(
            ctx,
            tex,
            w,
            h,
            &lumit_gpu::fx::lens_dirt::LensDirtOp {
                seed: e.seed,
                intensity: e.intensity.max(0.0),
                defocus: e.defocus(),
                scale: (e.scale / 100.0).max(0.01),
                dust: e.dust.clamp(0.0, 1.0),
                smudges: e.smudges.clamp(0.0, 1.0),
                haze: e.haze.clamp(0.0, 1.0),
                scratches: e.scratches.clamp(0.0, 1.0),
                droplets: e.droplets.clamp(0.0, 1.0),
                refraction: e.refraction.max(0.0),
                grit: e.grit.clamp(0.0, 1.0),
                hairs: e.hairs.clamp(0.0, 1.0),
                ambient: e.ambient.max(0.0),
                alone: e.display == 1,
                blades: e.blades.clamp(3, 16) as u32,
                roundness: e.roundness.clamp(0.0, 1.0),
                rotation_deg: e.rotation,
                threshold: e.threshold.max(0.0),
                spread: e.spread.max(0.0),
                tint: [e.tint[0], e.tint[1], e.tint[2]],
                tint_2: [e.tint_2[0], e.tint_2[1], e.tint_2[2]],
                gradient: e.colour == 1,
                variation: e.variation.clamp(0.0, 1.0),
                curvature: e.curvature.clamp(-2.0, 2.0),
                mix: (e.mix / 100.0).clamp(0.0, 1.0),
            },
            aux.layer_input(),
        )
    }
}

pub(crate) struct LensFlare;
impl GpuEffect for LensFlare {
    fn match_name(&self) -> &'static str {
        "lens_flare"
    }
    /// The custom `.lens` prescription: the k-th flare op binds the k-th entry.
    ///
    /// **The Matte source is no longer counted here**. It used to ride
    /// beside the prescription off one index, because both were the flare's
    /// private business; it is now the generic matte every effect can take, and
    /// the flare is simply one of the four that claim it inside their own maths
    /// — it reaches [`AuxSlot::matte`] off the one carriage, not a list of the
    /// flare's own.
    fn aux(&self) -> AuxKind {
        AuxKind::LensFile
    }
    /// The one wrapper that is not thin, and could not be: the flare needs a
    /// **bake** — the prescription parsed, every ghost path ray-probed and ranked,
    /// the starburst transformed — which is far too heavy to redo per frame, so it
    /// is handed over as a closure the GPU side runs only when its parameter-hash
    /// cache misses, and may run beside the frame rather than inside it
    /// (`FxEngine::set_deferred_flare_bakes`).
    ///
    /// Everything below the bake is still the registry's rule: no arithmetic of
    /// its own. Every frame-time number comes out of the one `lumit-core` module
    /// that owns the formulas (the CPU reference and the kernels read
    /// identical values), through the effect's `packed`.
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
        use lumit_core::fx::lens_flare as lf;
        let (matte, custom) = (aux.matte(), aux.lens_file());
        let schema = &<effects::lens_flare::LensFlare as EffectMetadata>::SCHEMA;
        let row = |id: &str| {
            let at = match aux.layer_inputs().len() {
                1 => (id == "depth_m").then_some(0),
                _ => schema.layer_inputs().position(|r| r == id),
            };
            at.and_then(|at| aux.layer_inputs().get(at)?.as_ref())
        };
        // The Depth row's metres, with a placed light's own distance.
        let effect = effects::lens_flare::LensFlare::read(p);
        let depth = row("depth_m").map(|d| (&d.tex, effect.light_distance_m.max(0.01)));
        let (lights, light_count) = effects::lens_flare::LensFlare::lights_of(p);
        let mut params = effect.packed(lights, light_count);
        if params.intensity <= 0.0 || params.mix <= 0.0 {
            return tex.clone();
        }
        let sensor = effects::lens_flare::LensFlare::DERIVED_SENSOR_MM;
        params.extras.sensor_w_mm = p.float(sensor, params.extras.sensor_w_mm).max(1.0);
        let picture = row("aperture").and_then(|l| {
            let side = lf::iris::PUPIL_RES as u32;
            let (px, pw, ph) =
                lumit_gpu::fx::common::readback_shrunk(fx, ctx, &l.tex, side).ok()?;
            let rot = params.aperture_rotation_deg.to_radians();
            Some(lf::iris::picture_open(&px, pw as usize, ph as usize, rot))
        });
        if let Some(t) = &picture {
            params.extras.aperture_key = lf::iris::picture_key(t);
        }
        let p = &params;

        let (tier_base, tier_lambda, flare_div) = lf::params::quality_ladder(p.quality);
        // The Detail dial scales the tier's base and wavelength count —
        // through the shared helpers, so this equals the CPU reference.
        let grid = lf::grid::detail_base(tier_base, p.detail);
        let lambda_count = lf::grid::detail_lambda(tier_lambda, p.detail);
        let energy = p.ghost_intensity;
        let (dust, dust_depth) = lumit_core::fx::optics::sensor::dust(
            lf::cpu::SENSOR_DUST_SEED,
            p.extras.sensor_dust * p.extras.dust_strength,
            p.fstop,
            w,
            h,
        );
        // The traced bands with their eight radiometric sub-samples,
        // Ghost intensity folded into every sub-weight — the bake's
        // auto-exposure gain joins it GPU-side.
        let bands: Vec<lumit_gpu::fx::lens_flare::tables::FlareBand> =
            lf::spectral::spectral_bands(lambda_count, p.dispersion)
                .into_iter()
                .map(|b| lumit_gpu::fx::lens_flare::tables::FlareBand {
                    traced_nm: b.traced_nm,
                    sub_idx: b.sub_idx,
                    sub_rgb: b
                        .sub_rgb
                        .map(|c| [c[0] * energy, c[1] * energy, c[2] * energy]),
                })
                .collect();
        let op = lumit_gpu::fx::lens_flare::tables::LensFlareOp {
            // Raster pixels → fraction here, where the raster is known (the
            // parameter is px@comp).
            light_frac: [p.light[0] / w.max(1) as f32, p.light[1] / h.max(1) as f32],
            // Manual mode's lights: ONE entry per light, size and all. An
            // area source is no longer replicated into point samples — every ray
            // integrates the extent itself, so the extent travels with the light.
            manual_lights: lf::params::manual_light(p, w, h)
                .iter()
                .map(|l| {
                    [
                        l.pos[0],
                        l.pos[1],
                        l.rgb[0],
                        l.rgb[1],
                        l.rgb[2],
                        l.extent[0],
                        l.extent[1],
                    ]
                })
                .collect(),
            intensity: p.intensity,
            bands,
            max_ghosts: p.max_ghosts,
            coating: p.coating,
            focus_m: p.focus_m,
            fstop: p.fstop,
            blades: p.blades,
            aperture_rotation_deg: p.aperture_rotation_deg,
            roundness: p.roundness,
            round_stops: p.extras.round_stops,
            aperture_softness: p.aperture_softness,
            ghost_softness: p.ghost_softness,
            grid,
            flare_div,
            screen_transform: lf::spectral::screen_transform(w, p.extras.sensor_w_mm),
            sensor_w_mm: p.extras.sensor_w_mm,
            starburst_intensity: p.starburst_intensity,
            scale: p.scale,
            anamorphic: p.anamorphic,
            source: p.source,
            threshold: p.threshold,
            threshold_softness: p.threshold_softness,
            light_tint: p.light_tint,
            use_source_colour: p.use_source_colour,
            matte_invert: p.matte_invert,
            blend: p.blend,
            mix: p.mix,
            bake_key: lf::grid::bake_key_with(p, custom.map(|(h, _)| *h)),
            max_lights: p.extras.max_lights,
            matte_hides: p.extras.matte_hides,
            glare: p.extras.glare,
            rings: p.extras.rings,
            ring_size_rad: p.extras.ring_size_deg.to_radians(),
            edge_bloom: p.extras.edge_bloom,
            barrel: lf::barrel::barrel_rgb(lf::barrel::drawn_amount(&p.extras), p.coating),
            barrel_traced: lf::barrel::traced_amount(&p.extras),
            sensor_edges: p.extras.edge_mask(),
            ghost_tint: p.extras.ghost_tint,
            dust,
            dust_depth,
        };
        let custom_text = custom.map(|(_, text)| text.clone());
        // Manual mode's frame-time grid probe: the GPU hands back its
        // cached bake's tables and this closure runs the one lumit-core probe
        // both twins share, at the frame's actual light direction.
        let light_frac = op.light_frac;
        let aspect = h as f32 / w.max(1) as f32;
        let probe = move |pb: &lumit_gpu::fx::lens_flare::tables::FlareProbeBake| {
            let needs = lf::grid::frame_grid_needs_from_rows(
                pb.surfaces,
                pb.ghosts,
                pb.sensor_z_mm,
                pb.focal_mm,
                pb.pupil_mm,
                pb.start_z_mm,
                pb.pair_count,
                lf::trace::light_direction(
                    light_frac,
                    aspect,
                    pb.focal_mm,
                    params.extras.sensor_w_mm,
                ),
                params.coating,
                lf::coating::fstop_scale(pb.native_fstop, params.fstop),
                lf::params::focus_shift_mm(params.focus_m, pb.focal_mm),
                params.extras.sensor_w_mm,
            );
            let view = lf::grid::baked_view(
                pb.surfaces,
                &[],
                pb.sensor_z_mm,
                pb.focal_mm,
                pb.native_fstop,
                pb.pupil_mm,
                pb.start_z_mm,
            );
            let lights = lf::params::manual_light(&params, w, h);
            (
                lf::grid::plan_frame_grids(grid, pb.spreads, &needs),
                lf::barrel::frame_walls(&view, &params, &lights, w, h)
                    .iter()
                    .map(|path| path[0])
                    .collect(),
            )
        };
        fx.lens_flare_at_depth(
            ctx,
            tex,
            w,
            h,
            &op,
            matte,
            depth,
            // The bake as something the bake thread can own and run: one
            // small `Arc` a flare a frame, beside a pass that traces hundreds of
            // thousands of rays. Whether it is actually run beside the frame or
            // inside it is the engine's policy, not this call's — see
            // `FxEngine::set_deferred_flare_bakes`.
            &(std::sync::Arc::new(move || {
                let b = lf::bake::bake_with(&params, custom_text.as_deref(), picture.as_deref());
                lumit_gpu::fx::lens_flare::tables::FlareBakeData {
                    surfaces: b
                        .surfaces
                        .iter()
                        .map(|s| {
                            [
                                s.radius_mm,
                                s.z_mm,
                                s.semi_ap_mm,
                                s.cauchy_a,
                                s.cauchy_b,
                                s.coating_layers,
                                s.is_stop,
                                0.0,
                            ]
                        })
                        .collect(),
                    ghosts: b.pairs.clone(),
                    spreads: b.spreads.clone(),
                    sensor_z_mm: b.sensor_z_mm,
                    focal_mm: b.focal_mm,
                    native_fstop: b.native_fstop,
                    pupil_mm: b.pupil_mm,
                    start_z_mm: b.start_z_mm,
                    energy_gain: b.energy_gain,
                    reflectance: [b.reflectance.as_slice(), &b.pupil].concat(),
                    pupil_side: (b.pupil.len() as f32).sqrt() as u32,
                    starburst: b.starburst,
                    sb_res: lf::params::STARBURST_RES,
                    sb_fields: lf::params::STARBURST_FIELDS as u32,
                }
            }) as lumit_gpu::fx::lens_flare::tables::FlareBake),
            &probe,
        )
    }
}
