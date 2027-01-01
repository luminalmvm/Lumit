use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;
use ash::vk;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use wgpu::hal::api::Vulkan;

struct Export {
    raw: ash::Device,
    family: u32,
    uuid: [u8; 16],
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    allocation: u64,
    handle: OwnedHandle,
    _reservation: lumit_budget::Reservation,
}

pub(crate) struct Pool {
    export: Export,
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    size: u64,
    format: wgpu::TextureFormat,
    pack: wgpu::ComputePipeline,
    unpack: wgpu::ComputePipeline,
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.buffer.destroy();
        let _ = self.device.poll(wgpu::Maintain::Wait);
        unsafe { self.export.raw.free_memory(self.export.memory, None) }
    }
}

fn allocate(ctx: &GpuContext, size: u64) -> Option<Export> {
    unsafe {
        ctx.device.as_hal::<Vulkan, _, _>(|hal| {
            let hal = hal?;
            if !hal
                .enabled_device_extensions()
                .contains(&ash::khr::external_memory_win32::NAME)
            {
                return None;
            }
            let raw = hal.raw_device();
            let instance = hal.shared_instance().raw_instance();
            let card = hal.raw_physical_device();
            let mut ids = vk::PhysicalDeviceIDProperties::default();
            let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut ids);
            instance.get_physical_device_properties2(card, &mut properties);
            if properties.properties.vendor_id != 0x10de {
                return None;
            }
            let kind = vk::ExternalMemoryHandleTypeFlags::OPAQUE_WIN32;
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
            let info = vk::PhysicalDeviceExternalBufferInfo::default()
                .usage(usage)
                .handle_type(kind);
            let mut caps = vk::ExternalBufferProperties::default();
            instance.get_physical_device_external_buffer_properties(card, &info, &mut caps);
            if !caps
                .external_memory_properties
                .external_memory_features
                .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
            {
                return None;
            }
            let mut ext = vk::ExternalMemoryBufferCreateInfo::default().handle_types(kind);
            let create = vk::BufferCreateInfo::default()
                .size(size)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .push_next(&mut ext);
            let buffer = raw.create_buffer(&create, None).ok()?;
            let req = raw.get_buffer_memory_requirements(buffer);
            let mut memory = vk::DeviceMemory::null();
            let result = (|| {
                let types = instance.get_physical_device_memory_properties(card);
                let index = (0..types.memory_type_count).find(|&i| {
                    req.memory_type_bits & (1 << i) != 0
                        && types.memory_types[i as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                })?;
                let reservation = ctx.reserve_fresh(req.size).ok()?;
                let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(kind);
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
                let alloc = vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(index)
                    .push_next(&mut export)
                    .push_next(&mut dedicated);
                memory = raw.allocate_memory(&alloc, None).ok()?;
                raw.bind_buffer_memory(buffer, memory, 0).ok()?;
                let win = ash::khr::external_memory_win32::Device::new(instance, raw);
                let spec = vk::MemoryGetWin32HandleInfoKHR::default()
                    .memory(memory)
                    .handle_type(kind);
                let handle = win.get_memory_win32_handle(&spec).ok()?;
                Some(Export {
                    raw: raw.clone(),
                    family: hal.queue_family_index(),
                    uuid: ids.device_uuid,
                    buffer,
                    memory,
                    allocation: req.size,
                    handle: OwnedHandle::from_raw_handle(handle as _),
                    _reservation: reservation,
                })
            })();
            if result.is_none() {
                raw.destroy_buffer(buffer, None);
                if memory != vk::DeviceMemory::null() {
                    raw.free_memory(memory, None)
                }
            }
            result
        })
    }
}

