use std::sync::{Arc, Mutex, PoisonError};

use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;

use super::kept::{Kept, KeptPool};
use super::phys_pipes::{
    groups, PhysCollider, PhysColliders, PhysPass, PhysPipes, LANES, MOST_COLLIDERS, MOST_GROUPS,
    PASS_STRIDE, SCAN_BLOCK,
};
use super::phys_scratch::{Lease, Scratch, ScratchPool, ScratchSize};
use super::phys_spare::masks_view;
use super::phys_trace::Traced;
use crate::GpuContext;

pub const HEAD_BYTES: u64 = 16;
pub const PART_BYTES: u64 = 64;

#[must_use]
pub fn state_bytes(cap: u32) -> u64 {
    HEAD_BYTES + u64::from(cap) * PART_BYTES
}

const KID_FLOOR: u32 = 262_144;
const KID_HEAD_BYTES: u64 = 32;
const GENERATIONS: u32 = 5;
const SIZE_SCAN: u64 = 0;
const SIZE_PLACE: u64 = 1;
const SIZE_KID_SCAN: u64 = 2;
const SIZE_KIDS: u64 = 3;
const SIZE_KID_PLACE: u64 = 4;
const SIZE_CUTS: u64 = 5;
const SIZE_BYTES: u64 = 12;
const MOST_SIZED_CUTS: usize = 1024;
const SIZES_BYTES: u64 = (SIZE_CUTS + MOST_SIZED_CUTS as u64) * SIZE_BYTES;
pub const MAP_HEAD: usize = 56;

#[must_use]
pub fn kid_cap(cap: u32) -> u32 {
    KID_FLOOR.max(cap / 8)
}

fn room(cap: u32) -> u32 {
    cap.saturating_add(kid_cap(cap))
}

fn counts_bytes(room: u32) -> u64 {
    (u64::from(room) + u64::from(room.div_ceil(SCAN_BLOCK))) * 4
}

#[must_use]
pub fn hist_bytes(cap: u32, hist: u32) -> u64 {
    u64::from(cap) * u64::from(hist) * 16
}

#[must_use]
pub fn work_bytes(cap: u32, hist: u32) -> u64 {
    state_bytes(cap) + hist_bytes(cap, hist) + scratch_size(cap, hist).bytes()
}

