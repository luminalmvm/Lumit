use super::*;
use crate::OwnShaders;

impl DisplayParams {
    /// What every export, every read-back oracle and the linearise pass use.
    pub const NEUTRAL: Self = Self {
        gain: 1.0,
        tone_map: false,
    };

    /// Stops → gain, by the same arithmetic the Exposure effect resolves with
    /// (`lumit_core::fx::resolved`), so the Viewer reading `+1.4` and
    /// the effect set to `+1.4` multiply by the identical float.
    #[must_use]
    pub fn from_stops(stops: f64, tone_map: bool) -> Self {
        Self {
            gain: 2f64.powf(stops) as f32,
            tone_map,
        }
    }

    #[must_use]
    pub fn is_neutral(&self) -> bool {
        self.gain == 1.0 && !self.tone_map
    }

    pub(super) fn raw(&self) -> ViewParamsRaw {
        ViewParamsRaw {
            gain: self.gain,
            tone_map: u32::from(self.tone_map),
            _pad: [0.0; 2],
        }
    }
}

impl Default for DisplayParams {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

impl ColourEngine {
    pub fn new(ctx: &GpuContext) -> Self {
        // The OCIO sampler is prepended rather than included: WGSL has no
        // modules, and the effects' kernel prepends the same file, which is
        // what makes an effect and the display pass one implementation.
        let shader = ctx.device.own_shader(wgpu::ShaderModuleDescriptor {
            label: Some("colour"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("ocio_sample.wgsl"),
                    include_str!("colour.wgsl")
                )
                .into(),
            ),
        });
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("colour-src"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    // The viewer-only exposure and tone map. Bound by every
                    // pass, including linearise, which simply passes the
                    // neutral value and takes the shader's short-circuit —
                    // cheaper than a second bind group layout to avoid it.
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let ocio_layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("colour-ocio"),
                entries: &[
                    // The curve table. `filterable: false` and no sampler at
                    // all: the interpolation is done by hand in the shader, so
                    // it is the arithmetic the processor does rather than
                    // whatever the card's fixed-function unit rounds to
                    // (docs/impl/lut.md §3).
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D3,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("colour"),
                bind_group_layouts: &[&layout],
                push_constant_ranges: &[],
            });
        let ocio_pipeline_layout =
            ctx.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("colour-ocio"),
                    bind_group_layouts: &[&layout, &ocio_layout],
                    push_constant_ranges: &[],
                });
        let make_with = |pl: &wgpu::PipelineLayout,
                         target: wgpu::TextureFormat,
                         label: &'static str,
                         entry: &'static str| {
            let (device, pl, shader, cache) = (
                ctx.device.clone(),
                pl.clone(),
                shader.clone(),
                ctx.pipeline_cache().cloned(),
            );
            compiling::Compiling::start(move || {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pl),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_fullscreen"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(entry),
                        targets: &[Some(target.into())],
                        compilation_options: Default::default(),
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview: None,
                    cache: cache.as_ref(),
                })
            })
        };
        let make = |target: wgpu::TextureFormat, label: &'static str, entry: &'static str| {
            make_with(&pipeline_layout, target, label, entry)
        };
        let make_ocio = |target: wgpu::TextureFormat, label: &'static str, entry: &'static str| {
            make_with(&ocio_pipeline_layout, target, label, entry)
        };
        // All eight are started here, so they compile side by side.
        let linearise = make(WORKING_FORMAT, "linearise", "fs_copy");
        let linearise_ocio = make_ocio(WORKING_FORMAT, "linearise-ocio", "fs_ocio_in");
        let linearise_decode = make(WORKING_FORMAT, "linearise-decode", "fs_decode");
        let display = make(SRGB_FORMAT, "display", "fs_copy");
        let display_bgra = make(
            wgpu::TextureFormat::Bgra8UnormSrgb,
            "display-bgra",
            "fs_copy",
        );
        let display16 = make(DEEP_DISPLAY_FORMAT, "display16", "fs_display16");
        let display_ocio = make_ocio(unencoded(SRGB_FORMAT), "display-ocio", "fs_ocio");
        let display_bgra_ocio = make_ocio(
            unencoded(wgpu::TextureFormat::Bgra8UnormSrgb),
            "display-bgra-ocio",
            "fs_ocio",
        );
        let display16_ocio = make_ocio(DEEP_DISPLAY_FORMAT, "display16-ocio", "fs_ocio16");
        let sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("colour-nearest"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        // Only for [`Self::display_scaled`]. The 1:1 passes must stay Nearest —
        // exact texel-for-texel sampling is what makes the colour round-trip
        // golden meaningful — but a downscale sampled Nearest is just aliasing.
        let linear_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("colour-linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            // Built on demand per working format; the sixteen-bit pair is the
            // one nearly every project asks for, so it is made here rather
            // than on the first frame.
            linearise: std::sync::Mutex::new(std::collections::HashMap::from([(
                WORKING_FORMAT,
                std::sync::Arc::new(LinearisePair {
                    plain: linearise.wait(),
                    ocio: linearise_ocio.wait(),
                    decode: linearise_decode.wait(),
                }),
            )])),
            premultiplied: Default::default(),
            display: display.wait(),
            display_bgra: display_bgra.wait(),
            display16: display16.wait(),
            display_ocio: display_ocio.wait(),
            display_bgra_ocio: display_bgra_ocio.wait(),
            display16_ocio: display16_ocio.wait(),
            shader,
            pipeline_layout,
            ocio_pipeline_layout,
            layout,
            ocio_layout,
            sampler,
            linear_sampler,
            neutral_buf: view_uniform(ctx, "colour-view-neutral", DisplayParams::NEUTRAL),
            view_buf: view_uniform(ctx, "colour-view", DisplayParams::NEUTRAL),
            packer: std::sync::OnceLock::new(),
            yuv_packer: std::sync::OnceLock::new(),
        }
    }

    pub(super) fn linearise_pipelines(
        &self,
        ctx: &GpuContext,
        format: wgpu::TextureFormat,
    ) -> std::sync::Arc<LinearisePair> {
        let build = || std::sync::Arc::new(self.build_linearise(ctx, format));
        match self.linearise.lock() {
            Ok(mut map) => std::sync::Arc::clone(map.entry(format).or_insert_with(build)),
            Err(_) => build(),
        }
    }

    pub(super) fn linearise_with(
        &self,
        ctx: &GpuContext,
        format: wgpu::TextureFormat,
        layout: &wgpu::PipelineLayout,
        label: &str,
        entry: &str,
    ) -> wgpu::RenderPipeline {
        ctx.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_fullscreen"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(entry),
                    targets: &[Some(format.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: ctx.pipeline_cache(),
            })
    }

    pub(super) fn build_linearise(
        &self,
        ctx: &GpuContext,
        format: wgpu::TextureFormat,
    ) -> LinearisePair {
        let make = |layout: &wgpu::PipelineLayout, label: &str, entry: &str| {
            self.linearise_with(ctx, format, layout, label, entry)
        };
        LinearisePair {
            plain: make(&self.pipeline_layout, "linearise", "fs_copy"),
            decode: make(&self.pipeline_layout, "linearise-decode", "fs_decode"),
            ocio: make(&self.ocio_pipeline_layout, "linearise-ocio", "fs_ocio_in"),
        }
    }
}