fn pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    pack: bool,
) -> wgpu::ComputePipeline {
    let source = if pack {
        r"
@group(0) @binding(0) var tex:texture_2d<f32>;
@group(0) @binding(1) var<storage,read_write> plane:array<vec4<f32>>;
@compute @workgroup_size(16,16)
fn main(@builtin(global_invocation_id) p:vec3<u32>){
    let d=textureDimensions(tex);
    if p.x<d.x && p.y<d.y {plane[(d.y-1u-p.y)*d.x+p.x]=textureLoad(tex,p.xy,0);}
}"
        .to_owned()
    } else {
        r"
fn nearestHalf(v:vec4<f32>)->vec4<f32> {
    let bits=bitcast<vec4<u32>>(v);
    let odd=(bits>>vec4<u32>(13u))&vec4<u32>(1u);
    let normal=(bits+vec4<u32>(4095u)+odd)&vec4<u32>(0xffffe000u);
    let tiny=bitcast<vec4<u32>>(round(abs(v)*16777216.0)/16777216.0)|(bits&vec4<u32>(0x80000000u));
    let rounded=select(normal,tiny,abs(v)<vec4<f32>(0.00006103515625));
    return select(v,bitcast<vec4<f32>>(rounded),abs(v)<vec4<f32>(65536.0));
}
@group(0) @binding(0) var tex:texture_storage_2d<FORMAT,write>;
@group(0) @binding(1) var<storage,read> plane:array<vec4<f32>>;
@compute @workgroup_size(16,16)
fn main(@builtin(global_invocation_id) p:vec3<u32>){
    let d=textureDimensions(tex);
    if p.x<d.x && p.y<d.y {
        let v=plane[(d.y-1u-p.y)*d.x+p.x];
        textureStore(tex,p.xy,ROUND);
    }
}"
        .replace(
            "ROUND",
            if format == wgpu::TextureFormat::Rgba16Float {
                "nearestHalf(v)"
            } else {
                "v"
            },
        )
        .replace(
            "FORMAT",
            match format {
                wgpu::TextureFormat::Rgba8Unorm => "rgba8unorm",
                wgpu::TextureFormat::Rgba32Float => "rgba32float",
                _ => "rgba16float",
            },
        )
    };
    let label = Some("OFX shared image");
    let module = device.own_shader(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl Pool {
    fn new(ctx: &GpuContext, size: u64) -> Option<Self> {
        let export = allocate(ctx, size)?;
        let device = ctx.device.clone();
        let buffer = unsafe {
            let raw = wgpu::hal::vulkan::Device::buffer_from_raw(export.buffer);
            device.create_buffer_from_hal::<Vulkan>(
                raw,
                &wgpu::BufferDescriptor {
                    label: Some("OFX CUDA planes"),
                    size,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                },
            )
        };
        let format = ctx.working();
        let pack = pipeline(&device, format, true);
        let unpack = pipeline(&device, format, false);
        Some(Self {
            export,
            buffer,
            device,
            size,
            format,
            pack,
            unpack,
        })
    }

    fn transfer(&self, encoder: &mut wgpu::CommandEncoder, release: bool) {
        let e = &self.export;
        let access = vk::AccessFlags::MEMORY_WRITE | vk::AccessFlags::MEMORY_READ;
        let external = vk::QUEUE_FAMILY_EXTERNAL;
        let mut barrier = vk::BufferMemoryBarrier::default()
            .buffer(e.buffer)
            .offset(0)
            .size(vk::WHOLE_SIZE);
        barrier = if release {
            barrier
                .src_queue_family_index(e.family)
                .dst_queue_family_index(external)
                .src_access_mask(access)
        } else {
            barrier
                .src_queue_family_index(external)
                .dst_queue_family_index(e.family)
                .dst_access_mask(access)
        };
        unsafe {
            encoder.as_hal_mut::<Vulkan, _, _>(|hal| {
                if let Some(hal) = hal {
                    e.raw.cmd_pipeline_barrier(
                        hal.raw_handle(),
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[barrier],
                        &[],
                    );
                }
            });
        }
    }

    fn convert(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        tex: &wgpu::Texture,
        stride: u64,
        plane: usize,
        pack: bool,
    ) {
        let pipeline = if pack { &self.pack } else { &self.unpack };
        let view = tex.create_view(&Default::default());
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("OFX shared plane"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.buffer,
                        offset: plane as u64 * stride,
                        size: wgpu::BufferSize::new(stride),
                    }),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(tex.width().div_ceil(16), tex.height().div_ceil(16), 1);
    }
}

pub fn exchange(
    ctx: &GpuContext,
    textures: &[&wgpu::Texture],
    (w, h): (u32, u32),
    render: impl FnOnce(usize, u64, u64, [u8; 16]) -> Result<Option<usize>, String>,
) -> Result<Option<wgpu::Texture>, String> {
    let limits = ctx.device.limits();
    let stride = (u64::from(w) * u64::from(h))
        .saturating_mul(16)
        .div_ceil(256)
        .saturating_mul(256);
    if stride == 0
        || stride > u64::from(limits.max_storage_buffer_binding_size)
        || !(1..=257).contains(&textures.len())
        || textures.iter().any(|t| {
            t.width() != w
                || t.height() != h
                || !t.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING)
                || (t.format() == wgpu::TextureFormat::Rgba32Float
                    && !ctx
                        .device
                        .features()
                        .contains(wgpu::Features::FLOAT32_FILTERABLE))
        })
    {
        return Ok(None);
    }
    let size = stride * (textures.len() + 1) as u64;
    if size > limits.max_buffer_size {
        return Ok(None);
    }
    let held = || ctx.planes.lock().unwrap_or_else(|e| e.into_inner());
    let kept = held().take();
    let Some(pool) = kept
        .filter(|p| p.device == ctx.device && p.size >= size && p.format == ctx.working())
        .or_else(|| Pool::new(ctx, size))
    else {
        return Ok(None);
    };
    ctx.flush();
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    for (i, t) in textures.iter().enumerate() {
        pool.convert(&mut encoder, t, stride, i, true)
    }
    encoder.clear_buffer(&pool.buffer, stride * textures.len() as u64, Some(stride));
    pool.transfer(&mut encoder, true);
    let submitted = ctx.submit([encoder.finish()]);
    let _ = ctx
        .device
        .poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
    let export = &pool.export;
    let result = render(
        export.handle.as_raw_handle() as usize,
        export.allocation,
        stride,
        export.uuid,
    );
    let mut acquire = ctx.device.create_command_encoder(&Default::default());
    pool.transfer(&mut acquire, false);
    let mut unpack = ctx.device.create_command_encoder(&Default::default());
    let out = result.and_then(|index| match index {
        Some(i) if i < textures.len() => Ok(Some(textures[i].clone())),
        Some(i) if i == textures.len() => {
            let t = super::super::new_work_texture(ctx, w, h, "OFX shared result");
            pool.convert(&mut unpack, &t, stride, i, false);
            Ok(Some(t))
        }
        Some(_) => Err("invalid shared OFX plane".into()),
        None => Ok(None),
    });
    ctx.submit([acquire.finish(), unpack.finish()]);
    if out.is_ok() {
        let _before = held().replace(pool);
    }
    out
}
