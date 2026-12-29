use crate::GpuContext;
use std::cell::RefCell;
use std::sync::Mutex;

const SLAB_BYTES: usize = 512 * 1024;
const RETAINED_BYTES: usize = 8 * SLAB_BYTES;

pub(super) struct Arena {
    buffer: wgpu::Buffer,
    staging: Vec<u8>,
    uploaded: usize,
}

#[derive(Default)]
pub(super) struct Pool(Mutex<Vec<Arena>>);

pub(super) type Frame = RefCell<Option<Arena>>;

pub(crate) struct Uniform {
    pub(crate) buffer: wgpu::Buffer,
    pub(crate) offset: u64,
    size: Option<wgpu::BufferSize>,
}

impl Uniform {
    pub(crate) fn binding(&self) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.buffer,
            offset: self.offset,
            size: self.size,
        })
    }
}

impl Arena {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame uniforms"),
            size: SLAB_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            staging: Vec::new(),
            uploaded: 0,
        }
    }
}

impl GpuContext {
    pub(crate) fn uniform_bytes(&self, label: &'static str, bytes: &[u8]) -> Uniform {
        self.frame_bytes(label, bytes, wgpu::BufferUsages::UNIFORM)
    }

    pub(crate) fn vertex_bytes(&self, label: &'static str, bytes: &[u8]) -> Uniform {
        self.frame_bytes(label, bytes, wgpu::BufferUsages::VERTEX)
    }

    fn frame_bytes(&self, label: &'static str, bytes: &[u8], usage: wgpu::BufferUsages) -> Uniform {
        let batched = self.frame_depth.get() > 0;
        if batched && !bytes.is_empty() && bytes.len() <= SLAB_BYTES {
            let mut active = self.frame_uniforms.borrow_mut();
            let arena = active.get_or_insert_with(|| {
                self.uniform_pool
                    .0
                    .lock()
                    .ok()
                    .and_then(|mut pool| pool.pop())
                    .unwrap_or_else(|| Arena::new(&self.device))
            });
            let alignment =
                (self.device.limits().min_uniform_buffer_offset_alignment as usize).max(4);
            let offset = arena.staging.len().div_ceil(alignment) * alignment;
            let end = offset + bytes.len();
            let padded = end.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT as usize);
            if padded <= SLAB_BYTES {
                arena.staging.resize(offset, 0);
                arena.staging.extend_from_slice(bytes);
                arena.staging.resize(padded, 0);
                return Uniform {
                    buffer: arena.buffer.clone(),
                    offset: offset as u64,
                    size: wgpu::BufferSize::new(bytes.len() as u64),
                };
            }
        }
        use wgpu::util::DeviceExt;
        Uniform {
            buffer: self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytes,
                    usage,
                }),
            offset: 0,
            size: None,
        }
    }

    pub(super) fn upload_uniforms(&self) {
        let mut active = self.frame_uniforms.borrow_mut();
        if let Some(arena) = active.as_mut() {
            let end = arena.staging.len();
            if arena.uploaded < end {
                self.queue.write_buffer(
                    &arena.buffer,
                    arena.uploaded as u64,
                    &arena.staging[arena.uploaded..],
                );
                arena.uploaded = end;
            }
        }
    }

    pub(super) fn let_go_of_uniforms(&self) {
        if let Ok(mut pool) = self.uniform_pool.0.lock() {
            pool.clear();
        }
    }

    pub(super) fn release_uniforms(&self) {
        if let Some(mut arena) = self.frame_uniforms.take() {
            arena.staging.clear();
            arena.uploaded = 0;
            if let Ok(mut pool) = self.uniform_pool.0.lock() {
                if pool.len() * SLAB_BYTES < RETAINED_BYTES {
                    pool.push(arena);
                }
            }
        }
    }
}
