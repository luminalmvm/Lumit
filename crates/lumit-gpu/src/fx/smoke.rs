use std::sync::atomic::{AtomicU32, Ordering};

use wgpu::util::DeviceExt;

use super::FxEngine;
use crate::GpuContext;

pub(in crate::fx) mod noise;
pub(in crate::fx) mod pipes;
mod solve;

use pipes::{Kernel, SmokePipelines};

const CELL_BYTES: u64 = 8;
const AIR_STATE_BYTES: u64 = 3 * CELL_BYTES;
const WORK_GAS_BYTES: u64 = 3 * CELL_BYTES;
const WORK_AIR_BYTES: u64 = 11 * CELL_BYTES + 32;
const EMITTED_BYTES: u64 = 16;
const UNIFORM_STEP: u64 = 512;
const ROOM: u32 = 8;
const ROOM_STATE_BYTES: u64 = 16;
const ALL_ROOMS_STEPS: u32 = 2;
const TURNS: usize = 6;
const SPLAT_GROUP: u32 = 256;
const SPLAT_ACROSS: u32 = 256;
pub const EMBERS: u32 = 16384;
const EMBER_GROUP: u32 = 64;
const EMBER_BYTES: u64 = 32 * EMBERS as u64;

#[must_use]
pub fn cell_count(cells: [u32; 3]) -> u64 {
    cells.iter().map(|c| u64::from(*c)).product()
}

#[must_use]
pub fn air_of(cells: [u32; 3]) -> [u32; 3] {
    cells.map(|c| c / 2)
}

#[must_use]
pub fn rooms_each_way(cells: [u32; 3]) -> [u32; 3] {
    cells.map(|c| c.div_ceil(ROOM))
}

fn rooms_in(cells: [u32; 3]) -> u64 {
    cell_count(rooms_each_way(cells))
}

fn row_bytes(cells: [u32; 3]) -> u64 {
    (u64::from(cells[0]) * CELL_BYTES)
        .next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT))
}

fn field_bytes(cells: [u32; 3]) -> u64 {
    row_bytes(cells) * u64::from(cells[1]) * u64::from(cells[2])
}

#[must_use]
pub fn state_bytes(cells: [u32; 3]) -> u64 {
    let air = field_bytes(air_of(cells));
    field_bytes(cells)
        + air * (AIR_STATE_BYTES / CELL_BYTES)
        + rooms_in(cells) * ROOM_STATE_BYTES
        + EMBER_BYTES
}

#[must_use]
pub fn work_bytes(cells: [u32; 3]) -> u64 {
    cell_count(cells) * WORK_GAS_BYTES + cell_count(air_of(cells)) * WORK_AIR_BYTES + EMBER_BYTES
}

/// Whether a card with `limits` can hold a grid of `cells` at all.
#[must_use]
pub fn holds(limits: &wgpu::Limits, cells: [u32; 3]) -> bool {
    let air = air_of(cells);
    let deepest = cells.into_iter().chain([air[2] * 3]).max().unwrap_or(0);
    deepest <= limits.max_texture_dimension_3d
        && state_bytes(cells) <= limits.max_buffer_size
        && cell_count(air) * EMITTED_BYTES
            <= u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum EmitKind {
    Box = 0,
    Particles = 1,
    Model = 2,
}

/// A step's numbers, each already in cells and seconds.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SmokeStep {
    pub cells: [f32; 4],
    pub fine: [f32; 4],
    pub wind: [f32; 4],
    pub emit: [f32; 4],
    pub middle: [f32; 4],
    pub reach: [f32; 4],
    pub jet: [f32; 4],
    pub motion: [f32; 4],
    pub turb: [f32; 4],
    pub burn: [f32; 4],
    pub fade: [f32; 4],
    pub more: [f32; 4],
    pub drift: [f32; 4],
    pub seed: [f32; 4],
    pub maps: [f32; 4],
    pub solids: [f32; 4],
    /// Embers born before this step, born in it, how long one lasts, and whether
    /// there are any.
    pub embers: [f32; 4],
    pub sparks: [f32; 4],
    pub to_model: [[f32; 4]; 3],
    pub model_cells: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SmokeSolid {
    /// Cells of the grid to the solid's own space, by rows.
    pub from_cell: [[f32; 4]; 3],
    /// Cells of the grid to where that part of it was at the frame's start.
    pub was: [[f32; 4]; 3],
    /// A card's box in its own space.
    pub lo: [f32; 4],
    pub hi: [f32; 4],
    /// A model's distances: where they start, then its cells each way.
    pub grid: [u32; 4],
    /// 0 a card, 1 a model.
    pub kind: [u32; 4],
}

pub struct SmokeEmit<'a> {
    /// Every model's distances the walk reads, one after another, negative
    /// inside.
    pub distances: Option<&'a [f32]>,
    pub particles: bool,
    pub model: bool,
    pub solids: bool,
}

