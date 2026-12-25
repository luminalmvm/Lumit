use crate::own_shader::OwnShaders as _;
use super::lens_blur::{bind_layout, scratch, Slot};
use super::{at_depth, work_texture, FxEngine};
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;
use wgpu::util::DeviceExt;

const INK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4, 2 => Float32x4, 3 => Float32];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TurbiniuStyle {
    pub five_samples: bool,
    pub soft: bool,
    pub add_up_to: f32,
    pub core_colour: [f32; 3],
    pub core_strength: f32,
    pub core_width: f32,
    pub core_mixing: u32,
}

pub(super) struct TurbiniuPipelines {
    draw_layout: wgpu::BindGroupLayout,
    normal: wgpu::RenderPipeline,
    add: wgpu::RenderPipeline,
    sum: wgpu::RenderPipeline,
    resolve_layout: wgpu::BindGroupLayout,
    resolve: wgpu::ComputePipeline,
}

impl TurbiniuPipelines {
    pub(super) fn new(ctx: &GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("turbiniu"),
            source: wgpu::ShaderSource::Wgsl(at_depth(
                ctx.working(),
                concat!(
                    include_str!("../fx_colour_mix.wgsl"),
                    include_str!("../fx_turbiniu.wgsl")
                ),
            ).into()),
        });
        let layout = |bind| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("turbiniu"),
                bind_group_layouts: &[bind],
                push_constant_ranges: &[],
            })
        };
        let draw_layout = bind_layout(
            device,
            "turbiniu-draw",
            &[(0, Slot::Uniform)],
            wgpu::ShaderStages::VERTEX_FRAGMENT,
        );
        let draw = |blend| {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("turbiniu-draw"),
                layout: Some(&layout(&draw_layout)),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("draw_vertex"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: 44,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &VERTEX_ATTRIBUTES,
                    }],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("draw_fragment"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: INK_FORMAT,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let normal = draw(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let sum_component = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let add = draw(wgpu::BlendState {
            color: sum_component,
            alpha: wgpu::BlendComponent::OVER,
        });
        let sum = draw(wgpu::BlendState {
            color: sum_component,
            alpha: sum_component,
        });
        let resolve_layout = bind_layout(
            device,
            "turbiniu-resolve",
            &[
                (0, Slot::Uniform),
                (1, Slot::Tex),
                (2, Slot::Tex),
                (3, Slot::Store(ctx.working())),
            ],
            wgpu::ShaderStages::COMPUTE,
        );
        let resolve = device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("turbiniu-resolve"),
            layout: Some(&layout(&resolve_layout)),
            module: &module,
            entry_point: Some("resolve_ink"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            draw_layout,
            normal,
            add,
            sum,
            resolve_layout,
            resolve,
        }
    }
}

impl FxEngine {
    pub fn turbiniu(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        vertices: &[[f32; 11]],
        additive: bool,
        mix: f32,
        style: &TurbiniuStyle,
    ) -> wgpu::Texture {
        if mix <= 0.0 {
            return src.clone();
        }
        let (w, h) = (src.width(), src.height());
        let max_dimension = ctx.device.limits().max_texture_dimension_2d;
        let five_samples = style.five_samples && w.max(h) <= max_dimension / 2;
        let oversample = if five_samples { 2 } else { 1 };
        let fx = self.turbiniu.get_or_init(|| TurbiniuPipelines::new(ctx));
        let buffer = |label, contents: &[u8], usage| {
            ctx.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let limit = if additive {
            style.add_up_to.max(0.0)
        } else {
            0.0
        };
        let params = [
            w as f32,
            h as f32,
            f32::from(five_samples),
            mix,
            f32::from(additive),
            f32::from(style.soft),
            limit,
            style.core_strength.clamp(0.0, 1.0),
            style.core_colour[0],
            style.core_colour[1],
            style.core_colour[2],
            style.core_width.clamp(0.0, 1.0),
            style.core_mixing as f32,
            0.0,
            0.0,
            0.0,
        ];
        let params = buffer(
            "turbiniu-params",
            bytemuck::bytes_of(&params),
            wgpu::BufferUsages::UNIFORM,
        );
        let geometry = (!vertices.is_empty()).then(|| {
            buffer(
                "turbiniu-vertices",
                bytemuck::cast_slice(vertices),
                wgpu::BufferUsages::VERTEX,
            )
        });
        let ink = scratch(
            ctx,
            w * oversample,
            h * oversample,
            INK_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "turbiniu-ink",
        );
        let out = work_texture(ctx, w, h, "turbiniu-out");
        let view = |texture: &wgpu::Texture| texture.create_view(&Default::default());
        let (ink_view, src_view, out_view) = (view(&ink), view(src), view(&out));
        let group = |layout, entries: &[wgpu::BindGroupEntry<'_>]| {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("turbiniu"),
                layout,
                entries,
            })
        };
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let draw_group = group(&fx.draw_layout, &[bind(0, params.as_entire_binding())]);
        let resolve_group = group(
            &fx.resolve_layout,
            &[
                bind(0, params.as_entire_binding()),
                bind(1, wgpu::BindingResource::TextureView(&src_view)),
                bind(2, wgpu::BindingResource::TextureView(&ink_view)),
                bind(3, wgpu::BindingResource::TextureView(&out_view)),
            ],
        );
        let mut enc = ctx.encoder("turbiniu");
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("turbiniu-draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &ink_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(if limit > 0.0 {
                &fx.sum
            } else if additive {
                &fx.add
            } else {
                &fx.normal
            });
            pass.set_bind_group(0, &draw_group, &[]);
            if let Some(geometry) = geometry {
                pass.set_vertex_buffer(0, geometry.slice(..));
                pass.draw(0..vertices.len() as u32, 0..1);
            }
        }
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("turbiniu-resolve"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&fx.resolve);
            pass.set_bind_group(0, &resolve_group, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        out
    }
}
