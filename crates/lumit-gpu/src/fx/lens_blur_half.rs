use crate::GpuContext;

use super::lens_blur::{scratch, LensBlurFx, GATHER_MAX_SAMPLES, GATHER_SAMPLES_PER_SUBMIT, TILE};

const LEVELS: u32 = 5;
const MASK_TILE: u32 = 32;

fn pyramid(
    ctx: &GpuContext,
    w: u32,
    h: u32,
    levels: u32,
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::Texture {
    ctx.charge_vram(crate::texture_bytes(format, w, h) * 4 / 3);
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn level(t: &wgpu::Texture, l: u32) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: l,
        mip_level_count: Some(1),
        ..Default::default()
    })
}

type Run<'a> =
    &'a dyn Fn(&mut wgpu::CommandEncoder, &wgpu::ComputePipeline, &wgpu::BindGroup, u32, u32);

#[allow(clippy::too_many_arguments)]
pub(super) fn reduced(
    fx: &LensBlurFx,
    ctx: &GpuContext,
    (w, h): (u32, u32),
    full: &wgpu::Buffer,
    [v_src, v_info]: [&wgpu::TextureView; 2],
    bind: &super::lens_blur_rays::Bind<'_>,
    run: Run<'_>,
) -> [wgpu::Texture; 2] {
    use wgpu::BindingResource::TextureView as T;
    use wgpu::TextureFormat as F;
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let levels = LEVELS.min(32 - hw.min(hh).max(1).leading_zeros());
    let src = pyramid(ctx, hw, hh, levels, F::Rgba16Float, "fx-lens-blur-half-src");
    let info = pyramid(
        ctx,
        hw,
        hh,
        levels,
        F::Rgba16Float,
        "fx-lens-blur-half-info",
    );
    let down = bind(
        &fx.half_down.0,
        &[
            (0, T(v_src)),
            (4, T(v_info)),
            (8, T(&level(&src, 0))),
            (2, T(&level(&info, 0))),
            (3, full.as_entire_binding()),
        ],
    );
    let mut enc = ctx.encoder("fx-lens-blur-reduced");
    run(&mut enc, &fx.half_down.1, &down, hw, hh);
    for l in 1..levels {
        let group = bind(
            &fx.half_mip.0,
            &[
                (9, T(&level(&src, l - 1))),
                (4, T(&level(&info, l - 1))),
                (8, T(&level(&src, l))),
                (2, T(&level(&info, l))),
            ],
        );
        run(
            &mut enc,
            &fx.half_mip.1,
            &group,
            (hw >> l).max(1),
            (hh >> l).max(1),
        );
    }
    [src, info]
}

pub(super) fn highlights(
    fx: &LensBlurFx,
    ctx: &GpuContext,
    (w, h): (u32, u32),
    full: &wgpu::Buffer,
    [v_src, v_info]: [&wgpu::TextureView; 2],
    bind: &super::lens_blur_rays::Bind<'_>,
) -> wgpu::Texture {
    use wgpu::BindingResource::TextureView as T;
    let (mw, mh) = (w.div_ceil(MASK_TILE), h.div_ceil(MASK_TILE));
    let mask = scratch(
        ctx,
        mw,
        mh,
        wgpu::TextureFormat::R32Float,
        wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        "fx-lens-blur-sprite-mask",
    );
    let group = bind(
        &fx.sprite_mask.0,
        &[
            (0, T(v_src)),
            (4, T(v_info)),
            (43, T(&mask.create_view(&Default::default()))),
            (3, full.as_entire_binding()),
        ],
    );
    let mut enc = ctx.encoder("fx-lens-blur-sprite-mask");
    let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
        label: Some("fx-lens-blur-sprite-mask"),
        timestamp_writes: None,
    });
    pass.set_pipeline(&fx.sprite_mask.1);
    pass.set_bind_group(0, &group, &[]);
    pass.dispatch_workgroups(mw, mh, 1);
    drop(pass);
    drop(enc);
    mask
}

