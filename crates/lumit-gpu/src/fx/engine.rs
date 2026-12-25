use crate::{GpuContext, OwnShaders};

use super::lens_blur::{bind_layout, Slot};
use super::FxEngine;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

type Compile<T> = Box<dyn FnOnce() -> T + Send + Sync>;
pub(super) type Deferred<T> = LazyLock<T, Compile<T>>;
type Shader = Arc<Deferred<wgpu::ShaderModule>>;
pub(super) type Pipeline = Deferred<wgpu::ComputePipeline>;
pub(super) type Ahead = Arc<dyn Fn() + Send + Sync>;

pub(super) fn deferred<T>(compile: impl FnOnce() -> T + Send + Sync + 'static) -> Deferred<T> {
    LazyLock::new(Box::new(compile))
}

impl FxEngine {
    pub fn new(ctx: &GpuContext) -> Self {
        let lighting = super::lighting::LightingFx::deferred(ctx);
        let layout = shared_layout(ctx);
        let pipeline_layout = ctx.effect_layout("fx-pl", &[&layout]);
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
        let adjust_pl = ctx.effect_layout("fx-adjust-pl", &[&adjust_layout]);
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
        let mb_tile_pl = ctx.effect_layout("fx-mb-tile-pl", &[&mb_tile_layout]);
        // Depth of field's layout: three sampled inputs, the storage output (3)
        // and the uniform (4).
        let mb_layout = ctx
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
        let mb_pl = ctx.effect_layout("fx-mb-pl", &[&mb_layout]);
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
        let echo_pl = ctx.effect_layout("fx-echo-pl", &[&echo_layout]);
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
        let lut_pl = ctx.effect_layout("fx-lut-pl", &[&lut_layout]);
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
        let ocio_pl = ctx.effect_layout("fx-ocio-pl", &[&ocio_layout]);
        let module = |wgsl: &'static str, name: &'static str| -> Shader {
            let device = ctx.device.clone();
            let working = ctx.working();
            Arc::new(deferred(move || {
                device.own_shader(wgpu::ShaderModuleDescriptor {
                    label: Some(name),
                    source: wgpu::ShaderSource::Wgsl(super::at_depth(working, wgsl)),
                })
            }))
        };
        // Compiling the kernels is nearly all of what building the engine
        // costs. Each pipeline compiles on first use and shares its
        // module with the other entry points in the same shader.
        let kernels = std::cell::RefCell::new(Vec::<Ahead>::new());
        let pipeline_with = |layout: &wgpu::PipelineLayout,
                             shader: &Shader,
                             name: &'static str,
                             entry: &'static str,
                             zeroed: bool,
                             constants: HashMap<String, f64>| {
            let (device, layout, shader, cache) = (
                ctx.device.clone(),
                layout.clone(),
                shader.clone(),
                ctx.pipeline_cache().cloned(),
            );
            let make = Arc::new(move || {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: Some(&layout),
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        zero_initialize_workgroup_memory: zeroed,
                        constants: &constants,
                    },
                    cache: cache.as_ref(),
                })
            });
            let ahead = Arc::clone(&make);
            kernels.borrow_mut().push(Arc::new(move || drop(ahead())));
            deferred(move || make())
        };
        let pipeline_zeroed = |layout: &wgpu::PipelineLayout,
                               shader: &Shader,
                               name: &'static str,
                               entry: &'static str,
                               zeroed: bool| {
            pipeline_with(layout, shader, name, entry, zeroed, HashMap::new())
        };
        let pipeline_on = |layout: &wgpu::PipelineLayout,
                           shader: &Shader,
                           name: &'static str,
                           entry: &'static str| {
            pipeline_zeroed(layout, shader, name, entry, true)
        };
        let pipeline = |shader: &Shader, name: &'static str, entry: &'static str| {
            pipeline_on(&pipeline_layout, shader, name, entry)
        };
        let uncleared = |shader: &Shader, name: &'static str, entry: &'static str| {
            pipeline_zeroed(&pipeline_layout, shader, name, entry, false)
        };
        macro_rules! kernel {
            ($file:literal, $name:literal, $entry:literal) => {
                pipeline(
                    &module(include_str!(concat!("../fx_", $file, ".wgsl")), $name),
                    $name,
                    $entry,
                )
            };
        }
        let blur_mod = module(include_str!("../fx_blur.wgsl"), "fx-blur");
        let sharpen_mod = module(include_str!("../fx_sharpen.wgsl"), "fx-sharpen");
        let light_wrap_mod = module(include_str!("../fx_light_wrap.wgsl"), "fx-light-wrap");
        let matte_key_mod = module(include_str!("../fx_matte_key.wgsl"), "fx-matte-key");
        let matte_tidy_mod = module(include_str!("../fx_matte_tidy.wgsl"), "fx-matte-tidy");
        let mosaic_mod = module(include_str!("../fx_mosaic.wgsl"), "fx-mosaic");
        let stroke_mod = module(include_str!("../fx_stroke.wgsl"), "fx-stroke");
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
        let stabilise_mod = module(include_str!("../fx_stabilise.wgsl"), "fx-stabilise");
        let roughen_edges_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_roughenedges.wgsl")
            ),
            "fx-roughen-edges",
        );
        let mood_lighting_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_noise_tiles.wgsl"),
                include_str!("../fx_mood_lighting.wgsl")
            ),
            "fx-mood-lighting",
        );
        let luma_fade_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_lumafade.wgsl")
            ),
            "fx-luma-fade",
        );
        // The per-card shuffle is the shared hash, so the noise core is
        // prepended exactly as Fractal noise's and Roughen edges' are.
        let card_wipe_mod = module(
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_cardwipe.wgsl")
            ),
            "fx-card-wipe",
        );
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
        let echo_mod = module(include_str!("../fx_echo.wgsl"), "fx-echo");
        let vegas_mod = module(include_str!("../fx_vegas.wgsl"), "fx-vegas");
        let mb_tilemax_mod = module(include_str!("../fx_mb_tilemax.wgsl"), "fx-mb-tilemax");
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
        let lens_flare = super::lens_flare::LazyFlare::spawn(ctx);
        // Particulate (docs/08 §3.86): four compute passes and one instanced
        // draw off one module, so the closed forms and the quad that shows them
        // are read from one file (docs/impl/particulate.md §6).
        let particles = {
            let device = ctx.device.clone();
            let working = ctx.working();
            let shader = module(
                concat!(
                    include_str!("../fx_noise_core.wgsl"),
                    include_str!("../fx_blend_core.wgsl"),
                    include_str!("../fx_particulate.wgsl")
                ),
                "fx-particulate",
            );
            let make = Arc::new(move || {
                super::particulate_pipes::ParticulatePipelines::new(&device, working, &shader)
            });
            let ahead = Arc::clone(&make);
            kernels.borrow_mut().push(Arc::new(move || drop(ahead())));
            deferred(move || make())
        };
        Self {
            points_field: Default::default(),
            particles,
            lens_flare,
            kept: Default::default(),
            headroom: None,
            // wgpu zeroes workgroup memory first unless told not to: one thread
            // stores all of it while the rest wait, and FXC takes seconds over it.
            // The blur writes every slot before it reads one.
            blur: uncleared(&blur_mod, "fx-blur", "blur_pass"),
            sampled: Default::default(),
            sharpen_unpremultiply: pipeline(&sharpen_mod, "fx-sharpen-un", "unpremultiply"),
            sharpen_combine: pipeline(&sharpen_mod, "fx-sharpen", "sharpen_combine"),
            sharpen_simple: kernel!("sharpen_simple", "fx-sharpen-simple", "sharpen_simple"),
            light_wrap_pack: pipeline(&light_wrap_mod, "fx-light-wrap-pack", "pack"),
            light_wrap_combine: pipeline(&light_wrap_mod, "fx-light-wrap", "combine"),
            rgb_split: kernel!("rgbsplit", "fx-rgb-split", "rgb_split"),
            spectral_split: kernel!("spectral", "fx-spectral-split", "spectral_split"),
            chromatic_aberration: kernel!(
                "chromatic",
                "fx-chromatic-aberration",
                "chromatic_aberration"
            ),
            flash: kernel!("flash", "fx-flash", "flash"),
            colour_balance: kernel!("colourbalance", "fx-colour-balance", "colour_balance"),
            saturation: kernel!("saturation", "fx-saturation", "saturate_fx"),
            vibrancy: kernel!("vibrancy", "fx-vibrancy", "vibrance_fx"),
            matte_key: pipeline(&matte_key_mod, "fx-matte-key", "matte_key"),
            matte_key_screen: pipeline(&matte_key_mod, "fx-matte-key-screen", "matte_key_screen"),
            matte_key_combine: pipeline(
                &matte_key_mod,
                "fx-matte-key-combine",
                "matte_key_combine",
            ),
            matte_morph: pipeline(&matte_tidy_mod, "fx-matte-morph", "matte_morph"),
            matte_despot: pipeline(&matte_tidy_mod, "fx-matte-despot", "matte_despot"),
            stroke_morph: pipeline(&stroke_mod, "fx-stroke-morph", "stroke_morph"),
            stroke_combine: pipeline(&stroke_mod, "fx-stroke-combine", "stroke_combine"),
            matte_mask: kernel!("matte_mask", "fx-matte-mask", "matte_mask"),
            vignette: kernel!("vignette", "fx-vignette", "vignette"),
            exposure: kernel!("exposure", "fx-exposure", "exposure"),
            lighting,
            haze: Default::default(),
            cloud: Default::default(),
            ground: kernel!("ground", "fx-ground", "ground"),
            temperature: kernel!("temperature", "fx-temperature", "temperature"),
            invert: kernel!("invert", "fx-invert", "invert"),
            tint: kernel!("tint", "fx-tint", "tint"),
            hue_shift: kernel!("hue", "fx-hue", "hue_shift"),
            contrast: kernel!("contrast", "fx-contrast", "contrast"),
            gamma: kernel!("gamma", "fx-gamma", "gamma"),
            curves: kernel!("curves", "fx-curves", "curves"),
            levels: kernel!("levels", "fx-levels", "levels"),
            brightness: kernel!("brightness", "fx-brightness", "brightness"),
            hue_saturation: kernel!("huesat", "fx-hue-saturation", "hue_saturation"),
            posterize: kernel!("posterize", "fx-posterize", "posterize"),
            threshold: kernel!("threshold", "fx-threshold", "threshold"),
            tritone: kernel!("tritone", "fx-tritone", "tritone"),
            photo_filter: kernel!("photofilter", "fx-photo-filter", "photo_filter"),
            black_and_white: kernel!("blackwhite", "fx-black-and-white", "black_and_white"),
            shadow_highlight: kernel!("shadowhighlight", "fx-shadow-highlight", "shadow_highlight"),
            fill: kernel!("fill", "fx-fill", "fill"),
            gradient: pipeline(
                &module(
                    concat!(
                        include_str!("../fx_colour_mix.wgsl"),
                        include_str!("../fx_gradient.wgsl")
                    ),
                    "fx-gradient",
                ),
                "fx-gradient",
                "gradient",
            ),
            noise: kernel!("noise", "fx-noise", "noise"),
            fractal_noise: uncleared(&fractal_noise_mod, "fx-fractal-noise", "fractal_noise"),
            fractal_shaped: uncleared(&fractal_noise_mod, "fx-fractal-shaped", "fractal_shaped"),
            fractal_tiles: uncleared(&fractal_noise_mod, "fx-fractal-tiles", "fractal_tiles"),
            beam: kernel!("beam", "fx-beam", "beam"),
            lightning: kernel!("lightning", "fx-lightning", "lightning"),
            radio_waves: kernel!("radiowaves", "fx-radio-waves", "radio_waves"),
            grid_lines: kernel!("gridlines", "fx-grid-lines", "grid_lines"),
            vegas: uncleared(&vegas_mod, "fx-vegas", "vegas"),
            path_draw: pipeline(&path_draw_mod, "fx-path-draw", "path_draw"),
            add_grain: uncleared(&add_grain_mod, "fx-add-grain", "add_grain"),
            turbulent_displace: uncleared(
                &turbdisplace_mod,
                "fx-turbulent-displace",
                "turbulent_displace",
            ),
            tile: kernel!("tile", "fx-tile", "tile"),
            offset: kernel!("offset", "fx-offset", "offset"),
            mirror: kernel!("mirror", "fx-mirror", "mirror"),
            kaleidoscope: kernel!("kaleidoscope", "fx-kaleidoscope", "kaleidoscope"),
            lens_distort: kernel!("lensdistort", "fx-lens-distort", "lens_distort"),
            corner_pin: kernel!("cornerpin", "fx-corner-pin", "corner_pin"),
            stabilise: pipeline(&stabilise_mod, "fx-stabilise", "stabilise"),
            stabilise_fill: pipeline(&stabilise_mod, "fx-stabilise-fill", "stabilise_fill"),
            displacement_map: kernel!("dispmap", "fx-displacement-map", "displacement_map"),
            polar_coordinates: kernel!("polar", "fx-polar-coordinates", "polar_coordinates"),
            twirl: kernel!("twirl", "fx-twirl", "twirl"),
            spherize: kernel!("spherize", "fx-spherize", "spherize"),
            ripple: kernel!("ripple", "fx-ripple", "ripple"),
            wave_warp: kernel!("wavewarp", "fx-wave-warp", "wave_warp"),
            bezier_warp: kernel!("bezierwarp", "fx-bezier-warp", "bezier_warp"),
            mesh_warp: kernel!("meshwarp", "fx-mesh-warp", "mesh_warp"),
            warp: kernel!("warp", "fx-warp", "warp"),
            roughen_edges: pipeline(&roughen_edges_mod, "fx-roughen-edges", "roughen_edges"),
            median: kernel!("median", "fx-median", "median"),
            mosaic: pipeline(&mosaic_mod, "fx-mosaic", "mosaic"),
            mosaic_lay: pipeline(&mosaic_mod, "fx-mosaic-lay", "mosaic_lay"),
            find_edges: kernel!("findedges", "fx-find-edges", "find_edges"),
            emboss: kernel!("emboss", "fx-emboss", "emboss"),
            texturize: kernel!("texturize", "fx-texturize", "texturize"),
            mood_lighting: uncleared(&mood_lighting_mod, "fx-mood-lighting", "mood_lighting"),
            broadcast_safe: kernel!("broadcastsafe", "fx-broadcast-safe", "broadcast_safe"),
            median_net: Default::default(),
            channel_blur: kernel!("chanblur", "fx-channel-blur", "channel_blur"),
            drop_shadow: kernel!("dropshadow", "fx-drop-shadow", "drop_shadow"),
            set_matte: kernel!("setmatte", "fx-set-matte", "set_matte"),
            set_channels: kernel!("setchannels", "fx-set-channels", "set_channels"),
            linear_wipe: kernel!("linearwipe", "fx-linear-wipe", "linear_wipe"),
            crop: kernel!("crop", "fx-crop", "crop"),
            cinematic_bars: kernel!("cinematicbars", "fx-cinematic-bars", "cinematic_bars"),
            radial_wipe: kernel!("radialwipe", "fx-radial-wipe", "radial_wipe"),
            venetian_blinds: kernel!("venetianblinds", "fx-venetian-blinds", "venetian_blinds"),
            iris_wipe: kernel!("iriswipe", "fx-iris-wipe", "iris_wipe"),
            card_wipe: pipeline(&card_wipe_mod, "fx-card-wipe", "card_wipe"),
            luma_fade: pipeline(&luma_fade_mod, "fx-luma-fade", "luma_fade"),
            srgb_curve: kernel!("srgbcurve", "fx-srgb-curve", "srgb_curve"),
            transform: kernel!("transform", "fx-transform", "transform"),
            shake_mb: kernel!("shake_mb", "fx-shake-mb", "shake_mb"),
            jolt: kernel!("jolt", "fx-jolt", "jolt"),
            light_leak: uncleared(&light_leak_mod, "fx-light-leak", "light_leak"),
            flicker: kernel!("flicker", "fx-flicker", "flicker"),
            premultiply: kernel!("premultiply", "fx-premultiply", "premultiply"),
            slices: pipeline(&slices_mod, "fx-slices", "slices"),
            glow_bright: pipeline(&glow_mod, "fx-glow-bright", "glow_bright"),
            glow_combine: pipeline(&glow_mod, "fx-glow", "glow_combine"),
            block_glitch: kernel!("block_glitch", "fx-block-glitch", "block_glitch"),
            scanlines: kernel!("scanlines", "fx-scanlines", "scanlines"),
            echo: pipeline_on(&echo_pl, &echo_mod, "fx-echo", "echo"),
            time_loop: pipeline_on(&echo_pl, &echo_mod, "fx-time-loop", "time_loop"),
            accum_shutter: kernel!("accum_shutter", "fx-accum-shutter", "accum_shutter"),
            mb_tilemax: pipeline_zeroed(
                &mb_tile_pl,
                &mb_tilemax_mod,
                "fx-mb-tilemax",
                "mb_tilemax",
                false,
            ),
            // The supplied Motion vectors layer read as a flow field: the
            // same layout, since it is also "a picture in, an rgba32float field
            // out", and so no seam of its own.
            mb_vectors: pipeline_on(&mb_tile_pl, &mb_tilemax_mod, "fx-mb-vectors", "mb_vectors"),
            dof: std::array::from_fn(|version| {
                let fixed = super::dof::constants(version);
                pipeline_with(&mb_pl, &dof_mod, "fx-dof", "dof", false, fixed)
            }),
            dof_taps: pipeline_on(&mb_pl, &dof_mod, "fx-dof-taps", "dof_taps"),
            adjust: pipeline_on(&adjust_pl, &adjust_mod, "fx-adjust", "adjust_blend"),
            // The generic Matte dissolve. Same three-sampled-inputs shape
            // as the adjustment blend, so it borrows that layout rather than
            // declaring an identical one.
            matte_mix: pipeline_on(&adjust_pl, &matte_mix_mod, "fx-matte-mix", "matte_mix"),
            // The seam's two passes, on the same layout for the same reason.
            matte_prepare: pipeline_on(
                &adjust_pl,
                &matte_prepare_mod,
                "fx-matte-prepare",
                "matte_prepare",
            ),
            blend_mix: pipeline_on(&adjust_pl, &blend_mix_mod, "fx-blend-mix", "blend_mix"),
            lut: pipeline_on(&lut_pl, &lut_mod, "fx-lut", "lut_apply"),
            ocio: pipeline_on(&ocio_pl, &ocio_mod, "fx-ocio", "ocio_effect"),
            custom_shader: super::custom_shader::CustomShaderPipelines::new(ctx),
            lens_blur: Default::default(),
            lens_blur_bakes: Default::default(),
            camera_sensor: Default::default(),
            lens_aberrations: Default::default(),
            lens_dirt: Default::default(),
            lens_scatter: Default::default(),
            lens_warp: Default::default(),
            holographic_foil: Default::default(),
            shatter_burst: Default::default(),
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
            kernels: kernels.take(),
            layout,
            between_texels: between_texels(ctx),
            adjust_layout,
            mb_layout,
            mb_tile_layout,
            echo_layout,
            lut_layout,
            ocio_layout,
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
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout,
                module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: self.pipeline_cache(),
            })
    }
}
