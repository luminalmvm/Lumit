use std::collections::VecDeque;
use std::sync::Arc;

use lumit_budget::{Pressure, Tier};
use lumit_core::fx::phys::emit_plan::Walk;
use lumit_gpu::fx::phys_sim::{hist_bytes, state_bytes, PhysWork};
use lumit_gpu::fx::phys_spare::{Counted, Counting};
use lumit_gpu::GpuContext;
use wgpu::util::DeviceExt;

use super::phys::Live;
use super::{bake, state_name, with_store, KEEP_EVERY};

pub(super) struct Kept {
    pub(super) buffer: Arc<lumit_gpu::fx::kept::Kept>,
    pub(super) walk: Walk,
}

impl lumit_cache::ByteSized for Kept {
    fn byte_size(&self) -> usize {
        self.buffer.size() as usize
    }
}

const UNSPILLED: usize = 4096;

const SURE_ROWS: u32 = 16_384;

const ROOMY_ROWS: u32 = 262_144;

const COUNTING: usize = 4;

pub(super) struct Held {
    counting: Counting,
    walk: Walk,
    rows: u32,
    buffer: Option<lumit_gpu::fx::kept::Kept>,
}

fn file_of(frame: i64) -> String {
    format!("{frame}.sim")
}

fn insert(ctx: &GpuContext, name: &[u8; 32], buffer: lumit_gpu::fx::kept::Kept, walk: Walk) {
    let buffer = Arc::new(buffer);
    let frame = walk.clock.frame;
    let _ = with_store(ctx, |s| {
        s.phys
            .kept
            .insert(state_name(name, frame), Kept { buffer, walk });
        s.phys.unspilled.push_back((*name, frame));
        if s.phys.unspilled.len() > UNSPILLED {
            s.phys.unspilled.pop_front();
        }
    });
}

fn likely_rows(seen: Option<(u32, u64)>, walk: &Walk) -> Option<u32> {
    let (alive, serial) = seen?;
    let since = walk.births.serial.checked_sub(serial)?;
    let rows = u64::from(alive).saturating_add(since);
    let rows = rows.saturating_add(rows / 4).saturating_add(4096);
    u32::try_from(rows).ok()
}

fn most_kept(ctx: &GpuContext) -> u64 {
    match ctx.vram_pressure() {
        Pressure::Easy => u64::MAX,
        Pressure::Tight => ctx.ledger().budget(Tier::Vram) / 64,
        Pressure::Severe | Pressure::Full => 0,
    }
}

pub(super) fn landed(ctx: &GpuContext, live: &mut Live) {
    let mut held: VecDeque<Held> = std::mem::take(&mut live.held);
    while let Some(first) = held.pop_front() {
        let alive = match first.counting.landed(ctx) {
            Counted::Waiting => {
                held.push_front(first);
                break;
            }
            Counted::Lost => continue,
            Counted::Alive(alive) => alive,
        };
        live.seen = Some((alive, first.walk.births.serial));
        live.living.answer(&first.walk, alive);
        if let Some(buffer) = first.buffer.filter(|_| alive <= first.rows) {
            let walk = Walk {
                bound: alive,
                ..first.walk
            };
            insert(ctx, &live.name, buffer, walk);
        }
    }
    live.held = held;
}

pub(super) fn keep(ctx: &GpuContext, live: &mut Live) {
    let Some(walk) = live.walk else {
        return;
    };
    let counting = (live.held.len() < COUNTING).then(|| {
        live.living.ask(&walk);
        live.work.count_soon(ctx)
    });
    let most = walk.bound.min(live.work.cap);
    let sure = most <= SURE_ROWS || live.living.counted(&walk) || cfg!(target_arch = "wasm32");
    let roomy = most <= ROOMY_ROWS;
    let guess = likely_rows(live.seen, &walk).filter(|_| !sure && !roomy);
    let likely = guess.filter(|n| *n < most && counting.is_some());
    let rows = likely.unwrap_or(most);
    let full = sure || roomy || guess.is_some_and(|n| n >= most);
    let bytes = state_bytes(rows).saturating_add(hist_bytes(rows, live.work.hist));
    let wanted = walk.clock.frame >= live.whole && bytes <= most_kept(ctx);
    let copied = (wanted && (full || likely.is_some()))
        .then(|| super::kept_in(ctx, |pool| live.work.keep(ctx, rows, pool)))
        .flatten();
    let (now, later) = if likely.is_some() {
        (None, copied)
    } else {
        (copied, None)
    };
    if let Some(buffer) = now {
        insert(
            ctx,
            &live.name,
            buffer,
            Walk {
                bound: most,
                ..walk
            },
        );
    }
    if let Some(counting) = counting {
        live.held.push_back(Held {
            counting,
            walk,
            rows,
            buffer: later,
        });
    }
}

