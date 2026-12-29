use crate::GpuContext;

/// The per-frame scratch one flare render works through: the ray landings,
/// each ghost's pupil window and the light sum.
///
/// **Why this is pooled rather than allocated per frame.** These are the two
/// big buffers in the effect — tens of megabytes at working qualities — and a
/// frame used to create both, use them for a few milliseconds and drop them.
/// A graphics driver does not hand that memory straight back: it recycles it
/// when the submission it belonged to retires, so a Viewer re-rendering
/// continuously (a drag, or the idle cache fill) kept a rolling backlog of
/// abandoned tens-of-megabyte buffers, and on a unified-memory machine that
/// is how a flare in the composition ends up filling the graphics memory it
/// shares with everything else. Held and reused, the frame allocates nothing.
pub(super) struct Scratch {
    pub(super) rays: wgpu::Buffer,
    pub(super) found: wgpu::Buffer,
    pub(super) windows: wgpu::Buffer,
    /// The f32 splat accumulator, three channels a pixel, pooled with
    /// the rest because it is the same shape of per-frame scratch.
    pub(super) accum: wgpu::Buffer,
    pub(super) ray_bytes: u64,
    pub(super) window_bytes: u64,
    pub(super) accum_bytes: u64,
}

impl Scratch {
    pub(super) fn fit_rays(&mut self, ctx: &GpuContext, need: u64) {
        let room = need.next_power_of_two().min(SCRATCH_BYTE_BUDGET);
        if self.ray_bytes < need || self.ray_bytes > room.saturating_mul(4) {
            self.rays = scratch_buffer(ctx, "fx-lens-flare-rays", room);
            self.ray_bytes = room;
        }
    }
}

/// Byte budget for the per-frame ray scratch. A **hard** cap, not a hint: a
/// ghost with more rays than this holds is split by its bands.
pub(crate) const SCRATCH_BYTE_BUDGET: u64 = 48_000_000;

/// What the deposit and resolve stages need beyond the rays: the flare
/// buffer's size, because a splat's centre and axes are in its PIXELS, the
/// frame's light count, and which rays the dispatch covers.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct DepositDims {
    /// `[raster w, raster h, lights in the frame, level count]`. The level DIMS are
    /// not passed: FXC cannot dynamically index a uniform array without
    /// unrolling every loop that touches it, and the shader derives them
    /// from the raster instead — `ceil(raster / 2^level)`, which iterated
    /// ceil-halving ([`deposit_levels_of`]) provably equals, so the sizing
    /// here and the indexing there cannot disagree.
    pub(super) head: [u32; 4],
    /// `[bands, first band, first ghost listed, ray stride]`, then
    /// `[bands in all, ghosts a light, ghosts here, first lean]`.
    pub(super) batch: [u32; 4],
    pub(super) table: [u32; 4],
}

/// Most accumulator levels the deposit pyramid holds — the twin of
/// `lumit_core::fx::lens_flare::deposit::MAX_DEPOSIT_LEVELS` and of the WGSL `Dims`
/// array size, pinned by test.
pub const MAX_DEPOSIT_LEVELS: usize = 12;

/// The deposit pyramid's level dimensions — the exact twin of
/// `lumit_core::fx::lens_flare::deposit::deposit_levels` (lumit-gpu stays
/// lumit-core-free in production, so the formula is mirrored and a test
/// pins the two together).
pub fn deposit_levels_of(w: u32, h: u32) -> Vec<(u32, u32)> {
    let (mut lw, mut lh) = (w.max(1), h.max(1));
    let mut out = vec![(lw, lh)];
    while out.len() < MAX_DEPOSIT_LEVELS && lw.max(lh) > 32 {
        lw = lw.div_ceil(2);
        lh = lh.div_ceil(2);
        out.push((lw, lh));
    }
    out
}

/// The pyramid's level count and its total size in pixels (all levels —
/// about a third again over level 0), which is what the accumulator is
/// allocated and cleared for.
pub(super) fn deposit_pyramid_of(w: u32, h: u32) -> (u32, u64) {
    let levels = deposit_levels_of(w, h);
    let px = levels
        .iter()
        .map(|&(lw, lh)| u64::from(lw) * u64::from(lh))
        .sum();
    (levels.len() as u32, px)
}

/// The splat accumulator (a level pyramid). Cleared to
/// zero each frame, so it needs `COPY_DST` beside the storage binding.
///
/// NOT clamped to [`SCRATCH_BYTE_BUDGET`]: that budget bounds the per-batch
/// ray/splat scratch, whose size the settings can wind up, where this is a
/// framebuffer-scale allocation the raster alone decides — level 0 must
/// hold every pixel of the flare buffer or the deposit writes past the end
/// (the clamp silently truncated exactly that way past 2K, and the padded
/// pyramid would have hit it sooner).
pub(super) fn accum_buffer(ctx: &GpuContext, bytes: u64) -> wgpu::Buffer {
    ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fx-lens-flare-accum"),
        size: bytes.max(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// A storage buffer for the trace scratch. Never zero-sized (wgpu rejects
/// that) and never past the budget.
pub(super) fn scratch_buffer(ctx: &GpuContext, label: &str, bytes: u64) -> wgpu::Buffer {
    ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.clamp(16, SCRATCH_BYTE_BUDGET),
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

/// Fixed-point steps in one unit of radiance in the splat accumulator
/// — the twin of `ACCUM_SCALE` in `fx_lens_flare_deposit.wgsl`, pinned against
/// the shader text by test.
pub const ACCUM_SCALE: f32 = 16777216.0;

/// The radiance one accumulator channel may reach before its u32 wraps:
/// `u32::MAX / ACCUM_SCALE`. A test measures the CPU reference's
/// brightest pixel against it.
pub const ACCUM_CEILING: f32 = 255.99998;
