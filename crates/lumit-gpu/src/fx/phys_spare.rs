use std::sync::mpsc::{Receiver, TryRecvError};

use wgpu::util::DeviceExt;

use super::phys_sim::PhysWork;
use crate::GpuContext;

const MASK_ROW: u32 = 4096;

pub(super) fn masks_view(ctx: &GpuContext, masks: &[u8]) -> wgpu::TextureView {
    let rows = u32::try_from(masks.len().div_ceil(MASK_ROW as usize))
        .unwrap_or(u32::MAX)
        .clamp(1, ctx.device.limits().max_texture_dimension_2d);
    let mut texels = vec![0u8; (MASK_ROW * rows) as usize];
    let n = masks.len().min(texels.len());
    if let (Some(to), Some(from)) = (texels.get_mut(..n), masks.get(..n)) {
        to.copy_from_slice(from);
    }
    ctx.device
        .create_texture_with_data(
            &ctx.queue,
            &wgpu::TextureDescriptor {
                label: Some("fx-phys-masks"),
                size: wgpu::Extent3d {
                    width: MASK_ROW,
                    height: rows,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &texels,
        )
        .create_view(&wgpu::TextureViewDescriptor::default())
}

pub(super) struct Spare {
    pub(super) read: wgpu::Buffer,
    pub(super) written: wgpu::Buffer,
    pub(super) masks: wgpu::TextureView,
}

impl Spare {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let buffer = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 32,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let masks = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("fx-phys-no-masks"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            read: buffer("fx-phys-still-air"),
            written: buffer("fx-phys-no-deposit"),
            masks,
        }
    }
}

pub struct Counting {
    staging: wgpu::Buffer,
    told: Receiver<bool>,
    most: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    Waiting,
    Lost,
    Alive(u32),
}

impl Counting {
    #[must_use]
    pub fn landed(&self, ctx: &GpuContext) -> Counted {
        ctx.device.poll(wgpu::Maintain::Poll);
        match self.told.try_recv() {
            Err(TryRecvError::Empty) => return Counted::Waiting,
            Ok(true) if !ctx.device_lost() => {}
            _ => return Counted::Lost,
        }
        let bytes = self.staging.slice(..).get_mapped_range().to_vec();
        self.staging.unmap();
        let word = bytes.get(..4).and_then(|b| b.try_into().ok());
        word.map_or(Counted::Lost, |word| {
            Counted::Alive(u32::from_le_bytes(word).min(self.most))
        })
    }
}

impl PhysWork {
    #[must_use]
    pub fn alive(&self, ctx: &GpuContext) -> Option<u32> {
        use wgpu::BufferUsages as U;
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-count"),
            size: 4,
            usage: U::COPY_DST | U::MAP_READ,
            mapped_at_creation: false,
        });
        ctx.encoder("fx-phys-count")
            .copy_buffer_to_buffer(&self.state, 0, &staging, 0, 4);
        ctx.flush();
        let words = crate::device::read_buffer::<u32>(ctx, ("phys-count", self.cap), &staging)?;
        words.first().map(|n| (*n).min(self.cap))
    }

    #[must_use]
    pub fn count_soon(&self, ctx: &GpuContext) -> Counting {
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-count-soon"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        ctx.encoder("fx-phys-count-soon")
            .copy_buffer_to_buffer(&self.state, 0, &staging, 0, 4);
        let (tell, told) = std::sync::mpsc::channel();
        let read = staging.clone();
        ctx.once_submitted(move || {
            read.slice(..).map_async(wgpu::MapMode::Read, move |done| {
                let _ = tell.send(done.is_ok());
            });
        });
        Counting {
            staging,
            told,
            most: self.cap,
        }
    }
}
