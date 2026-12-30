use super::{EffectTiming, FrameProfile, LayerTiming};
use lumit_gpu::GpuContext;
use std::cell::{Cell, OnceCell};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use uuid::Uuid;
use web_time::Instant;

#[derive(Default)]
pub(super) struct Clock {
    set: OnceCell<(wgpu::QuerySet, u32)>,
    next: Cell<u32>,
    result: OnceCell<wgpu::Buffer>,
}

pub(crate) fn supported(gpu: &GpuContext) -> bool {
    gpu.device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
}

impl Clock {
    pub(super) fn prepare(&self, gpu: &GpuContext, draws: &[crate::draw::CompLayerDraw]) {
        if !supported(gpu) || draws.is_empty() {
            return;
        }
        let count = draws.iter().map(|l| 4 + 2 * l.fx_ids.len()).sum::<usize>();
        self.set.get_or_init(|| {
            let count = count.min(wgpu::QUERY_SET_MAX_QUERIES as usize) as u32;
            (
                gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("Viewer timings"),
                    ty: wgpu::QueryType::Timestamp,
                    count,
                }),
                count,
            )
        });
    }

    fn stamp(&self, gpu: &GpuContext) -> Option<u32> {
        let (set, capacity) = self.set.get()?;
        let index = self.next.get();
        if index >= *capacity || self.result.get().is_some() {
            return None;
        }
        gpu.encoder("Viewer timing").write_timestamp(set, index);
        self.next.set(index + 1);
        Some(index)
    }

    pub(super) fn resolve(&self, gpu: &GpuContext) {
        let count = self.next.get();
        let Some((set, _)) = self.set.get() else {
            return;
        };
        if count == 0 || self.result.get().is_some() {
            return;
        }
        let size = u64::from(count) * 8;
        let buffer = |usage| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Viewer timing results"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let staging = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let result = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let mut encoder = gpu.encoder("Viewer timing results");
        encoder.resolve_query_set(set, 0..count, &staging, 0);
        encoder.copy_buffer_to_buffer(&staging, 0, &result, 0, size);
        let _ = self.result.set(result);
    }

    pub(super) fn submit(self, gpu: &GpuContext, report: FrameProfile, rows: Vec<Row>) -> Pending {
        let read = self.result.into_inner().map(|buffer| {
            let (send, done) = mpsc::sync_channel(1);
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |r| _ = send.try_send(r.is_ok()));
            (buffer, done)
        });
        Pending {
            report,
            rows,
            read,
            period: gpu.queue.get_timestamp_period(),
        }
    }
}

pub(crate) struct Start {
    at: Instant,
    index: Option<u32>,
}

#[derive(Default)]
struct Span {
    cpu_ms: f32,
    ticks: Option<(u32, u32)>,
}

impl Start {
    fn new(clock: &Clock, gpu: &GpuContext) -> Self {
        Self {
            at: Instant::now(),
            index: clock.stamp(gpu),
        }
    }
    fn end(&self, clock: &Clock, gpu: &GpuContext) -> Span {
        let ticks = self.index.zip(clock.stamp(gpu));
        if clock.set.get().is_none() {
            gpu.flush();
            gpu.device.poll(wgpu::Maintain::Wait);
        }
        Span {
            cpu_ms: self.at.elapsed().as_secs_f32() * 1000.0,
            ticks,
        }
    }
}

impl Span {
    fn ms(&self, data: &[u8], period: f32) -> f32 {
        let tick = |index: u32| {
            let offset = index as usize * 8;
            let at = u64::from_le_bytes(data.get(offset..offset + 8)?.try_into().ok()?);
            (at != 0 && at != u64::MAX).then_some(at)
        };
        let elapsed = self.ticks.and_then(|(a, b)| tick(b)?.checked_sub(tick(a)?));
        self.cpu_ms
            .max(elapsed.unwrap_or(0) as f32 * period * 1.0e-6)
    }
}

pub struct LayerClock<'a> {
    clock: &'a Clock,
    start: Start,
    first: Span,
    effects: Vec<Span>,
}

impl<'a> LayerClock<'a> {
    pub(super) fn new(clock: &'a Clock, gpu: &GpuContext) -> Self {
        Self {
            clock,
            start: Start::new(clock, gpu),
            first: Span::default(),
            effects: Vec::new(),
        }
    }

