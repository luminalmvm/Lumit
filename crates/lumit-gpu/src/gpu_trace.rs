use crate::GpuContext;

pub struct Frame<'a> {
    ctx: Option<&'a GpuContext>,
}

pub struct Span<'a> {
    end: Option<(&'a GpuContext, u32)>,
}

pub struct Session {
    ctx: Option<Box<GpuContext>>,
}

pub struct CpuPhase {
    started: Option<(&'static str, std::time::Instant)>,
}

#[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
pub(crate) mod native {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;

    const LIMIT: u32 = 2048;

    struct Trace {
        queries: wgpu::QuerySet,
        labels: Vec<&'static str>,
        frame: u32,
        cpu_wait_ms: f64,
        cpu_submit_ms: f64,
        cpu_phases: BTreeMap<&'static str, f64>,
        allocations: BTreeMap<String, Allocation>,
        memory_activity: Option<(u64, u64)>,
        waits: u32,
        started: std::time::Instant,
    }

    #[derive(Default)]
    struct Allocation {
        count: usize,
        bytes: u64,
        millis: f64,
    }

    struct Pending {
        trace: Trace,
        read: wgpu::Buffer,
        ready: Arc<AtomicU8>,
        to_ms: f64,
    }

    thread_local! {
        static ACTIVE: RefCell<Option<Trace>> = const { RefCell::new(None) };
        static SEEN: Cell<u32> = const { Cell::new(0) };
        static PENDING: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn features() -> wgpu::Features {
        if limit() != 0 {
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
        } else {
            wgpu::Features::empty()
        }
    }

    fn limit() -> u32 {
        static LIMIT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *LIMIT.get_or_init(|| {
            std::env::var("LUMIT_GPU_TRACE")
                .ok()
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(0)
                .min(16)
        })
    }

    pub(crate) fn pace_children_as_frames() -> bool {
        static LEGACY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *LEGACY
            .get_or_init(|| std::env::var_os("LUMIT_GPU_TRACE_PACE_CHILDREN_AS_FRAMES").is_some())
    }

    pub(super) fn begin(ctx: &GpuContext) -> bool {
        let maximum = limit();
        if maximum == 0 || !ctx.device.features().contains(features()) {
            return false;
        }
        drain();
        ACTIVE.with(|active| {
            let mut active = active.borrow_mut();
            if active.is_some() {
                return false;
            }
            let frame = SEEN.get();
            if frame >= maximum {
                return false;
            }
            SEEN.set(frame + 1);
            let queries = ctx.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("compositing timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: LIMIT,
            });
            *active = Some(Trace {
                queries,
                labels: Vec::new(),
                frame,
                cpu_wait_ms: 0.0,
                cpu_submit_ms: 0.0,
                cpu_phases: BTreeMap::new(),
                allocations: BTreeMap::new(),
                memory_activity: memory_activity(ctx),
                waits: 0,
                started: std::time::Instant::now(),
            });
            true
        })
    }

    pub(super) fn span(ctx: &GpuContext, name: &'static str) -> Option<u32> {
        let (queries, index) = ACTIVE.with(|active| {
            let mut active = active.borrow_mut();
            let trace = active.as_mut()?;
            let index = trace.labels.len() as u32 * 2;
            if index + 1 >= LIMIT {
                return None;
            }
            trace.labels.push(name);
            Some((trace.queries.clone(), index))
        })?;
        ctx.encoder("timestamp start")
            .write_timestamp(&queries, index);
        Some(index + 1)
    }

    pub(super) fn mark_end(ctx: &GpuContext, index: u32) {
        let queries =
            ACTIVE.with(|active| active.borrow().as_ref().map(|trace| trace.queries.clone()));
        if let Some(queries) = queries {
            ctx.encoder("timestamp end")
                .write_timestamp(&queries, index);
        }
    }

    pub(crate) fn waiting() -> Option<std::time::Instant> {
        ACTIVE.with(|trace| trace.borrow().as_ref().map(|_| std::time::Instant::now()))
    }

