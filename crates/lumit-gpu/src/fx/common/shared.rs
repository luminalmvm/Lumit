use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;
#[cfg(unix)]
use std::os::fd::OwnedFd as SharedHandle;
#[cfg(windows)]
use std::os::windows::io::OwnedHandle as SharedHandle;

#[cfg(any(windows, target_os = "linux"))]
mod vulkan;
#[cfg(any(windows, target_os = "linux"))]
use vulkan::{Export, ALIGNMENT};
#[cfg(target_os = "macos")]
mod apple;
#[cfg(target_os = "macos")]
use apple::{Export, ALIGNMENT};

fn descriptor(size: u64) -> wgpu::BufferDescriptor<'static> {
    wgpu::BufferDescriptor {
        label: Some("OFX shared planes"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    }
}

struct Pool {
    export: Export,
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    size: u64,
    format: wgpu::TextureFormat,
    pack: wgpu::ComputePipeline,
    unpack: wgpu::ComputePipeline,
}

thread_local! {
    static POOL:std::cell::RefCell<Option<Pool>>=const{std::cell::RefCell::new(None)};
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.buffer.destroy();
        let _ = self.device.poll(wgpu::Maintain::Wait);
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
        let (export, buffer) = Export::new(ctx, size)?;
        let device = ctx.device.clone();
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
    render: impl FnOnce(
        std::sync::Arc<SharedHandle>,
        u64,
        u64,
        [u8; 16],
    ) -> Result<Option<usize>, String>,
) -> Result<Option<wgpu::Texture>, String> {
    let limits = ctx.device.limits();
    let stride = (u64::from(w) * u64::from(h))
        .saturating_mul(16)
        .div_ceil(ALIGNMENT)
        .saturating_mul(ALIGNMENT);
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
    let Some(pool) = POOL
        .take()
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
    #[cfg(any(windows, target_os = "linux"))]
    pool.export.transfer(&mut encoder, true);
    let submitted = ctx.submit([encoder.finish()]);
    let _ = ctx
        .device
        .poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
    let export = &pool.export;
    let result = render(
        export.handle.clone(),
        export.allocation,
        stride,
        export.uuid,
    );
    #[cfg(any(windows, target_os = "linux"))]
    let acquire = {
        let mut acquire = ctx.device.create_command_encoder(&Default::default());
        pool.export.transfer(&mut acquire, false);
        Some(acquire.finish())
    };
    #[cfg(target_os = "macos")]
    let acquire: Option<wgpu::CommandBuffer> = None;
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
    ctx.submit(acquire.into_iter().chain([unpack.finish()]));
    if out.is_ok() {
        POOL.set(Some(pool))
    }
    out
}
