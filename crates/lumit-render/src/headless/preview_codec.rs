use lumit_budget::{Reservation, Tier};
use lumit_cache::preview;
use lumit_gpu::{pipeline_cache::DevicePipelines as _, GpuContext, GpuError};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use wgpu::{util::DeviceExt, Buffer, BufferUsages as Usage, ComputePipeline, Texture};

const GRID: u32 = 32768;

struct Allocation {
    buffer: Buffer,
    _charge: Reservation,
}

pub(super) fn buffer_limit(gpu: &GpuContext) -> u64 {
    let limits = gpu.device.limits();
    limits
        .max_buffer_size
        .min(u64::from(limits.max_storage_buffer_binding_size))
}

impl Allocation {
    fn new(gpu: &GpuContext, bytes: u64, usage: Usage, tier: Tier) -> Option<Self> {
        if bytes > buffer_limit(gpu) {
            return None;
        }
        let charge = gpu.ledger().try_reserve(tier, bytes)?;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview-blocks"),
            size: bytes,
            usage: usage | Usage::STORAGE | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        Some(Self {
            buffer,
            _charge: charge,
        })
    }
}

enum Pass<'a> {
    Encode,
    Transfer(&'a Buffer),
    Decode,
}

struct Workspace {
    image: Allocation,
    cursor: Buffer,
    params: Buffer,
    stride: u32,
    blocks: u32,
    size: (u32, u32),
    limit: u64,
    stream: Allocation,
}

impl Workspace {
    fn new(gpu: &GpuContext, size: (u32, u32)) -> Option<Self> {
        let (width, height) = size;
        let pixels = width.checked_mul(height)?;
        let blocks = pixels.div_ceil(preview::TILE);
        let layout = preview::GpuLayout::new(width, height, buffer_limit(gpu))?;
        let stride = layout.stride;
        let limit = layout.stream_bytes;
        let image = Allocation::new(gpu, layout.raster_bytes, Usage::COPY_SRC, Tier::Vram)?;
        let cursor = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview-cursor"),
            size: 4,
            usage: Usage::STORAGE | Usage::COPY_DST | Usage::COPY_SRC,
            mapped_at_creation: false,
        });
        let params = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("preview-layout"),
                contents: bytemuck::cast_slice(&[width, stride, pixels, blocks]),
                usage: Usage::UNIFORM,
            });
        Some(Self {
            image,
            cursor,
            params,
            stride,
            blocks,
            size,
            limit,
            stream: Allocation::new(gpu, limit, Usage::empty(), Tier::Vram)?,
        })
    }

    fn raster(&self) -> wgpu::TexelCopyBufferInfo<'_> {
        wgpu::TexelCopyBufferInfo {
            buffer: &self.image.buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.stride * 4),
                rows_per_image: Some(self.size.1),
            },
        }
    }

    fn dispatch(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pipe: &ComputePipeline,
        pass: Pass<'_>,
    ) {
        let (image, groups) = match pass {
            Pass::Transfer(target) => (target, (self.limit / 4).div_ceil(256) as u32),
            _ => (&self.image.buffer, self.blocks),
        };
        let binding = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let entries = [
            binding(0, self.params.as_entire_binding()),
            binding(1, image.as_entire_binding()),
            binding(2, self.stream.buffer.as_entire_binding()),
            binding(3, self.cursor.as_entire_binding()),
        ];
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("preview-blocks"),
            layout: &pipe.get_bind_group_layout(0),
            entries: if matches!(pass, Pass::Encode) {
                &entries
            } else {
                &entries[..3]
            },
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(groups.min(GRID), groups.div_ceil(GRID), 1);
    }
}

pub(super) struct Codec {
    compress: ComputePipeline,
    decompress: ComputePipeline,
    transfer: ComputePipeline,
    workspace: Option<Workspace>,
    pool: Vec<Allocation>,
}