/// A particle simulation's state, and its own space to the grid's air cells by
/// rows.
pub struct SmokeParts<'a> {
    pub state: &'a wgpu::Buffer,
    pub cap: u32,
    pub to_cells: [[f32; 4]; 3],
}

pub struct SmokeWork {
    pub cells: [u32; 3],
    pub air: [u32; 3],
    gas: [wgpu::Texture; 3],
    speed: [wgpu::Texture; 3],
    maps: [[wgpu::Texture; 2]; 2],
    rooms: wgpu::Buffer,
    since: wgpu::Buffer,
    embers: wgpu::Buffer,
    args: wgpu::Buffer,
    no_rooms: wgpu::Buffer,
    emitted: wgpu::Buffer,
    distances: wgpu::Buffer,
    solid: wgpu::Buffer,
    solve: solve::Solve,
    wipes: [(wgpu::BindGroup, [u32; 3]); 4],
    source: Option<wgpu::BindGroup>,
    curl: wgpu::BindGroup,
    list: wgpu::BindGroup,
    forget: wgpu::BindGroup,
    turns: Vec<Turn>,
    turn: AtomicU32,
    fresh: AtomicU32,
}

struct Turn {
    before: wgpu::BindGroup,
    force: wgpu::BindGroup,
    push: wgpu::BindGroup,
    spread: wgpu::BindGroup,
    settle: wgpu::BindGroup,
    maps: wgpu::BindGroup,
    gas_carry: wgpu::BindGroup,
    react: wgpu::BindGroup,
    embers: wgpu::BindGroup,
    carry: wgpu::BindGroup,
    sharpen: wgpu::BindGroup,
}

fn first_of(turn: usize) -> usize {
    (3 - turn % 3) % 3
}

impl SmokeWork {
    #[must_use]
    pub fn bytes(&self) -> u64 {
        work_bytes(self.cells) + self.emitted.size()
    }

    fn at(&self) -> usize {
        self.turn.load(Ordering::Relaxed) as usize % TURNS
    }

    /// Density in red and heat in green, for the marcher.
    #[must_use]
    pub fn fields(&self) -> &wgpu::Texture {
        &self.gas[first_of(self.at())]
    }

    #[must_use]
    pub fn flow(&self) -> [&wgpu::Texture; 2] {
        let side = self.at() % 2;
        [&self.maps[0][side], &self.maps[1][side]]
    }

    #[must_use]
    pub fn rooms(&self) -> &wgpu::Buffer {
        &self.rooms
    }

    /// Where each ember is and how long it has left, then its speed.
    #[must_use]
    pub fn embers(&self) -> &wgpu::Buffer {
        &self.embers
    }

    fn state_buffers(&self) -> [&wgpu::Buffer; 3] {
        [&self.rooms, &self.since, &self.embers]
    }

    fn state(&self) -> [(&wgpu::Texture, [u32; 3]); 4] {
        let [a, b] = self.flow();
        [
            (self.fields(), self.cells),
            (&self.speed[first_of(self.at())], self.air),
            (a, self.air),
            (b, self.air),
        ]
    }

    fn start_over(&self) {
        self.turn.store(0, Ordering::Relaxed);
        self.fresh.store(ALL_ROOMS_STEPS, Ordering::Relaxed);
    }
}

fn thirds(size: [u32; 3]) -> [u32; 3] {
    size.map(|c| c.div_ceil(4))
}

fn extent(cells: [u32; 3]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: cells[0],
        height: cells[1],
        depth_or_array_layers: cells[2],
    }
}

