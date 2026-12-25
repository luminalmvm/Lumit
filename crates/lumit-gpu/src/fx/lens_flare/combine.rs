use super::deposit::{deposit_pyramid_of, DepositDims};
use super::detect::{depth_pass, DetectParams, DETECT_TILE};
use super::tables::{
    band_subs_of, FlareBake, FlareProbeBake, GpuCombo, GpuLight, LensFlareOp, ProbeAnswer, BARREL,
    BLEND_COUNT, MAX_SOURCES, NO_BOUNCE,
};
use super::trace::{
    barrel_grid_of, combo_deposit_cost, flare_pad_dims_of, frame_optics, ghost_fresnel_of,
    pair_grid_of, plan_batches, plan_flushes, Batch, FrameOptics, TraceParams, SENSOR_MM,
};
use crate::fx::{work_texture, FxEngine};
use crate::GpuContext;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurParams {
    w: u32,
    h: u32,
    radius: u32,
    dir: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CombineParams {
    w: f32,
    h: f32,
    fw: f32,
    fh: f32,
    intensity: f32,
    sb_intensity: f32,
    sb_half: f32,
    squeeze: f32,
    fscale: f32,
    mix_amt: f32,
    light_count: u32,
    blend: u32,
    glare: f32,
    rings: f32,
    ring_rad: f32,
    focal_px: f32,
    bloom: f32,
    edges: u32,
    tint: [f32; 3],
    barrel: [f32; 3],
    dust: [[f32; 4]; 16],
    dust_depth: [[f32; 4]; 4],
}

impl FxEngine {
    /// Apply one Lens flare (docs/08 §3.27) to a linear working texture,
    /// returning a new texture of the same size. `bake` is called only when
    /// the op's bake key misses the cache (the caller wraps
    /// `lumit_core::fx::lens_flare::bake::bake`). `matte` is the Matte source's
    /// rendered layer (the DoF layer-input shape) — read only when
    /// `op.source == 1`; an absent matte there means no sources, the
    /// labelled-no-op convention. The whole frame — source detection, trace,
    /// energy, splat build, the additive ghost raster in batches, and the
    /// combine — encodes into ONE encoder and submits once.
    #[allow(clippy::too_many_arguments)]
    pub fn lens_flare(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &LensFlareOp,
        matte: Option<&wgpu::Texture>,
        bake: &FlareBake,
        probe: &dyn Fn(&FlareProbeBake) -> ProbeAnswer,
    ) -> wgpu::Texture {
        self.lens_flare_at_depth(ctx, src, w, h, op, matte, None, bake, probe)
    }

    /// [`Self::lens_flare`] with a depth in metres and the manual light's own
    /// distance: a light hidden behind something nearer makes no flare, and
    /// each light's starburst fades as it goes out of focus
    /// (`fx_lens_flare_depth.wgsl`).
    #[allow(clippy::too_many_arguments)]
    pub fn lens_flare_at_depth(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &LensFlareOp,
        matte: Option<&wgpu::Texture>,
        depth: Option<(&wgpu::Texture, f32)>,
        bake: &FlareBake,
        probe: &dyn Fn(&FlareProbeBake) -> ProbeAnswer,
    ) -> wgpu::Texture {
        use std::sync::atomic::Ordering;
        use wgpu::util::DeviceExt;
        if op.mix <= 0.0 || op.intensity <= 0.0 {
            return src.clone();
        }
        let out = work_texture(ctx, w, h, "fx-lens-flare-out");
        let lf = self.lens_flare.get();
        let ghost_count_max = op.max_ghosts.min(200);
        let substituted = lf.substitutions.load(Ordering::Relaxed);
        let baked = lf.baked(ctx, op, bake);
        let traced = (baked.is_some()
            && op.source != 1
            && depth.is_none()
            && !(op.matte_hides && matte.is_some())
            && lf.substitutions.load(Ordering::Relaxed) == substituted)
            .then(|| crate::fx::flare_keep::traced_key(op, w, h, ghost_count_max));
        let held = traced.and_then(|key| lf.kept.get(key));
        // A deferred bake that has nothing to fall back on yet leaves the
        // frame with no flare at all rather than a wrong one: `live` is
        // "there is something to draw", and everything below already reads it
        // as that.
        let live = baked.is_some();

        // Matte mode runs with MAX_SOURCES candidate slots (dead ones carry
        // zero weight and cost no fill); Manual and the prepared Lights mode
        // run one.
        let matte_mode = op.source == 1;
        // The frame's light list. Manual fills its slots from the CPU — one
        // per light, size and all; Matte mode overwrites the buffer
        // with the detection kernels below and may fill any of them, so it
        // always dispatches the lot.
        let mut light_rows = vec![GpuLight { row: [0.0; 8] }; MAX_SOURCES as usize];
        // Matte mode leaves every slot zero here on purpose: the detection
        // kernels below fill them, and if no matte is bound they never run —
        // which is what makes an unset matte the labelled no-op rather than a
        // manual light nobody asked for.
        let mut manual_count = 1;
        if !matte_mode {
            if op.manual_lights.is_empty() {
                light_rows[0] = GpuLight {
                    row: [
                        op.light_frac[0],
                        op.light_frac[1],
                        op.light_tint[0],
                        op.light_tint[1],
                        op.light_tint[2],
                        0.0,
                        0.0,
                        0.0,
                    ],
                };
            } else {
                let n = op.manual_lights.len().min(MAX_SOURCES as usize);
                for (slot, light) in op.manual_lights.iter().take(n).enumerate() {
                    light_rows[slot] = GpuLight {
                        row: [
                            light[0], light[1], light[2], light[3], light[4], light[5], light[6],
                            0.0,
                        ],
                    };
                }
                manual_count = n as u32;
            }
        }
        let light_count = if matte_mode {
            MAX_SOURCES
        } else {
            manual_count
        };
        let lights_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-flare-lights"),
                contents: bytemuck::cast_slice(&light_rows),
                usage: wgpu::BufferUsages::STORAGE,
            });

        let div = op.flare_div.max(1);
        let (fw, fh) = ((w / div).max(1), (h / div).max(1));
        // The buffer renders PADDED for Squeeze/Scale under 1: the
        // combine samples past the base extent there, and the padding puts
        // real flare where a zero-outside tap showed black. Geometry
        // is centred; the screen transform stays derived from the base.
        let (fpw, fph) = flare_pad_dims_of(fw, fh, op.anamorphic, op.scale);
        let flare_tex = held
            .clone()
            .unwrap_or_else(|| work_texture(ctx, fpw, fph, "fx-lens-flare-buffer"));

        let mut encoder = ctx.encoder("fx-lens-flare-enc");

        // Matte-mode source detection (impl note §6): tile maxima, then the
        // serial top-K pick — both before any trace pass reads the lights.
        if live && matte_mode {
            if let Some(matte) = matte {
                let (mw, mh) = (matte.width(), matte.height());
                let tiles_x = mw.div_ceil(DETECT_TILE);
                let tiles_y = mh.div_ceil(DETECT_TILE);
                let tiles_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("fx-lens-flare-tiles"),
                    // Twenty words per tile: the brightest pixel's
                    // luma and index, the gated coverage, colour and flux
                    // moments that describe the whole lit area of it, the
                    // patch it joins and that patch's sums, and which of
                    // its edge pixels are lit.
                    size: u64::from(tiles_x * tiles_y) * 80,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                });
                let dp = ctx
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("fx-lens-flare-detect-params"),
                        contents: bytemuck::bytes_of(&DetectParams {
                            w: mw,
                            h: mh,
                            tiles_x,
                            tiles_y,
                            threshold: op.threshold,
                            softness: op.threshold_softness,
                            use_source_colour: u32::from(op.use_source_colour),
                            invert: u32::from(op.matte_invert),
                            tint: op.light_tint,
                            max_lights: op.max_lights.clamp(1, MAX_SOURCES),
                        }),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-lens-flare-detect-bind"),
                    layout: &lf.detect_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(
                                &matte.create_view(&Default::default()),
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: tiles_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: lights_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: dp.as_entire_binding(),
                        },
                    ],
                });
                {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("fx-lens-flare-detect-tiles-pass"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(&lf.detect_tiles);
                    cpass.set_bind_group(0, &bind, &[]);
                    cpass.dispatch_workgroups(tiles_x, tiles_y, 1);
                }
                {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("fx-lens-flare-detect-pick-pass"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(&lf.detect_pick);
                    cpass.set_bind_group(0, &bind, &[]);
                    cpass.dispatch_workgroups(1, 1, 1);
                }
            }
            // No matte bound: the zero-filled lights render nothing — the
            // labelled-no-op convention for an unset layer reference.
        }
        let light_pass =
            |encoder: &mut wgpu::CommandEncoder, tex: &wgpu::Texture, words: [f32; 12]| {
                let (bgl, pipe) = lf.depth_pass.get_or_init(|| depth_pass(&ctx.device));
                let dp = ctx
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("fx-lens-flare-depth-params"),
                        contents: bytemuck::cast_slice(&words),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-lens-flare-depth-bind"),
                    layout: bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(
                                &tex.create_view(&Default::default()),
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: lights_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: dp.as_entire_binding(),
                        },
                    ],
                });
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("fx-lens-flare-depth-pass"),
                    timestamp_writes: None,
                });
                cpass.set_pipeline(pipe);
                cpass.set_bind_group(0, &bind, &[]);
                cpass.dispatch_workgroups(1, 1, 1);
            };
        if let (true, false, true, Some(matte)) = (live, matte_mode, op.matte_hides, matte) {
            let mut words = [0.0; 12];
            words[8] = f32::from_bits(light_count);
            words[9] = f32::from_bits(1 + u32::from(op.matte_invert));
            light_pass(&mut encoder, matte, words);
        }
        if let (true, Some((depth, light_m)), Some(baked)) = (live, depth, &baked) {
            light_pass(
                &mut encoder,
                depth,
                [
                    w as f32,
                    h as f32,
                    baked.focal_mm,
                    op.fstop,
                    op.focus_m,
                    op.screen_transform,
                    light_m,
                    f32::from_bits(u32::from(!matte_mode)),
                    f32::from_bits(light_count),
                    0.0,
                    0.0,
                    0.0,
                ],
            );
        }

        // Always clear the flare buffer (a zero-ghost frame must not read
        // stale memory). A live frame overwrites every texel in the
        // resolve, so this is what covers the idle one — and the frame that
        // plans no batches at all, whose resolve writes the cleared
        // accumulator's zeros.
        if held.is_none() {
            let view = flare_tex.create_view(&Default::default());
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fx-lens-flare-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }

        if let (None, Some(baked)) = (&held, &baked) {
            // Build the (ghost × wavelength) combo table for this frame; the
            // light dimension rides the dispatch z instead (its population is
            // only known GPU-side in Matte mode).
            let ghost_count = (ghost_count_max as usize).min(baked.ghosts.len());
            let gain = baked.energy_gain;
            // Manual mode's frame-time grid probe: ask the caller
            // (who owns the lumit-core maths) for the frame's final per-pair
            // grids — each pair's rung floor raised toward its need under
            // the frame's bounded ray headroom. Matte lights exist GPU-side
            // only, so Matte mode keeps the bake grids; the CPU reference
            // gates the same way and parity holds.
            let (frame_grids, walls) = if !matte_mode {
                probe(&FlareProbeBake {
                    surfaces: &baked.surface_rows,
                    ghosts: &baked.ghosts,
                    sensor_z_mm: baked.sensor_z_mm,
                    focal_mm: baked.focal_mm,
                    native_fstop: baked.native_fstop,
                    pupil_mm: baked.pupil_mm,
                    start_z_mm: baked.start_z_mm,
                    spreads: &baked.spreads,
                    pair_count: ghost_count,
                })
            } else if op.barrel_traced > 0.0 {
                let rows = &baked.surface_rows;
                (
                    Vec::new(),
                    (0..rows.len() as u32)
                        .filter(|&k| rows[k as usize][6] < 0.5)
                        .collect(),
                )
            } else {
                (Vec::new(), Vec::new())
            };
            // Each pair gets its own pupil grid by its measured image spread
            // (mirroring `lumit_core::fx::lens_flare::grid::pair_grid`), so
            // combos are sorted grid-major: a run of equal-grid combos is one
            // dispatch batch, and the scratch is sized for the widest grid.
            // The working stop shrinks the pupil, and with it every ghost —
            // which is what each path's rim-fringe scale is derived from.
            let stop_scale = frame_optics(
                baked.native_fstop,
                baked.focal_mm,
                op.fstop,
                op.focus_m,
                op.round_stops,
            )
            .stop_scale;
            // The flare buffer's diagonal scales each pair's bake spread
            // into the deposit-cost estimate the flush pacing reads.
            let diag_px = ((fpw * fpw + fph * fph) as f32).sqrt();
            let mut tagged: Vec<(u32, u64, GpuCombo)> =
                Vec::with_capacity(ghost_count * op.bands.len());
            for (gi, ghost) in baked.ghosts.iter().take(ghost_count).enumerate() {
                let spread = baked.spreads.get(gi).copied().unwrap_or(1.0);
                let rung = pair_grid_of(op.grid, spread);
                let pg = frame_grids.get(gi).copied().unwrap_or(rung);
                for (bi, band) in op.bands.iter().enumerate() {
                    tagged.push((
                        pg,
                        combo_deposit_cost(spread * stop_scale, diag_px, pg),
                        GpuCombo {
                            bounce1: ghost[0],
                            bounce2: ghost[1],
                            lambda_nm: band.traced_nm,
                            barrel: 0.0,
                            band: bi as u32,
                            bounce3: ghost[2],
                            bounce4: ghost[3],
                            ring_fresnel: ghost_fresnel_of(
                                spread * stop_scale,
                                op.fstop,
                                op.sensor_w_mm,
                            ),
                        },
                    ));
                }
            }
            // Stable sort: equal grids become contiguous runs and ties keep
            // the ranked pair order (determinism, §2.4).
            tagged.sort_by_key(|&(g, _, _)| g);
            let ghost_combos = tagged.len() as u32;
            let bg = barrel_grid_of(op.grid);
            for &k in &walls {
                for (bi, band) in op.bands.iter().enumerate() {
                    tagged.push((
                        bg,
                        combo_deposit_cost(2.0, diag_px, bg),
                        GpuCombo {
                            bounce1: k,
                            bounce2: BARREL,
                            lambda_nm: band.traced_nm,
                            barrel: op.barrel_traced,
                            band: bi as u32,
                            bounce3: NO_BOUNCE,
                            bounce4: NO_BOUNCE,
                            ring_fresnel: 0.0,
                        },
                    ));
                }
            }
            let combo_grids: Vec<u32> = tagged.iter().map(|&(g, _, _)| g).collect();
            let combo_costs: Vec<u64> = tagged.iter().map(|&(_, c, _)| c).collect();
            let combos: Vec<GpuCombo> = tagged.into_iter().map(|(_, _, c)| c).collect();
            if !combos.is_empty() {
                // The frame's dispatch plan. Combos are sorted
                // grid-major, so the table falls into runs of one grid; each
                // run is cut into batches of combos and chunks of lights that
                // fit the scratch budget, and every batch strides the scratch
                // by ITS OWN grid. One stride once served the whole
                // frame — the widest grid in it — so a single frame-filling
                // ghost made every compact ghost dispatch and draw at that
                // ghost's ray count, tens of times the rays they own.
                let split = ghost_combos as usize;
                let mut plan =
                    plan_batches(&combo_grids[..split], light_count, &combo_costs[..split]);
                plan.extend(
                    plan_batches(&combo_grids[split..], light_count, &combo_costs[split..])
                        .into_iter()
                        .map(|b| Batch {
                            combo_offset: b.combo_offset + ghost_combos,
                            ..b
                        }),
                );
                let combos_buf = ctx
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("fx-lens-flare-combos"),
                        contents: bytemuck::cast_slice(&combos),
                        usage: wgpu::BufferUsages::STORAGE,
                    });
                // The bands' sub-samples, carrying the exposure
                // gain the combo colour used to. Non-empty whenever the
                // combo table is: a combo exists only per band.
                let band_subs = band_subs_of(&op.bands, gain);
                let bands_buf = ctx
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("fx-lens-flare-bands"),
                        contents: bytemuck::cast_slice(&band_subs),
                        usage: wgpu::BufferUsages::STORAGE,
                    });
                // One scratch for the whole frame, big enough for its widest
                // batch and pooled between frames (see [`Scratch`]).
                let (need_rays, need_splats) = plan.iter().fold((16u64, 16u64), |(r, s), b| {
                    (r.max(b.ray_bytes), s.max(b.splat_bytes))
                });
                // Three fixed-point channels a pixel, across every level of
                // the deposit pyramid.
                let (level_count, accum_px) = deposit_pyramid_of(fpw, fph);
                let accum_bytes = accum_px * 3 * 4;
                let scratch = lf.take_scratch(ctx, need_rays, need_splats, accum_bytes);
                // Start from nothing: the accumulator is pooled, so last
                // frame's sums are still in it.
                encoder.clear_buffer(&scratch.accum, 0, Some(accum_bytes));

                // The resolve writes it once, at the end.
                let flare_view = flare_tex.create_view(&Default::default());
                let flushes = plan_flushes(&plan, baked.surface_count, &combo_costs);
                for (bi, job) in plan.iter().enumerate() {
                    let Batch {
                        grid,
                        combo_offset: offset,
                        combos: batch,
                        light_offset: light_from,
                        lights: light_chunk,
                        ..
                    } = *job;
                    let batch_rays = grid * grid;
                    // Frame-time optics shared with the CPU reference,
                    // plus the launch cell area in flare-buffer px².
                    let FrameOptics {
                        stop_scale,
                        wide_open,
                        sensor_shift_mm,
                    } = frame_optics(
                        baked.native_fstop,
                        baked.focal_mm,
                        op.fstop,
                        op.focus_m,
                        op.round_stops,
                    );
                    let st_flare = op.screen_transform / div as f32;
                    let cell_mm = 2.0 * baked.pupil_mm * stop_scale / (grid.max(2) - 1) as f32;
                    let params = ctx
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("fx-lens-flare-trace-params"),
                            contents: bytemuck::bytes_of(&TraceParams {
                                surface_count: baked.surface_count,
                                combo_count: batch,
                                grid,
                                combo_offset: offset,
                                coating: op.coating,
                                aspect: h as f32 / w.max(1) as f32,
                                focal_mm: baked.focal_mm * (SENSOR_MM[0] / op.sensor_w_mm),
                                screen_transform: st_flare,
                                raster_w: fpw as f32,
                                raster_h: fph as f32,
                                light_count: light_chunk,
                                sensor_shift_mm,
                                pupil_mm: baked.pupil_mm * stop_scale,
                                start_z_mm: baked.start_z_mm,
                                sensor_z_mm: baked.sensor_z_mm,
                                stop_scale,
                                cell_area_px: cell_mm * cell_mm * st_flare * st_flare,
                                ray_stride: batch_rays,
                                pupil_side: baked.pupil_side,
                                blades: op.blades.clamp(3, 16),
                                rot_rad: op.aperture_rotation_deg.to_radians(),
                                roundness: op.roundness.max(wide_open),
                                softness: op.aperture_softness,
                                light_offset: light_from,
                            }),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                    let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("fx-lens-flare-trace-bind"),
                        layout: &lf.trace_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: baked.surfaces.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: combos_buf.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: scratch.rays.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: scratch.splats.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 5,
                                resource: params.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 6,
                                resource: lights_buf.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 7,
                                resource: baked.reflectance.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 8,
                                resource: bands_buf.as_entire_binding(),
                            },
                        ],
                    });
                    // The deposit's own view of the frame: the flare
                    // buffer's size, and EXACTLY how many splats this batch
                    // filled. It has to be exact — the dispatch's last
                    // workgroup runs a tail of up to 63 idle threads, and a
                    // looser bound would have them deposit whatever the
                    // previous batch left in those slots.
                    let splats_here = light_chunk * batch * batch_rays;
                    let deposit_dims =
                        ctx.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("fx-lens-flare-deposit-dims"),
                                contents: bytemuck::bytes_of(&DepositDims {
                                    head: [fpw, fph, splats_here, level_count],
                                }),
                                usage: wgpu::BufferUsages::UNIFORM,
                            });
                    let deposit_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("fx-lens-flare-deposit-bind"),
                        layout: &lf.deposit_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: scratch.splats.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: scratch.accum.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: deposit_dims.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::TextureView(&flare_view),
                            },
                        ],
                    });
                    // Each stage in its own pass: the pass boundary is the
                    // write-then-read barrier between them. The splat stage
                    // reads its NEIGHBOURS' landings for the footprint,
                    // and a neighbour traced by another workgroup
                    // needs a pass boundary to be visible.
                    let stages: [(&wgpu::ComputePipeline, u32, &str); 2] = [
                        (
                            if offset >= ghost_combos {
                                lf.barrel_trace(&ctx.device)
                            } else {
                                &lf.trace
                            },
                            batch_rays,
                            "fx-lens-flare-trace-pass",
                        ),
                        (&lf.build_splats, batch_rays, "fx-lens-flare-splats-pass"),
                    ];
                    for (pipeline, x_items, label) in stages {
                        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some(label),
                            timestamp_writes: None,
                        });
                        cpass.set_pipeline(pipeline);
                        cpass.set_bind_group(0, &bind, &[]);
                        cpass.dispatch_workgroups(x_items.div_ceil(64), batch, light_chunk);
                    }
                    {
                        // The deposit: one thread per splat, scattering
                        // into the f32 accumulator. This is where the raster
                        // pass used to be, and the reason it is not one any
                        // more is that the blender could only sum in fp16.
                        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some("fx-lens-flare-deposit-pass"),
                            timestamp_writes: None,
                        });
                        cpass.set_pipeline(&lf.deposit);
                        cpass.set_bind_group(0, &deposit_bind, &[]);
                        cpass.dispatch_workgroups(splats_here.div_ceil(64), 1, 1);
                    }
                    // Hand over what is encoded before it grows into a
                    // submission the operating system would kill (see
                    // [`STEPS_PER_SUBMIT`]).
                    if flushes[bi] {
                        // The guard is dropped first because the flush needs
                        // the batch it borrows. Inside a frame batch this
                        // submits the frame so far and opens a fresh buffer;
                        // outside one it submits this pass's own. Either way
                        // the reason is unchanged — the scratch below is
                        // recycled once this work has gone to the driver.
                        drop(encoder);
                        ctx.flush();
                        encoder = ctx.encoder("fx-lens-flare-enc");
                    }
                }
                // One write into the fp16 texture, now that every batch has
                // added its light in f32. `splat_count` is nothing to
                // the resolve, which walks the raster rather than the splats.
                let resolve_dims =
                    ctx.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("fx-lens-flare-resolve-dims"),
                            contents: bytemuck::bytes_of(&DepositDims {
                                head: [fpw, fph, 0, level_count],
                            }),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                let resolve_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-lens-flare-resolve-bind"),
                    layout: &lf.deposit_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: scratch.splats.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: scratch.accum.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: resolve_dims.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&flare_view),
                        },
                    ],
                });
                {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("fx-lens-flare-resolve-pass"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(&lf.resolve);
                    cpass.set_bind_group(0, &resolve_bind, &[]);
                    cpass.dispatch_workgroups(fpw.div_ceil(8), fph.div_ceil(8), 1);
                }
                lf.put_scratch(scratch);
            }

            // Ghost blur: 3 separable box
            // passes over the flare buffer, ping-ponging through a scratch
            // texture — an even pass count lands the result back in
            // `flare_tex` for the combine.
            // Mirrors `lumit_core::fx::lens_flare::cpu::ghost_blur_radius`,
            // cap included (an uncapped radius on a 4K frame is a
            // thousand taps per pixel across six passes — a GPU timeout).
            // Ghost softness is px@comp and already raster pixels
            // here, so the radius is the number itself over the flare
            // buffer's own divisor — a distance the padding does not
            // change; the passes run over the padded buffer.
            let radius = {
                let r = op.ghost_softness.max(0.0) / op.flare_div.max(1) as f32;
                (r.round() as u32).min(80)
            };
            if radius > 0 {
                let scratch_tex = work_texture(ctx, fpw, fph, "fx-lens-flare-blur-scratch");
                for pass in 0..3u32 {
                    for dir in 0..2u32 {
                        let _ = pass;
                        let (src_t, dst_t) = if dir == 0 {
                            (&flare_tex, &scratch_tex)
                        } else {
                            (&scratch_tex, &flare_tex)
                        };
                        let bp = ctx
                            .device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("fx-lens-flare-blur-params"),
                                contents: bytemuck::bytes_of(&BlurParams {
                                    w: fpw,
                                    h: fph,
                                    radius,
                                    dir,
                                }),
                                usage: wgpu::BufferUsages::UNIFORM,
                            });
                        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("fx-lens-flare-blur-bind"),
                            layout: &lf.blur_layout,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: wgpu::BindingResource::TextureView(
                                        &src_t.create_view(&Default::default()),
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::TextureView(
                                        &dst_t.create_view(&Default::default()),
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: bp.as_entire_binding(),
                                },
                            ],
                        });
                        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some("fx-lens-flare-blur-pass"),
                            timestamp_writes: None,
                        });
                        cpass.set_pipeline(&lf.blur);
                        cpass.set_bind_group(0, &bind, &[]);
                        // x runs ALONG the blur axis in tiles of 64, y across
                        // it — the shape the line cache needs.
                        let (along, across) = if dir == 0 { (fpw, fph) } else { (fph, fpw) };
                        cpass.dispatch_workgroups(along.div_ceil(64), across, 1);
                    }
                }
            }
        }

        // Combine. The starburst texture must exist even when the bake was
        // skipped (identity path): bind a 1×1 black stand-in then.
        let black;
        let sb_tex = match &baked {
            Some(b) => &b.starburst,
            None => {
                black = work_texture(ctx, 1, 1, "fx-lens-flare-black");
                &black
            }
        };
        let fscale = op.scale.clamp(0.05, 20.0);
        let focal_px = baked
            .as_ref()
            .map_or(0.0, |b| b.focal_mm * op.screen_transform);
        let veil = if focal_px > 0.0 { 1.0 } else { 0.0 };
        let cp = CombineParams {
            w: w as f32,
            h: h as f32,
            fw: fw as f32,
            fh: fh as f32,
            intensity: op.intensity,
            sb_intensity: op.starburst_intensity,
            sb_half: 0.6 * fscale * w.min(h) as f32,
            squeeze: op.anamorphic.clamp(0.25, 4.0),
            fscale,
            mix_amt: op.mix,
            light_count,
            blend: op.blend.min(BLEND_COUNT - 1),
            glare: op.glare * veil,
            rings: op.rings * veil,
            ring_rad: op.ring_size_rad,
            focal_px,
            bloom: op.edge_bloom * veil,
            edges: op.sensor_edges,
            tint: op.ghost_tint,
            barrel: op.barrel.map(|b| b * veil),
            dust: op.dust,
            dust_depth: [0, 4, 8, 12].map(|i| {
                [
                    op.dust_depth[i],
                    op.dust_depth[i + 1],
                    op.dust_depth[i + 2],
                    op.dust_depth[i + 3],
                ]
            }),
        };
        let cp_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-flare-combine-params"),
                contents: bytemuck::bytes_of(&cp),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let combine_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-lens-flare-combine-bind"),
            layout: &lf.combine_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &src.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &flare_tex.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &sb_tex.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        &out.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: cp_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: lights_buf.as_entire_binding(),
                },
            ],
        });
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-lens-flare-combine-pass"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&lf.combine);
            cpass.set_bind_group(0, &combine_bind, &[]);
            cpass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        drop(encoder);
        if let (Some(key), None) = (traced, &held) {
            lf.kept.put(ctx, key, &flare_tex);
        }
        out
    }
}