fn scratch_size(cap: u32, hist: u32) -> ScratchSize {
    ScratchSize {
        moved: state_bytes(room(cap)) + hist_bytes(cap, hist),
        counts: counts_bytes(room(cap)),
        kids: u64::from(kid_cap(cap)) * PART_BYTES,
        kid_keys: u64::from(kid_cap(cap)) * 8,
        kid_head: KID_HEAD_BYTES,
        sizes: SIZES_BYTES,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysLaunch {
    pub count: u32,
    pub base: u32,
    pub offset: f32,
    pub span: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct PhysFrame<'a> {
    pub settings: &'a [u8],
    pub derived: &'a [u8],
    pub air: &'a [u8],
    pub t0: f32,
    pub dt: f32,
    pub h0: f32,
    pub coarse: (f32, f32),
    pub steps: u32,
    pub seed: u32,
    pub poses: [[[f32; 4]; 4]; 2],
    pub births: [[[f32; 4]; 4]; 2],
    pub launches: &'a [PhysLaunch],
    pub bound: u32,
    pub likely: u32,
    pub generations: u32,
    pub colliders: &'a [PhysCollider],
    pub masks: &'a [u8],
    pub map: &'a [u32],
    pub spawn: bool,
    pub flock: bool,
    pub solids: &'a [super::particulate_sim::SimCollider],
    pub follow: u32,
    pub solid_words: &'a [u32],
    pub ppm: f32,
    pub grid: Option<PhysGrid<'a>>,
    pub step: &'a wgpu::ComputePipeline,
}

#[derive(Debug, Clone, Copy)]
pub struct PhysGrid<'a> {
    pub air: &'a wgpu::Buffer,
    pub deposit: &'a wgpu::Buffer,
    pub cells: [u32; 3],
    pub origin: [f32; 3],
    pub h: f32,
    pub detail: f32,
    pub detail_scale: f32,
    pub push: f32,
    pub heat: f32,
}

const FLOCK_BYTES: u64 = 64 * 64 * 64 * 7 * 4;

pub const MOST_SOLIDS: usize = 32;

pub struct PhysWork {
    pub state: wgpu::Buffer,
    scratch: Mutex<Arc<Scratch>>,
    pool: Arc<ScratchPool>,
    cells: std::sync::OnceLock<(wgpu::Buffer, Reservation)>,
    pub cap: u32,
    pub hist: u32,
    _held: Reservation,
}

impl PhysWork {
    #[must_use]
    pub fn refusal(ctx: &GpuContext, cap: u32, hist: u32) -> (u64, u64) {
        let limits = ctx.device.limits();
        let most = u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        let scratch = scratch_size(cap, hist);
        let biggest = scratch.moved.max(scratch.counts).max(scratch.kids);
        if biggest > most {
            (biggest, most)
        } else {
            (work_bytes(cap, hist), ctx.ledger().free(Tier::Vram))
        }
    }

    #[must_use]
    pub fn new(ctx: &GpuContext, cap: u32, hist: u32, pool: &Arc<ScratchPool>) -> Option<Self> {
        use wgpu::BufferUsages as U;
        let (biggest, most) = Self::refusal(ctx, cap, hist);
        if cap == 0 || biggest > most {
            return None;
        }
        let scratch = pool.take(ctx, scratch_size(cap, hist))?;
        let bytes = state_bytes(cap) + hist_bytes(cap, hist);
        let held = ctx.ledger().reserve(Tier::Vram, bytes).ok()?;
        Some(Self {
            state: ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-phys-state"),
                size: bytes,
                usage: U::STORAGE | U::COPY_DST | U::COPY_SRC,
                mapped_at_creation: false,
            }),
            scratch: Mutex::new(scratch),
            pool: Arc::clone(pool),
            cells: std::sync::OnceLock::new(),
            cap,
            hist,
            _held: held,
        })
    }

    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.state.size() + self.cells.get().map_or(0, |(c, _)| c.size())
    }

    fn lease(&self, ctx: &GpuContext) -> Option<Lease> {
        let mut scratch = self.scratch.lock().unwrap_or_else(PoisonError::into_inner);
        let free = scratch.lease(ctx.handle());
        if free.is_some() {
            return free;
        }
        let lease = self.pool.lease(ctx, scratch_size(self.cap, self.hist))?;
        *scratch = Arc::clone(&lease.0);
        Some(lease)
    }

    #[must_use]
    pub fn ready(&self, ctx: &GpuContext, flock: bool) -> bool {
        self.lease(ctx).is_some() && (!flock || self.cells(ctx).is_some())
    }

    #[must_use]
    pub fn missing(&self, ctx: &GpuContext, flock: bool) -> (u64, u64) {
        let scratch = scratch_size(self.cap, self.hist).bytes();
        let flock = if flock { FLOCK_BYTES } else { 0 };
        (scratch + flock, ctx.ledger().free(Tier::Vram))
    }

    fn cells(&self, ctx: &GpuContext) -> Option<&wgpu::Buffer> {
        if self.cells.get().is_none() {
            let held = ctx.ledger().reserve(Tier::Vram, FLOCK_BYTES).ok()?;
            let cells = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-phys-flock"),
                size: FLOCK_BYTES,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let _ = self.cells.set((cells, held));
        }
        self.cells.get().map(|(c, _)| c)
    }

    pub fn clear(&self, ctx: &GpuContext) {
        ctx.encoder("fx-phys-clear")
            .clear_buffer(&self.state, 0, Some(HEAD_BYTES));
    }

    #[must_use]
    pub fn keep(
        &self,
        ctx: &GpuContext,
        bound: u32,
        (pool, most): (&KeptPool, u64),
    ) -> Option<Kept> {
        let n = bound.min(self.cap);
        let (head, rows) = (state_bytes(n), hist_bytes(n, self.hist));
        let kept = pool.take(ctx, head + rows, most)?;
        let (to, at) = (kept.buffer(), kept.at());
        let mut enc = ctx.encoder("fx-phys-keep");
        enc.copy_buffer_to_buffer(&self.state, 0, to, at, head);
        if rows > 0 {
            enc.copy_buffer_to_buffer(&self.state, state_bytes(self.cap), to, at + head, rows);
        }
        drop(enc);
        Some(kept)
    }

    pub fn restore(&self, ctx: &GpuContext, kept: &Kept) {
        let each = PART_BYTES + hist_bytes(1, self.hist);
        let n = (kept.size().saturating_sub(HEAD_BYTES) / each).min(u64::from(self.cap)) as u32;
        let (head, rows) = (state_bytes(n), hist_bytes(n, self.hist));
        let (from, at) = (kept.buffer(), kept.at());
        let mut enc = ctx.encoder("fx-phys-restore");
        enc.copy_buffer_to_buffer(from, at, &self.state, 0, head);
        if rows > 0 {
            enc.copy_buffer_to_buffer(from, at + head, &self.state, state_bytes(self.cap), rows);
        }
    }

    #[must_use]
    pub fn read(&self, ctx: &GpuContext) -> Option<Vec<u8>> {
        use wgpu::BufferUsages as U;
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-read"),
            size: self.state.size(),
            usage: U::COPY_DST | U::MAP_READ,
            mapped_at_creation: false,
        });
        ctx.encoder("fx-phys-read").copy_buffer_to_buffer(
            &self.state,
            0,
            &staging,
            0,
            self.state.size(),
        );
        ctx.flush();
        let mut bytes: Vec<u8> = crate::device::read_buffer(ctx, ("phys-sim", self.cap), &staging)?;
        let count = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?).min(self.cap);
        let at = state_bytes(self.cap) as usize;
        let rows = bytes
            .get(at..at + hist_bytes(count, self.hist) as usize)?
            .to_vec();
        bytes.truncate(state_bytes(count) as usize);
        bytes.extend_from_slice(&rows);
        Some(bytes)
    }

    #[must_use]
    pub fn write(&self, ctx: &GpuContext, bytes: &[u8]) -> bool {
        let Some(count) = bytes
            .get(..4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
        else {
            return false;
        };
        let head = state_bytes(count);
        if count > self.cap || bytes.len() as u64 != head + hist_bytes(count, self.hist) {
            return false;
        }
        let from = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-write"),
                contents: bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        let mut enc = ctx.encoder("fx-phys-write");
        enc.copy_buffer_to_buffer(&from, 0, &self.state, 0, head);
        let rows = bytes.len() as u64 - head;
        if rows > 0 {
            enc.copy_buffer_to_buffer(&from, head, &self.state, state_bytes(self.cap), rows);
        }
        true
    }
}