fn gas_texture(ctx: &GpuContext, label: &str, cells: [u32; 3]) -> wgpu::Texture {
    use wgpu::TextureUsages as U;
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(cells),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: U::TEXTURE_BINDING | U::STORAGE_BINDING | U::COPY_SRC | U::COPY_DST,
        view_formats: &[],
    })
}

fn row_layout(at: u64, cells: [u32; 3]) -> wgpu::TexelCopyBufferLayout {
    wgpu::TexelCopyBufferLayout {
        offset: at,
        bytes_per_row: Some(row_bytes(cells) as u32),
        rows_per_image: Some(cells[1]),
    }
}

enum Bound<'a> {
    Buffer(&'a wgpu::Buffer),
    View(&'a wgpu::TextureView),
    Sampler(&'a wgpu::Sampler),
}

fn group_of(ctx: &GpuContext, kernel: &Kernel, bound: &[(u32, Bound<'_>)]) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry<'_>> = bound
        .iter()
        .map(|(binding, b)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: match b {
                Bound::Buffer(b) => b.as_entire_binding(),
                Bound::View(v) => wgpu::BindingResource::TextureView(v),
                Bound::Sampler(s) => wgpu::BindingResource::Sampler(s),
            },
        })
        .collect();
    ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("fx-smoke-pass"),
        layout: &kernel.0,
        entries: &entries,
    })
}

#[must_use]
pub fn field_texture(ctx: &GpuContext, cells: [u32; 3]) -> wgpu::Texture {
    use wgpu::TextureUsages as U;
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fx-smoke-drawn"),
        size: wgpu::Extent3d {
            width: cells[0],
            height: cells[1],
            depth_or_array_layers: cells[2],
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rg16Float,
        usage: U::TEXTURE_BINDING | U::COPY_DST,
        view_formats: &[],
    })
}

#[must_use]
pub fn field_from(ctx: &GpuContext, cells: [u32; 3], pitch: u32, values: &[u16]) -> wgpu::Texture {
    let texture = field_texture(ctx, cells);
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(values),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(pitch * 4),
            rows_per_image: Some(cells[1]),
        },
        texture.size(),
    );
    texture
}

impl FxEngine {
    fn smoke_pipes(&self, ctx: &GpuContext) -> &SmokePipelines {
        self.smoke.get_or_init(|| {
            let [own, haze] = [ctx.clone_handle(), ctx.clone_handle()];
            let own = move || {
                let fx = SmokePipelines::new(&own);
                fx.solve.plain(&own);
                fx
            };
            rayon::join(own, move || self.haze.boxes_ahead(&haze)).0
        })
    }

