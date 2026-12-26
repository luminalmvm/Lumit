use crate::own_shader::OwnShaders as _;
use crate::{pipeline_cache::DevicePipelines as _, ColourEngine, GpuContext, SRGB_FORMAT};

const RAW: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub(crate) fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.own_shader(wgpu::include_wgsl!("spans.wgsl"));
    device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor{
        label:Some("shape spans"),
        layout:None,
        vertex:wgpu::VertexState{
            module:&shader,
            entry_point:Some("span"),
            buffers:&[wgpu::VertexBufferLayout{
                array_stride:16,
                step_mode:wgpu::VertexStepMode::Instance,
                attributes:&wgpu::vertex_attr_array![0=>Uint16x2,1=>Uint32,2=>Uint16x2,3=>Unorm8x4],
            }],
            compilation_options:Default::default(),
        },
        primitive:wgpu::PrimitiveState{topology:wgpu::PrimitiveTopology::TriangleStrip,..Default::default()},
        depth_stencil:None,
        multisample:Default::default(),
        fragment:Some(wgpu::FragmentState{
            module:&shader,
            entry_point:Some("paint"),
            targets:&[Some(RAW.into())],
            compilation_options:Default::default(),
        }),
        multiview:None,
        cache:None,
    })
}

impl ColourEngine {
    pub fn draw_spans(
        &self,
        ctx: &GpuContext,
        spans: &[[u32; 4]],
        width: u32,
        height: u32,
    ) -> wgpu::Texture {
        let _span = ctx.trace_span("shape spans");
        let texture = ctx.make_texture(&wgpu::TextureDescriptor {
            label: Some("shape-srgb8"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SRGB_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[RAW],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(RAW),
            ..Default::default()
        });
        let instances = (!spans.is_empty())
            .then(|| ctx.vertex_bytes("shape spans", bytemuck::cast_slice(spans)));
        let mut encoder = ctx.encoder("shape spans");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("shape spans"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some(vertices) = instances {
            pass.set_pipeline(&self.spans);
            pass.set_vertex_buffer(
                0,
                vertices
                    .buffer
                    .slice(vertices.offset..vertices.offset + std::mem::size_of_val(spans) as u64),
            );
            pass.draw(0..4, 0..spans.len() as u32);
        }
        texture
    }
}

#[cfg(test)]
#[test]
#[allow(clippy::unwrap_used)]
fn shape_spans_match_painted_pixels() {
    use lumit_core::{
        anim::Property,
        mask::Mask,
        model::LinearColour,
        shape::{self, colour, modifier::ShapeEntry, surface, ShapeItem},
    };
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let engine = ctx.colour();
    let (w, h) = (1027, 523);
    let bounds = (0.0, 0.0, f64::from(w), f64::from(h));
    let blend = (false, lumit_core::oklab::OKLAB);
    let mut a = ShapeItem::filled(
        "A",
        Mask::rectangle(57.2, 0.0, 90.5, 89.7).path,
        LinearColour([0.3, 0.2, 0.1, 0.6]),
    );
    a.stroke = Some(colour::still(LinearColour([1.0, 0.0, 0.6, 0.7])));
    a.stroke_width = Property::fixed(3.2);
    let mut b = ShapeItem::filled(
        "B",
        Mask::rectangle(100.2, 32.4, 936.2, 47.0).path,
        LinearColour([0.2, 0.9, 0.0, 0.3]),
    );
    b.gradient = 1;
    b.gradient_colour = Some(colour::still(LinearColour([1.0, 0.2, 0.2, 1.0])));
    b.gradient_end_x = Property::fixed(345.0);
    let entries = [ShapeEntry::Item(a), ShapeEntry::Item(b)];
    let reference = shape::rasterise_contents_in(&entries, w, h, bounds, 0.0, blend, false);
    let image = surface::rasterise(&entries, (w, h), bounds, 0.0, blend);
    assert!(matches!(image, surface::Image::Spans(_)));
    if let surface::Image::Spans(s) = image {
        assert!(reference == s.expand());
        let shown = |src: &wgpu::Texture| {
            let linear = engine.linearise(&ctx, src);
            let dst = engine.display(&ctx, &linear, crate::DisplayParams::NEUTRAL);
            engine.readback8(&ctx, &dst).unwrap()
        };
        let expected = shown(&engine.upload_srgb8(&ctx, &reference, w, h));
        let result = shown(&engine.draw_spans(&ctx, s.runs(), w, h));
        assert!(result == expected);
    }
}