fn entry<'a>(binding: u32, resource: wgpu::BindingResource<'a>) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry { binding, resource }
}

impl PhysPipes {
    pub fn frame(
        &self,
        ctx: &GpuContext,
        work: &PhysWork,
        f: &PhysFrame<'_>,
        cut: u64,
        between: &mut dyn FnMut(u64) -> bool,
    ) -> bool {
        self.run(ctx, work, f, cut, between, None)
    }

    pub fn trace(
        &self,
        ctx: &GpuContext,
        work: &PhysWork,
        f: &PhysFrame<'_>,
        cut: u64,
        between: &mut dyn FnMut(u64) -> bool,
        traced: &Traced<'_>,
    ) -> bool {
        self.run(ctx, work, f, cut, between, Some(traced))
    }

    fn run(
        &self,
        ctx: &GpuContext,
        work: &PhysWork,
        f: &PhysFrame<'_>,
        cut: u64,
        between: &mut dyn FnMut(u64) -> bool,
        traced: Option<&Traced<'_>>,
    ) -> bool {
        let Some(lease) = work.lease(ctx) else {
            return false;
        };
        let scratch: &Scratch = &lease.0;
        let done = self.record(ctx, (work, scratch), f, cut, between, traced);
        ctx.once_submitted(move || drop(lease));
        done
    }

