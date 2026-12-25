use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::sync::{Arc, Mutex};

use crate::{ColourEngine, GpuContext, PendingReadback, SpareReadback};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YuvWeights {
    pub luma: [i32; 3],
    pub blue: [i32; 3],
    pub red: [i32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Shape {
    width: u32,
    height: u32,
    stride: u32,
    across: u32,
    luma: [i32; 4],
    blue: [i32; 4],
    red: [i32; 4],
}

struct Room {
    shape: Shape,
    pixels: wgpu::Buffer,
    planes: wgpu::Buffer,
    bind: wgpu::BindGroup,
    _charge: lumit_budget::Reservation,
}

pub(crate) struct YuvPacker {
    pipeline: wgpu::ComputePipeline,
    room: Mutex<Option<Arc<Room>>>,
}

#[must_use]
pub fn plane_rows(width: u32) -> (usize, usize) {
    let across = width.div_ceil(8) as usize;
    (across * 8, across * 4)
}

impl YuvPacker {
    pub(crate) fn new(ctx: &GpuContext) -> Self {
        let module = ctx.device.own_shader(wgpu::include_wgsl!("yuv_pack.wgsl"));
        let pipeline = ctx
            .device
            .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("yuv-pack"),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
        Self {
            pipeline,
            room: Mutex::default(),
        }
    }

    fn room(&self, ctx: &GpuContext, size: (u32, u32), weights: &YuvWeights) -> Option<Arc<Room>> {
        let (width, height) = size;
        let stride = width
            .checked_mul(4)?
            .checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)?;
        let four = |[a, b, c]: [i32; 3]| [a, b, c, 0];
        let shape = Shape {
            width,
            height,
            stride: stride / 4,
            across: width.div_ceil(8),
            luma: four(weights.luma),
            blue: four(weights.blue),
            red: four(weights.red),
        };
        let mut held = self.room.lock().ok()?;
        if let Some(room) = held.as_ref().filter(|r| r.shape == shape) {
            return Some(room.clone());
        }
        let pixels = u64::from(stride) * u64::from(height);
        let planes = u64::from(shape.across) * 12 * u64::from(height);
        let limits = ctx.device.limits();
        if pixels > u64::from(limits.max_storage_buffer_binding_size)
            || height.div_ceil(16) > limits.max_compute_workgroups_per_dimension
        {
            return None;
        }
        *held = None;
        let charge = ctx
            .ledger()
            .try_reserve(lumit_budget::Tier::Vram, pixels + planes)?;
        let buffer = |label, size, usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | usage,
                mapped_at_creation: false,
            })
        };
        let pixels = buffer("yuv-pack-pixels", pixels, wgpu::BufferUsages::COPY_DST);
        let planes = buffer("yuv-pack-planes", planes, wgpu::BufferUsages::COPY_SRC);
        let uniform = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("yuv-pack-shape"),
            size: std::mem::size_of::<Shape>() as u64,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: true,
        });
        uniform
            .slice(..)
            .get_mapped_range_mut()
            .copy_from_slice(bytemuck::bytes_of(&shape));
        uniform.unmap();
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuv-pack"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[(0, &uniform), (1, &pixels), (2, &planes)].map(|(binding, buffer)| {
                wgpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                }
            }),
        });
        let room = Arc::new(Room {
            shape,
            pixels,
            planes,
            bind,
            _charge: charge,
        });
        *held = Some(room.clone());
        Some(room)
    }
}

impl ColourEngine {
    pub fn start_yuv_readback(
        &self,
        ctx: &GpuContext,
        texture: &wgpu::Texture,
        weights: &YuvWeights,
        spare: Option<SpareReadback>,
    ) -> Result<PendingReadback, Option<SpareReadback>> {
        let (width, height) = (texture.width(), texture.height());
        let fits = texture.format().remove_srgb_suffix() == wgpu::TextureFormat::Rgba8Unorm
            && width % 2 == 0
            && height % 2 == 0
            && height >= 16;
        let packer = self.yuv_packer.get_or_init(|| YuvPacker::new(ctx));
        let Some(room) = fits
            .then(|| packer.room(ctx, (width, height), weights))
            .flatten()
        else {
            return Err(spare);
        };
        let size = room.planes.size();
        let (buffer, charge) = readback_buffer(ctx, size, spare);
        ctx.flush();
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &room.pixels,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(room.shape.stride * 4),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("yuv-pack"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&packer.pipeline);
            pass.set_bind_group(0, &room.bind, &[]);
            pass.dispatch_workgroups(room.shape.across.div_ceil(8), height.div_ceil(16), 1);
        }
        encoder.copy_buffer_to_buffer(&room.planes, 0, &buffer, 0, size);
        let submitted = ctx.submit([encoder.finish()]);
        let (tx, done) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| _ = tx.send(r));
        let row = room.shape.across * 12;
        Ok(PendingReadback {
            buffer,
            width: row / 4,
            height,
            padded: row,
            done,
            taken: false,
            submitted,
            charge,
        })
    }
}

pub(super) fn readback_buffer(
    ctx: &GpuContext,
    bytes: u64,
    spare: Option<SpareReadback>,
) -> (wgpu::Buffer, Option<lumit_budget::Reservation>) {
    match spare {
        Some(s) if s.buffer.size() == bytes => (s.buffer, Some(s.charge)),
        _ => (
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback-async"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            None,
        ),
    }
}