impl ColourEngine {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pass(
        &self,
        ctx: &GpuContext,
        pipeline: &wgpu::RenderPipeline,
        src: &wgpu::Texture,
        format: wgpu::TextureFormat,
        extra_usage: wgpu::TextureUsages,
        label: &str,
        view: DisplayParams,
        ocio: Option<&OcioArtefact>,
    ) -> wgpu::Texture {
        self.pass_sized(
            ctx,
            pipeline,
            src,
            None,
            format,
            extra_usage,
            label,
            view,
            ocio,
        )
    }

    /// [`Self::pass`] with an explicit destination size. A `size` smaller than
    /// the source resamples through the linear sampler, which is how a preview
    /// is reduced on the graphics card rather than after it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pass_sized(
        &self,
        ctx: &GpuContext,
        pipeline: &wgpu::RenderPipeline,
        src: &wgpu::Texture,
        size: Option<(u32, u32)>,
        format: wgpu::TextureFormat,
        extra_usage: wgpu::TextureUsages,
        label: &str,
        view: DisplayParams,
        ocio: Option<&OcioArtefact>,
    ) -> wgpu::Texture {
        let scaled = size.is_some();
        let size = match size {
            Some((width, height)) => wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            None => src.size(),
        };
        // The double-encode trap, both ends of it (see [`unencoded`]). With an
        // artefact bound, the destination is written through a plain `Unorm`
        // view of the same sRGB texture, and an eight-bit *source* is read
        // through one too — otherwise the hardware would decode footage code
        // values as sRGB before the input transform ever saw them.
        let plain = ocio.map(|_| unencoded(format)).filter(|f| *f != format);
        let dst = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | extra_usage,
            view_formats: plain.as_slice(),
        });
        self.draw_onto(ctx, pipeline, src, &dst, plain, scaled, label, view, ocio);
        dst
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_onto(
        &self,
        ctx: &GpuContext,
        pipeline: &wgpu::RenderPipeline,
        src: &wgpu::Texture,
        dst: &wgpu::Texture,
        plain: Option<wgpu::TextureFormat>,
        scaled: bool,
        label: &str,
        view: DisplayParams,
        ocio: Option<&OcioArtefact>,
    ) {
        // Queue writes are ordered against submissions, so writing here lands
        // before this pass's own submit — and before any other pass batched
        // into it, every one of which carries this same non-neutral view.
        let view_buf = if view.is_neutral() {
            &self.neutral_buf
        } else {
            ctx.queue
                .write_buffer(&self.view_buf, 0, bytemuck::bytes_of(&view.raw()));
            &self.view_buf
        };
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &src.create_view(&wgpu::TextureViewDescriptor {
                            format: ocio
                                .map(|_| unencoded(src.format()))
                                .filter(|f| *f != src.format()),
                            ..Default::default()
                        }),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(if scaled {
                        &self.linear_sampler
                    } else {
                        &self.sampler
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: view_buf.as_entire_binding(),
                },
            ],
        });
        let mut encoder = ctx.encoder(label);
        {
            let view = dst.create_view(&wgpu::TextureViewDescriptor {
                format: plain,
                ..Default::default()
            });
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            rpass.set_pipeline(pipeline);
            rpass.set_bind_group(0, &bind, &[]);
            if let Some(ocio) = ocio {
                rpass.set_bind_group(1, &ocio.bind, &[]);
            }
            rpass.draw(0..3, 0..1);
        }
    }

    pub fn linearise(&self, ctx: &GpuContext, src: &wgpu::Texture) -> wgpu::Texture {
        self.linearise_through(ctx, src, None)
    }

    /// [`Self::linearise`] with the footage item's own input transform
    /// (docs/impl/ocio.md 5.2): the same pass, new tables, still no processor
    /// round trip. `None` is the built-in interpretation - the hardware sRGB
    /// decode this file opens by describing - and is the pass this always was.
    pub fn linearise_through(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        ocio: Option<&OcioArtefact>,
    ) -> wgpu::Texture {
        self.linearise_into(ctx, src, ocio, ctx.working())
    }

    /// [`Self::linearise_through`] writing into a chosen format.
    ///
    /// The one caller that wants anything but [`WORKING_FORMAT`] is a float
    /// source with a colour space assigned: its samples arrived at full float
    /// precision, and narrowing them to half on the way through an input
    /// transform would throw away exactly what the source was carrying. The
    /// transform itself is the same pass either way.
    pub fn linearise_into(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        ocio: Option<&OcioArtefact>,
        format: wgpu::TextureFormat,
    ) -> wgpu::Texture {
        let pipelines = self.linearise_pipelines(ctx, format);
        let pipeline = if ocio.is_some() {
            &pipelines.ocio
        } else {
            &pipelines.plain
        };
        self.pass(
            ctx,
            pipeline,
            src,
            format,
            // Readable, like the display pass beside it, so the linear
            // stage can be compared against its CPU oracle (docs/08 §1.6)
            // — which is how the OCIO input transform is gated at all.
            wgpu::TextureUsages::COPY_SRC,
            "linearise",
            // Decoding source pixels is not a view of anything.
            DisplayParams::NEUTRAL,
            ocio,
        )
    }

    /// Linear working texture → sRGB display texture (register this with the
    /// UI, or read it back for export/tests).
    ///
    /// `view` is the Viewer's own exposure and tone map — preview only, so
    /// export passes [`DisplayParams::NEUTRAL`] and gets the pixels it always
    /// got.
    pub fn display(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        view: DisplayParams,
    ) -> wgpu::Texture {
        self.display_through(ctx, src, view, None)
    }

    /// [`Self::display`] through a baked display/view transform, or through
    /// the built-in one when there is none.
    ///
    /// **This is the dispatch the export runs too** - not a second
    /// implementation that agrees with it, the same one.
    pub fn display_through(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        view: DisplayParams,
        ocio: Option<&OcioArtefact>,
    ) -> wgpu::Texture {
        self.pass(
            ctx,
            if ocio.is_some() {
                &self.display_ocio
            } else {
                &self.display
            },
            src,
            SRGB_FORMAT,
            wgpu::TextureUsages::COPY_SRC,
            "display",
            view,
            ocio,
        )
    }

    /// Linear working texture → sRGB-encoded BGRA display texture.
    ///
    /// For the zero-copy Viewer only (see the field's comment): pixels bound for
    /// a DXGI share handle must be BGRA or ANGLE cannot open the surface, and
    /// it declines silently. Encoded by the same hardware sRGB write as
    /// [`Self::display`], so the values are bit-identical, reordered.
    pub fn display_bgra(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        view: DisplayParams,
    ) -> wgpu::Texture {
        self.display_bgra_through(ctx, src, view, None)
    }

    pub fn display_bgra_through(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        view: DisplayParams,
        ocio: Option<&OcioArtefact>,
    ) -> wgpu::Texture {
        self.pass(
            ctx,
            if ocio.is_some() {
                &self.display_bgra_ocio
            } else {
                &self.display_bgra
            },
            src,
            wgpu::TextureFormat::Bgra8UnormSrgb,
            wgpu::TextureUsages::COPY_SRC,
            "display-bgra",
            view,
            ocio,
        )
    }

    /// Linear working texture → sRGB display texture at `width` x `height`.
    ///
    /// The point is what does *not* happen afterwards: a preview shown at a
    /// third of comp resolution used to be composited full size, read back full
    /// size — 8 MB off the graphics card for a 1080p comp — and only then
    /// resized on the processor. Resizing here means the read-back is already
    /// the size the Viewer wants.
    pub fn display_scaled(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        width: u32,
        height: u32,
        view: DisplayParams,
    ) -> wgpu::Texture {
        // No artefact here on purpose: every caller of this is resampling
        // pixels that were already put through the display transform, and
        // putting them through a second time would grade the picture twice.
        self.pass_sized(
            ctx,
            &self.display,
            src,
            Some((width, height)),
            SRGB_FORMAT,
            wgpu::TextureUsages::COPY_SRC,
            "display-scaled",
            view,
            None,
        )
    }

    /// Linear working texture → display-encoded **sixteen-bit** texture, for a
    /// sixteen-bit export ([`Self::readback16`] takes it from here).
    ///
    /// In plain terms: the same pass [`Self::display`] runs, ending in a wider
    /// bucket. The eight-bit display target rounds every channel to one of 256
    /// values before anything can read it, so a file asking for sixteen bits
    /// could only ever be handed those 256 values stretched out; this keeps the
    /// float pipeline's own precision as far as the file.
    ///
    /// `size` resamples on the way, exactly as [`Self::display_scaled`] does —
    /// the export composites at the comp's raster and may deliver another.
    pub fn display16(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        size: Option<(u32, u32)>,
        view: DisplayParams,
    ) -> wgpu::Texture {
        self.display16_through(ctx, src, size, view, None)
    }

    /// [`Self::display16`] through a baked display/view transform. The deep
    /// target does the encode by hand either way - with an artefact there is
    /// simply nothing left to encode, so it only clamps.
    pub fn display16_through(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        size: Option<(u32, u32)>,
        view: DisplayParams,
        ocio: Option<&OcioArtefact>,
    ) -> wgpu::Texture {
        self.pass_sized(
            ctx,
            if ocio.is_some() {
                &self.display16_ocio
            } else {
                &self.display16
            },
            src,
            size,
            DEEP_DISPLAY_FORMAT,
            wgpu::TextureUsages::COPY_SRC,
            "display16",
            view,
            ocio,
        )
    }
}
