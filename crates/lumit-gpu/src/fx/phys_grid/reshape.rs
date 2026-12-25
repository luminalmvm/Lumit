use wgpu::util::DeviceExt;

use super::{AirPipelines, AirStep, AirWork, GridSize, LANES, MOST_GROUPS};
use crate::GpuContext;

impl AirPipelines {
    fn regrid(
        &self,
        ctx: &GpuContext,
        from: [&wgpu::Buffer; 2],
        to: [&wgpu::Buffer; 2],
        sizes: [&GridSize; 2],
        by: [i32; 3],
    ) {
        let [was, now] = sizes.map(|s| s.cells);
        let step = AirStep {
            cells: [now[0], now[1], now[2], 0],
            up: [by[0], by[1], by[2], 0].map(|b| f32::from_bits(b as u32)),
            seeds: [was[0], was[1], was[2], 0],
            ..bytemuck::Zeroable::zeroed()
        };
        let (step_group, _step_out) = self.step_group(ctx, bytemuck::bytes_of(&step));
        let entries = [(0, from[0]), (4, from[1]), (3, to[0]), (5, to[1])].map(|(binding, b)| {
            wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            }
        });
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-grid-regrid"),
            layout: &self.regrid.0,
            entries: &entries,
        });
        let mut enc = ctx.encoder("fx-phys-grid-regrid");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-phys-grid-regrid"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.regrid.1);
        pass.set_bind_group(0, &group, &[]);
        pass.set_bind_group(1, &step_group, &[0]);
        pass.dispatch_workgroups(now[0].div_ceil(8), now[1].div_ceil(8), now[2].div_ceil(4));
    }

    pub fn shift(&self, ctx: &GpuContext, work: &mut AirWork, by: [i32; 3]) {
        if by == [0; 3] {
            return;
        }
        let size = work.size;
        let now = [work.air_now(), &work.pressure];
        self.regrid(
            ctx,
            now,
            [&work.air[1], &work.divergence],
            [&size, &size],
            by,
        );
        let mut enc = ctx.encoder("fx-phys-grid-shift");
        enc.copy_buffer_to_buffer(&work.air[1], 0, now[0], 0, work.pressure.size() * 4);
        enc.copy_buffer_to_buffer(&work.divergence, 0, now[1], 0, work.pressure.size());
        drop(enc);
        for (o, b) in work.origin.iter_mut().zip(by) {
            *o += b as f32 * size.h;
        }
    }

    #[must_use]
    pub fn grown(
        &self,
        ctx: &GpuContext,
        work: &AirWork,
        size: GridSize,
        by: [i32; 3],
    ) -> Option<AirWork> {
        let origin = [0, 1, 2].map(|i| by[i] as f32 * size.h + work.origin[i]);
        let next = self.work(ctx, size, origin)?;
        self.regrid(
            ctx,
            [work.air_now(), &work.pressure],
            [&next.air[0], &next.pressure],
            [&work.size, &size],
            by,
        );
        Some(next)
    }

    #[must_use]
    pub fn bounds(
        &self,
        ctx: &GpuContext,
        particles: &wgpu::Buffer,
        cap: u32,
    ) -> Option<[[f32; 3]; 2]> {
        use wgpu::BufferUsages as U;
        let lanes = cap.div_ceil(LANES);
        if lanes == 0 {
            return None;
        }
        let start = [i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN];
        let keys = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-grid-bounds"),
                contents: bytemuck::cast_slice(&start),
                usage: U::STORAGE | U::COPY_SRC,
            });
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-grid-bounds-read"),
            size: std::mem::size_of_val(&start) as u64,
            usage: U::COPY_DST | U::MAP_READ,
            mapped_at_creation: false,
        });
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-phys-grid-bounds"),
            layout: &self.bounds.0,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: particles.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: keys.as_entire_binding(),
                },
            ],
        });
        let mut enc = ctx.encoder("fx-phys-grid-bounds");
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-phys-grid-bounds"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.bounds.1);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(lanes.min(MOST_GROUPS), lanes.div_ceil(MOST_GROUPS), 1);
        }
        enc.copy_buffer_to_buffer(&keys, 0, &staging, 0, staging.size());
        drop(enc);
        ctx.flush();
        let read: Vec<i32> = crate::device::read_buffer(ctx, ("phys-grid-bounds", cap), &staging)?;
        let read: [i32; 6] = read.get(..6)?.try_into().ok()?;
        if read[0] == i32::MAX {
            return None;
        }
        let f = read.map(|k| f32::from_bits((if k < 0 { k ^ i32::MAX } else { k }) as u32));
        Some([[f[0], f[1], f[2]], [f[3], f[4], f[5]]])
    }
}