#[allow(clippy::too_many_arguments)]
pub(super) fn gather(
    fx: &LensBlurFx,
    ctx: &GpuContext,
    w: u32,
    h: u32,
    quality: u32,
    full: &wgpu::Buffer,
    half: &wgpu::Buffer,
    [v_src, v_depth, v_info, v_atlas, v_smoothed, v_aperture, v_both]: [&wgpu::TextureView; 7],
    bind: &super::lens_blur_rays::Bind<'_>,
    run: Run<'_>,
) {
    use wgpu::util::DeviceExt;
    use wgpu::BindingResource::TextureView as T;
    use wgpu::TextureFormat as F;
    use wgpu::TextureUsages as U;
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let (tw, th) = (hw.div_ceil(TILE), hh.div_ceil(TILE));
    let tex = |w, h, format, label| {
        scratch(
            ctx,
            w,
            h,
            format,
            U::STORAGE_BINDING | U::TEXTURE_BINDING,
            label,
        )
    };
    let [src, info] = reduced(fx, ctx, (w, h), full, [v_src, v_info], bind, run);
    let tiles = tex(tw, th, F::R32Float, "fx-lens-blur-half-tiles");
    let reach = tex(tw, th, F::R32Float, "fx-lens-blur-half-reach");
    let acc = tex(hw, hh, F::Rgba16Float, "fx-lens-blur-half-acc");
    let smoothed = tex(hw, hh, F::Rgba16Float, "fx-lens-blur-half-smoothed");
    let view = |t: &wgpu::Texture| t.create_view(&Default::default());
    let (vs, vi, vt, vr, va, vm) = (
        view(&src),
        view(&info),
        view(&tiles),
        view(&reach),
        view(&acc),
        view(&smoothed),
    );
    let (fu, hu) = (full.as_entire_binding(), half.as_entire_binding());
    let tile = bind(&fx.tiles.0, &[(4, T(&vi)), (5, T(&vt)), (3, hu.clone())]);
    let dilate = bind(&fx.dilate.0, &[(6, T(&vt)), (5, T(&vr)), (3, hu.clone())]);
    let smooth = bind(
        &fx.smooth.0,
        &[(4, T(&vi)), (9, T(&va)), (8, T(&vm)), (3, hu.clone())],
    );
    let up = bind(
        &fx.half_up.0,
        &[
            (0, T(v_src)),
            (4, T(v_info)),
            (9, T(&vm)),
            (40, T(&vs)),
            (41, T(&vi)),
            (8, T(v_smoothed)),
            (3, fu.clone()),
        ],
    );
    let mut enc = ctx.encoder("fx-lens-blur-half");
    run(&mut enc, &fx.tiles.1, &tile, tw * 8, th * 8);
    run(&mut enc, &fx.dilate.1, &dilate, tw, th);
    drop(enc);
    let per = GATHER_SAMPLES_PER_SUBMIT / (u64::from(hw) * GATHER_MAX_SAMPLES).max(1);
    let rows = (u32::try_from(per).unwrap_or(u32::MAX) / 8 * 8).clamp(8, hh.max(8));
    for y in (0..hh).step_by(rows as usize) {
        let part = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-lens-blur-part"),
                contents: bytemuck::cast_slice(&[y, quality, 0u32, 0]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let group = bind(
            &fx.gather.0,
            &[
                (0, T(&vs)),
                (1, T(v_depth)),
                (4, T(&vi)),
                (6, T(&vr)),
                (7, T(v_atlas)),
                (8, T(&va)),
                (3, hu.clone()),
                (12, part.as_entire_binding()),
                (44, T(v_aperture)),
                (45, wgpu::BindingResource::Sampler(&fx.smoothly)),
                (47, T(v_both)),
                (49, T(v_both)),
            ],
        );
        let mut enc = ctx.encoder("fx-lens-blur-half-gather");
        run(&mut enc, &fx.gather_half, &group, hw, rows.min(hh - y));
        drop(enc);
        ctx.flush();
    }
    let mut enc = ctx.encoder("fx-lens-blur-half-up");
    run(&mut enc, &fx.smooth.1, &smooth, hw, hh);
    run(&mut enc, &fx.half_up.1, &up, w, h);
}