    pub(crate) fn waited(kind: &'static str, started: std::time::Instant) {
        ACTIVE.with(|trace| {
            if let Some(trace) = trace.borrow_mut().as_mut() {
                let elapsed = started.elapsed().as_secs_f64() * 1000.0;
                trace.cpu_wait_ms += elapsed;
                *trace.cpu_phases.entry(kind).or_default() += elapsed;
                trace.waits += 1;
            }
        });
    }

    pub(crate) fn submitted(started: std::time::Instant) {
        ACTIVE.with(|trace| {
            if let Some(trace) = trace.borrow_mut().as_mut() {
                trace.cpu_submit_ms += started.elapsed().as_secs_f64() * 1000.0;
            }
        });
    }

    pub(super) fn phase(name: &'static str, started: std::time::Instant) {
        ACTIVE.with(|trace| {
            if let Some(trace) = trace.borrow_mut().as_mut() {
                *trace.cpu_phases.entry(name).or_default() +=
                    started.elapsed().as_secs_f64() * 1000.0;
            }
        });
    }

    pub(super) fn allocation(label: Option<&str>, bytes: u64, started: std::time::Instant) {
        ACTIVE.with(|trace| {
            if let Some(trace) = trace.borrow_mut().as_mut() {
                let entry = trace
                    .allocations
                    .entry(label.unwrap_or("unlabelled").into())
                    .or_default();
                entry.count += 1;
                entry.bytes = entry.bytes.saturating_add(bytes);
                entry.millis += started.elapsed().as_secs_f64() * 1000.0;
            }
        });
    }

    fn memory_activity(_ctx: &GpuContext) -> Option<(u64, u64)> {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        {
            // SAFETY: the HAL callback only reads the device's atomic counters.
            #[allow(unsafe_code)]
            unsafe {
                _ctx.device
                    .as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
                        device.map(|device| device.memory_object_activity())
                    })
            }
        }
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        None
    }

    pub(super) fn finish(ctx: &GpuContext) {
        let Some(trace) = ACTIVE.with(|active| active.borrow_mut().take()) else {
            return;
        };
        if trace.labels.is_empty() || ctx.device_lost() {
            return;
        }
        let total_ms = trace.started.elapsed().as_secs_f64() * 1000.0;
        note!(
            "GPU trace frame {} CPU render {:.2} ms, submit {:.2} ms",
            trace.frame,
            total_ms,
            trace.cpu_submit_ms
        );
        for (name, ms) in &trace.cpu_phases {
            note!(
                "GPU trace frame {} CPU phase {name} {:.2} ms",
                trace.frame,
                ms
            );
        }
        if let Some(((allocs, frees), (end_allocs, end_frees))) =
            trace.memory_activity.zip(memory_activity(ctx))
        {
            note!(
                "GPU trace frame {} Vulkan memory allocations {} frees {}",
                trace.frame,
                end_allocs.saturating_sub(allocs),
                end_frees.saturating_sub(frees),
            );
        }
        let count = trace.labels.len() as u32 * 2;
        let size = u64::from(count) * 8;
        let buffer = |label, usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolve = buffer(
            "compositing timestamp resolve",
            wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        );
        let read = buffer(
            "compositing timestamp read",
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&trace.queries, 0..count, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, size);
        ctx.submit_viewer_release(encoder.finish());
        let ready = Arc::new(AtomicU8::new(0));
        let signal = Arc::clone(&ready);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, move |status| {
                signal.store(if status.is_ok() { 1 } else { 2 }, Ordering::Release);
            });
        let to_ms = f64::from(ctx.queue.get_timestamp_period()) / 1e6;
        PENDING.with(|frames| {
            frames.borrow_mut().push(Pending {
                trace,
                read,
                ready,
                to_ms,
            })
        });
    }

    pub(crate) fn drain() {
        if limit() == 0 {
            return;
        }
        let pending = PENDING.with(|frames| std::mem::take(&mut *frames.borrow_mut()));
        for frame in pending {
            match frame.ready.load(Ordering::Acquire) {
                0 => PENDING.with(|frames| frames.borrow_mut().push(frame)),
                1 => write_sample(frame),
                _ => {}
            }
        }
    }

    fn write_sample(
        Pending {
            trace, read, to_ms, ..
        }: Pending,
    ) {
        let bytes = read.slice(..).get_mapped_range();
        let ticks: &[u64] = bytemuck::cast_slice(&bytes);
        let mut totals: BTreeMap<&str, (f64, u32)> = BTreeMap::new();
        let mut spans = Vec::new();
        for (name, pair) in trace.labels.into_iter().zip(ticks.chunks_exact(2)) {
            if pair[0] == 0 || pair[1] < pair[0] {
                continue;
            }
            let entry = totals.entry(name).or_default();
            entry.0 += (pair[1] - pair[0]) as f64 * to_ms;
            entry.1 += 1;
            spans.push((pair[0], pair[1]));
        }
        spans.sort_unstable();
        if let Some((first, _)) = spans.first().copied() {
            let mut end = first;
            let mut covered = 0;
            for (start, stop) in spans {
                covered += stop.saturating_sub(start.max(end));
                end = end.max(stop);
            }
            note!(
                "GPU trace frame {} timestamp envelope {:.2} ms, covered {:.2} ms",
                trace.frame,
                (end - first) as f64 * to_ms,
                covered as f64 * to_ms,
            );
        }
        note!(
            "GPU trace frame {} CPU queue waits {} {:.2} ms",
            trace.frame,
            trace.waits,
            trace.cpu_wait_ms
        );
        for (label, a) in trace.allocations {
            note!(
                "GPU trace frame {} allocation {label} {} {} {:.3} ms",
                trace.frame,
                a.count,
                a.bytes,
                a.millis
            );
        }
        for (name, (ms, count)) in totals {
            note!(
                "GPU trace frame {} {name} {count} {:.3} ms",
                trace.frame,
                ms
            );
        }
    }
}

