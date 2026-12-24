use super::deposit::{deposit_pyramid_of, DepositDims, Scratch};
use super::detect::{depth_pass, DetectParams, DETECT_TILE, SUM_BYTES, TILE_BYTES};
use super::tables::{
    band_subs_of, placed_lights, FlareBake, FlareProbeBake, GpuCombo, LensFlareOp, ProbeAnswer,
    BARREL, BLEND_COUNT, LIGHT_BYTES, MAX_SOURCES, NO_BOUNCE, SHAPE_CELLS,
};
use super::trace::{
    barrel_grid_of, combo_deposit_cost, flare_pad_dims_of, frame_optics, frame_params,
    ghost_fresnel_of, ghost_grid_of, plan_batches, plan_flushes, plan_probes, seen_windows,
    GpuWindow, Seen, TraceParams, LOOK_SIDE, PROBE_SIDE, SOFT_SPREAD, SOFT_STEPS, STEPS_PER_SUBMIT,
    WINDOW_BYTES,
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

/// Scales the soft lights' glow is drawn at, each half the one before, and
/// the pixels between the samples of the finest (`glow_step`).
const GLOW_LEVELS: u32 = 6;

fn glow_step(w: u32, h: u32) -> u32 {
    ((w.min(h) + 135) / 270).max(2)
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
    frame: [f32; 4],
}

impl FxEngine {
    /// Apply one Lens flare (docs/08 §3.27) to a linear working texture,
    /// returning a new texture of the same size. `bake` is called only when
    /// the op's bake key misses the cache (the caller wraps
    /// `lumit_core::fx::lens_flare::bake::bake`). `matte` is the Matte source's
    /// rendered layer (the DoF layer-input shape) — read only when
    /// `op.source == 1`; an absent matte there means no sources, the
    /// labelled-no-op convention. The whole frame — source detection, trace,
    /// energy, the ghost trace and deposit in batches, and the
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
        // The frame's lights: placed ones are written here, and the kernels
        // below fill Matte mode's, any of which may be soft. With no matte
        // bound they never run, and an unset matte is the labelled no-op.
        let (lights_buf, light_count, soft) = if matte_mode {
            let rows = 2 * u64::from(MAX_SOURCES) + u64::from(MAX_SOURCES) * SHAPE_CELLS as u64;
            let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-lens-flare-lights"),
                size: rows * LIGHT_BYTES,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            (buffer, MAX_SOURCES, true)
        } else {
            let (rows, count, soft) = placed_lights(op);
            let buffer = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx-lens-flare-lights"),
                    contents: bytemuck::cast_slice(&rows),
                    usage: wgpu::BufferUsages::STORAGE,
                });
            (buffer, count, soft)
        };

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

        // Matte-mode source detection (impl note §6), before any trace pass
        // reads the lights: what each tile holds, how much light it stands
        // for, the serial top-K pick, then the shape of each light found.
        if live && matte_mode {
            if let Some(matte) = matte {
                let (mw, mh) = (matte.width(), matte.height());
                let tiles_x = mw.div_ceil(DETECT_TILE);
                let tiles_y = mh.div_ceil(DETECT_TILE);
                let tiles_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("fx-lens-flare-tiles"),
                    size: u64::from(tiles_x * tiles_y) * TILE_BYTES,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                });
                let sums_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("fx-lens-flare-shape-sums"),
                    size: SUM_BYTES,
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
                            scale: op.px_scale,
                            pad: [0; 3],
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
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: sums_buf.as_entire_binding(),
                        },
                    ],
                });
                for (pipeline, x, y) in [
                    (&lf.detect_tiles, tiles_x, tiles_y),
                    (&lf.detect_count, tiles_x.div_ceil(8), tiles_y.div_ceil(8)),
                    (&lf.detect_pick, 1, 1),
                    (&lf.detect_gather, tiles_x, tiles_y),
                    (&lf.detect_shape, MAX_SOURCES, 1),
                ] {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("fx-lens-flare-detect-pass"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(pipeline);
                    cpass.set_bind_group(0, &bind, &[]);
                    cpass.dispatch_workgroups(x, y, 1);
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
                    (op.frame[0] / op.sensor_w_mm),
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
            // Matte lights are only known on the card, so every wall is traced
            // there. The caller names the walls that matter for placed ones.
            let walls = if !matte_mode {
                probe(&FlareProbeBake {
                    surfaces: &baked.surface_rows,
                    sensor_z_mm: baked.sensor_z_mm,
                    focal_mm: baked.focal_mm,
                    native_fstop: baked.native_fstop,
                    pupil_mm: baked.pupil_mm,
                    start_z_mm: baked.start_z_mm,
                })
            } else if op.barrel_traced > 0.0 {
                let rows = &baked.surface_rows;
                (0..rows.len() as u32)
                    .filter(|&k| rows[k as usize][6] < 0.5)
                    .collect()
            } else {
                Vec::new()
            };
            let ghost_grid = ghost_grid_of(op.grid);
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
            let ghost_paths = baked.ghosts.iter().take(ghost_count).enumerate();
            let paths: Vec<([u32; 4], f32, f32)> = ghost_paths
                .map(|(gi, ghost)| {
                    let spread = baked.spreads.get(gi).copied().unwrap_or(1.0);
                    (*ghost, 0.0, spread)
                })
                .chain(
                    walls
                        .iter()
                        .map(|&k| ([k, BARREL, NO_BOUNCE, NO_BOUNCE], op.barrel_traced, 2.0)),
                )
                .collect();
            let combos: Vec<GpuCombo> = paths
                .iter()
                .flat_map(|&(path, barrel, spread)| {
                    let ring_fresnel = if path[1] == BARREL {
                        0.0
                    } else {
                        ghost_fresnel_of(spread * stop_scale, op.fstop, op.sensor_w_mm)
                    };
                    let bands = op.bands.iter().enumerate();
                    bands.map(move |(bi, band)| GpuCombo {
                        bounce1: path[0],
                        bounce2: path[1],
                        lambda_nm: band.traced_nm,
                        barrel,
                        band: bi as u32,
                        bounce3: path[2],
                        bounce4: path[3],
                        ring_fresnel,
                    })
                })
                .collect();
            if !combos.is_empty() {
                let bands = op.bands.len().max(1) as u32;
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
                let windows = paths.len() as u32;
                let need_windows = u64::from(windows * light_count) * WINDOW_BYTES;
                let frame = TraceParams {
                    windows,
                    ..frame_params(op, baked, w, h, (fpw, fph), div)
                };
                let reflectance = baked.reflectance_for(ctx, &op.bands);
                // Three fixed-point channels a pixel, across every level of
                // the deposit pyramid.
                let (level_count, accum_px) = deposit_pyramid_of(fpw, fph);
                let accum_bytes = accum_px * 3 * 4;
                let mut scratch = lf.take_scratch(ctx, need_windows, accum_bytes);
                // Start from nothing: the accumulator is pooled, so last
                // frame's sums are still in it.
                encoder.clear_buffer(&scratch.accum, 0, Some(accum_bytes));
                encoder.clear_buffer(&scratch.found, 0, Some(need_windows));
                let trace_bind = |scratch: &Scratch, params: TraceParams| {
                    let uniform =
                        ctx.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("fx-lens-flare-trace-params"),
                                contents: bytemuck::bytes_of(&params),
                                usage: wgpu::BufferUsages::UNIFORM,
                            });
                    let entries = [
                        &baked.surfaces,
                        &combos_buf,
                        &scratch.rays,
                        &scratch.found,
                        &scratch.windows,
                        &uniform,
                        &lights_buf,
                        &reflectance,
                        &bands_buf,
                    ];
                    let entries: Vec<_> = entries
                        .iter()
                        .enumerate()
                        .map(|(binding, buffer)| wgpu::BindGroupEntry {
                            binding: binding as u32,
                            resource: buffer.as_entire_binding(),
                        })
                        .collect();
                    ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("fx-lens-flare-trace-bind"),
                        layout: &lf.trace_layout,
                        entries: &entries,
                    })
                };
                let mut pending = 0u64;
                let whole = trace_bind(
                    &scratch,
                    TraceParams {
                        combo_count: combos.len() as u32,
                        light_count,
                        ..frame
                    },
                );
                let each_window = |encoder: &mut wgpu::CommandEncoder, pipeline, label| {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some(label),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(pipeline);
                    cpass.set_bind_group(0, &whole, &[]);
                    cpass.dispatch_workgroups((windows * light_count).div_ceil(64), 1, 1);
                };
                // A point's window is found in one look. A soft light takes a
                // second, along the way the first says its rays slide.
                let looks = [(&lf.probe, PROBE_SIDE), (&lf.look, LOOK_SIDE)];
                for (n, &(pipeline, side)) in looks[..1 + usize::from(soft)].iter().enumerate() {
                    if n == 1 {
                        each_window(&mut encoder, &lf.slide, "fx-lens-flare-slide-pass");
                    }
                    let surfaces = baked.surface_count;
                    for part in plan_probes(ghost_count as u32, light_count, surfaces) {
                        let bind = trace_bind(
                            &scratch,
                            TraceParams {
                                combo_count: part.windows * bands,
                                combo_offset: part.window_offset * bands,
                                light_count: part.lights,
                                light_offset: part.light_offset,
                                ..frame
                            },
                        );
                        {
                            let mut cpass =
                                encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                                    label: Some("fx-lens-flare-probe-pass"),
                                    timestamp_writes: None,
                                });
                            cpass.set_pipeline(pipeline);
                            cpass.set_bind_group(0, &bind, &[]);
                            cpass.dispatch_workgroups(
                                (side * side).div_ceil(64),
                                part.windows,
                                part.lights,
                            );
                        }
                        pending += part.steps(surfaces);
                        if pending >= STEPS_PER_SUBMIT {
                            drop(encoder);
                            ctx.flush();
                            encoder = ctx.encoder("fx-lens-flare-enc");
                            pending = 0;
                        }
                    }
                }
                each_window(&mut encoder, &lf.aim, "fx-lens-flare-aim-pass");

                // Read the windows back, so that only the ghosts the frame
                // holds are traced, each at its own size.
                let seen_bytes = u64::from(windows * light_count) * size_of::<GpuWindow>() as u64;
                let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("fx-lens-flare-windows-read"),
                    size: seen_bytes,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                encoder.copy_buffer_to_buffer(&scratch.windows, 0, &staging, 0, seen_bytes);
                drop(encoder);
                ctx.flush();
                let sides = seen_windows(ctx, &staging, (windows * light_count) as usize);
                let mut seen: Vec<Seen> = (0..windows * light_count)
                    .filter_map(|window| {
                        let ghost = (window % windows) as usize;
                        let barrel = ghost >= ghost_count;
                        let side = match &sides {
                            Some(sides) => *sides.get(window as usize)?,
                            None if barrel => barrel_grid_of(op.grid),
                            None => ghost_grid,
                        };
                        let spread = match paths.get(ghost)?.2 {
                            spread if soft && !barrel => spread.max(SOFT_SPREAD),
                            spread => spread,
                        };
                        let wide = if barrel { 1.0 } else { stop_scale };
                        let px = combo_deposit_cost(spread * wide, diag_px, side);
                        (side > 0).then_some(Seen {
                            window,
                            side,
                            barrel,
                            px,
                        })
                    })
                    .collect();
                seen.sort_by_key(|s| (s.barrel, std::cmp::Reverse(s.side)));
                let plan = plan_batches(&seen, bands, soft);
                scratch.fit_rays(ctx, plan.iter().fold(16, |r, b| r.max(b.ray_bytes)));
                encoder = ctx.encoder("fx-lens-flare-enc");
                if !seen.is_empty() {
                    let order: Vec<u32> = seen.iter().map(|s| s.window).collect();
                    let listed = ctx
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("fx-lens-flare-order"),
                            contents: bytemuck::cast_slice(&order),
                            usage: wgpu::BufferUsages::COPY_SRC,
                        });
                    encoder.copy_buffer_to_buffer(&listed, 0, &scratch.found, 0, listed.size());
                }

                // The resolve writes it once, at the end.
                let flare_view = flare_tex.create_view(&Default::default());
                let leaning = if soft {
                    SOFT_STEPS * baked.surface_count
                } else {
                    0
                };
                let surfaces = baked.surface_count + leaning.div_ceil(bands);
                let flushes = plan_flushes(&plan, surfaces, 0);
                for (bi, job) in plan.iter().enumerate() {
                    let batch_rays = job.side * job.side;
                    let rims = if soft {
                        batch_rays * job.bands * job.windows
                    } else {
                        0
                    };
                    let bind = trace_bind(
                        &scratch,
                        TraceParams {
                            combo_count: job.bands,
                            grid: job.side,
                            combo_offset: job.band,
                            light_count: job.windows,
                            ray_stride: batch_rays,
                            rims,
                            first: job.first,
                            ..frame
                        },
                    );
                    let deposit_dims =
                        ctx.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("fx-lens-flare-deposit-dims"),
                                contents: bytemuck::bytes_of(&DepositDims {
                                    head: [fpw, fph, light_count, level_count],
                                    batch: [job.bands, job.band, job.first, batch_rays],
                                    table: [bands, windows, job.windows, rims],
                                }),
                                usage: wgpu::BufferUsages::UNIFORM,
                            });
                    let deposit_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("fx-lens-flare-deposit-bind"),
                        layout: &lf.deposit_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: scratch.rays.as_entire_binding(),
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
                                binding: 5,
                                resource: scratch.windows.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 6,
                                resource: lights_buf.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 7,
                                resource: scratch.found.as_entire_binding(),
                            },
                        ],
                    });
                    // Each stage in its own pass: a patch reads the landings
                    // its neighbours traced, and the pass boundary is what
                    // makes those visible.
                    let [leaner, tracer] = if job.barrel {
                        lf.barrel_trace(&ctx.device)
                    } else {
                        &lf.trace
                    };
                    let stages = [
                        (leaner, &bind, 1, "fx-lens-flare-lean-pass"),
                        (tracer, &bind, job.bands, "fx-lens-flare-trace-pass"),
                        (
                            &lf.deposit,
                            &deposit_bind,
                            job.bands,
                            "fx-lens-flare-deposit-pass",
                        ),
                    ];
                    for &(pipeline, bind, bands, label) in &stages[usize::from(!soft)..] {
                        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some(label),
                            timestamp_writes: None,
                        });
                        cpass.set_pipeline(pipeline);
                        cpass.set_bind_group(0, bind, &[]);
                        cpass.dispatch_workgroups(job.side.div_ceil(8).pow(2), bands, job.windows);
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
                // added its light.
                let resolve_dims =
                    ctx.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("fx-lens-flare-resolve-dims"),
                            contents: bytemuck::bytes_of(&DepositDims {
                                head: [fpw, fph, light_count, level_count],
                                batch: [0; 4],
                                table: [0; 4],
                            }),
                            usage: wgpu::BufferUsages::UNIFORM,
                        });
                let resolve_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-lens-flare-resolve-bind"),
                    layout: &lf.resolve_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: resolve_dims.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&flare_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: scratch.accum.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: lights_buf.as_entire_binding(),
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
        // skipped (identity path), and so must the glow with no soft light to
        // draw: a 1×1 black stands in.
        let black = work_texture(ctx, 1, 1, "fx-lens-flare-black");
        let sb_tex = baked.as_ref().map_or(&black, |b| &b.starburst);
        let fscale = op.scale.clamp(0.05, 20.0);
        let focal_px = baked
            .as_ref()
            .map_or(0.0, |b| b.focal_mm * (op.frame[0] / op.sensor_w_mm));
        let veil = if focal_px > 0.0 { 1.0 } else { 0.0 };
        let cp = CombineParams {
            w: w as f32,
            h: h as f32,
            fw: fw as f32,
            fh: fh as f32,
            intensity: op.intensity,
            sb_intensity: if live { op.starburst_intensity } else { 0.0 },
            sb_half: 0.6 * fscale * op.frame[0].min(op.frame[1]),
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
            frame: [
                0.5 * (w as f32 - op.frame[0]),
                0.5 * (h as f32 - op.frame[1]),
                op.frame[0],
                op.frame[1],
            ],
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
        let mut glow = black.create_view(&Default::default());
        let glowing = cp.sb_intensity > 0.0
            || [cp.glare, cp.rings, cp.bloom]
                .iter()
                .chain(&cp.barrel)
                .any(|&v| v > 0.0);
        if live && soft && glowing {
            let sb_view = sb_tex.create_view(&Default::default());
            for level in (0..GLOW_LEVELS).rev() {
                let apart = glow_step(w, h) << level;
                let [gw, gh] = [w, h].map(|n| n.div_ceil(apart) + 2);
                let to = crate::fx::lens_blur::scratch(
                    ctx,
                    gw,
                    gh,
                    wgpu::TextureFormat::Rgba32Float,
                    wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                    "fx-lens-flare-glow",
                )
                .create_view(&Default::default());
                let scale = ctx
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("fx-lens-flare-glow-scale"),
                        contents: bytemuck::cast_slice(&[level, 0, 0, 0]),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let texture = wgpu::BindingResource::TextureView;
                let entries = [
                    (2, texture(&sb_view)),
                    (4, cp_buf.as_entire_binding()),
                    (5, lights_buf.as_entire_binding()),
                    (6, texture(&glow)),
                    (7, texture(&to)),
                    (8, scale.as_entire_binding()),
                ]
                .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource });
                let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-lens-flare-glow-bind"),
                    layout: &lf.glow_layout,
                    entries: &entries,
                });
                {
                    let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("fx-lens-flare-glow-pass"),
                        timestamp_writes: None,
                    });
                    cpass.set_pipeline(&lf.glow);
                    cpass.set_bind_group(0, &bind, &[]);
                    cpass.dispatch_workgroups(gw.div_ceil(8), gh.div_ceil(8), 1);
                }
                glow = to;
            }
        }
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
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&glow),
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