impl Codec {
    pub(super) fn new(gpu: &GpuContext) -> Option<Self> {
        if !gpu
            .device
            .features()
            .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
        {
            return None;
        }
        let shader = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("preview-codec"),
                source: wgpu::ShaderSource::Wgsl(include_str!("preview_codec.wgsl").into()),
            });
        let pipeline = |entry| {
            gpu.device
                .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
        };
        Some(Self {
            compress: pipeline("compress"),
            decompress: pipeline("decompress"),
            transfer: pipeline("transfer"),
            workspace: None,
            pool: Vec::new(),
        })
    }

    pub(super) fn release(&mut self) {
        self.workspace = None;
        self.pool.clear();
    }

    fn prepare(&mut self, gpu: &GpuContext, size: (u32, u32)) -> Option<()> {
        if self.workspace.as_ref().is_none_or(|w| w.size != size) {
            self.release();
            self.workspace = Some(Workspace::new(gpu, size)?);
        }
        Some(())
    }

    pub(super) fn start(&mut self, gpu: &GpuContext, texture: &Texture) -> Option<Pending> {
        let size = (texture.width(), texture.height());
        self.prepare(gpu, size)?;
        let work = self.workspace.as_ref()?;
        let target = match self.pool.pop() {
            Some(target) => target,
            None => Allocation::new(gpu, work.limit, Usage::MAP_READ, Tier::Ram)?,
        };
        gpu.flush();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&work.cursor, 0, None);
        encoder.copy_texture_to_buffer(texture.as_image_copy(), work.raster(), texture.size());
        work.dispatch(gpu, &mut encoder, &self.compress, Pass::Encode);
        encoder.copy_buffer_to_buffer(&work.cursor, 0, &work.stream.buffer, 0, 4);
        work.dispatch(
            gpu,
            &mut encoder,
            &self.transfer,
            Pass::Transfer(&target.buffer),
        );
        gpu.submit([encoder.finish()]);
        let (tx, done) = mpsc::sync_channel(1);
        target
            .buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| _ = tx.try_send(r));
        Some(Pending {
            size,
            blocks: work.blocks,
            target,
            done,
        })
    }

    pub(super) fn decode(
        &mut self,
        gpu: &GpuContext,
        body: &[u8],
        texture: &Texture,
    ) -> Option<()> {
        let size = (texture.width(), texture.height());
        self.prepare(gpu, size)?;
        let work = self.workspace.as_ref()?;
        gpu.queue.write_buffer(&work.stream.buffer, 0, body);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        work.dispatch(gpu, &mut encoder, &self.decompress, Pass::Decode);
        encoder.copy_buffer_to_texture(work.raster(), texture.as_image_copy(), texture.size());
        gpu.submit([encoder.finish()]);
        Some(())
    }
}

pub(super) struct Pending {
    size: (u32, u32),
    blocks: u32,
    target: Allocation,
    done: Receiver<Result<(), wgpu::BufferAsyncError>>,
}

impl Pending {
    fn poll(&mut self, gpu: &GpuContext) -> Option<Result<Vec<u8>, GpuError>> {
        gpu.device.poll(wgpu::Maintain::Poll);
        match self.done.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(Ok(())) => {}
            _ => return Some(Err(GpuError::Readback("preview mapping failed".into()))),
        }
        let data = self.target.buffer.slice(..).get_mapped_range();
        let result = (|| {
            let count = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
            if count < self.blocks * 2 || count > self.blocks * (preview::TILE + 2) {
                return None;
            }
            let end = (1 + self.blocks + count) as usize * 4;
            let payload = data.get(..end)?;
            let mut out = Vec::new();
            out.try_reserve_exact(end + 1).ok()?;
            out.extend_from_slice(payload);
            out.push(preview::VERSION);
            Some(out)
        })();
        drop(data);
        self.target.buffer.unmap();
        Some(result.ok_or_else(|| GpuError::Readback("invalid preview block length".into())))
    }
}

pub(super) enum Readback {
    Raw(lumit_gpu::PendingReadback),
    Packed(Pending),
}

impl Readback {
    pub(super) fn size(&self) -> (u32, u32) {
        match self {
            Self::Raw(p) => p.size(),
            Self::Packed(p) => p.size,
        }
    }
    pub(super) fn poll(&mut self, gpu: &GpuContext) -> Option<Result<Vec<u8>, GpuError>> {
        match self {
            Self::Raw(p) => p.poll(gpu),
            Self::Packed(p) => p.poll(gpu),
        }
    }
    pub(super) fn recycle(self, renderer: &mut super::HeadlessRenderer) {
        if renderer.gpu.vram_pressure().should_trim() {
            return;
        }
        match self {
            Self::Packed(p) => {
                if let Some(codec) = renderer.preview_codec.as_mut() {
                    if codec.workspace.as_ref().is_some_and(|w| w.size == p.size)
                        && codec.pool.len() < super::MAX_DEMOTIONS_IN_FLIGHT
                    {
                        codec.pool.push(p.target);
                    }
                }
            }
            Self::Raw(p) if renderer.spare_readback.is_none() => {
                renderer.spare_readback = p.into_spare(&renderer.gpu)
            }
            Self::Raw(_) => {}
        }
    }
}

