use crate::own_shader::OwnShaders as _;
use crate::{GpuContext};

use super::lens_blur::{bind_layout, scratch, LensBlurOp, Slot};

const EDGE_MAX_PX: f32 = 64.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensBlurPrep {
    pub kind: u32,
    pub from_point: bool,
    pub despeckle: bool,
    pub edge_px: f32,
    pub edge_mode: u32,
    pub focus_range: f32,
    pub range_edge: bool,
    pub near_blur: f32,
    pub far_blur: f32,
    pub field_curvature: f32,
    pub flat_middle: f32,
    pub tilt_deg: f32,
    pub swing_deg: f32,
    pub miniature: f32,
    pub squeeze: f32,
    pub cats_eye: f32,
}

impl Default for LensBlurPrep {
    fn default() -> Self {
        Self {
            kind: 0,
            from_point: false,
            despeckle: false,
            edge_px: 0.0,
            edge_mode: 0,
            focus_range: 0.0,
            range_edge: false,
            near_blur: 1.0,
            far_blur: 1.0,
            field_curvature: 0.0,
            flat_middle: 0.0,
            tilt_deg: 0.0,
            swing_deg: 0.0,
            miniature: 1.0,
            squeeze: 1.0,
            cats_eye: 1.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    w: u32,
    h: u32,
    kind: u32,
    channel: u32,
    invert: u32,
    metres_in: u32,
    from_point: u32,
    despeckle: u32,
    edge_px: u32,
    edge_mode: u32,
    pad: [u32; 2],
    near_m: f32,
    far_m: f32,
    focal_px: f32,
    pad2: f32,
}

type Pipe = (wgpu::BindGroupLayout, wgpu::ComputePipeline);

pub(super) struct DepthFx {
    conform: Pipe,
    range_h: Pipe,
    range_v: Pipe,
    edge: Pipe,
}

impl DepthFx {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("fx-lens-blur-depth"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../fx_lens_blur_depth.wgsl").into()),
        });
        let compute = |entry: &str, slots: &[(u32, Slot)]| {
            let bgl = bind_layout(
                device,
                "fx-lens-blur-depth",
                slots,
                wgpu::ShaderStages::COMPUTE,
            );
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-lens-blur-depth"),
                bind_group_layouts: &[&bgl],
                push_constant_ranges: &[],
            });
            let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            });
            (bgl, pipe)
        };
        use wgpu::TextureFormat as F;
        Self {
            conform: compute(
                "ld_conform",
                &[
                    (0, Slot::Tex),
                    (2, Slot::Store(F::R32Float)),
                    (3, Slot::Uniform),
                ],
            ),
            range_h: compute(
                "ld_range_h",
                &[
                    (3, Slot::Uniform),
                    (4, Slot::Tex),
                    (5, Slot::Store(F::Rg32Float)),
                ],
            ),
            range_v: compute(
                "ld_range_v",
                &[
                    (3, Slot::Uniform),
                    (5, Slot::Store(F::Rg32Float)),
                    (6, Slot::Tex),
                ],
            ),
            edge: compute(
                "ld_edge",
                &[
                    (1, Slot::Tex),
                    (2, Slot::Store(F::R32Float)),
                    (3, Slot::Uniform),
                    (4, Slot::Tex),
                    (6, Slot::Tex),
                ],
            ),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn metres(
    fx: &DepthFx,
    ctx: &GpuContext,
    depth: &wgpu::Texture,
    v_src: &wgpu::TextureView,
    w: u32,
    h: u32,
    op: &LensBlurOp,
    focal_mm: f32,
) -> wgpu::Texture {
    use wgpu::util::DeviceExt;
    use wgpu::BindingResource::TextureView as T;
    use wgpu::TextureFormat as F;
    use wgpu::TextureUsages as U;
    let prep = &op.prep;
    let edge_px = prep.edge_px.clamp(0.0, EDGE_MAX_PX).round() as u32;
    let params = Params {
        w,
        h,
        kind: prep.kind,
        channel: op.depth_channel,
        invert: u32::from(op.depth_invert),
        metres_in: u32::from(op.depth_metres),
        from_point: u32::from(prep.from_point),
        despeckle: u32::from(prep.despeckle),
        edge_px,
        edge_mode: prep.edge_mode,
        pad: [0; 2],
        near_m: op.near_m,
        far_m: op.far_m,
        focal_px: (focal_mm * op.frame[0] / op.sensor_w_mm.max(1.0)).max(1e-3),
        pad2: 0.0,
    };
    let ubuf = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fx-lens-blur-depth-params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
    let u = ubuf.as_entire_binding();
    let tex = |format, label| {
        scratch(
            ctx,
            w,
            h,
            format,
            U::STORAGE_BINDING | U::TEXTURE_BINDING,
            label,
        )
    };
    let view = |t: &wgpu::Texture| t.create_view(&Default::default());
    let bind = |bgl: &wgpu::BindGroupLayout, entries: &[(u32, wgpu::BindingResource<'_>)]| {
        let entries: Vec<_> = entries
            .iter()
            .map(|(binding, resource)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: resource.clone(),
            })
            .collect();
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-lens-blur-depth"),
            layout: bgl,
            entries: &entries,
        })
    };
    let run = |enc: &mut wgpu::CommandEncoder, pipe: &Pipe, group: &wgpu::BindGroup| {
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-lens-blur-depth"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipe.1);
        pass.set_bind_group(0, group, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
    };
    let conformed = tex(F::R32Float, "fx-lens-blur-metres");
    let v_conformed = view(&conformed);
    let v_depth = view(depth);
    let mut enc = ctx.encoder("fx-lens-blur-depth");
    run(
        &mut enc,
        &fx.conform,
        &bind(
            &fx.conform.0,
            &[(0, T(&v_depth)), (2, T(&v_conformed)), (3, u.clone())],
        ),
    );
    if edge_px == 0 {
        drop(enc);
        return conformed;
    }
    let rows = tex(F::Rg32Float, "fx-lens-blur-depth-rows");
    let square = tex(F::Rg32Float, "fx-lens-blur-depth-square");
    let fixed = tex(F::R32Float, "fx-lens-blur-metres-fixed");
    let (v_rows, v_square, v_fixed) = (view(&rows), view(&square), view(&fixed));
    run(
        &mut enc,
        &fx.range_h,
        &bind(
            &fx.range_h.0,
            &[(3, u.clone()), (4, T(&v_conformed)), (5, T(&v_rows))],
        ),
    );
    run(
        &mut enc,
        &fx.range_v,
        &bind(
            &fx.range_v.0,
            &[(3, u.clone()), (5, T(&v_square)), (6, T(&v_rows))],
        ),
    );
    run(
        &mut enc,
        &fx.edge,
        &bind(
            &fx.edge.0,
            &[
                (1, T(v_src)),
                (2, T(&v_fixed)),
                (3, u.clone()),
                (4, T(&v_conformed)),
                (6, T(&v_square)),
            ],
        ),
    );
    drop(enc);
    fixed
}