impl GpuContext {
    pub(crate) fn make_texture(&self, desc: &wgpu::TextureDescriptor<'_>) -> wgpu::Texture {
        #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
        let started = native::waiting();
        let texture = self.device.create_texture(desc);
        #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
        if let Some(started) = started {
            let size = crate::texture_bytes(desc.format, desc.size.width, desc.size.height)
                .saturating_mul(u64::from(desc.size.depth_or_array_layers))
                .saturating_mul(u64::from(desc.sample_count));
            native::allocation(desc.label, size, started);
        }
        texture
    }

    pub fn trace_session(&self) -> Session {
        #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
        if native::begin(self) {
            return Session {
                ctx: Some(Box::new(self.clone_handle())),
            };
        }
        Session { ctx: None }
    }

    pub fn trace_cpu_phase(_name: &'static str) -> CpuPhase {
        #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
        if let Some(started) = native::waiting() {
            return CpuPhase {
                started: Some((_name, started)),
            };
        }
        CpuPhase { started: None }
    }

    pub fn trace_frame(&self) -> Frame<'_> {
        #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
        if native::begin(self) {
            return Frame { ctx: Some(self) };
        }
        Frame { ctx: None }
    }

    pub fn trace_span(&self, _name: &'static str) -> Span<'_> {
        #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
        if let Some(index) = native::span(self, _name) {
            return Span {
                end: Some((self, index)),
            };
        }
        Span { end: None }
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        if let Some(_ctx) = self.ctx.take() {
            #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
            native::finish(_ctx);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(_ctx) = self.ctx.take() {
            #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
            native::finish(&_ctx);
        }
    }
}

impl Drop for CpuPhase {
    fn drop(&mut self) {
        if let Some((_name, _started)) = self.started.take() {
            #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
            native::phase(_name, _started);
        }
    }
}

impl Drop for Span<'_> {
    fn drop(&mut self) {
        if let Some((_ctx, _index)) = self.end.take() {
            #[cfg(all(feature = "gpu-trace", not(target_arch = "wasm32")))]
            native::mark_end(_ctx, _index);
        }
    }
}
