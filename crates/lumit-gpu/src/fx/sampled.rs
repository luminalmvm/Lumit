use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::sync::OnceLock;

use super::engine::{deferred, Pipeline};
use super::FxEngine;
use crate::GpuContext;

pub(super) type LazySampled = OnceLock<Sampled>;

pub(super) struct Kernel {
    pipeline: Pipeline,
    aside: bool,
    fills: Fills,
}

#[derive(Clone, Copy)]
enum Fills {
    Dst,
    Src,
    Orig,
    Part,
}

pub(super) struct Sampled {
    layouts: [wgpu::BindGroupLayout; 2],
    sampler: wgpu::Sampler,
    pub(super) aside: wgpu::TextureFormat,
    pub(super) blur_down: Kernel,
    pub(super) blur_across: Kernel,
    pub(super) blur_up: Kernel,
    pub(super) glow_down: Kernel,
    pub(super) glow_conv: Kernel,
    pub(super) glow_lift: Kernel,
    pub(super) round_across: Kernel,
    pub(super) round_down: Kernel,
    pub(super) glow_up: Kernel,
    pub(super) vary_shrink: Kernel,
    pub(super) vary_across: Kernel,
    pub(super) vary_down: Kernel,
    pub(super) streak: Kernel,
    pub(super) streak_near: Kernel,
    pub(super) streak_far: Kernel,
    pub(super) radial: Kernel,
    pub(super) radial_near: Kernel,
    pub(super) radial_far: Kernel,
    pub(super) vector_field: Kernel,
    pub(super) vector_blur: Kernel,
    pub(super) mosaic_rows: Kernel,
    pub(super) mosaic_cells: Kernel,
    pub(super) rays_light: Kernel,
    pub(super) rays_gather: Kernel,
    pub(super) rays_combine: Kernel,
    flow_in_half_floats: Kernel,
    pub(super) motion_blur: Kernel,
    pub(super) datamosh: Kernel,
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

fn picture(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    entry(
        binding,
        wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
    )
}

#[cfg(any(
    test,
    target_os = "macos",
    all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
))]
pub(super) fn build(fx: &Sampled) {
    for kernel in [
        &fx.blur_down,
        &fx.blur_across,
        &fx.blur_up,
        &fx.glow_down,
        &fx.glow_conv,
        &fx.glow_lift,
        &fx.round_across,
        &fx.round_down,
        &fx.glow_up,
        &fx.vary_shrink,
        &fx.vary_across,
        &fx.vary_down,
        &fx.streak,
        &fx.streak_near,
        &fx.streak_far,
        &fx.radial,
        &fx.radial_near,
        &fx.radial_far,
        &fx.vector_field,
        &fx.vector_blur,
        &fx.mosaic_rows,
        &fx.mosaic_cells,
        &fx.rays_light,
        &fx.rays_gather,
        &fx.rays_combine,
        &fx.flow_in_half_floats,
        &fx.motion_blur,
        &fx.datamosh,
    ] {
        std::sync::LazyLock::force(&kernel.pipeline);
    }
}

