use crate::{ColourEngine, GpuContext, OwnShaders, PendingReadback};
use lumit_cache::pack;
use std::sync::Mutex;

const SIZES_HELD: usize = 2;

struct Room {
    size: (u32, u32),
    stride: u32,
    shape: wgpu::Buffer,
    pixels: wgpu::Buffer,
    packed: wgpu::Buffer,
    _charge: lumit_budget::Reservation,
}

pub(crate) struct FramePacker {
    layout: wgpu::BindGroupLayout,
    pack: wgpu::ComputePipeline,
    unpack: wgpu::ComputePipeline,
    rooms: Mutex<Vec<std::sync::Arc<Room>>>,
}

fn groups(width: u32, height: u32) -> u32 {
    (width.div_ceil(8) * height.div_ceil(8)).div_ceil(64)
}

impl FramePacker {
    pub(crate) fn new(ctx: &GpuContext) -> Self {
        let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("frame-pack"),
                entries: &[
                    buffer(0, wgpu::BufferBindingType::Uniform),
                    buffer(1, storage(true)),
                    buffer(2, storage(false)),
                ],
            });
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("frame-pack"),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let pipeline = |label, source| {
            let module = ctx.device.own_shader(source);
            ctx.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: Some("main"),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        zero_initialize_workgroup_memory: false,
                        ..Default::default()
                    },
                    cache: ctx.pipeline_cache(),
                })
        };
        Self {
            pack: pipeline("frame-pack", wgpu::include_wgsl!("frame_pack.wgsl")),
            unpack: pipeline("frame-unpack", wgpu::include_wgsl!("frame_unpack.wgsl")),
            layout,
            rooms: Mutex::default(),
        }
    }

    fn room(&self, ctx: &GpuContext, width: u32, height: u32) -> Option<std::sync::Arc<Room>> {
        let mut rooms = self.rooms.lock().ok()?;
        if let Some(at) = rooms.iter().position(|r| r.size == (width, height)) {
            let room = rooms.remove(at);
            rooms.push(room.clone());
            return Some(room);
        }
        let row = width
            .checked_mul(4)?
            .checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)?;
        let pixels = u64::from(row) * u64::from(height);
        let packed = u64::try_from(pack::most_bytes(width, height)?).ok()?;
        let most = u64::from(ctx.device.limits().max_storage_buffer_binding_size);
        if pixels > most
            || packed > most
            || groups(width, height) > ctx.device.limits().max_compute_workgroups_per_dimension
        {
            return None;
        }
        while rooms.len() >= SIZES_HELD {
            rooms.remove(0);
        }
        let charge = ctx
            .ledger()
            .try_reserve(lumit_budget::Tier::Vram, pixels + packed)?;
        let buffer = |label, size| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let shape = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-pack-shape"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: true,
        });
        shape
            .slice(..)
            .get_mapped_range_mut()
            .copy_from_slice(bytemuck::bytes_of(&[width, height, row / 4, 0]));
        shape.unmap();
        let room = std::sync::Arc::new(Room {
            size: (width, height),
            stride: row,
            shape,
            pixels: buffer("frame-pack-pixels", pixels),
            packed: buffer("frame-pack-packed", packed),
            _charge: charge,
        });
        rooms.push(room.clone());
        Some(room)
    }

    fn run(&self, ctx: &GpuContext, encoder: &mut wgpu::CommandEncoder, room: &Room, pack: bool) {
        let (pipeline, from, to) = if pack {
            (&self.pack, &room.pixels, &room.packed)
        } else {
            (&self.unpack, &room.packed, &room.pixels)
        };
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame-pack"),
            layout: &self.layout,
            entries: &[(0, &room.shape), (1, from), (2, to)].map(|(binding, buffer)| {
                wgpu::BindGroupEntry {
                    binding,
                    resource: buffer.as_entire_binding(),
                }
            }),
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("frame-pack"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(groups(room.size.0, room.size.1), 1, 1);
    }
}

impl Room {
    fn rows(&self) -> wgpu::TexelCopyBufferInfo<'_> {
        wgpu::TexelCopyBufferInfo {
            buffer: &self.pixels,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.stride),
                rows_per_image: Some(self.size.1),
            },
        }
    }
}

