use crate::own_shader::OwnShaders;
use crate::pipeline_cache::DevicePipelines as _;
use std::num::NonZeroU32;

use wgpu::util::DeviceExt;

pub struct SampleSums<'a> {
    pub size: [u32; 2],
    pub samples: NonZeroU32,
    pub radiance_and_squared_length: &'a wgpu::Buffer,
    pub unfiltered_radiance: Option<&'a wgpu::Buffer>,
    pub albedo_and_transmission: &'a wgpu::Buffer,
    pub normal_and_depth: &'a wgpu::Buffer,
}

#[derive(Clone, Copy)]
pub enum Quality<'a> {
    Fast,
    High,
    Detail { filtered_residual: &'a wgpu::Buffer },
}

#[derive(Debug, thiserror::Error)]
pub enum DenoiseError {
    #[error("invalid sample dimensions")]
    Dimensions,
    #[error("invalid denoise storage buffer")]
    Storage,
}

pub struct Denoiser {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl Denoiser {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("Sample denoise"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../sample_denoise.wgsl").into()),
        });
        let pipeline = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Sample denoise"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        Self { pipeline, layout }
    }

    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sums: SampleSums<'_>,
        quality: Quality<'_>,
        scratch: &wgpu::Buffer,
        mean_and_variance: &wgpu::Buffer,
    ) -> Result<(), DenoiseError> {
        let [w, h] = sums.size;
        let limit = device.limits();
        let pixels = w.checked_mul(h).ok_or(DenoiseError::Dimensions)?;
        let bytes = u64::from(pixels) * 16;
        if pixels == 0
            || bytes > u64::from(limit.max_storage_buffer_binding_size)
            || w.max(h).div_ceil(8) > limit.max_compute_workgroups_per_dimension
        {
            return Err(DenoiseError::Dimensions);
        }
        let (strides, filtered): (&[u32], _) = match quality {
            Quality::Fast => (&[1, 2], None),
            Quality::High => (&[1, 2, 4, 8], None),
            Quality::Detail { filtered_residual } => (&[1, 2], Some(filtered_residual)),
        };
        let inputs = [
            sums.radiance_and_squared_length,
            sums.albedo_and_transmission,
            sums.normal_and_depth,
            sums.unfiltered_radiance
                .unwrap_or(sums.radiance_and_squared_length),
            filtered.unwrap_or(sums.radiance_and_squared_length),
        ];
        if scratch == mean_and_variance
            || inputs.contains(&scratch)
            || inputs.contains(&mean_and_variance)
            || inputs
                .into_iter()
                .chain([scratch, mean_and_variance])
                .any(|b| b.size() < bytes || !b.usage().contains(wgpu::BufferUsages::STORAGE))
        {
            return Err(DenoiseError::Storage);
        }
        let mut source = inputs[0];
        for (i, &stride) in strides.iter().enumerate() {
            let dest = if i % 2 == 0 {
                scratch
            } else {
                mean_and_variance
            };
            let last = i + 1 == strides.len();
            let settings = [
                w,
                h,
                sums.samples.get(),
                stride,
                u32::from(last && sums.unfiltered_radiance.is_some()),
                u32::from(last && filtered.is_some()),
                0,
                0,
            ];
            let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Sample denoise settings"),
                contents: bytemuck::cast_slice(&settings),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let storage = |binding, buffer| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(bytes),
                }),
            };
            let entries = [
                storage(0, source),
                storage(1, inputs[1]),
                storage(2, inputs[2]),
                storage(3, dest),
                storage(4, inputs[3]),
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: params.as_entire_binding(),
                },
                storage(6, inputs[0]),
                storage(7, inputs[4]),
            ];
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Sample denoise"),
                layout: &self.layout,
                entries: &entries,
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
            source = dest;
        }
        Ok(())
    }
}