    fn record(
        &self,
        ctx: &GpuContext,
        (work, scratch): (&PhysWork, &Scratch),
        f: &PhysFrame<'_>,
        cut: u64,
        between: &mut dyn FnMut(u64) -> bool,
        traced: Option<&Traced<'_>>,
    ) -> bool {
        let cap = work.cap;
        let bound = f.bound.min(cap);
        if bound == 0 {
            return true;
        }
        if f.settings.is_empty() || f.derived.is_empty() || f.air.is_empty() {
            return false;
        }
        let cells = match f.flock.then(|| work.cells(ctx)) {
            Some(None) => return false,
            Some(cells) => cells,
            None => None,
        };
        let turns = if f.h0 > 0.0 {
            (f.dt / f.h0) as u32 + 8
        } else {
            0
        };
        let mut hits = PhysColliders::default();
        for (to, c) in hits.list.iter_mut().zip(f.colliders) {
            *to = *c;
        }
        hits.count = f.colliders.len().min(MOST_COLLIDERS) as u32;
        hits.ppm = f.ppm;
        hits.solids = f.solids.len().min(MOST_SOLIDS) as u32;
        hits.moving = u32::from(
            f.colliders
                .iter()
                .take(MOST_COLLIDERS)
                .any(|c| c.moving != 0),
        );
        let (coarse, substeps) = if hits.count == 0 {
            (f.coarse, u64::from(f.steps.max(1)))
        } else {
            ((0.0, 0.0), u64::from(turns.saturating_sub(8).max(1)))
        };
        let (room, kid_cap) = (room(cap), kid_cap(cap));
        let slots = if f.spawn && f.bound >= cap {
            room
        } else {
            bound
        };
        let blocks = slots.div_ceil(SCAN_BLOCK);
        let mut base = PhysPass {
            room,
            kid_cap,
            dt: f.dt,
            t0: f.t0,
            h0: f.h0,
            turns,
            cap,
            blocks,
            coarse_len: coarse.0,
            coarse_step: coarse.1,
            seed: f.seed,
            pose_dt: f.dt,
            hist: work.hist,
            from: f.poses[0],
            to: f.poses[1],
            ..PhysPass::default()
        };
        if let Some(g) = f.grid {
            base.grid = [g.origin[0], g.origin[1], g.origin[2], 1.0 / g.h];
            base.cells = [g.cells[0], g.cells[1], g.cells[2], 1];
            base.feel = [g.detail, 1.0 / g.detail_scale.max(0.003), g.push, g.heat];
        }
        let mut passes = vec![base];
        let born_here = f.spawn && traced.is_none();
        let gens: Vec<usize> = (1..=GENERATIONS.min(f.generations.max(1)))
            .filter(|_| born_here)
            .map(|g| {
                passes.push(PhysPass { kids: g, ..base });
                passes.len() - 1
            })
            .collect();
        let mut emits = Vec::new();
        let mut first = 0u32;
        for l in f.launches {
            if first >= cap {
                break;
            }
            let threads = l.count.min(cap - first);
            if threads > 0 {
                emits.push((passes.len(), threads));
                passes.push(PhysPass {
                    first,
                    count: l.count,
                    base: l.base,
                    offset: l.offset,
                    span: l.span,
                    from: f.births[0],
                    to: f.births[1],
                    ..base
                });
            }
            first = first.saturating_add(l.count);
        }
        if let Some(open) = passes.first_mut() {
            open.births = first.min(cap);
        }
        let most = u64::from(MOST_GROUPS) * u64::from(LANES);
        let per_cut = ((cut / substeps).clamp(u64::from(LANES), most) as u32) / LANES * LANES;
        let per_cut = traced.map_or(per_cut, |t| per_cut.min(t.per_cut.max(1)));
        let reach = traced.map_or(bound, |t| bound.min(t.alive.saturating_add(first.min(cap))));
        let mut cuts = Vec::new();
        let mut at = 0u32;
        while at < reach {
            let n = per_cut.min(reach - at);
            cuts.push((passes.len(), n));
            passes.push(PhysPass {
                first: at,
                base: f.follow,
                count: n,
                ..base
            });
            at += n;
        }
        let sized = born_here && f.bound >= cap && cuts.len() <= MOST_SIZED_CUTS;

        let device = &ctx.device;
        let state = traced.map_or(&work.state, |t| &t.state.buffer);
        if let Some(t) = traced {
            if t.state.buffer.size() < work.state.size() {
                return false;
            }
            let n = t.alive.min(cap);
            let (head, rows) = (state_bytes(n), hist_bytes(n, work.hist));
            let tail = state_bytes(cap);
            let mut enc = ctx.encoder("fx-phys-trace");
            enc.copy_buffer_to_buffer(&work.state, 0, state, 0, head);
            if rows > 0 {
                enc.copy_buffer_to_buffer(&work.state, tail, state, tail, rows);
            }
        }
        let step_pipeline = traced.map_or(f.step, |t| &t.pipe.pipeline);
        let mut bytes = vec![0u8; passes.len() * PASS_STRIDE as usize];
        for (slot, pass) in bytes.chunks_exact_mut(PASS_STRIDE as usize).zip(&passes) {
            if let Some(to) = slot.get_mut(..std::mem::size_of::<PhysPass>()) {
                to.copy_from_slice(bytemuck::bytes_of(pass));
            }
        }
        let mut uniform = |contents: &[u8]| {
            let at = bytes.len() as u64;
            bytes.extend_from_slice(contents);
            bytes.resize(bytes.len().next_multiple_of(PASS_STRIDE as usize), 0);
            (at, wgpu::BufferSize::new(contents.len() as u64))
        };
        let settings = uniform(f.settings);
        let derived = uniform(f.derived);
        let air = uniform(f.air);
        let colliders = uniform(bytemuck::bytes_of(&hits));
        let mut solids =
            [<super::particulate_sim::SimCollider as bytemuck::Zeroable>::zeroed(); MOST_SOLIDS];
        for (to, c) in solids.iter_mut().zip(f.solids) {
            *to = *c;
        }
        let solids = uniform(bytemuck::cast_slice(&solids));
        let shares = uniform(bytemuck::bytes_of(&[per_cut, cuts.len() as u32, 0, 0]));
        let uniforms = ctx.lend("fx-phys-uniforms", &bytes);
        let part = |(offset, size)| uniforms.part(offset, size);
        let spare = &self.spare;
        let made_masks = (!f.masks.is_empty()).then(|| masks_view(ctx, f.masks));
        let masks = made_masks.as_ref().unwrap_or(&spare.masks);
        let grid_air = f.grid.map_or(&spare.read, |g| g.air);
        let grid_deposit = f.grid.map_or(&spare.written, |g| g.deposit);
        let made_words = (!f.solid_words.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-solid-words"),
                contents: bytemuck::cast_slice(f.solid_words),
                usage: wgpu::BufferUsages::STORAGE,
            })
        });
        let words = made_words.as_ref().unwrap_or(&spare.read);
        let mut padded = [0u32; MAP_HEAD];
        let map_words = if let Some(prefix) = padded.get_mut(..f.map.len()) {
            prefix.copy_from_slice(f.map);
            &padded[..]
        } else {
            f.map
        };
        let map = ctx.lend("fx-phys-map", bytemuck::cast_slice(map_words));
        let pass = || {
            part((
                0,
                wgpu::BufferSize::new(std::mem::size_of::<PhysPass>() as u64),
            ))
        };
        let group = |label, layout, entries: &[wgpu::BindGroupEntry<'_>]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries,
            })
        };
        let emit = group(
            "fx-phys-emit",
            &self.emit_layout,
            &[
                entry(0, pass()),
                entry(1, part(settings)),
                entry(2, part(derived)),
                entry(3, state.as_entire_binding()),
                entry(4, map.whole()),
            ],
        );
        let step = group(
            "fx-phys-step",
            &self.step_layout,
            &[
                entry(0, pass()),
                entry(1, part(settings)),
                entry(2, part(derived)),
                entry(3, state.as_entire_binding()),
                entry(4, scratch.moved.as_entire_binding()),
                entry(6, part(derived)),
                entry(7, part(air)),
                entry(8, part(colliders)),
                entry(9, wgpu::BindingResource::TextureView(masks)),
                entry(13, grid_air.as_entire_binding()),
                entry(14, grid_deposit.as_entire_binding()),
                entry(5, scratch.counts.as_entire_binding()),
                entry(10, scratch.kids.as_entire_binding()),
                entry(11, scratch.kid_keys.as_entire_binding()),
                entry(12, scratch.kid_head.as_entire_binding()),
                entry(15, cells.unwrap_or(&spare.read).as_entire_binding()),
                entry(16, part(solids)),
                entry(17, words.as_entire_binding()),
            ],
        );
        let flock = cells.map(|cells| {
            group(
                "fx-phys-flock",
                &self.flock_layout,
                &[
                    entry(1, part(settings)),
                    entry(3, state.as_entire_binding()),
                    entry(15, cells.as_entire_binding()),
                ],
            )
        });
        let kid = group(
            "fx-phys-kids",
            &self.kid_layout,
            &[
                entry(0, pass()),
                entry(3, state.as_entire_binding()),
                entry(4, scratch.moved.as_entire_binding()),
                entry(5, scratch.counts.as_entire_binding()),
                entry(10, scratch.kids.as_entire_binding()),
                entry(11, scratch.kid_keys.as_entire_binding()),
                entry(12, scratch.kid_head.as_entire_binding()),
            ],
        );
        let sizes = group(
            "fx-phys-sizes",
            &self.size_layout,
            &[
                entry(0, part(shares)),
                entry(1, state.as_entire_binding()),
                entry(2, scratch.kid_head.as_entire_binding()),
                entry(3, scratch.sizes.as_entire_binding()),
            ],
        );
        let compact = group(
            "fx-phys-compact",
            &self.compact_layout,
            &[
                entry(0, pass()),
                entry(3, state.as_entire_binding()),
                entry(4, scratch.moved.as_entire_binding()),
                entry(5, scratch.counts.as_entire_binding()),
            ],
        );
        let offset = |slot: usize| [(slot as u64 * PASS_STRIDE) as u32];
        let compute = |label| wgpu::ComputePassDescriptor {
            label: Some(label),
            timestamp_writes: None,
        };

        let dispatch = |cp: &mut wgpu::ComputePass<'_>, size: u64, n: u32, lanes: u32| {
            if sized {
                cp.dispatch_workgroups_indirect(&scratch.sizes, size * SIZE_BYTES);
            } else {
                let [x, y] = groups(n, lanes);
                cp.dispatch_workgroups(x, y, 1);
            }
        };

        let shaped = super::phys_pipes::reshapes(f.settings).then(|| self.shaped_emit());
        {
            let mut enc = ctx.encoder("fx-phys-emit");
            if let Some(cells) = cells {
                enc.clear_buffer(cells, 0, None);
            }
            let mut cp = enc.begin_compute_pass(&compute("fx-phys-emit"));
            cp.set_pipeline(&self.open);
            cp.set_bind_group(0, &compact, &offset(0));
            cp.dispatch_workgroups(1, 1, 1);
            if f.spawn {
                cp.set_pipeline(&self.kid_open);
                cp.set_bind_group(0, &kid, &offset(0));
                cp.dispatch_workgroups(1, 1, 1);
            }
            cp.set_pipeline(shaped.as_ref().unwrap_or(&self.emit));
            for (slot, threads) in emits {
                let [x, y] = groups(threads, LANES);
                cp.set_bind_group(0, &emit, &offset(slot));
                cp.dispatch_workgroups(x, y, 1);
            }
            if let Some(flock) = &flock {
                let [x, y] = groups(bound, LANES);
                cp.set_bind_group(0, flock, &[]);
                cp.set_pipeline(&self.flock_add);
                cp.dispatch_workgroups(x, y, 1);
            }
            if sized {
                cp.set_bind_group(0, &sizes, &[]);
                cp.set_pipeline(&self.size_first);
                cp.dispatch_workgroups(1, 1, 1);
            }
        }
        let mut unspent = f.likely;
        for (size, (slot, n)) in (SIZE_CUTS..).zip(cuts) {
            {
                let mut enc = ctx.encoder("fx-phys-step");
                let mut cp = enc.begin_compute_pass(&compute("fx-phys-step"));
                cp.set_pipeline(step_pipeline);
                cp.set_bind_group(0, &step, &offset(slot));
                if let Some(t) = traced {
                    cp.set_bind_group(1, t.group, &[]);
                }
                dispatch(&mut cp, size, n, LANES);
            }
            let likely = n.min(unspent);
            unspent -= likely;
            if !between(u64::from(likely) * substeps) {
                return false;
            }
        }
        if born_here {
            let mut enc = ctx.encoder("fx-phys-kids");
            let mut cp = enc.begin_compute_pass(&compute("fx-phys-kids"));
            let kids = kid_cap.min(slots);
            for &slot in &gens {
                cp.set_bind_group(0, &kid, &offset(0));
                cp.set_pipeline(&self.kid_scan);
                dispatch(&mut cp, SIZE_KID_SCAN, blocks, 1);
                cp.set_pipeline(&self.kid_sums);
                cp.dispatch_workgroups(1, 1, 1);
                if sized {
                    cp.set_bind_group(0, &sizes, &[]);
                    cp.set_pipeline(&self.size_kids);
                    cp.dispatch_workgroups(1, 1, 1);
                    cp.set_bind_group(0, &kid, &offset(0));
                }
                cp.set_pipeline(&self.kid_clear);
                dispatch(&mut cp, SIZE_KIDS, kids, LANES);
                cp.set_pipeline(&self.kid_place);
                dispatch(&mut cp, SIZE_KID_PLACE, kids, LANES);
                cp.set_bind_group(0, &step, &offset(slot));
                cp.set_pipeline(f.step);
                dispatch(&mut cp, SIZE_KIDS, kids, LANES);
            }
        }
        if traced.is_some() {
            return true;
        }
        let mut enc = ctx.encoder("fx-phys-compact");
        let mut cp = enc.begin_compute_pass(&compute("fx-phys-compact"));
        cp.set_bind_group(0, &compact, &offset(0));
        cp.set_pipeline(&self.scan);
        dispatch(&mut cp, SIZE_SCAN, blocks, 1);
        cp.set_pipeline(&self.sums);
        cp.dispatch_workgroups(1, 1, 1);
        cp.set_pipeline(&self.place);
        dispatch(&mut cp, SIZE_PLACE, slots, LANES);
        cp.set_pipeline(&self.close);
        cp.dispatch_workgroups(1, 1, 1);
        true
    }
}

