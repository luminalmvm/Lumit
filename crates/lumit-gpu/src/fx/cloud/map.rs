use super::cache::storage;
use super::{entry, loaded};
use crate::fx::FxEngine;
use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;
use std::sync::atomic::Ordering;

pub const MAP_SIDE: u32 = 1024;
const MAP_BYTES: u64 = MAP_SIDE as u64 * MAP_SIDE as u64 * 2;
const KEPT: usize = 8;

#[derive(Clone)]
pub struct CloudMap {
    pub(super) name: u128,
    pub(super) buffer: wgpu::Buffer,
}

pub(super) struct Kept {
    key: u128,
    map: CloudMap,
    _held: Option<lumit_budget::Reservation>,
}

pub(super) struct Pack {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    pub(super) none: wgpu::Buffer,
}

impl Pack {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let comp = wgpu::ShaderStages::COMPUTE;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cloud-map"),
            entries: &[
                entry(0, comp, loaded(wgpu::TextureViewDimension::D2)),
                entry(1, comp, storage(false)),
            ],
        });
        let module = device.own_shader(wgpu::include_wgsl!("../../cloud_map.wgsl"));
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cloud-map"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloud-map"),
            layout: Some(&pl),
            module: &module,
            entry_point: Some("gas_map_pack"),
            compilation_options: Default::default(),
            cache: None,
        });
        let none = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cloud-no-map"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Self {
            layout,
            pipeline,
            none,
        }
    }
}

fn map_buffer(ctx: &GpuContext, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::STORAGE | usage,
        mapped_at_creation: false,
    })
}

impl FxEngine {
    pub fn kept_cloud_map(&self, key: u128) -> Option<CloudMap> {
        let kept = self.cloud.maps.lock().ok()?;
        kept.iter().find(|k| k.key == key).map(|k| k.map.clone())
    }

    pub fn cloud_map(
        &self,
        ctx: &GpuContext,
        key: Option<u128>,
        picture: &wgpu::Texture,
    ) -> CloudMap {
        let fx = self
            .cloud
            .fx
            .get_or_init(|| super::CloudFx::new(&ctx.device));
        let held = ctx
            .ledger()
            .reserve(lumit_budget::Tier::Vram, MAP_BYTES)
            .ok();
        if held.is_none() {
            ctx.charge_vram(MAP_BYTES);
        }
        let buffer = map_buffer(ctx, "cloud-map", MAP_BYTES, wgpu::BufferUsages::COPY_SRC);
        let view = picture.create_view(&Default::default());
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloud-map"),
            layout: &fx.map.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        {
            let mut encoder = ctx.encoder("cloud-map");
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cloud-map"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&fx.map.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(MAP_SIDE / 16, MAP_SIDE / 8, 1);
        }
        let name = key.unwrap_or_else(|| {
            u128::MAX - u128::from(self.cloud.nonce.fetch_add(1, Ordering::Relaxed))
        });
        let map = CloudMap { name, buffer };
        if let (Some(key), Ok(mut kept)) = (key, self.cloud.maps.lock()) {
            if kept.len() >= KEPT {
                kept.remove(0);
            }
            kept.push(Kept {
                key,
                map: map.clone(),
                _held: held,
            });
        }
        map
    }

    pub(super) fn cloud_map_join(
        &self,
        ctx: &GpuContext,
        maps: &[Option<&CloudMap>],
    ) -> Option<wgpu::Buffer> {
        if let [Some(one)] = maps {
            return Some(one.buffer.clone());
        }
        if maps.iter().all(Option::is_none) {
            return None;
        }
        let size = MAP_BYTES * maps.len() as u64;
        ctx.charge_vram(size);
        let joined = map_buffer(ctx, "cloud-map-joined", size, wgpu::BufferUsages::COPY_DST);
        let mut encoder = ctx.encoder("cloud-map-joined");
        for (k, map) in maps.iter().enumerate() {
            if let Some(map) = map {
                encoder.copy_buffer_to_buffer(
                    &map.buffer,
                    0,
                    &joined,
                    MAP_BYTES * k as u64,
                    MAP_BYTES,
                );
            }
        }
        drop(encoder);
        Some(joined)
    }
}
