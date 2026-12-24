use super::deposit::SCRATCH_BYTE_BUDGET;
use super::iris::GpuBaked;
use super::tables::{band_subs_of, placed_lights, FlareBake, GpuCombo, LensFlareOp};
use crate::fx::FxEngine;
use crate::GpuContext;

pub(crate) const RAY_BYTES: u64 = 32;

pub(super) const SOFT_STEPS: u32 = 2;

pub(super) const SOFT_SPREAD: f32 = 0.1;

/// Ray–surface steps one command buffer may hold before the frame submits
/// what it has and opens another.
///
/// **Why a frame is split at all.** Every operating system kills a graphics
/// submission that runs too long — macOS and Windows both watch for it — and
/// a killed submission does not merely drop a frame: it takes the device with
/// it, so the Viewer stays frozen for the rest of the session and re-opening
/// the project does not help, because the process's graphics device is the
/// thing that died. The flare's cost is set by parameters the user is free to
/// wind up (Quality, Max ghosts, an eight-source matte), so the frame is
/// broken into submissions small enough that no combination can reach the
/// watchdog. Splitting changes nothing about the picture: the batches are
/// queued in the same order and blend in the same order, they are merely
/// handed over in several pieces.
pub(crate) const STEPS_PER_SUBMIT: u64 = 48_000_000;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct TraceParams {
    pub(super) surface_count: u32,
    pub(super) combo_count: u32,
    pub(super) grid: u32,
    pub(super) combo_offset: u32,
    pub(super) coating: f32,
    pub(super) aspect: f32,
    pub(super) focal_mm: f32,
    pub(super) screen_transform: f32,
    pub(super) raster_w: f32,
    pub(super) raster_h: f32,
    pub(super) light_count: u32,
    pub(super) sensor_shift_mm: f32,
    pub(super) pupil_mm: f32,
    pub(super) start_z_mm: f32,
    pub(super) sensor_z_mm: f32,
    pub(super) stop_scale: f32,
    pub(super) cell_area_px: f32,
    pub(super) ray_stride: u32,
    pub(super) pupil_side: u32,
    pub(super) blades: u32,
    pub(super) rot_rad: f32,
    pub(super) roundness: f32,
    pub(super) softness: f32,
    pub(super) light_offset: u32,
    pub(super) bands: u32,
    pub(super) windows: u32,
    pub(super) probe_side: u32,
    pub(super) target_px: f32,
    pub(super) barrel_side: u32,
    pub(super) rims: u32,
    pub(super) pad: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuWindow {
    origin: [f32; 2],
    step: [f32; 2],
    side: u32,
    cell_area_px: f32,
    cells: [u32; 2],
    shear: [f32; 4],
}

pub(super) const WINDOW_BYTES: u64 = 64;

/// The frame-time optics both the production trace and the §8.5 debug hook
/// derive before filling [`TraceParams`] — shared with the CPU reference:
/// the stop-down scale, the wide-open roundness blend, and the thin-lens
/// focus shift (f²/(1000·d − f), exactly as the CPU reference computes
/// it). One place, so the two fills cannot drift.
pub(super) struct FrameOptics {
    pub(super) stop_scale: f32,
    pub(super) wide_open: f32,
    pub(super) sensor_shift_mm: f32,
}

pub(super) fn frame_optics(
    native_fstop: f32,
    focal_mm: f32,
    fstop: f32,
    focus_m: f32,
    round_stops: f32,
) -> FrameOptics {
    let stop_scale = if native_fstop > 0.0 && fstop > 0.0 {
        (native_fstop / fstop).clamp(0.05, 1.0)
    } else {
        1.0
    };
    let native = (native_fstop * (0.5 * round_stops.max(0.0)).exp2()).max(0.7);
    let wide_open = (1.0 - (fstop / native - 1.0).clamp(0.0, 2.0) / 2.0).clamp(0.0, 1.0);
    let f = focal_mm;
    let sensor_shift_mm = if focus_m <= 0.0 {
        0.0
    } else {
        (f * f / (1000.0 * focus_m - f).max(f)).clamp(0.0, f)
    };
    FrameOptics {
        stop_scale,
        wide_open,
        sensor_shift_mm,
    }
}

pub fn ghost_grid_of(base: u32) -> u32 {
    (base.saturating_mul(3).div_ceil(2).div_ceil(8) * 8).clamp(16, 512)
}

pub fn target_px_of(base: u32, w: u32, h: u32) -> f32 {
    0.58 * (w as f32).hypot(h as f32) / base.max(8) as f32
}

pub const PROBE_SIDE: u32 = 64;
pub const LOOK_SIDE: u32 = 32;

pub fn barrel_grid_of(base: u32) -> u32 {
    base.saturating_mul(4).clamp(8, 512)
}

/// One ghost's Fresnel number from its image spread and the working stop —
/// the exact twin of `lumit_core::fx::lens_flare::bake::ghost_fresnel_number`,
/// pinned by test.
///
/// `spread` is the bake's measured spread already scaled by the frame's
/// `stop_scale`, since stopping down shrinks the ghost as well as the pupil.
pub fn ghost_fresnel_of(spread: f32, fstop: f32, sensor_w_mm: f32) -> f32 {
    if !(spread.is_finite() && fstop.is_finite()) || spread <= 0.0 || fstop <= 0.0 {
        return 0.0;
    }
    let sensor_h = sensor_w_mm * SENSOR_MM[1] / SENSOR_MM[0];
    let sensor_diag = (sensor_w_mm * sensor_w_mm + sensor_h * sensor_h).sqrt();
    let a_um = spread * sensor_diag * 0.5 * 1000.0;
    (a_um / (2.0 * fstop * RING_LAMBDA_UM)).clamp(0.0, 1.0e6)
}

/// The full-frame sensor the trace projects onto, mm — the twin of
/// `lumit_core::fx::lens_flare::params::SENSOR_MM`.
pub const SENSOR_MM: [f32; 2] = [36.0, 24.0];

/// The wavelength the ghost-edge ringing is scaled at, µm — the twin of
/// `lumit_core::fx::lens_flare::params::RING_LAMBDA_UM`.
pub const RING_LAMBDA_UM: f32 = 0.55;

/// The flare buffer's padded dimensions for Squeeze/Scale under 1 — the
/// exact twin of `lumit_core::fx::lens_flare::grid::flare_pad_dims`,
/// pinned by test.
pub fn flare_pad_dims_of(fw: u32, fh: u32, squeeze: f32, scale: f32) -> (u32, u32) {
    let squeeze = squeeze.clamp(0.25, 4.0);
    let fscale = scale.clamp(0.05, 20.0);
    let px = (1.0 / (squeeze * fscale)).clamp(1.0, 2.0);
    let py = (1.0 / fscale).clamp(1.0, 2.0);
    (
        ((fw as f32) * px).ceil() as u32,
        ((fh as f32) * py).ceil() as u32,
    )
}

pub(super) fn frame_params(
    op: &LensFlareOp,
    baked: &GpuBaked,
    w: u32,
    h: u32,
    raster: (u32, u32),
    div: u32,
) -> TraceParams {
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
    let (base_w, base_h) = ((w / div).max(1), (h / div).max(1));
    TraceParams {
        surface_count: baked.surface_count,
        combo_count: 0,
        grid: ghost_grid_of(op.grid),
        combo_offset: 0,
        coating: op.coating,
        aspect: h as f32 / w.max(1) as f32,
        focal_mm: baked.focal_mm * (SENSOR_MM[0] / op.sensor_w_mm),
        screen_transform: op.screen_transform / div as f32,
        raster_w: raster.0 as f32,
        raster_h: raster.1 as f32,
        light_count: 0,
        sensor_shift_mm,
        pupil_mm: baked.pupil_mm * stop_scale,
        start_z_mm: baked.start_z_mm,
        sensor_z_mm: baked.sensor_z_mm,
        stop_scale,
        cell_area_px: 0.0,
        ray_stride: 0,
        pupil_side: baked.pupil_side,
        blades: op.blades.clamp(3, 16),
        rot_rad: op.aperture_rotation_deg.to_radians(),
        roundness: op.roundness.max(wide_open),
        softness: op.aperture_softness,
        light_offset: 0,
        bands: op.bands.len().max(1) as u32,
        windows: 0,
        probe_side: PROBE_SIDE,
        target_px: target_px_of(op.grid, base_w, base_h),
        barrel_side: barrel_grid_of(op.grid),
        rims: 0,
        pad: [0; 2],
    }
}

/// One dispatch of the trace and its deposit: a run of combos that
/// share a pupil grid, and a chunk of the frame's lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) grid: u32,
    pub(crate) combo_offset: u32,
    pub(crate) combos: u32,
    pub(crate) light_offset: u32,
    pub(crate) lights: u32,
    pub(crate) ray_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProbeBatch {
    pub(crate) window_offset: u32,
    pub(crate) windows: u32,
    pub(crate) light_offset: u32,
    pub(crate) lights: u32,
}

impl ProbeBatch {
    pub(crate) fn steps(&self, surface_count: u32) -> u64 {
        probe_steps(surface_count) * u64::from(self.windows) * u64::from(self.lights)
    }
}

fn probe_steps(surface_count: u32) -> u64 {
    u64::from(PROBE_SIDE * PROBE_SIDE) * u64::from(surface_count.max(1)) * 3
}

pub(crate) fn plan_probes(windows: u32, light_count: u32, surface_count: u32) -> Vec<ProbeBatch> {
    let mut plan = Vec::new();
    if windows == 0 {
        return plan;
    }
    let slots =
        (STEPS_PER_SUBMIT / probe_steps(surface_count)).clamp(1, u64::from(u32::MAX)) as u32;
    let light_chunk = (slots / windows).max(1);
    let window_chunk = slots.min(windows);
    for light_offset in (0..light_count).step_by(light_chunk as usize) {
        for window_offset in (0..windows).step_by(window_chunk as usize) {
            plan.push(ProbeBatch {
                window_offset,
                windows: window_chunk.min(windows - window_offset),
                light_offset,
                lights: light_chunk.min(light_count - light_offset),
            });
        }
    }
    plan
}

impl Batch {
    /// Ray–surface steps the batch asks the card for — the cost model the
    /// submission split is paced by. One traced ray walks the prescription
    /// about three times (forward to the far bounce, back to the near one,
    /// forward to the sensor), which is where the 3 comes from; it only has
    /// to be proportional.
    pub(crate) fn steps(&self, surface_count: u32) -> u64 {
        u64::from(self.grid)
            * u64::from(self.grid)
            * u64::from(self.combos)
            * u64::from(self.lights)
            * u64::from(surface_count.max(1))
            * 3
    }

    /// The deposit's cost for this batch, in the same step-shaped units:
    /// the pixels its splats touch, summed from the per-combo
    /// estimates. Independent of the ray count — the splats of a coarser
    /// grid are individually larger, so a ghost's deposit always costs its
    /// own image area times the kernel overlap, however it is sampled.
    pub(crate) fn deposit_px(&self, combo_costs: &[u64]) -> u64 {
        let from = self.combo_offset as usize;
        let to = (self.combo_offset + self.combos) as usize;
        let per_light: u64 = combo_costs
            .get(from..to.min(combo_costs.len()))
            .map(|c| c.iter().sum())
            .unwrap_or(0);
        per_light.saturating_mul(u64::from(self.lights))
    }
}

pub(crate) fn leans_of(offset: u32, combos: u32, bands: u32) -> u32 {
    let bands = bands.max(1);
    (offset + combos.max(1) - 1) / bands - offset / bands + 1
}

/// One combo's deposit cost estimate: the pixels its splats will
/// touch, from the pair's bake-time image spread. The quadratic B-spline
/// reaches one and a half grid steps each way, so each splat covers about
/// nine times its own cell of the ghost, and the deposit pyramid keeps
/// each one under `DEPOSIT_SPAN_PX` across where it is not thin, so a ray
/// costs at most that square. `spread` is the pair's bounding measure as a
/// fraction of the sensor diagonal; squaring the whole diagonal extent
/// over-counts elongated ghosts, which errs the safe way.
pub(crate) fn combo_deposit_cost(spread: f32, diag_px: f32, grid: u32) -> u64 {
    let extent = (spread.clamp(0.0, 4.0) * diag_px.max(0.0)).min(1.0e5);
    ((9.0 * extent * extent) as u64).min(u64::from(grid).pow(2) * 12 * 12)
}

/// Which batches of a plan end a command buffer: `true` at index `i`
/// means the frame hands over what it has encoded after batch `i` and opens a
/// fresh encoder.
///
/// Separate from the encoding loop so it can be checked without a graphics
/// card — the thing it prevents (a submission long enough for the operating
/// system to kill, taking the device with it) is precisely the thing a test
/// cannot afford to reproduce.
///
/// Paced by the trace's ray–surface steps AND the deposit's pixels:
/// earlier only the trace was counted, and the deposit — nine times
/// each ghost's image area in atomic adds, per combo per light — rode along
/// unmetered, so a frame of big defocused ghosts packed *seconds* of scatter
/// into one submission. That is the shape of submission the watchdog kills,
/// and a killed submission takes the device (and the session) with it.
pub(crate) fn plan_flushes(
    plan: &[Batch],
    surface_count: u32,
    combo_costs: &[u64],
    mut pending: u64,
) -> Vec<bool> {
    let mut flushes = vec![false; plan.len()];
    for (i, batch) in plan.iter().enumerate() {
        pending = pending
            .saturating_add(batch.steps(surface_count))
            .saturating_add(batch.deposit_px(combo_costs));
        if pending >= STEPS_PER_SUBMIT {
            flushes[i] = true;
            pending = 0;
        }
    }
    flushes
}

/// Cut the frame's grid-major combo table into [`Batch`]es that each fit
/// [`SCRATCH_BYTE_BUDGET`] and stay under one submission's worth of
/// deposit work.
///
/// The combo table is sorted by grid, so equal grids are contiguous: each run
/// becomes one or more batches, split by however many (light × combo) slots
/// the budget affords at that grid. When even ONE combo across every light
/// will not fit — an Ultra grid with eight matte sources — the lights split
/// too, which is what makes the budget a real bound rather than a wish.
/// Lights are chunked inside the combo batch so the drawn order stays
/// light-major within a batch, exactly as it was.
///
/// `combo_costs` (parallel to `combo_grids`, [`combo_deposit_cost`] each) is
/// the other half: a batch is the atomic unit of encoding, so a flush
/// between batches cannot save a frame whose ONE batch holds sixty-four
/// frame-filling deposits. The slot count is therefore also capped so a
/// batch's deposit stays about one [`STEPS_PER_SUBMIT`] — a batch of one
/// combo and one light is always allowed, and is itself about that size for
/// the biggest ghost a padded 4K buffer can hold. When a light may be soft,
/// each ghost has one more set of rays, shared by its bands ([`leans_of`]).
pub(crate) fn plan_batches(
    combo_grids: &[u32],
    light_count: u32,
    combo_costs: &[u64],
    bands: u32,
    soft: bool,
) -> Vec<Batch> {
    let mut plan = Vec::new();
    let lights_total = light_count.max(1);
    let mut offset = 0usize;
    while offset < combo_grids.len() {
        let grid = combo_grids[offset].clamp(2, 512);
        let run_end = combo_grids[offset..]
            .iter()
            .position(|&g| g != combo_grids[offset])
            .map(|n| offset + n)
            .unwrap_or(combo_grids.len());
        let rays = u64::from(grid) * u64::from(grid);
        let per_slot = rays * RAY_BYTES;
        // At least one slot always runs: a single (light × combo) pair at the
        // widest grid is 27 MB, inside the budget, so this floor is a
        // formality that keeps the loop total rather than a silent overrun.
        let mut slots = (SCRATCH_BYTE_BUDGET / per_slot.max(1)).max(1);
        if soft {
            let bands = u64::from(bands.max(1));
            slots = (slots * bands / (bands + 1))
                .min(slots.saturating_sub(2))
                .max(1);
        }
        // The deposit cap: the run's worst deposit sets how many slots one
        // submission can afford.
        let worst_cost = combo_costs
            .get(offset..run_end.min(combo_costs.len()))
            .and_then(|c| c.iter().max().copied())
            .unwrap_or(0);
        let slots = slots.min((STEPS_PER_SUBMIT / worst_cost.max(1)).max(1));
        let ghost = u64::from(bands.max(1)).min(slots);
        let light_chunk = lights_total
            .min((slots / ghost).min(u64::from(u32::MAX)) as u32)
            .max(1);
        let combo_cap = (slots / u64::from(light_chunk)).clamp(1, 64);
        let combo_cap = (combo_cap - combo_cap % ghost.min(combo_cap)) as u32;
        let mut at = offset;
        while at < run_end {
            let combos = combo_cap.min((run_end - at) as u32);
            let mut light_at = 0u32;
            while light_at < lights_total {
                let lights = light_chunk.min(lights_total - light_at);
                let leans = if soft {
                    leans_of(at as u32, combos, bands)
                } else {
                    0
                };
                let slots_used = u64::from(lights) * u64::from(combos + leans);
                plan.push(Batch {
                    grid,
                    combo_offset: at as u32,
                    combos,
                    light_offset: light_at,
                    lights,
                    ray_bytes: slots_used * per_slot,
                });
                light_at += lights;
            }
            at += combos as usize;
        }
        offset = run_end;
    }
    plan
}

impl FxEngine {
    /// The trace-oracle hook (docs/impl/lens-flare.md §8.5): run the trace
    /// pass alone for the first `combo_limit` (pair × band) combos of the
    /// op's MANUAL light and read the ray buffer back — the whole WGSL `Ray`
    /// per corner, combo-major: `[pos_x, pos_y, weight, pad, r, g, b, pad]`,
    /// weight −1 being the GPU's dead sentinel where the CPU returns None.
    /// The weight is geometry (feather × iris mask) and the rgb
    /// is the band-integrated energy, so the two halves of
    /// `trace_splat_spectral` can be checked apart. `w`/`h` feed the aspect
    /// the in-shader light direction uses. Diagnostics and tests only; no
    /// production path calls it.
    pub fn lens_flare_trace_debug(
        &self,
        ctx: &GpuContext,
        op: &LensFlareOp,
        bake: &FlareBake,
        combo_limit: u32,
        w: u32,
        h: u32,
    ) -> Vec<[f32; 8]> {
        use wgpu::util::DeviceExt;
        let lf = self.lens_flare.get();
        // The debug trace wants the real bake, whatever the policy: it is a
        // test and diagnostic path, and an answer for the previous lens would
        // be an answer to a question nobody asked.
        let baked = lf.baked_exact(ctx, op, bake);
        let ghost_count = (op.max_ghosts as usize).min(baked.ghosts.len());
        let stop_scale = frame_optics(
            baked.native_fstop,
            baked.focal_mm,
            op.fstop,
            op.focus_m,
            op.round_stops,
        )
        .stop_scale;
        let mut combos: Vec<GpuCombo> = Vec::new();
        'outer: for (gi, ghost) in baked.ghosts.iter().take(ghost_count).enumerate() {
            for (bi, band) in op.bands.iter().enumerate() {
                if combos.len() >= combo_limit as usize {
                    break 'outer;
                }
                combos.push(GpuCombo {
                    bounce1: ghost[0],
                    bounce2: ghost[1],
                    lambda_nm: band.traced_nm,
                    barrel: 0.0,
                    band: bi as u32,
                    bounce3: ghost[2],
                    bounce4: ghost[3],
                    ring_fresnel: ghost_fresnel_of(
                        baked.spreads.get(gi).copied().unwrap_or(1.0) * stop_scale,
                        op.fstop,
                        op.sensor_w_mm,
                    ),
                });
            }
        }
        if combos.is_empty() {
            return Vec::new();
        }
        // The op's own band weights, unscaled: the debug hook answers what
        // one traced ray carries, not what a frame's auto-exposure makes of
        // it (the production path folds `energy_gain` in here).
        let band_subs = band_subs_of(&op.bands, 1.0);
        let bands_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-flare-dbg-bands"),
                contents: bytemuck::cast_slice(&band_subs),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let grid = op.grid.clamp(2, 128);
        let ray_count = grid * grid;
        let combos_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-flare-dbg-combos"),
                contents: bytemuck::cast_slice(&combos),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let (light_rows, _, _) = placed_lights(&LensFlareOp {
            manual_lights: Vec::new(),
            ..op.clone()
        });
        let lights_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-flare-dbg-lights"),
                contents: bytemuck::cast_slice(&light_rows),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let rays_size = combos.len() as u64 * u64::from(ray_count) * RAY_BYTES;
        let rays_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-lens-flare-dbg-rays"),
            size: rays_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let bands = op.bands.len().max(1) as u32;
        let windows = (combos.len() as u32).div_ceil(bands);
        let step = 2.0 / (grid - 1) as f32;
        let full = GpuWindow {
            origin: [-1.0 - 0.5 * step; 2],
            step: [step; 2],
            side: grid,
            cell_area_px: 0.0,
            cells: [1; 2],
            shear: [0.0; 4],
        };
        let windows_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-flare-dbg-windows"),
                contents: bytemuck::cast_slice(&vec![full; windows as usize]),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let found_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-lens-flare-dbg-found"),
            size: u64::from(windows) * WINDOW_BYTES,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let reflectance = baked.reflectance_for(ctx, &op.bands);
        let params = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-flare-dbg-params"),
                contents: bytemuck::bytes_of(&TraceParams {
                    combo_count: combos.len() as u32,
                    grid,
                    light_count: 1,
                    ray_stride: ray_count,
                    windows,
                    ..frame_params(op, &baked, w, h, (w, h), 1)
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-lens-flare-dbg-bind"),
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
                    resource: rays_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: found_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: windows_buf.as_entire_binding(),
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
                    resource: reflectance.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: bands_buf.as_entire_binding(),
                },
            ],
        });
        let read_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-lens-flare-dbg-read"),
            size: rays_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("fx-lens-flare-dbg-enc"),
            });
        {
            let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-lens-flare-dbg-pass"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&lf.trace[1]);
            cpass.set_bind_group(0, &bind, &[]);
            cpass.dispatch_workgroups(grid.div_ceil(8).pow(2), combos.len() as u32, 1);
        }
        enc.copy_buffer_to_buffer(&rays_buf, 0, &read_buf, 0, rays_size);
        ctx.submit([enc.finish()]);
        let slice = read_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        ctx.device.poll(wgpu::Maintain::Wait);
        if rx.recv().map(|r| r.is_err()).unwrap_or(true) {
            return Vec::new();
        }
        let data = slice.get_mapped_range();
        data.chunks_exact(RAY_BYTES as usize)
            .map(|row| {
                let f = |i: usize| f32::from_le_bytes([row[i], row[i + 1], row[i + 2], row[i + 3]]);
                [f(0), f(4), f(8), f(12), f(16), f(20), f(24), f(28)]
            })
            .collect()
    }
}