    pub fn smoke_work(&self, ctx: &GpuContext, cells: [u32; 3], emit: &SmokeEmit<'_>) -> SmokeWork {
        use wgpu::BufferUsages as U;
        use Bound::{Buffer as B, Sampler as S, View as V};
        let fx = self.smoke_pipes(ctx);
        let air = air_of(cells);
        let cells = air.map(|c| c * 2);
        let buffer = |label, size, usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let (n, held) = (cell_count(air), solve::cells_held(air));
        let gas: [_; 3] = std::array::from_fn(|_| gas_texture(ctx, "fx-smoke-gas", cells));
        let speed: [_; 3] = std::array::from_fn(|_| gas_texture(ctx, "fx-smoke-air", air));
        let maps: [[_; 2]; 2] =
            std::array::from_fn(|_| std::array::from_fn(|_| gas_texture(ctx, "fx-smoke-map", air)));
        let seen = |t: &wgpu::Texture| t.create_view(&Default::default());
        let (gas_v, speed_v) = (gas.each_ref().map(seen), speed.each_ref().map(seen));
        let maps_v = maps.each_ref().map(|m| m.each_ref().map(seen));
        let fed = emit.particles || emit.model;
        let [curl, middle, source] = [air, air, if fed { air } else { [4; 3] }]
            .map(|size| seen(&gas_texture(ctx, "fx-smoke-passing", size)));
        let rooms_n = rooms_in(cells);
        let pressure = buffer("fx-smoke-pressure", held * 4, U::STORAGE);
        let spread = buffer("fx-smoke-spread", held * 4, U::STORAGE);
        let kept = U::STORAGE | U::COPY_DST | U::COPY_SRC;
        let rooms = buffer("fx-smoke-rooms", rooms_n * 12, kept);
        let since = buffer("fx-smoke-since", rooms_n * 4, kept);
        let embers = buffer("fx-smoke-embers", EMBER_BYTES, kept);
        let list = buffer("fx-smoke-list", rooms_n * 4, U::STORAGE);
        let args = buffer("fx-smoke-args", 16, U::STORAGE | U::INDIRECT | U::COPY_DST);
        let no_rooms = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-smoke-no-rooms"),
                contents: bytemuck::cast_slice(&[0u32, 1, 2, 0]),
                usage: U::COPY_SRC,
            });
        let emitted = buffer(
            "fx-smoke-emitted",
            if emit.particles {
                n * EMITTED_BYTES
            } else {
                EMITTED_BYTES
            },
            U::STORAGE | U::COPY_DST,
        );
        let distances = match emit.distances {
            Some(values) if !values.is_empty() => {
                ctx.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("fx-smoke-distances"),
                        contents: bytemuck::cast_slice(values),
                        usage: U::STORAGE,
                    })
            }
            _ => buffer("fx-smoke-no-distances", 4, U::STORAGE),
        };
        let solid = buffer(
            "fx-smoke-solid",
            if emit.solids { n * 8 } else { 8 },
            U::STORAGE,
        );
        let (clamped, wrapped, stir) = (&fx.clamped, &fx.wrapped, &fx.stir);
        let wipes = [
            (&gas_v[0], cells),
            (&speed_v[0], air),
            (&maps_v[0][0], air),
            (&maps_v[1][0], air),
        ]
        .map(|(view, size)| (group_of(ctx, &fx.wipe, &[(12, V(view))]), thirds(size)));
        let turns = (0..TURNS)
            .map(|turn| {
                let first = first_of(turn);
                let [g, h, i] = [0, 1, 2].map(|k| &gas_v[(first + k) % 3]);
                let [a, b, c] = [0, 1, 2].map(|k| &speed_v[(first + k) % 3]);
                let (now, next) = (turn % 2, 1 - turn % 2);
                let [was_a, was_b] = [&maps_v[0][now], &maps_v[1][now]];
                let [map_a, map_b] = [&maps_v[0][next], &maps_v[1][next]];
                Turn {
                    before: group_of(ctx, &fx.middle, &[(2, V(a)), (12, V(&middle))]),
                    force: group_of(
                        ctx,
                        &fx.force,
                        &[
                            (0, S(clamped)),
                            (1, S(wrapped)),
                            (4, V(&middle)),
                            (5, V(&curl)),
                            (6, V(g)),
                            (10, V(stir)),
                            (11, V(&source)),
                            (12, V(c)),
                        ],
                    ),
                    push: group_of(
                        ctx,
                        &fx.push,
                        &[
                            (1, S(wrapped)),
                            (2, V(a)),
                            (3, V(c)),
                            (10, V(stir)),
                            (12, V(b)),
                            (21, B(&solid)),
                        ],
                    ),
                    spread: group_of(
                        ctx,
                        &fx.spread,
                        &[
                            (0, S(clamped)),
                            (2, V(b)),
                            (6, V(g)),
                            (14, B(&pressure)),
                            (15, B(&spread)),
                        ],
                    ),
                    settle: group_of(
                        ctx,
                        &fx.settle,
                        &[(2, V(b)), (12, V(a)), (14, B(&pressure)), (21, B(&solid))],
                    ),
                    maps: group_of(
                        ctx,
                        &fx.maps,
                        &[
                            (0, S(clamped)),
                            (4, V(&middle)),
                            (8, V(was_a)),
                            (9, V(was_b)),
                            (12, V(map_a)),
                            (13, V(map_b)),
                        ],
                    ),
                    gas_carry: group_of(
                        ctx,
                        &fx.gas_carry,
                        &[
                            (0, S(clamped)),
                            (1, S(wrapped)),
                            (4, V(&middle)),
                            (6, V(g)),
                            (8, V(map_a)),
                            (9, V(map_b)),
                            (10, V(stir)),
                            (12, V(h)),
                            (20, B(&list)),
                        ],
                    ),
                    react: group_of(
                        ctx,
                        &fx.react,
                        &[
                            (0, S(clamped)),
                            (1, S(wrapped)),
                            (4, V(&middle)),
                            (6, V(h)),
                            (7, V(g)),
                            (8, V(map_a)),
                            (9, V(map_b)),
                            (10, V(stir)),
                            (11, V(&source)),
                            (12, V(i)),
                            (16, B(&rooms)),
                            (20, B(&list)),
                            (21, B(&solid)),
                        ],
                    ),
                    embers: group_of(
                        ctx,
                        &fx.embers,
                        &[
                            (0, S(clamped)),
                            (1, S(wrapped)),
                            (4, V(&middle)),
                            (6, V(i)),
                            (10, V(stir)),
                            (26, B(&embers)),
                        ],
                    ),
                    carry: group_of(
                        ctx,
                        &fx.carry,
                        &[(0, S(clamped)), (2, V(a)), (4, V(&middle)), (12, V(b))],
                    ),
                    sharpen: group_of(
                        ctx,
                        &fx.sharpen,
                        &[
                            (0, S(clamped)),
                            (2, V(a)),
                            (3, V(b)),
                            (4, V(&middle)),
                            (12, V(c)),
                        ],
                    ),
                }
            })
            .collect();
        SmokeWork {
            cells,
            air,
            solve: solve::Solve::new(
                ctx,
                &fx.solve,
                air,
                (&pressure, &spread, &solid),
                emit.solids,
            ),
            wipes,
            source: fed.then(|| {
                group_of(
                    ctx,
                    &fx.source,
                    &[
                        (12, V(&source)),
                        (16, B(&rooms)),
                        (24, B(&distances)),
                        (25, B(&emitted)),
                    ],
                )
            }),
            curl: group_of(ctx, &fx.curl, &[(4, V(&middle)), (12, V(&curl))]),
            list: group_of(
                ctx,
                &fx.list,
                &[
                    (0, S(clamped)),
                    (4, V(&middle)),
                    (16, B(&rooms)),
                    (17, B(&since)),
                    (18, B(&list)),
                    (19, B(&args)),
                ],
            ),
            forget: group_of(ctx, &fx.forget, &[(16, B(&rooms))]),
            turns,
            gas,
            speed,
            maps,
            rooms,
            since,
            embers,
            args,
            no_rooms,
            emitted,
            distances,
            solid,
            turn: AtomicU32::new(0),
            fresh: AtomicU32::new(ALL_ROOMS_STEPS),
        }
    }

    pub fn smoke_clear(&self, ctx: &GpuContext, work: &SmokeWork) {
        let fx = self.smoke_pipes(ctx);
        let Some(step) = self.step_group(ctx, &[bytemuck::Zeroable::zeroed()]) else {
            return;
        };
        work.start_over();
        let mut enc = ctx.encoder("fx-smoke-clear");
        for buffer in work.state_buffers() {
            enc.clear_buffer(buffer, 0, None);
        }
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-smoke-clear"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&fx.wipe.1);
        pass.set_bind_group(1, &step, &[0]);
        for (group, [x, y, z]) in &work.wipes {
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(*x, *y, *z);
        }
    }

    fn smoke_out(&self, ctx: &GpuContext, work: &SmokeWork, (to, at): (&wgpu::Buffer, u64)) {
        let mut enc = ctx.encoder("fx-smoke-keep");
        let mut at = at;
        for (texture, cells) in work.state() {
            enc.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: to,
                    layout: row_layout(at, cells),
                },
                extent(cells),
            );
            at += field_bytes(cells);
        }
        for buffer in work.state_buffers() {
            enc.copy_buffer_to_buffer(buffer, 0, to, at, buffer.size());
            at += buffer.size();
        }
    }

    pub fn smoke_keep(
        &self,
        ctx: &GpuContext,
        work: &SmokeWork,
        (pool, most): (&super::kept::KeptPool, u64),
    ) -> Option<super::kept::Kept> {
        let kept = pool.take(ctx, state_bytes(work.cells), most)?;
        self.smoke_out(ctx, work, (kept.buffer(), kept.at()));
        Some(kept)
    }

    pub fn smoke_restore(
        &self,
        ctx: &GpuContext,
        work: &SmokeWork,
        (from, at, len): (&wgpu::Buffer, u64, u64),
    ) {
        if len < state_bytes(work.cells) {
            return;
        }
        work.start_over();
        let mut enc = ctx.encoder("fx-smoke-restore");
        let mut at = at;
        for (texture, cells) in work.state() {
            enc.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: from,
                    layout: row_layout(at, cells),
                },
                texture.as_image_copy(),
                extent(cells),
            );
            at += field_bytes(cells);
        }
        for buffer in work.state_buffers() {
            enc.copy_buffer_to_buffer(from, at, buffer, 0, buffer.size());
            at += buffer.size();
        }
    }

    /// `work`'s state as bytes, for disk or a test. Waits for the card. `None`
    /// when it would not give them back.
    pub fn smoke_read(&self, ctx: &GpuContext, work: &SmokeWork) -> Option<Vec<u8>> {
        use wgpu::BufferUsages as U;
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-smoke-read"),
            size: state_bytes(work.cells),
            usage: U::COPY_DST | U::MAP_READ,
            mapped_at_creation: false,
        });
        self.smoke_out(ctx, work, (&staging, 0));
        ctx.flush();
        crate::device::read_buffer(ctx, ("smoke", work.cells[0]), &staging)
    }

    /// `work`'s state from bytes [`Self::smoke_read`] gave. `false` when they
    /// are the wrong size.
    pub fn smoke_write(&self, ctx: &GpuContext, work: &SmokeWork, bytes: &[u8]) -> bool {
        if bytes.len() as u64 != state_bytes(work.cells) {
            return false;
        }
        let from = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-smoke-write"),
                contents: bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        self.smoke_restore(ctx, work, (&from, 0, from.size()));
        true
    }

    /// Lays particles into the grid `work` emits from this frame, over what is
    /// there when `add` is set.
    pub fn smoke_splat(
        &self,
        ctx: &GpuContext,
        work: &SmokeWork,
        parts: &SmokeParts<'_>,
        add: bool,
    ) {
        let fx = self.smoke_pipes(ctx);
        #[repr(C)]
        #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
        struct Splat {
            to_cells: [[f32; 4]; 3],
            cells: [u32; 4],
        }
        let u = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-smoke-splat"),
                contents: bytemuck::bytes_of(&Splat {
                    to_cells: parts.to_cells,
                    cells: [work.air[0], work.air[1], work.air[2], parts.cap],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-smoke-splat"),
            layout: &fx.splat.0,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: parts.state.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: work.emitted.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: u.as_entire_binding(),
                },
            ],
        });
        let mut enc = ctx.encoder("fx-smoke-splat");
        if !add {
            enc.clear_buffer(&work.emitted, 0, None);
        }
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-smoke-splat"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&fx.splat.1);
        pass.set_bind_group(0, &bind, &[]);
        let groups = parts.cap.div_ceil(SPLAT_GROUP);
        pass.dispatch_workgroups(groups.min(SPLAT_ACROSS), groups.div_ceil(SPLAT_ACROSS), 1);
    }

    pub fn smoke_solids(
        &self,
        ctx: &GpuContext,
        work: &SmokeWork,
        solids: &[SmokeSolid],
        each: &SmokeStep,
    ) {
        let fx = self.smoke_pipes(ctx);
        let Some(steps) = self.step_group(ctx, std::slice::from_ref(each)) else {
            return;
        };
        let list = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-smoke-solids"),
                contents: bytemuck::cast_slice(solids),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-smoke-solids"),
            layout: &fx.solids.0,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 24,
                    resource: work.distances.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 23,
                    resource: list.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 22,
                    resource: work.solid.as_entire_binding(),
                },
            ],
        });
        let [x, y, z] = thirds(work.air);
        let mut enc = ctx.encoder("fx-smoke-solids");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-smoke-solids"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&fx.solids.1);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_bind_group(1, &steps, &[0]);
        pass.dispatch_workgroups(x, y, z);
        work.solve.open_faces(ctx, &fx.solve, &mut pass);
    }

    pub fn smoke_source(&self, ctx: &GpuContext, work: &SmokeWork, each: &SmokeStep) {
        let fx = self.smoke_pipes(ctx);
        let (Some(source), Some(step)) = (
            &work.source,
            self.step_group(ctx, std::slice::from_ref(each)),
        ) else {
            return;
        };
        let [x, y, z] = thirds(work.air);
        let mut enc = ctx.encoder("fx-smoke-source");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-smoke-source"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&fx.source.1);
        pass.set_bind_group(0, source, &[]);
        pass.set_bind_group(1, &step, &[0]);
        pass.dispatch_workgroups(x, y, z);
    }

    fn step_group(&self, ctx: &GpuContext, steps: &[SmokeStep]) -> Option<wgpu::BindGroup> {
        let fx = self.smoke_pipes(ctx);
        let mut bytes = vec![0u8; steps.len() * UNIFORM_STEP as usize];
        for (slot, step) in bytes.chunks_exact_mut(UNIFORM_STEP as usize).zip(steps) {
            slot[..std::mem::size_of::<SmokeStep>()].copy_from_slice(bytemuck::bytes_of(step));
        }
        if bytes.is_empty() {
            return None;
        }
        let buffer = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-smoke-steps"),
                contents: &bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        Some(ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-smoke-steps"),
            layout: &fx.step,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<SmokeStep>() as u64),
                }),
            }],
        }))
    }

    pub fn smoke_steps(&self, ctx: &GpuContext, work: &SmokeWork, steps: &[SmokeStep]) {
        let fx = self.smoke_pipes(ctx);
        let fresh = work.fresh.load(Ordering::Relaxed);
        let steps: Vec<SmokeStep> = (0u32..)
            .zip(steps)
            .map(|(k, s)| SmokeStep {
                maps: [s.maps[0], s.maps[1], s.maps[2], f32::from(k < fresh)],
                ..*s
            })
            .collect();
        let Some(group) = self.step_group(ctx, &steps) else {
            return;
        };
        let whole = thirds(work.air);
        let rooms = thirds(rooms_each_way(work.cells));
        let mut enc = ctx.encoder("fx-smoke-steps");
        for (k, step) in steps.iter().enumerate() {
            let turn = &work.turns[work.at()];
            let offset = [k as u32 * UNIFORM_STEP as u32];
            let run = |pass: &mut wgpu::ComputePass<'_>,
                       kernel: &Kernel,
                       bind: &wgpu::BindGroup,
                       [x, y, z]: [u32; 3]| {
                pass.set_pipeline(&kernel.1);
                pass.set_bind_group(0, bind, &[]);
                pass.set_bind_group(1, &group, &offset);
                pass.dispatch_workgroups(x, y, z);
            };
            let pass_of = wgpu::ComputePassDescriptor {
                label: Some("fx-smoke-step"),
                timestamp_writes: None,
            };
            {
                let mut pass = enc.begin_compute_pass(&pass_of);
                let p = &mut pass;
                run(p, &fx.middle, &turn.before, whole);
                run(p, &fx.curl, &work.curl, whole);
                run(p, &fx.force, &turn.force, whole);
                run(p, &fx.push, &turn.push, whole);
                run(p, &fx.spread, &turn.spread, whole);
                work.solve.run(ctx, &fx.solve, p, step.solids[0] > 0.5);
                run(p, &fx.settle, &turn.settle, whole);
                run(p, &fx.middle, &turn.before, whole);
                run(p, &fx.maps, &turn.maps, whole);
            }
            enc.copy_buffer_to_buffer(&work.no_rooms, 0, &work.args, 0, 16);
            let mut pass = enc.begin_compute_pass(&pass_of);
            let p = &mut pass;
            run(p, &fx.list, &work.list, rooms);
            run(p, &fx.forget, &work.forget, rooms);
            for (kernel, bind) in [(&fx.gas_carry, &turn.gas_carry), (&fx.react, &turn.react)] {
                p.set_pipeline(&kernel.1);
                p.set_bind_group(0, bind, &[]);
                p.set_bind_group(1, &group, &offset);
                p.dispatch_workgroups_indirect(&work.args, 0);
            }
            if step.embers[3] > 0.5 {
                run(p, &fx.embers, &turn.embers, [EMBERS / EMBER_GROUP, 1, 1]);
            }
            run(p, &fx.carry, &turn.carry, whole);
            run(p, &fx.sharpen, &turn.sharpen, whole);
            work.turn
                .store((work.at() as u32 + 1) % TURNS as u32, Ordering::Relaxed);
        }
        let done = u32::try_from(steps.len()).unwrap_or(u32::MAX);
        work.fresh
            .store(fresh.saturating_sub(done), Ordering::Relaxed);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