    pub(crate) fn held(&mut self) {
        self.effects.push(Span::default());
    }
    pub(crate) fn begin_effect(&self, gpu: &GpuContext) -> Start {
        Start::new(self.clock, gpu)
    }
    pub(crate) fn end_effect(&mut self, gpu: &GpuContext, start: Start) {
        self.effects.push(start.end(self.clock, gpu));
    }
    pub(crate) fn pause(mut self, gpu: &GpuContext) -> Self {
        self.first = self.start.end(self.clock, gpu);
        self
    }
    pub(crate) fn resume(mut self, gpu: &GpuContext) -> Self {
        self.start = Start::new(self.clock, gpu);
        self
    }

    pub(super) fn close(mut self, gpu: &GpuContext, layer: &crate::draw::CompLayerDraw) -> Row {
        if self.effects.is_empty() {
            self.effects.resize_with(layer.fx_ids.len(), Span::default);
        }
        Row {
            id: layer.layer,
            first: self.first,
            last: self.start.end(self.clock, gpu),
            effects: layer.fx_ids.iter().copied().zip(self.effects).collect(),
        }
    }
}

pub(super) struct Row {
    id: Uuid,
    first: Span,
    last: Span,
    effects: Vec<(Uuid, Span)>,
}

pub(crate) struct Pending {
    report: FrameProfile,
    rows: Vec<Row>,
    read: Option<(wgpu::Buffer, Receiver<bool>)>,
    period: f32,
}

impl Pending {
    pub(crate) fn poll(&mut self, gpu: &GpuContext) -> Option<bool> {
        if let Some((_, done)) = &self.read {
            gpu.device.poll(wgpu::Maintain::Poll);
            match done.try_recv() {
                Ok(true) => {}
                Err(TryRecvError::Empty) => return None,
                _ => return Some(false),
            }
        }
        Some(true)
    }

    pub(crate) fn finish(mut self) -> FrameProfile {
        let view = self
            .read
            .as_ref()
            .map(|(buf, _)| buf.slice(..).get_mapped_range());
        let data = view.as_deref().unwrap_or_default();
        let time = |s: &Span| s.ms(data, self.period);
        let mut total = 0.0;
        for row in self.rows {
            let effects: Vec<_> = row
                .effects
                .into_iter()
                .map(|(effect, span)| EffectTiming {
                    effect,
                    ms: time(&span),
                })
                .collect();
            let ms = (time(&row.first) + time(&row.last)).max(effects.iter().map(|e| e.ms).sum());
            total += ms;
            self.report.layers.push(LayerTiming {
                layer: row.id,
                ms,
                effects,
            });
        }
        drop(view);
        if let Some((buf, _)) = self.read {
            buf.unmap();
        }
        let stage = &mut self.report.stage_ms[super::RenderStage::Compositing.code() as usize];
        self.report.total_ms += (total - *stage).max(0.0);
        *stage = stage.max(total);
        self.report
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_stamp_leaves_the_time_measured_on_the_processor() {
        let ms = |stamps: [u64; 2]| {
            let span = Span {
                cpu_ms: 3.0,
                ticks: Some((0, 1)),
            };
            span.ms(&stamps.map(u64::to_le_bytes).concat(), 1.0)
        };
        let now = 522_000_000_000_000;
        assert_eq!(ms([now, now + 8_000_000]), 8.0);
        for missing in [0, u64::MAX] {
            assert_eq!(ms([missing, now]), 3.0);
            assert_eq!(ms([now, missing]), 3.0);
        }
    }

    #[test]
    fn stamps_with_nothing_drawn_between_them_are_all_written() {
        const STAMPS: u32 = 64;
        let Some(gpu) = lumit_gpu::test_support::lease() else {
            lumit_gpu::no_adapter();
            return;
        };
        if !supported(&gpu) {
            return;
        }
        for _ in 0..20 {
            let clock = Clock::default();
            clock.set.get_or_init(|| {
                let set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: None,
                    ty: wgpu::QueryType::Timestamp,
                    count: STAMPS,
                });
                (set, STAMPS)
            });
            gpu.in_one_go(|| {
                for _ in 0..STAMPS {
                    clock.stamp(&gpu).unwrap();
                }
                clock.resolve(&gpu);
            });
            let result = clock.result.get().unwrap();
            result
                .slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            gpu.device.poll(wgpu::Maintain::Wait);
            let view = result.slice(..).get_mapped_range();
            let stamps: Vec<u64> = (view.chunks_exact(8))
                .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
                .collect();
            assert!(stamps[0] != 0 && stamps.is_sorted(), "{stamps:?}");
        }
    }
}
