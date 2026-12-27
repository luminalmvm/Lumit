use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::sync::OnceLock;

use crate::GpuContext;

use super::{work_texture, FxEngine};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraSensorOp {
    pub to_ap1: [[f32; 3]; 3],
    pub from_ap1: [[f32; 3]; 3],
    pub gains: [f32; 3],
    pub clip: f32,
    pub hue_path: f32,
    pub purity: f32,
    pub shot: f32,
    pub read: f32,
    pub chroma: f32,
    pub inv_size: f32,
    pub inv_chroma_size: f32,
    pub seed: u32,
    pub tick: i32,
    pub low_pass: f32,
    pub dust: [[f32; 4]; 16],
    pub dust_depth: [f32; 16],
    pub origin: [i32; 2],
    pub debayer: f32,
    pub kernel: [[[f32; 25]; 3]; 4],
    pub mix: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    to_ap1: [[f32; 4]; 3],
    from_ap1: [[f32; 4]; 3],
    gains: [f32; 4],
    clip: f32,
    hue_path: f32,
    purity: f32,
    shot: f32,
    read: f32,
    chroma: f32,
    inv_size: f32,
    inv_chroma_size: f32,
    seed: u32,
    tick: i32,
    mix_amt: f32,
    _pad: u32,
    dust: [[f32; 4]; 16],
    dust_depth: [f32; 16],
    kernel: [f32; 300],
    low_pass: f32,
    debayer: f32,
    origin: [i32; 2],
}

pub(super) type LazyCameraSensor = OnceLock<[wgpu::ComputePipeline; 2]>;

pub(super) fn build(ctx: &GpuContext) -> [wgpu::ComputePipeline; 2] {
    let device = &ctx.device;
    let source = format!(
        "{}{}",
        include_str!("../fx_noise_core.wgsl"),
        include_str!("../fx_camera_sensor.wgsl")
    );
    let module = device.own_shader(wgpu::ShaderModuleDescriptor {
        label: Some("fx-camera-sensor"),
        source: wgpu::ShaderSource::Wgsl(super::at_depth(ctx.working(), &source).into()),
    });
    ["camera_sensor", "debayer"].map(|entry| {
        device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("fx-camera-sensor"),
            layout: None,
            module: &module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                zero_initialize_workgroup_memory: false,
                ..Default::default()
            },
            cache: None,
        })
    })
}

fn rows(m: [[f32; 3]; 3]) -> [[f32; 4]; 3] {
    m.map(|r| [r[0], r[1], r[2], 0.0])
}

impl FxEngine {
    pub fn camera_sensor(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        op: &CameraSensorOp,
    ) -> wgpu::Texture {
        use wgpu::util::DeviceExt;
        if op.mix == 0.0 {
            return src.clone();
        }
        let [sense, debayer] = self.camera_sensor.get_or_init(|| build(ctx));
        let out = work_texture(ctx, w, h, "fx-camera-sensor-out");
        let params = Params {
            to_ap1: rows(op.to_ap1),
            from_ap1: rows(op.from_ap1),
            gains: [op.gains[0], op.gains[1], op.gains[2], 0.0],
            clip: op.clip,
            hue_path: op.hue_path,
            purity: op.purity,
            shot: op.shot,
            read: op.read,
            chroma: op.chroma,
            inv_size: op.inv_size,
            inv_chroma_size: op.inv_chroma_size,
            seed: op.seed,
            tick: op.tick,
            mix_amt: op.mix,
            _pad: 0,
            dust: op.dust,
            dust_depth: op.dust_depth,
            kernel: bytemuck::cast(op.kernel),
            low_pass: op.low_pass,
            debayer: op.debayer,
            origin: op.origin,
        };
        let ubuf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-camera-sensor"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let pass = |pipeline: &wgpu::ComputePipeline,
                    dst: &wgpu::Texture,
                    sensed: Option<&wgpu::Texture>| {
            let views: Vec<_> = [Some(src), Some(dst), sensed]
                .into_iter()
                .flatten()
                .map(|t| t.create_view(&Default::default()))
                .collect();
            let mut entries: Vec<_> = views
                .iter()
                .zip([0, 1, 3])
                .map(|(v, binding)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect();
            entries.push(wgpu::BindGroupEntry {
                binding: 2,
                resource: ubuf.as_entire_binding(),
            });
            let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-camera-sensor"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut enc = ctx.encoder("fx-camera-sensor");
            let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-camera-sensor"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(pipeline);
            cpass.set_bind_group(0, &bind, &[]);
            let group = if sensed.is_some() { 16 } else { 8 };
            cpass.dispatch_workgroups(w.div_ceil(group), h.div_ceil(group), 1);
        };
        if op.debayer > 0.0 {
            let sensed = work_texture(ctx, w, h, "fx-camera-sensor-sensed");
            pass(sense, &sensed, None);
            pass(debayer, &out, Some(&sensed));
            ctx.recycle(sensed);
        } else {
            pass(sense, &out, None);
        }
        out
    }
}