#[cfg(test)]
mod solid_fixture;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use lumit_core::fx::phys::emit_plan::{self, Plan, Pose, Walk};
    use lumit_core::fx::phys::settings::{ForceSlot, Settings};
    use lumit_core::time::FrameRate;

    const CAP: u32 = 1024;
    const CUT: u64 = 20_000;
    const HIST: u32 = 6;
    const SHAPES: [u32; 6] = [0, 1, 2, 3, 4, 8];

    fn settings_at(frame: i64) -> Settings {
        let mut forces = [ForceSlot::DEFAULT; 8];
        forces[0] = ForceSlot {
            what: 1,
            at: [2.0, 1.0, 0.0],
            ..ForceSlot::DEFAULT
        };
        forces[1] = ForceSlot {
            what: 7,
            at: [4.0, 1.0, 0.0],
            ..ForceSlot::DEFAULT
        };
        Settings {
            force_slots: forces,
            birth_rate: 1000.0,
            warm_up: 0.2,
            life: 0.5,
            burn_secs: 0.3,
            split_chance: 0.5,
            split_generations: 2,
            grain_trail_rate: 10.0,
            event_on: 1,
            event_count: 1.5,
            event2_on: 3,
            event2_age: 0.1,
            homing: u32::from((4..20).contains(&frame)),
            homing_spiral: 0.5,
            homing_turns: 0.5,
            homing_orbit_jitter: 0.3,
            homing_wander: 0.2,
            homing_sheets: 0.4,
            shape: SHAPES[frame.rem_euclid(6) as usize],
            glow_kind: frame.rem_euclid(3) as u32,
            ember_share: 0.3,
            sim_speed: if (10..14).contains(&frame) { 0.4 } else { 1.0 },
            ribbon_points: HIST as i32,
            drawn_as: u32::from(frame >= 12),
            flake_flight: 1,
            flock: if (6..18).contains(&frame) {
                [0.4, 0.5, 0.6, 0.4]
            } else {
                [0.0; 4]
            },
            contact: [0, 2, 3, 1][frame.rem_euclid(24) as usize / 6],
            edge: [2, 0, 1][frame.rem_euclid(24) as usize / 8],
            edge_box: [-3.0, -2.0, 3.0, 2.0],
            ..Settings::default()
        }
    }

    fn cards() -> ([PhysCollider; 2], Vec<u8>) {
        let wall = PhysCollider {
            o: [0.5, 0.0, -1.0],
            w: 2.0,
            u: [0.0, 1.0, 0.0],
            h: 2.0,
            v: [0.0, 0.0, 1.0],
            flags: 1,
            n: [1.0, 0.0, 0.0],
            mask_w: 4,
            mask_h: 4,
            ..PhysCollider::default()
        };
        let lift = PhysCollider {
            o: [-2.0, 0.3, -2.0],
            w: 4.0,
            u: [1.0, 0.0, 0.0],
            h: 4.0,
            v: [0.0, 0.0, 1.0],
            flags: 1,
            n: [0.0, -1.0, 0.0],
            moving: 1,
            d_o: [0.0, 0.2, 0.0],
            ..PhysCollider::default()
        };
        let mask = (0..16u32)
            .map(|i| if (i + i / 4) % 2 == 0 { 255 } else { 0 })
            .collect();
        ([wall, lift], mask)
    }

    fn four(v: [f32; 3]) -> [f32; 4] {
        [v[0], v[1], v[2], 0.0]
    }

    fn poses(plan: &Plan) -> [[[f32; 4]; 4]; 2] {
        plan.poses
            .map(|p: Pose| [four(p.pos), four(p.dir), four(p.axis), four(p.end)])
    }

    fn launches(plan: &Plan) -> Vec<PhysLaunch> {
        plan.launches
            .iter()
            .map(|l| PhysLaunch {
                count: l.count,
                base: l.base as u32,
                offset: l.offset as f32,
                span: l.span as f32,
            })
            .collect()
    }

    #[test]
    fn a_jump_and_a_play_come_to_the_same_bytes() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let pipes = PhysPipes::new(&ctx, &emit_plan::kernel_words());
        let step = pipes
            .step(crate::fx::phys_pipes::STEP_ALL, &|| false)
            .unwrap();
        let work = PhysWork::new(&ctx, CAP, HIST, &Arc::default()).unwrap();
        let timing = emit_plan::timing(FrameRate::new(30, 1).unwrap(), &settings_at(0));
        let pool = KeptPool::default();
        let mut kept = Vec::new();
        let (walls, mask) = cards();
        let (solid, words) = super::solid_fixture::solids();
        let run = |walk: &mut Walk, to: i64, cut: u64, kept: &mut Vec<(Walk, Kept)>| {
            while walk.clock.frame < to {
                let (next, plan) = walk.next(&timing, settings_at(walk.clock.frame), &[], CAP);
                let launches = launches(&plan);
                let frame = PhysFrame {
                    settings: plan.settings_bytes(),
                    derived: plan.derived_bytes(),
                    air: plan.air_bytes(),
                    t0: plan.span.begin as f32,
                    dt: (plan.span.end - plan.span.begin) as f32,
                    h0: plan.derived.base_step,
                    coarse: emit_plan::coarse(&plan.settings, &plan.derived),
                    steps: emit_plan::steps(
                        &plan.settings,
                        &plan.derived,
                        plan.span.end - plan.span.begin,
                    ),
                    seed: plan.derived.seed_hash,
                    poses: poses(&plan),
                    births: poses(&plan),
                    launches: &launches,
                    bound: plan.bound,
                    likely: plan.bound,
                    generations: u32::MAX,
                    colliders: &walls,
                    masks: &mask,
                    map: &[],
                    spawn: true,
                    flock: plan.settings.flock[0] > 0.0,
                    solids: if (4..20).contains(&walk.clock.frame) {
                        &solid
                    } else {
                        &[]
                    },
                    follow: 0,
                    solid_words: &words,
                    ppm: 100.0,
                    grid: None,
                    step: &step,
                };
                assert!(pipes.frame(&ctx, &work, &frame, cut, &mut |_| true));
                *walk = next;
                if walk.clock.frame % 8 == 0 {
                    kept.push((
                        *walk,
                        work.keep(&ctx, work.alive(&ctx).unwrap(), (&pool, u64::MAX))
                            .unwrap(),
                    ));
                }
            }
        };

        let start = Walk::start(&timing);
        assert_eq!(start.clock.frame, -6);
        work.clear(&ctx);
        let mut walk = start;
        run(&mut walk, 24, CUT, &mut kept);
        let played = work.read(&ctx).unwrap();
        let count = u32::from_le_bytes(played[..4].try_into().unwrap());
        assert!(count > 0 && count <= CAP, "{count} alive");
        let parts = &played[16..16 + count as usize * 64];
        let rows = &played[16 + count as usize * 64..];
        assert_eq!(rows.len(), (count * HIST) as usize * 16);
        assert!(
            rows.chunks_exact(16 * HIST as usize)
                .any(|r| r[16 + 12..16 + 16] == 1f32.to_le_bytes()),
            "history kept"
        );
        let ids: Vec<u32> = parts
            .chunks_exact(64)
            .filter(|p| p[60] == 0)
            .map(|p| u32::from_le_bytes(p[52..56].try_into().unwrap()))
            .collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "born in order");
        assert!(ids.len() < count as usize, "children made");
        let words: Vec<f32> = parts
            .chunks_exact(4)
            .enumerate()
            .filter(|(i, _)| i % 16 < 12 && i % 16 != 7 && i % 16 != 10)
            .map(|(_, w)| f32::from_le_bytes(w.try_into().unwrap()))
            .collect();
        assert!(words.iter().all(|w| w.is_finite()), "finite");
        assert!((ids.len() as u64) < walk.births.serial, "some died");

        let (at, buffer) = kept.iter().find(|(w, _)| w.clock.frame == 16).unwrap();
        assert!(buffer.size() < work.state.size(), "kept by the live count");
        work.restore(&ctx, buffer);
        let mut walk = *at;
        run(&mut walk, 24, CUT, &mut Vec::new());
        assert!(work.read(&ctx).unwrap() == played, "from a kept state");

        let (at, buffer) = kept.iter().find(|(w, _)| w.clock.frame == 8).unwrap();
        work.restore(&ctx, buffer);
        let baked = work.read(&ctx).unwrap();
        work.clear(&ctx);
        assert!(work.write(&ctx, &baked));
        let mut walk = *at;
        run(&mut walk, 24, CUT, &mut Vec::new());
        assert!(work.read(&ctx).unwrap() == played, "from baked bytes");

        work.clear(&ctx);
        let mut walk = start;
        run(&mut walk, 24, 1, &mut Vec::new());
        assert!(work.read(&ctx).unwrap() == played, "one wave a cut");
    }
}