fn eight_bit(texture: &wgpu::Texture) -> bool {
    texture.format().block_copy_size(None) == Some(4)
        && texture.depth_or_array_layers() == 1
        && texture.sample_count() == 1
}

impl ColourEngine {
    pub fn drop_pack_room(&self) {
        if let Some(mut rooms) = self.packer.get().and_then(|p| p.rooms.lock().ok()) {
            rooms.clear();
        }
    }

    pub fn start_packed_readback8(
        &self,
        ctx: &GpuContext,
        texture: &wgpu::Texture,
    ) -> PendingReadback {
        let packer = self.packer.get_or_init(|| FramePacker::new(ctx));
        let (width, height) = (texture.width(), texture.height());
        let Some(room) = eight_bit(texture)
            .then(|| packer.room(ctx, width, height))
            .flatten()
        else {
            return self.start_readback8(ctx, texture);
        };
        let size = room.packed.size();
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback-packed"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        ctx.flush();
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(texture.as_image_copy(), room.rows(), texture.size());
        encoder.clear_buffer(&room.packed, 0, Some(16));
        packer.run(ctx, &mut encoder, &room, true);
        encoder.copy_buffer_to_buffer(&room.packed, 0, &buffer, 0, size);
        let submitted = ctx.submit([encoder.finish()]);
        let (tx, done) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| _ = tx.send(r));
        PendingReadback {
            buffer,
            width,
            height,
            padded: 0,
            done,
            taken: false,
            submitted,
            charge: None,
        }
    }

    pub(crate) fn write_packed8(
        &self,
        ctx: &GpuContext,
        texture: &wgpu::Texture,
        packed: &[u8],
    ) -> bool {
        let (width, height) = (texture.width(), texture.height());
        if !eight_bit(texture) || !pack::is_whole(packed, width, height) || ctx.device_lost() {
            return false;
        }
        let packer = self.packer.get_or_init(|| FramePacker::new(ctx));
        let need = packed.len() as u64;
        let Some(room) = packer.room(ctx, width, height) else {
            return false;
        };
        let Some((staging, at)) = ctx.staging_room(need) else {
            return false;
        };
        staging
            .slice(at..at + need)
            .get_mapped_range_mut()
            .copy_from_slice(packed);
        let mut encoder = ctx.encoder("unpack");
        encoder.copy_buffer_to_buffer(&staging, at, &room.packed, 0, need);
        packer.run(ctx, &mut encoder, &room, false);
        encoder.copy_buffer_to_texture(room.rows(), texture.as_image_copy(), texture.size());
        true
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::ColourEngine;
    use lumit_cache::pack;

    fn picture(width: u32, height: u32) -> Vec<u8> {
        (0..height)
            .flat_map(|y| {
                (0..width).flat_map(move |x| {
                    let grain = (x * 7 + y * 13) % 5;
                    [x + grain, y * 2, (x * y) >> 4, 255 - (x & y)].map(|v| v as u8)
                })
            })
            .collect()
    }

    #[test]
    fn the_card_and_the_processor_pack_the_same_picture() {
        let Some(gpu) = crate::test_support::lease() else {
            return;
        };
        let (ctx, colour): (&crate::GpuContext, _) = (&gpu, gpu.colour());
        for (width, height, bgra) in [(1, 1, false), (9, 17, true), (320, 181, true)] {
            let pixels = picture(width, height);
            let texture = colour
                .upload_display8(ctx, &pixels, width, height, bgra)
                .unwrap();
            let packed = colour
                .start_packed_readback8(ctx, &texture)
                .wait(ctx)
                .unwrap();
            assert_eq!(
                packed.len(),
                pack::pack(&pixels, width, height).unwrap().len()
            );
            assert_eq!(pack::unpack(&packed, width, height).unwrap(), pixels);

            let back = colour
                .upload_display8(ctx, &packed, width, height, bgra)
                .unwrap();
            assert_eq!(colour.readback8(ctx, &back).unwrap(), pixels);
            assert!(colour
                .upload_display8(ctx, &packed[..packed.len() - 4], width, height, bgra)
                .is_none());
        }
        assert_eq!(
            ColourEngine::display8_format(true),
            wgpu::TextureFormat::Bgra8UnormSrgb
        );
    }
}