pub(super) fn spill_one(ctx: &GpuContext) -> bool {
    if !super::spill::on() {
        let _ = with_store(ctx, |s| s.phys.unspilled.clear());
        return false;
    }
    loop {
        if super::spill::full() {
            return with_store(ctx, |s| !s.phys.unspilled.is_empty()).unwrap_or(false);
        }
        let Some((name, frame)) = with_store(ctx, |s| s.phys.unspilled.pop_back()).flatten() else {
            return false;
        };
        let file = file_of(frame);
        if !super::spill::wanted(&name, &file) {
            continue;
        }
        let kept = with_store(ctx, |s| {
            let kept = s.phys.kept.peek(&state_name(&name, frame))?;
            Some((Arc::clone(&kept.buffer), kept.walk))
        });
        let Some((buffer, walk)) = kept.flatten() else {
            continue;
        };
        if let Some(bytes) = super::spill::read_back(ctx, &buffer) {
            super::spill::write(&name, file, move || bake::pack_phys(&walk, &bytes));
        }
        return true;
    }
}

pub(super) fn kept_frames(
    ctx: &GpuContext,
    name: &[u8; 32],
    (frame, from): (i64, i64),
    disk: bool,
) -> Vec<i64> {
    let top = frame.div_euclid(KEEP_EVERY) * KEEP_EVERY;
    let on_disk = if disk {
        super::spill::frames(name, ".sim")
    } else {
        Vec::new()
    };
    with_store(ctx, |s| {
        (0..)
            .map(|i| top - i * KEEP_EVERY)
            .take_while(|k| *k >= from)
            .filter(|k| {
                s.phys.kept.peek(&state_name(name, *k)).is_some()
                    || on_disk.binary_search(k).is_ok()
            })
            .collect()
    })
    .unwrap_or_default()
}

pub(super) fn kept_at(
    ctx: &GpuContext,
    name: &[u8; 32],
    frame: i64,
    work: &PhysWork,
) -> Option<Kept> {
    let at = state_name(name, frame);
    let held = with_store(ctx, |s| {
        s.phys.kept.get(&at).map(|kept| Kept {
            buffer: Arc::clone(&kept.buffer),
            walk: kept.walk,
        })
    })
    .flatten();
    if held.is_some() {
        return held;
    }
    let file = super::spill::read(name, &file_of(frame))?;
    let (walk, bytes) = bake::unpack_phys(&file, work.state.size())?;
    let each = lumit_gpu::fx::phys_sim::PART_BYTES + hist_bytes(1, work.hist);
    let rows = (bytes.len() as u64).checked_sub(lumit_gpu::fx::phys_sim::HEAD_BYTES)?;
    if walk.clock.frame != frame || rows % each != 0 {
        return None;
    }
    let buffer = super::kept_in(ctx, |(pool, most)| pool.take(ctx, bytes.len() as u64, most))?;
    let from = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-phys-kept"),
            contents: &bytes,
            usage: wgpu::BufferUsages::COPY_SRC,
        });
    ctx.encoder("fx-phys-kept").copy_buffer_to_buffer(
        &from,
        0,
        buffer.buffer(),
        buffer.at(),
        bytes.len() as u64,
    );
    let buffer = Arc::new(buffer);
    if matches!(ctx.vram_pressure(), Pressure::Easy) {
        let kept = Kept {
            buffer: Arc::clone(&buffer),
            walk,
        };
        let _ = with_store(ctx, |s| s.phys.kept.insert(at, kept));
    }
    Some(Kept { buffer, walk })
}
