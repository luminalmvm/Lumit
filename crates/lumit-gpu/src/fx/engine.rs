use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;

use super::{at_depth, EffectPipeline, FxEngine};

type DeferredModule = std::sync::Arc<super::OnFirstUse<wgpu::ShaderModule>>;

pub(super) type Pipeline = super::OnFirstUse<wgpu::ComputePipeline>;
pub(super) fn deferred<T>(
    compile: impl FnOnce() -> T + Send + Sync + 'static,
) -> super::OnFirstUse<T> {
    std::sync::LazyLock::new(Box::new(compile))
}

impl FxEngine {
    pub fn new(ctx: &GpuContext) -> Self {
        let layout = shared_layout(ctx);
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-pl"),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let adjust_layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fx-adjust-layout"),
                entries: &[
                    texture_entry(0),
                    texture_entry(1),
                    texture_entry(2),
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: ctx.working(),
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let adjust_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-adjust-pl"),
                bind_group_layouts: &[&adjust_layout],
                push_constant_ranges: &[],
            });
        // The dominant-motion reduction Motion blur runs first
        // (docs/impl/optical-flow.md §4.5 item 3): the flow field in (0), one
        // texel per tile out (1), the uniform (2). Its own layout because the
        // output must be rgba32float — the tile vectors are compared against an
        // f32 CPU oracle, and the working fp16 format would round them.
        let mb_tile_layout =
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("fx-mb-tile-layout"),
                    entries: &[
                        texture_entry(0),
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::StorageTexture {
                                access: wgpu::StorageTextureAccess::WriteOnly,
                                format: wgpu::TextureFormat::Rgba32Float,
                                view_dimension: wgpu::TextureViewDimension::D2,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });
        let mb_tile_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-mb-tile-pl"),
                bind_group_layouts: &[&mb_tile_layout],
                push_constant_ranges: &[],
            });
        let dof_layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fx-mb-layout"),
                entries: &[
                    texture_entry(0),
                    texture_entry(1),
                    texture_entry(2),
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: ctx.working(),
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    texture_entry(5),
                ],
            });
        let dof_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-mb-pl"),
                bind_group_layouts: &[&dof_layout],
                push_constant_ranges: &[],
            });
        // The LUT lookup's layout: src (0), orig-for-mix (1), the storage
        // output (2), the uniform (3) and — the one thing no other kernel has —
        // the cube as a 3D texture at binding 4 (filterable:false; the shader
        // does its own trilinear via textureLoad, docs/impl/lut.md §3).
        let lut_layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fx-lut-layout"),
                entries: &[
                    texture_entry(0),
                    texture_entry(1),
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: ctx.working(),
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D3,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let lut_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-lut-pl"),
                bind_group_layouts: &[&lut_layout],
                push_constant_ranges: &[],
            });
        // The OCIO effects' layout: src (0), the storage output (1), the
        // kernel's own uniform (2), then the baked table exactly as the colour
        // pipeline binds it - the curve (3) and cube (4), both read by hand and
        // so unfilterable, and the table's params (5).
        let uniform_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let ocio_layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fx-ocio-layout"),
                entries: &[
                    texture_entry(0),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: ctx.working(),
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    uniform_entry(2),
                    texture_entry(3),
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D3,
                            multisampled: false,
                        },
                        count: None,
                    },
                    uniform_entry(5),
                ],
            });
        let ocio_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-ocio-pl"),
                bind_group_layouts: &[&ocio_layout],
                push_constant_ranges: &[],
            });
        // A shared module with several entry points is parsed once, only when
        // the timeline or the warmer asks for its first pipeline.
        let module = |wgsl: &'static str, name: &'static str| -> DeferredModule {
            let device = ctx.device.clone();
            let working = ctx.working();
            std::sync::Arc::new(std::sync::LazyLock::new(Box::new(move || {
                device.own_shader(wgpu::ShaderModuleDescriptor {
                    label: Some(name),
                    source: wgpu::ShaderSource::Wgsl(at_depth(working, wgsl).into()),
                })
            })))
        };
        #[cfg(any(
            target_os = "macos",
            all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
        ))]
        let builtins = std::cell::RefCell::new(Vec::new());
        let pipeline_with = |layout: &wgpu::PipelineLayout,
                             shader: &DeferredModule,
                             name: &'static str,
                             entry: &'static str,
                             zeroed: bool,
                             constants: std::collections::HashMap<String, f64>|
         -> EffectPipeline {
            let (device, layout, shader) = (ctx.device.clone(), layout.clone(), shader.clone());
            let pipeline: EffectPipeline =
                std::sync::Arc::new(std::sync::LazyLock::new(Box::new(move || {
                    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(name),
                        layout: Some(&layout),
                        module: &shader,
                        entry_point: Some(entry),
                        compilation_options: wgpu::PipelineCompilationOptions {
                            constants: &constants,
                            zero_initialize_workgroup_memory: zeroed,
                        },
                        cache: None,
                    })
                })));
            #[cfg(any(
                target_os = "macos",
                all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
            ))]
            builtins.borrow_mut().push(pipeline.clone());
            pipeline
        };
        let pipeline_zeroed = |layout: &wgpu::PipelineLayout,
                               shader: &DeferredModule,
                               name: &'static str,
                               entry: &'static str,
                               zeroed: bool| {
            pipeline_with(layout, shader, name, entry, zeroed, Default::default())
        };
        let pipeline_on = |layout: &wgpu::PipelineLayout,
                           shader: &DeferredModule,
                           name: &'static str,
                           entry: &'static str| {
            pipeline_zeroed(layout, shader, name, entry, true)
        };
        let pipeline = |shader: &DeferredModule, name: &'static str, entry: &'static str| {
            pipeline_on(&pipeline_layout, shader, name, entry)
        };
        let blur_mod = module(include_str!("../fx_blur.wgsl"), "fx-blur");
        let sharpen_mod = module(include_str!("../fx_sharpen.wgsl"), "fx-sharpen");
        let sharpen_simple_mod = module(
            include_str!("../fx_sharpen_simple.wgsl"),
            "fx-sharpen-simple",
        );
        let light_wrap_mod = module(include_str!("../fx_light_wrap.wgsl"), "fx-light-wrap");
        let rgb_split_mod = module(include_str!("../fx_rgbsplit.wgsl"), "fx-rgb-split");
        let spectral_mod = module(include_str!("../fx_spectral.wgsl"), "fx-spectral-split");
        let chromatic_mod = module(
            include_str!("../fx_chromatic.wgsl"),
            "fx-chromatic-aberration",
        );
        let flash_mod = module(include_str!("../fx_flash.wgsl"), "fx-flash");
        let balance_mod = module(
            include_str!("../fx_colourbalance.wgsl"),
            "fx-colour-balance",
        );
        let saturation_mod = module(include_str!("../fx_saturation.wgsl"), "fx-saturation");
        let vibrancy_mod = module(include_str!("../fx_vibrancy.wgsl"), "fx-vibrancy");
        let matte_key_mod = module(include_str!("../fx_matte_key.wgsl"), "fx-matte-key");
        let matte_tidy_mod = module(include_str!("../fx_matte_tidy.wgsl"), "fx-matte-tidy");
        let stroke_mod = module(include_str!("../fx_stroke.wgsl"), "fx-stroke");
        let bevel_mod = module(include_str!("../fx_bevel.wgsl"), "fx-bevel");
        let matte_mask_mod = module(include_str!("../fx_matte_mask.wgsl"), "fx-matte-mask");
        let vignette_mod = module(include_str!("../fx_vignette.wgsl"), "fx-vignette");
        let ground_mod = module(include_str!("../fx_ground.wgsl"), "fx-ground");
        let exposure_mod = module(include_str!("../fx_exposure.wgsl"), "fx-exposure");
        let temperature_mod = module(include_str!("../fx_temperature.wgsl"), "fx-temperature");
        let invert_mod = module(include_str!("../fx_invert.wgsl"), "fx-invert");
        let tint_mod = module(include_str!("../fx_tint.wgsl"), "fx-tint");
        let hue_mod = module(include_str!("../fx_hue.wgsl"), "fx-hue");
        let contrast_mod = module(include_str!("../fx_contrast.wgsl"), "fx-contrast");
        let gamma_mod = module(include_str!("../fx_gamma.wgsl"), "fx-gamma");
        let curves_mod = module(include_str!("../fx_curves.wgsl"), "fx-curves");
        let levels_mod = module(include_str!("../fx_levels.wgsl"), "fx-levels");
        let brightness_mod = module(include_str!("../fx_brightness.wgsl"), "fx-brightness");
        let huesat_mod = module(include_str!("../fx_huesat.wgsl"), "fx-hue-saturation");
        let posterize_mod = module(include_str!("../fx_posterize.wgsl"), "fx-posterize");
        let threshold_mod = module(include_str!("../fx_threshold.wgsl"), "fx-threshold");
        let tritone_mod = module(include_str!("../fx_tritone.wgsl"), "fx-tritone");
        let photo_filter_mod = module(include_str!("../fx_photofilter.wgsl"), "fx-photo-filter");
        let blackwhite_mod = module(include_str!("../fx_blackwhite.wgsl"), "fx-black-and-white");
        let shadow_highlight_mod = module(
            include_str!("../fx_shadowhighlight.wgsl"),
            "fx-shadow-highlight",
        );
        let fill_mod = module(include_str!("../fx_fill.wgsl"), "fx-fill");
        let alpha_box_mod = module(include_str!("../fx_alpha_box.wgsl"), "fx-alpha-box");
        let gradient_mod = module(
            concat!(
                include_str!("../fx_colour_mix.wgsl"),
                include_str!("../fx_gradient.wgsl")
            ),
            "fx-gradient",
        );
        let noise_mod = module(include_str!("../fx_noise.wgsl"), "fx-noise");
        // The noise core is not a kernel: it is prepended to every kernel that
        // reads the noise field, which is WGSL's only way of having a shared
        // module (docs/08 §3.37, §3.38). One twin of `lumit_core::fx::noise`,
        // not one per effect.
        let fractal_noise_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_noise_tiles.wgsl"),
                include_str!("../fx_fractal_noise.wgsl")
            ),
            "fx-fractal-noise",
        );
        let beam_mod = module(include_str!("../fx_beam.wgsl"), "fx-beam");
        let lightning_mod = module(include_str!("../fx_lightning.wgsl"), "fx-lightning");
        let radio_waves_mod = module(include_str!("../fx_radiowaves.wgsl"), "fx-radio-waves");
        let grid_lines_mod = module(include_str!("../fx_gridlines.wgsl"), "fx-grid-lines");
        // Scribble's waver is the shared lattice read as a displacement, so
        // the noise core is prepended exactly as Fractal noise's is.
        let path_draw_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_pathdraw.wgsl")
            ),
            "fx-path-draw",
        );
        // The grain is the shared lattice, so the noise core is prepended
        // exactly as Fractal noise's is.
        let add_grain_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_addgrain.wgsl")
            ),
            "fx-add-grain",
        );
        let turbdisplace_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_noise_tiles.wgsl"),
                include_str!("../fx_turbdisplace.wgsl")
            ),
            "fx-turbulent-displace",
        );
        let tile_mod = module(include_str!("../fx_tile.wgsl"), "fx-tile");
        let offset_mod = module(include_str!("../fx_offset.wgsl"), "fx-offset");
        let mirror_mod = module(include_str!("../fx_mirror.wgsl"), "fx-mirror");
        let film_strip_mod = module(super::film_strip::FLAT, "fx-film-strip");
        let film_sheet_mod = module(super::film_strip::LAID, "fx-film-sheet");
        let film_strip_pack_mod = module(
            include_str!("../fx_film_strip_pack.wgsl"),
            "fx-film-strip-pack",
        );
        let lens_distort_mod = module(include_str!("../fx_lensdistort.wgsl"), "fx-lens-distort");
        let corner_pin_mod = module(include_str!("../fx_cornerpin.wgsl"), "fx-corner-pin");
        let stabilise_mod = module(include_str!("../fx_stabilise.wgsl"), "fx-stabilise");
        let dispmap_mod = module(include_str!("../fx_dispmap.wgsl"), "fx-displacement-map");
        let polar_mod = module(include_str!("../fx_polar.wgsl"), "fx-polar-coordinates");
        let twirl_mod = module(include_str!("../fx_twirl.wgsl"), "fx-twirl");
        let spherize_mod = module(include_str!("../fx_spherize.wgsl"), "fx-spherize");
        let ripple_mod = module(include_str!("../fx_ripple.wgsl"), "fx-ripple");
        let wave_warp_mod = module(include_str!("../fx_wavewarp.wgsl"), "fx-wave-warp");
        let bezier_warp_mod = module(include_str!("../fx_bezierwarp.wgsl"), "fx-bezier-warp");
        let mesh_warp_mod = module(
            concat!(
                include_str!("../fx_meshwarp.wgsl"),
                include_str!("../fx_mesh_sample.wgsl")
            ),
            "fx-mesh-warp",
        );
        let mesh_field_mod = module(
            concat!(
                include_str!("../fx_meshwarp.wgsl"),
                include_str!("../fx_mesh_field.wgsl")
            ),
            "fx-mesh-field",
        );
        let warp_mod = module(include_str!("../fx_warp.wgsl"), "fx-warp");
        let roughen_edges_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_roughenedges.wgsl")
            ),
            "fx-roughen-edges",
        );
        let median_mod = module(include_str!("../fx_median.wgsl"), "fx-median");
        let mosaic_mod = module(include_str!("../fx_mosaic.wgsl"), "fx-mosaic");
        let find_edges_mod = module(include_str!("../fx_findedges.wgsl"), "fx-find-edges");
        let emboss_mod = module(include_str!("../fx_emboss.wgsl"), "fx-emboss");
        let texturize_mod = module(include_str!("../fx_texturize.wgsl"), "fx-texturize");
        let mood_lighting_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_noise_tiles.wgsl"),
                include_str!("../fx_mood_lighting.wgsl")
            ),
            "fx-mood-lighting",
        );
        let broadcast_safe_mod = module(
            include_str!("../fx_broadcastsafe.wgsl"),
            "fx-broadcast-safe",
        );
        let chan_blur_mod = module(include_str!("../fx_chanblur.wgsl"), "fx-channel-blur");
        let drop_shadow_mod = module(include_str!("../fx_dropshadow.wgsl"), "fx-drop-shadow");
        let set_matte_mod = module(include_str!("../fx_setmatte.wgsl"), "fx-set-matte");
        let set_channels_mod = module(include_str!("../fx_setchannels.wgsl"), "fx-set-channels");
        let linear_wipe_mod = module(include_str!("../fx_linearwipe.wgsl"), "fx-linear-wipe");
        let cinematic_bars_mod = module(
            include_str!("../fx_cinematicbars.wgsl"),
            "fx-cinematic-bars",
        );
        let crop_mod = module(include_str!("../fx_crop.wgsl"), "fx-crop");
        let radial_wipe_mod = module(include_str!("../fx_radialwipe.wgsl"), "fx-radial-wipe");
        let venetian_blinds_mod = module(
            include_str!("../fx_venetianblinds.wgsl"),
            "fx-venetian-blinds",
        );
        let iris_wipe_mod = module(include_str!("../fx_iriswipe.wgsl"), "fx-iris-wipe");
        let luma_fade_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_lumafade.wgsl")
            ),
            "fx-luma-fade",
        );
        let srgb_curve_mod = module(include_str!("../fx_srgbcurve.wgsl"), "fx-srgb-curve");
        // The per-card shuffle is the shared hash, so the noise core is
        // prepended exactly as Fractal noise's and Roughen edges' are.
        let card_wipe_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_cardwipe.wgsl")
            ),
            "fx-card-wipe",
        );
        let transform_mod = module(include_str!("../fx_transform.wgsl"), "fx-transform");
        let shake_mb_mod = module(include_str!("../fx_shake_mb.wgsl"), "fx-shake-mb");
        let jolt_mod = module(include_str!("../fx_jolt.wgsl"), "fx-jolt");
        let flicker_mod = module(include_str!("../fx_flicker.wgsl"), "fx-flicker");
        let premultiply_mod = module(include_str!("../fx_premultiply.wgsl"), "fx-premultiply");
        let light_leak_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_light_leak.wgsl")
            ),
            "fx-light-leak",
        );
        let slices_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_slices.wgsl")
            ),
            "fx-slices",
        );
        let glow_mod = module(include_str!("../fx_glow.wgsl"), "fx-glow");
        let block_glitch_mod = module(include_str!("../fx_block_glitch.wgsl"), "fx-block-glitch");
        let shatter_burst_mod =
            module(include_str!("../fx_shatter_burst.wgsl"), "fx-shatter-burst");
        let scanlines_mod = module(include_str!("../fx_scanlines.wgsl"), "fx-scanlines");
        use super::lens_blur::{bind_layout, Slot};
        let echo_layout = bind_layout(
            &ctx.device,
            "fx-echo-layout",
            &[
                (0, Slot::Tex),
                (1, Slot::Tex),
                (2, Slot::Tex),
                (3, Slot::Tex),
                (4, Slot::Tex),
                (5, Slot::Tex),
                (6, Slot::Tex),
                (7, Slot::Store(ctx.working())),
                (8, Slot::Uniform),
            ],
            wgpu::ShaderStages::COMPUTE,
        );
        let echo_pl = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fx-echo-pl"),
                bind_group_layouts: &[&echo_layout],
                push_constant_ranges: &[],
            });
        let echo_mod = module(include_str!("../fx_echo.wgsl"), "fx-echo");
        let vegas_mod = module(include_str!("../fx_vegas.wgsl"), "fx-vegas");
        let mb_tilemax_mod = module(include_str!("../fx_mb_tilemax.wgsl"), "fx-mb-tilemax");
        let accum_shutter_mod =
            module(include_str!("../fx_accum_shutter.wgsl"), "fx-accum-shutter");
        let dof_mod = module(include_str!("../fx_dof.wgsl"), "fx-dof");
        let adjust_mod = module(include_str!("../fx_adjust.wgsl"), "fx-adjust");
        let matte_mix_mod = module(include_str!("../fx_matte_mix.wgsl"), "fx-matte-mix");
        let matte_prepare_mod =
            module(include_str!("../fx_matte_prepare.wgsl"), "fx-matte-prepare");
        // The layer modes' maths is shared with Particulate's Particle blend,
        // so it is prepended the way the noise core is.
        let blend_mix_mod = module(
            concat!(
                include_str!("../fx_blend_core.wgsl"),
                include_str!("../fx_blend_mix.wgsl")
            ),
            "fx-blend-mix",
        );
        let lut_mod = module(include_str!("../fx_lut.wgsl"), "fx-lut");
        // The sampler first, then the kernel - the same prepend the colour
        // pipeline does, so the two compile one sampler.
        let ocio_mod = module(
            concat!(
                include_str!("../ocio_sample.wgsl"),
                include_str!("../fx_ocio.wgsl")
            ),
            "fx-ocio",
        );
        // wgpu zeroes workgroup memory first unless told not to: one thread
        // stores all of it while the rest wait, and FXC takes seconds over it.
        // The blur writes every slot before it reads one.
        let blur = pipeline_zeroed(&pipeline_layout, &blur_mod, "fx-blur", "blur_pass", false);
        let sharpen_unpremultiply = pipeline(&sharpen_mod, "fx-sharpen-un", "unpremultiply");
        let sharpen_combine = pipeline(&sharpen_mod, "fx-sharpen", "sharpen_combine");
        let sharpen_simple = pipeline(&sharpen_simple_mod, "fx-sharpen-simple", "sharpen_simple");
        let light_wrap_pack = pipeline(&light_wrap_mod, "fx-light-wrap-pack", "pack");
        let light_wrap_combine = pipeline(&light_wrap_mod, "fx-light-wrap", "combine");
        let rgb_split = pipeline(&rgb_split_mod, "fx-rgb-split", "rgb_split");
        let spectral_split = pipeline(&spectral_mod, "fx-spectral-split", "spectral_split");
        let chromatic_aberration = pipeline(
            &chromatic_mod,
            "fx-chromatic-aberration",
            "chromatic_aberration",
        );
        let flash = pipeline(&flash_mod, "fx-flash", "flash");
        let colour_balance = pipeline(&balance_mod, "fx-colour-balance", "colour_balance");
        let saturation = pipeline(&saturation_mod, "fx-saturation", "saturate_fx");
        let vibrancy = pipeline(&vibrancy_mod, "fx-vibrancy", "vibrance_fx");
        let matte_key = pipeline(&matte_key_mod, "fx-matte-key", "matte_key");
        let matte_key_screen = pipeline(&matte_key_mod, "fx-matte-key-screen", "matte_key_screen");
        let matte_key_combine =
            pipeline(&matte_key_mod, "fx-matte-key-combine", "matte_key_combine");
        let matte_morph = pipeline(&matte_tidy_mod, "fx-matte-morph", "matte_morph");
        let matte_despot = pipeline(&matte_tidy_mod, "fx-matte-despot", "matte_despot");
        let stroke_morph = pipeline(&stroke_mod, "fx-stroke-morph", "stroke_morph");
        let stroke_combine = pipeline(&stroke_mod, "fx-stroke-combine", "stroke_combine");
        let bevel_nearest = pipeline(&bevel_mod, "fx-bevel-nearest", "bevel_nearest");
        let bevel_ramp = pipeline(&bevel_mod, "fx-bevel-ramp", "bevel_ramp");
        let bevel_shade = pipeline(&bevel_mod, "fx-bevel-shade", "bevel_shade");
        let bevel_combine = pipeline(&bevel_mod, "fx-bevel-combine", "bevel_combine");
        let matte_mask = pipeline(&matte_mask_mod, "fx-matte-mask", "matte_mask");
        let vignette = pipeline(&vignette_mod, "fx-vignette", "vignette");
        let exposure = pipeline(&exposure_mod, "fx-exposure", "exposure");
        let ground = pipeline(&ground_mod, "fx-ground", "ground");
        let temperature = pipeline(&temperature_mod, "fx-temperature", "temperature");
        let invert = pipeline(&invert_mod, "fx-invert", "invert");
        let tint = pipeline(&tint_mod, "fx-tint", "tint");
        let hue_shift = pipeline(&hue_mod, "fx-hue", "hue_shift");
        let contrast = pipeline(&contrast_mod, "fx-contrast", "contrast");
        let gamma = pipeline(&gamma_mod, "fx-gamma", "gamma");
        let curves = pipeline(&curves_mod, "fx-curves", "curves");
        let levels = pipeline(&levels_mod, "fx-levels", "levels");
        let brightness = pipeline(&brightness_mod, "fx-brightness", "brightness");
        let hue_saturation = pipeline(&huesat_mod, "fx-hue-saturation", "hue_saturation");
        let posterize = pipeline(&posterize_mod, "fx-posterize", "posterize");
        let threshold = pipeline(&threshold_mod, "fx-threshold", "threshold");
        let tritone = pipeline(&tritone_mod, "fx-tritone", "tritone");
        let photo_filter = pipeline(&photo_filter_mod, "fx-photo-filter", "photo_filter");
        let black_and_white = pipeline(&blackwhite_mod, "fx-black-and-white", "black_and_white");
        let shadow_highlight = pipeline(
            &shadow_highlight_mod,
            "fx-shadow-highlight",
            "shadow_highlight",
        );
        let fill = pipeline(&fill_mod, "fx-fill", "fill");
        let gradient = pipeline(&gradient_mod, "fx-gradient", "gradient");
        let alpha_box = pipeline(&alpha_box_mod, "fx-alpha-box", "alpha_box");
        let noise = pipeline(&noise_mod, "fx-noise", "noise");
        let fractal =
            |name, entry| pipeline_zeroed(&pipeline_layout, &fractal_noise_mod, name, entry, false);
        let beam = pipeline(&beam_mod, "fx-beam", "beam");
        let lightning = pipeline(&lightning_mod, "fx-lightning", "lightning");
        let radio_waves = pipeline(&radio_waves_mod, "fx-radio-waves", "radio_waves");
        let grid_lines = pipeline(&grid_lines_mod, "fx-grid-lines", "grid_lines");
        let vegas = pipeline_zeroed(&pipeline_layout, &vegas_mod, "fx-vegas", "vegas", false);
        let path_draw = pipeline(&path_draw_mod, "fx-path-draw", "path_draw");
        let add_grain = pipeline_zeroed(
            &pipeline_layout,
            &add_grain_mod,
            "fx-add-grain",
            "add_grain",
            false,
        );
        let turbulent_displace = pipeline_zeroed(
            &pipeline_layout,
            &turbdisplace_mod,
            "fx-turbulent-displace",
            "turbulent_displace",
            false,
        );
        let tile = pipeline(&tile_mod, "fx-tile", "tile");
        let offset = pipeline(&offset_mod, "fx-offset", "offset");
        let mirror = pipeline(&mirror_mod, "fx-mirror", "mirror");
        let film_strip = pipeline(&film_strip_mod, "fx-film-strip", "film_strip");
        let film_sheet = pipeline(&film_sheet_mod, "fx-film-sheet", "film_sheet");
        let film_strip_pack = pipeline(
            &film_strip_pack_mod,
            "fx-film-strip-pack",
            "film_strip_pack",
        );
        let lens_distort = pipeline(&lens_distort_mod, "fx-lens-distort", "lens_distort");
        let corner_pin = pipeline(&corner_pin_mod, "fx-corner-pin", "corner_pin");
        let stabilise = pipeline(&stabilise_mod, "fx-stabilise", "stabilise");
        let stabilise_fill = pipeline(&stabilise_mod, "fx-stabilise-fill", "stabilise_fill");
        let displacement_map = pipeline(&dispmap_mod, "fx-displacement-map", "displacement_map");
        let polar_coordinates = pipeline(&polar_mod, "fx-polar-coordinates", "polar_coordinates");
        let twirl = pipeline(&twirl_mod, "fx-twirl", "twirl");
        let spherize = pipeline(&spherize_mod, "fx-spherize", "spherize");
        let ripple = pipeline(&ripple_mod, "fx-ripple", "ripple");
        let wave_warp = pipeline(&wave_warp_mod, "fx-wave-warp", "wave_warp");
        let bezier_warp = pipeline(&bezier_warp_mod, "fx-bezier-warp", "bezier_warp");
        let mesh_warp = pipeline(&mesh_warp_mod, "fx-mesh-warp", "mesh_warp");
        let warp = pipeline(&warp_mod, "fx-warp", "warp");
        let roughen_edges = pipeline(&roughen_edges_mod, "fx-roughen-edges", "roughen_edges");
        let median = pipeline(&median_mod, "fx-median", "median");
        let mosaic = pipeline(&mosaic_mod, "fx-mosaic", "mosaic");
        let find_edges = pipeline(&find_edges_mod, "fx-find-edges", "find_edges");
        let emboss = pipeline(&emboss_mod, "fx-emboss", "emboss");
        let texturize = pipeline(&texturize_mod, "fx-texturize", "texturize");
        let mood_lighting = pipeline_zeroed(
            &pipeline_layout,
            &mood_lighting_mod,
            "fx-mood-lighting",
            "mood_lighting",
            false,
        );
        let broadcast_safe = pipeline(&broadcast_safe_mod, "fx-broadcast-safe", "broadcast_safe");
        let channel_blur = pipeline(&chan_blur_mod, "fx-channel-blur", "channel_blur");
        let drop_shadow = pipeline(&drop_shadow_mod, "fx-drop-shadow", "drop_shadow");
        let set_matte = pipeline(&set_matte_mod, "fx-set-matte", "set_matte");
        let set_channels = pipeline(&set_channels_mod, "fx-set-channels", "set_channels");
        let linear_wipe = pipeline(&linear_wipe_mod, "fx-linear-wipe", "linear_wipe");
        let cinematic_bars = pipeline(&cinematic_bars_mod, "fx-cinematic-bars", "cinematic_bars");
        let crop = pipeline(&crop_mod, "fx-crop", "crop");
        let radial_wipe = pipeline(&radial_wipe_mod, "fx-radial-wipe", "radial_wipe");
        let venetian_blinds = pipeline(
            &venetian_blinds_mod,
            "fx-venetian-blinds",
            "venetian_blinds",
        );
        let iris_wipe = pipeline(&iris_wipe_mod, "fx-iris-wipe", "iris_wipe");
        let card_wipe = pipeline(&card_wipe_mod, "fx-card-wipe", "card_wipe");
        let luma_fade = pipeline(&luma_fade_mod, "fx-luma-fade", "luma_fade");
        let srgb_curve = pipeline(&srgb_curve_mod, "fx-srgb-curve", "srgb_curve");
        let transform = pipeline(&transform_mod, "fx-transform", "transform");
        let shake_mb = pipeline(&shake_mb_mod, "fx-shake-mb", "shake_mb");
        let jolt = pipeline(&jolt_mod, "fx-jolt", "jolt");
        let light_leak = pipeline_zeroed(
            &pipeline_layout,
            &light_leak_mod,
            "fx-light-leak",
            "light_leak",
            false,
        );
        let flicker = pipeline(&flicker_mod, "fx-flicker", "flicker");
        let premultiply = pipeline(&premultiply_mod, "fx-premultiply", "premultiply");
        let slices = pipeline(&slices_mod, "fx-slices", "slices");
        let glow_bright = pipeline(&glow_mod, "fx-glow-bright", "glow_bright");
        let glow_combine = pipeline(&glow_mod, "fx-glow", "glow_combine");
        let block_glitch = pipeline(&block_glitch_mod, "fx-block-glitch", "block_glitch");
        let shatter_burst = pipeline(&shatter_burst_mod, "fx-shatter-burst", "shatter_burst");
        let scanlines = pipeline(&scanlines_mod, "fx-scanlines", "scanlines");
        let echo = pipeline_on(&echo_pl, &echo_mod, "fx-echo", "echo");
        let accum_shutter = pipeline(&accum_shutter_mod, "fx-accum-shutter", "accum_shutter");
        let time_loop = pipeline_on(&echo_pl, &echo_mod, "fx-time-loop", "time_loop");
        let kaleidoscope_mod = module(include_str!("../fx_kaleidoscope.wgsl"), "fx-kaleidoscope");
        let mb_tilemax = pipeline_zeroed(
            &mb_tile_pl,
            &mb_tilemax_mod,
            "fx-mb-tilemax",
            "mb_tilemax",
            false,
        );
        // The supplied Motion vectors layer read as a flow field: the
        // same layout, since it is also "a picture in, an rgba32float field
        // out", and so no seam of its own.
        let mb_vectors = pipeline_on(&mb_tile_pl, &mb_tilemax_mod, "fx-mb-vectors", "mb_vectors");
        let dof = std::array::from_fn(|version| {
            let fixed = super::dof::constants(version);
            pipeline_with(&dof_pl, &dof_mod, "fx-dof", "dof", false, fixed)
        });
        let adjust = pipeline_on(&adjust_pl, &adjust_mod, "fx-adjust", "adjust_blend");
        // The generic Matte dissolve. Same three-sampled-inputs shape
        // as the adjustment blend, so it borrows that layout rather than
        // declaring an identical one.
        let matte_mix = pipeline_on(&adjust_pl, &matte_mix_mod, "fx-matte-mix", "matte_mix");
        // The seam's two passes, on the same layout for the same reason.
        let matte_prepare = pipeline_on(
            &adjust_pl,
            &matte_prepare_mod,
            "fx-matte-prepare",
            "matte_prepare",
        );
        let blend_mix = pipeline_on(&adjust_pl, &blend_mix_mod, "fx-blend-mix", "blend_mix");
        let lut = pipeline_on(&lut_pl, &lut_mod, "fx-lut", "lut_apply");
        let ocio = pipeline_on(&ocio_pl, &ocio_mod, "fx-ocio", "ocio_effect");
        let lens_flare = super::lens_flare::LazyFlare::new(ctx);
        Self {
            points_field: super::points_field::PointsFieldPipelines::deferred(ctx),
            particulate: super::particulate::pipelines::ParticulatePipelines::deferred(ctx),
            lens_flare,
            kept: Default::default(),
            blur,
            sampled: Default::default(),
            sharpen_unpremultiply,
            sharpen_combine,
            sharpen_simple,
            light_wrap_pack,
            light_wrap_combine,
            rgb_split,
            spectral_split,
            chromatic_aberration,
            flash,
            colour_balance,
            saturation,
            vibrancy,
            matte_key,
            matte_key_screen,
            matte_key_combine,
            matte_morph,
            matte_despot,
            stroke_morph,
            stroke_combine,
            bevel_nearest,
            bevel_ramp,
            bevel_shade,
            bevel_combine,
            matte_mask,
            vignette,
            exposure,
            lighting: std::sync::Arc::new(super::lighting::LightingFx::deferred(ctx)),
            haze: Default::default(),
            cloud: Default::default(),
            ground,
            temperature,
            invert,
            tint,
            hue_shift,
            contrast,
            gamma,
            curves,
            levels,
            brightness,
            hue_saturation,
            posterize,
            threshold,
            tritone,
            photo_filter,
            black_and_white,
            shadow_highlight,
            fill,
            gradient,
            alpha_box,
            noise,
            fractal_noise: fractal("fx-fractal-noise", "fractal_noise"),
            fractal_shaped: fractal("fx-fractal-shaped", "fractal_shaped"),
            fractal_alone: fractal("fx-fractal-alone", "fractal_alone"),
            fractal_tiles: fractal("fx-fractal-tiles", "fractal_tiles"),
            beam,
            lightning,
            radio_waves,
            grid_lines,
            vegas,
            path_draw,
            add_grain,
            turbulent_displace,
            tile,
            offset,
            mirror,
            film_strip,
            film_sheet,
            film_strip_pack,
            lens_distort,
            corner_pin,
            stabilise,
            stabilise_fill,
            displacement_map,
            polar_coordinates,
            twirl,
            spherize,
            ripple,
            wave_warp,
            bezier_warp,
            mesh_warp,
            mesh_field: pipeline_on(&mb_tile_pl, &mesh_field_mod, "fx-mesh-field", "mesh_field"),
            mesh_sample: pipeline(&mesh_warp_mod, "fx-mesh-sample", "mesh_sample"),
            mesh_fields: Default::default(),
            warp,
            roughen_edges,
            median,
            median_net: Default::default(),
            mosaic,
            mosaic_lay: pipeline(&mosaic_mod, "fx-mosaic-lay", "mosaic_lay"),
            find_edges,
            emboss,
            texturize,
            mood_lighting,
            broadcast_safe,
            channel_blur,
            drop_shadow,
            set_matte,
            set_channels,
            linear_wipe,
            crop,
            cinematic_bars,
            radial_wipe,
            venetian_blinds,
            iris_wipe,
            card_wipe,
            luma_fade,
            srgb_curve,
            transform,
            shake_mb,
            jolt,
            light_leak,
            flicker,
            premultiply,
            slices,
            glow_bright,
            glow_combine,
            block_glitch,
            scanlines,
            echo,
            echo_layout,
            accum_shutter,
            time_loop,
            headroom: None,
            mb_tilemax,
            mb_vectors,
            dof,
            dof_taps: pipeline_on(&dof_pl, &dof_mod, "fx-dof-taps", "dof_taps"),
            adjust,
            matte_mix,
            matte_prepare,
            blend_mix,
            lut,
            ocio,
            custom_shader: super::custom_shader::CustomShaderPipelines::new(ctx),
            lens_blur: super::lens_blur_warm::LazyLensBlur::spawn(ctx),
            lens_blur_bakes: Default::default(),
            camera_sensor: Default::default(),
            lens_aberrations: Default::default(),
            lens_dirt: Default::default(),
            lens_scatter: Default::default(),
            lens_warp: Default::default(),
            holographic_foil: Default::default(),
            shatter_burst,
            tv_signal: Default::default(),
            minimax: Default::default(),
            hologram: Default::default(),
            film: Default::default(),
            grade: Default::default(),
            correction: Default::default(),
            particulate_scene: Default::default(),
            particulate_sim: Default::default(),
            smoke: Default::default(),
            depth_points: Default::default(),
            depth_in_scene: Default::default(),
            sprite_flare: Default::default(),
            energy_line: Default::default(),
            turbiniu: Default::default(),
            audio_spectrum: Default::default(),
            mesh: Default::default(),
            environment: Default::default(),
            layout,
            between_texels: between_texels(ctx),
            adjust_layout,
            dof_layout,
            mb_tile_layout,
            kaleidoscope: pipeline(&kaleidoscope_mod, "fx-kaleidoscope", "kaleidoscope"),
            lut_layout,
            ocio_layout,
            #[cfg(any(
                target_os = "macos",
                all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
            ))]
            builtins: builtins.into_inner(),
        }
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(super) fn shared_layout(ctx: &GpuContext) -> wgpu::BindGroupLayout {
    ctx.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    ..texture_entry(0)
                },
                texture_entry(1),
                // The generic Matte at binding 4, below. It is on
                // the SHARED layout rather than a layout of its own because
                // a kernel need not use every binding its pipeline layout
                // declares — so the two kernels that read a matte get one,
                // the twenty that do not are unchanged, and there is no
                // second bind-group shape to keep in step.
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: ctx.working(),
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(4),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        })
}

pub(super) fn between_texels(ctx: &GpuContext) -> wgpu::Sampler {
    ctx.device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("fx-between-texels"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    })
}

impl GpuContext {
    /// For a kernel that fills the shared memory it reads. Clearing it first
    /// slows every tile.
    pub(super) fn compute_pipeline_uncleared(
        &self,
        label: &str,
        layout: Option<&wgpu::PipelineLayout>,
        module: &wgpu::ShaderModule,
        entry: &str,
    ) -> wgpu::ComputePipeline {
        self.device
            .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout,
                module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            })
    }
}