#[cfg(test)]
#[test]
fn preview_blocks_restore_every_byte_on_the_card_and_in_sampling_tools(
) -> Result<(), Box<dyn std::error::Error>> {
    let Ok(mut renderer) = super::HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return Ok(());
    };
    let renderer: &mut super::HeadlessRenderer = &mut renderer;
    if renderer.preview_codec.is_none() {
        assert!(!renderer
            .gpu
            .device
            .features()
            .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS));
        return Ok(());
    }
    renderer.set_frame_texture_budget(32 << 20);
    renderer.set_preview_slots(Some(1));
    let mut random = 7u32;
    for (width, height, mask) in [
        (1, 1, 0),
        (63, 3, 7),
        (64, 1, 0),
        (67, 127, 255),
        (1300, 1300, 31),
        (1920, 1080, 63),
    ] {
        let bytes: Vec<_> = (0..width * height * 4)
            .map(|i| {
                random = random.wrapping_mul(1664525).wrapping_add(1013904223);
                let base = if i % 4 == 3 { 255 } else { 113 };
                base ^ ((random >> 24) as u8 & mask)
            })
            .collect();
        for bgra in [false, true] {
            renderer.clear_frame_textures();
            let gpu = &renderer.gpu;
            let colour = &renderer.parts.as_ref().ok_or("missing renderer")?.colour;
            let codec = renderer.preview_codec.as_mut().ok_or("missing codec")?;
            let src = colour
                .upload_display8(gpu, &bytes, width, height, bgra)
                .ok_or("source texture")?;
            let mut download = codec.start(gpu, &src).ok_or("pack failed")?;
            gpu.device.poll(wgpu::Maintain::Wait);
            let packed = download.poll(gpu).ok_or("pending transfer")??;
            let picture =
                preview::Picture::from_bytes(&packed, width, height).ok_or("invalid picture")?;
            assert!(picture.valid_stream());
            assert_eq!(
                picture
                    .pixel(width as usize * height as usize - 1)
                    .ok_or("missing pixel")?,
                bytes[bytes.len() - 4..]
            );
            assert!(picture.unpack().ok_or("CPU restore")? == bytes);
            let changed: Vec<_> = bytes.iter().map(|b| !b).collect();
            for (index, (payload, expected)) in [
                (&packed, &bytes),
                (&changed, &changed),
                (&changed, &changed),
                (&packed, &bytes),
            ]
            .into_iter()
            .enumerate()
            {
                let key = u128::from(width) << 32 | u128::from(index as u32);
                let frame = renderer
                    .upload_frame_texture(super::Promotion {
                        key,
                        bgra,
                        width,
                        height,
                        bytes: payload,
                        cost_ms: 1,
                        provenance: super::FrameProvenance {
                            comp: uuid::Uuid::nil(),
                            frame: 0,
                            scale_q: 1,
                            quality: Default::default(),
                        },
                    })
                    .ok_or("GPU restore")?;
                let gpu = &renderer.gpu;
                let colour = &renderer.parts.as_ref().ok_or("missing renderer")?.colour;
                let restored = colour.readback8(gpu, &frame.texture)?;
                assert!(&restored == expected, "{width}x{height}, bgra={bgra}");
                #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
                {
                    gpu.watch_faults();
                    let snapshot = colour.snapshot_display(gpu, &frame.texture);
                    gpu.flush();
                    let error = gpu.faults();
                    assert!(error.is_none(), "display snapshot: {error:?}");
                    assert!(
                        &colour.readback8(gpu, &snapshot)? == expected,
                        "snapshot {width}x{height}, bgra={bgra}"
                    );
                }
            }
        }
    }
    assert!(renderer.shed_vram(1) > 0);
    assert!(renderer.upload_pool.is_empty());
    assert!(renderer
        .preview_codec
        .as_ref()
        .is_some_and(|codec| codec.workspace.is_none()));
    assert!(renderer.shed_vram(1) > 0);
    assert_eq!(renderer.frame_texture_stats().2, 0);
    assert_eq!(renderer.demotions_in_flight(), 0);
    Ok(())
}