impl Sampled {
    fn new(ctx: &GpuContext) -> Self {
        let working = ctx.working();
        let aside = match working {
            wgpu::TextureFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba16Float,
            deep => deep,
        };
        let layout = |format| {
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("fx-sampled"),
                    entries: &[
                        picture(0, true),
                        picture(1, false),
                        entry(
                            2,
                            wgpu::BindingType::StorageTexture {
                                access: wgpu::StorageTextureAccess::WriteOnly,
                                format,
                                view_dimension: wgpu::TextureViewDimension::D2,
                            },
                        ),
                        entry(
                            3,
                            wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                        ),
                        picture(4, true),
                        entry(
                            5,
                            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        ),
                        picture(6, true),
                    ],
                })
        };
        let layouts = [layout(working), layout(aside)];
        let pipes = layouts
            .each_ref()
            .map(|l| ctx.effect_layout("fx-sampled", &[l]));
        let kernel = |source: &'static str, name: &'static str, to_aside: bool| {
            let (device, pipe) = (ctx.device.clone(), pipes[usize::from(to_aside)].clone());
            let format = if to_aside { aside } else { working };
            Kernel {
                aside: to_aside,
                fills: match name {
                    "streak" | "radial_blur" | "vector_blur" | "motion_blur" => Fills::Src,
                    "lr_combine" | "flow_in_half_floats" | "datamosh" => Fills::Orig,
                    "mosaic_rows" | "mosaic_cells" => Fills::Part,
                    _ => Fills::Dst,
                },
                pipeline: deferred(move || {
                    let module = device.own_shader(wgpu::ShaderModuleDescriptor {
                        label: Some(name),
                        source: wgpu::ShaderSource::Wgsl(super::at_depth(format, source).into()),
                    });
                    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(name),
                        layout: Some(&pipe),
                        module: &module,
                        entry_point: Some(name),
                        compilation_options: wgpu::PipelineCompilationOptions {
                            zero_initialize_workgroup_memory: false,
                            ..Default::default()
                        },
                        cache: None,
                    })
                }),
            }
        };
        let blur = include_str!("../fx_blur_wide.wgsl");
        let glow = include_str!("../fx_glow_exp.wgsl");
        let round = include_str!("../fx_glow_round.wgsl");
        let vary = include_str!("../fx_blur_vary.wgsl");
        let streak = include_str!("../fx_dirblur.wgsl");
        let radial = include_str!("../fx_radialblur.wgsl");
        let vector = include_str!("../fx_vecblur.wgsl");
        let mosaic = include_str!("../fx_mosaic.wgsl");
        let half_flow = include_str!("../fx_half_flow.wgsl");
        let motion_blur = include_str!("../fx_motionblur.wgsl");
        let datamosh = include_str!("../fx_datamosh.wgsl");
        let rays = concat!(
            include_str!("../fx_blend_core.wgsl"),
            include_str!("../fx_light_rays.wgsl")
        );
        Self {
            blur_down: kernel(blur, "blur_down", true),
            blur_across: kernel(blur, "blur_across", false),
            blur_up: kernel(blur, "blur_up", false),
            glow_down: kernel(glow, "glow_exp_down", true),
            glow_conv: kernel(glow, "glow_exp_conv", true),
            glow_lift: kernel(glow, "glow_exp_up", true),
            round_across: kernel(round, "round_across", true),
            round_down: kernel(round, "round_down", true),
            glow_up: kernel(glow, "glow_exp_up", false),
            vary_shrink: kernel(vary, "vary_shrink", true),
            vary_across: kernel(vary, "vary_across", true),
            vary_down: kernel(vary, "vary_down", false),
            streak: kernel(streak, "streak", false),
            streak_near: kernel(streak, "streak_near", true),
            streak_far: kernel(streak, "streak_far", false),
            radial: kernel(radial, "radial_blur", false),
            radial_near: kernel(radial, "radial_near", true),
            radial_far: kernel(radial, "radial_far", false),
            vector_field: kernel(vector, "vector_field", true),
            vector_blur: kernel(vector, "vector_blur", false),
            mosaic_rows: kernel(mosaic, "mosaic_rows", true),
            mosaic_cells: kernel(mosaic, "mosaic_cells", true),
            rays_light: kernel(rays, "lr_light", false),
            rays_gather: kernel(rays, "lr_gather", false),
            rays_combine: kernel(rays, "lr_combine", false),
            flow_in_half_floats: kernel(half_flow, "flow_in_half_floats", true),
            motion_blur: kernel(motion_blur, "motion_blur", false),
            datamosh: kernel(datamosh, "datamosh", false),
            layouts,
            sampler: super::engine::between_texels(ctx),
            aside,
        }
    }

    pub(super) fn run(
        &self,
        ctx: &GpuContext,
        kernel: &Kernel,
        [src, orig, beside]: [&wgpu::Texture; 3],
        dst: &wgpu::Texture,
        params: &[u8],
    ) {
        self.run_with(ctx, kernel, [src, orig, beside, src], dst, params);
    }

    pub(super) fn run_with(
        &self,
        ctx: &GpuContext,
        kernel: &Kernel,
        from: [&wgpu::Texture; 4],
        dst: &wgpu::Texture,
        params: &[u8],
    ) {
        let (w, h) = (dst.width(), dst.height());
        match kernel.fills {
            Fills::Dst => ctx.fills(dst, w, h, &[]),
            Fills::Src => ctx.fills(dst, w, h, &from[..1]),
            Fills::Orig => ctx.fills(dst, w, h, &from[1..2]),
            Fills::Part => {}
        }
        let groups = [w.div_ceil(8), h.div_ceil(8)];
        self.run_over(ctx, kernel, from, dst, params, groups);
    }

    pub(super) fn half_flow(
        &self,
        ctx: &GpuContext,
        flow: &wgpu::Texture,
        any_picture: &wgpu::Texture,
    ) -> wgpu::Texture {
        let (w, h) = (flow.width(), flow.height());
        let out = super::work_texture_as(ctx, w, h, self.aside, "fx-half-flow");
        let from = [any_picture, flow, any_picture];
        self.run(ctx, &self.flow_in_half_floats, from, &out, &[0; 16]);
        out
    }

    pub(super) fn run_over(
        &self,
        ctx: &GpuContext,
        kernel: &Kernel,
        [src, orig, beside, small]: [&wgpu::Texture; 4],
        dst: &wgpu::Texture,
        params: &[u8],
        [across, down]: [u32; 2],
    ) {
        use wgpu::util::DeviceExt;
        let uniform = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-params"),
                contents: params,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let views = [src, orig, dst, beside, small].map(|t| t.create_view(&Default::default()));
        let seen = |binding: u32, at: usize| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(&views[at]),
        };
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fx-sampled"),
            layout: &self.layouts[usize::from(kernel.aside)],
            entries: &[
                seen(0, 0),
                seen(1, 1),
                seen(2, 2),
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniform.as_entire_binding(),
                },
                seen(4, 3),
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                seen(6, 4),
            ],
        });
        let mut enc = ctx.encoder("fx-enc");
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("fx-pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&kernel.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(across, down, 1);
    }
}

impl FxEngine {
    pub(super) fn sampled(&self, ctx: &GpuContext) -> &Sampled {
        self.sampled.get_or_init(|| Sampled::new(ctx))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_kernel_is_made_at_every_colour_depth() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        for bits in [8, 16, 32] {
            ctx.set_working_bits(bits);
            ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
            build(&Sampled::new(&ctx));
            let refused = pollster::block_on(ctx.device.pop_error_scope());
            ctx.set_working_bits(16);
            assert!(refused.is_none(), "{bits}: {}", refused.unwrap());
        }
    }
}
