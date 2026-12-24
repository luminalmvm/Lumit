use super::*;

pub(super) const ATTACHMENTS_KEPT: usize = 4;

impl Compositor {
    /// Let go of the kept multisample attachment, and the motion blur's
    /// scratch. The attachment is kept from one composite to the next because
    /// making it costs more than drawing into it, at 4K and 8x it is half a
    /// gigabyte, and a frame with an adjustment layer composites more than
    /// once. The Viewer lets go of it when it goes
    /// idle, so an idle project holds none.
    pub fn drop_attachment(&self) {
        if let Ok(mut k) = self.kept.lock() {
            k.clear();
        }
        if let Ok(mut k) = self.mb_kept.lock() {
            k.clear();
        }
    }

    /// The kept attachment when it has this shape, or a new one. Every
    /// composite clears it before drawing, so what it held last time never
    /// shows.
    pub(super) fn attachment(
        &self,
        ctx: &GpuContext,
        desc: &wgpu::TextureDescriptor<'_>,
    ) -> wgpu::Texture {
        let fits = |t: &wgpu::Texture| {
            t.size() == desc.size
                && t.sample_count() == desc.sample_count
                && t.format() == desc.format
        };
        let kept = self.kept.lock().ok().and_then(|mut k| {
            let at = k.iter().position(|(t, _)| fits(t))?;
            Some(k.remove(at).0)
        });
        kept.unwrap_or_else(|| ctx.device.create_texture(desc))
    }

    pub(super) fn give_back(&self, ctx: &GpuContext, texture: wgpu::Texture) {
        let size = texture.size();
        let bytes = crate::texture_bytes(texture.format(), size.width, size.height)
            .saturating_mul(u64::from(texture.sample_count()));
        let Ok(mut kept) = self.kept.lock() else {
            return;
        };
        let vram = lumit_budget::Tier::Vram;
        if ctx.ledger().pressure(vram) != lumit_budget::Pressure::Easy {
            kept.clear();
        }
        while kept.len() >= ATTACHMENTS_KEPT {
            kept.remove(0);
        }
        let mut held = ctx.ledger().reserve(vram, bytes).ok();
        if held.is_none() && !kept.is_empty() {
            kept.clear();
            held = ctx.ledger().reserve(vram, bytes).ok();
        }
        if held.is_some() || ctx.in_frame() {
            kept.push((texture, held));
        }
    }

    /// The four geometry pipelines plus the seed blit, built for one sample
    /// count. Every descriptor here is the one that used to sit inline in
    /// [`Self::new`]; the only thing that varies with `samples` is the
    /// `multisample` state, which is exactly trap 2's point.
    pub(super) fn build_set(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        samples: u32,
        format: wgpu::TextureFormat,
        cut: Option<wgpu::CompareFunction>,
        entry: &str,
    ) -> PipelineSet {
        let blend = wgpu::BlendState {
            color: OVER,
            alpha: OVER,
        };
        let blend_add = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: OVER,
        };
        let blend_multiply = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let blend_uncovered = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: OVER,
        };
        let plus = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let blend_plus = wgpu::BlendState {
            color: plus,
            alpha: plus,
        };
        let multisample = wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        };
        // A cut set tests every draw against the depth its run has laid
        // down, nearer being larger, and lays a layer's own down with `depth`.
        let tested = |write: bool| {
            cut.map(|compare| wgpu::DepthStencilState {
                format: CUT_DEPTH,
                depth_write_enabled: write,
                depth_compare: if write {
                    wgpu::CompareFunction::GreaterEqual
                } else {
                    compare
                },
                stencil: Default::default(),
                bias: Default::default(),
            })
        };
        let draw = |entry: &str,
                    state: Option<wgpu::BlendState>,
                    label: &str,
                    write_mask: wgpu::ColorWrites,
                    depth_stencil: Option<wgpu::DepthStencilState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_layer"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: state,
                        write_mask,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil,
                multisample,
                multiview: None,
                cache: None,
            })
        };
        let make = |entry: &str, state: Option<wgpu::BlendState>, label: &str| {
            draw(entry, state, label, wgpu::ColorWrites::ALL, tested(false))
        };
        // The nearest wins: layers that pass through each other cut in depth
        // as they do in the picture.
        let nearest = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Min,
        };
        PipelineSet {
            normal: make(entry, Some(blend), "composite-normal"),
            add: make(entry, Some(blend_add), "composite-add"),
            multiply: make(entry, Some(blend_multiply), "composite-multiply"),
            uncovered: make(entry, Some(blend_uncovered), "composite-uncovered"),
            plus: make(entry, Some(blend_plus), "composite-plus"),
            erase: make(entry, Some(join::ERASE), "composite-erase"),
            // Snapshot blends: no fixed-function blending — the fragment
            // composites itself from the dst snapshot and writes the final value.
            snapshot: make("fs_layer_snapshot", None, "composite-snapshot"),
            seed: cut
                .is_none()
                .then(|| make("fs_seed", None, "composite-seed")),
            depth: match cut {
                None => Some(make(
                    "fs_layer_depth",
                    Some(wgpu::BlendState {
                        color: nearest,
                        alpha: nearest,
                    }),
                    "composite-depth",
                )),
                Some(wgpu::CompareFunction::Equal) => Some(draw(
                    "fs_layer_cut",
                    None,
                    "composite-cut",
                    wgpu::ColorWrites::empty(),
                    tested(true),
                )),
                Some(_) => None,
            },
            depth_clear: cut
                .is_none()
                .then(|| make("fs_layer_depth", None, "composite-depth-clear")),
        }
    }

    /// The placement matrix for a 1:1 full-frame quad, in the logical comp dims.
    ///
    /// The full-frame passes — the fp32 accumulate and resolve, the motion-blur
    /// add, and the MSAA seed draw — all place their quad exactly the same way,
    /// so they share one matrix rather than each restating the identity layer.
    /// The texture named here is only a placeholder: [`CompositeLayer::matrix`]
    /// reads the placement, never the pixels.
    pub(super) fn full_frame_matrix(
        &self,
        width: u32,
        height: u32,
        region: Option<Region>,
    ) -> [[f32; 4]; 4] {
        CompositeLayer {
            texture: &self.white,
            size: (width as f32, height as f32),
            position: (0.0, 0.0),
            anchor: (0.0, 0.0),
            scale: (100.0, 100.0),
            rotation_deg: 0.0,
            opacity: 100.0,
            matte: None,
            blend: Blend::Add,
            z: 0.0,
            rotation_x_deg: 0.0,
            rotation_y_deg: 0.0,
            three_d: false,
            layer_mask: None,
            pre: None,
            premultiplied: false,
        }
        .matrix(width as f32, height as f32, None, region)
        .to_cols_array_2d()
    }

    /// The pipeline set for `samples`, building and keeping it on first use.
    ///
    /// A poisoned lock cannot happen (nothing here panics while holding it) but
    /// must not panic if it somehow did, so the fallback is to build a set and
    /// not cache it: a slower frame, never a dead engine
    /// (docs/14-ENGINEERING-RULES.md — no panics in engine crates).
    pub(super) fn pipelines(
        &self,
        ctx: &GpuContext,
        samples: u32,
        cut: Option<wgpu::CompareFunction>,
    ) -> std::sync::Arc<PipelineSet> {
        self.pipelines_in(ctx, samples, ctx.working(), cut)
    }

    pub(super) fn pipelines_in(
        &self,
        ctx: &GpuContext,
        samples: u32,
        format: wgpu::TextureFormat,
        cut: Option<wgpu::CompareFunction>,
    ) -> std::sync::Arc<PipelineSet> {
        // Keyed on the working format as well as the sample count, because
        // wgpu bakes both into a pipeline: a project switched to thirty-two
        // bits builds its own set once and then costs nothing (docs/06 §3.4).
        let key = (samples, format, cut);
        let build = || {
            std::sync::Arc::new(Self::build_set(
                &ctx.device,
                &self.shader,
                &self.pipeline_layout,
                samples,
                format,
                cut,
                "fs_layer",
            ))
        };
        match self.pipelines.lock() {
            Ok(mut map) => std::sync::Arc::clone(map.entry(key).or_insert_with(build)),
            Err(_) => build(),
        }
    }

    /// Render layers bottom-up over a linear background colour; returns the
    /// linear fp16 comp frame (feed to ColourEngine::display for the screen).
    pub fn composite(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompositeLayer<'_>],
    ) -> wgpu::Texture {
        self.composite_with_camera(ctx, width, height, background, layers, None)
    }

    pub fn composite_with_camera(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompositeLayer<'_>],
        camera: Option<Mat4>,
    ) -> wgpu::Texture {
        self.composite_seeded(
            ctx, width, height, background, layers, camera, None, 1.0, 1, None,
        )
    }

    /// As [`Self::composite_with_camera`], but when `seed` is given the
    /// target starts as a copy of it instead of the cleared background —
    /// the continuation half of adjustment-layer staging (docs/06 §1.5):
    /// the layers above an adjustment composite onto the blended
    /// intermediate exactly as they would have onto the live accumulation,
    /// with no intervening resample. `seed` must be a target-sized working
    /// texture (the previous stage's output).
    ///
    /// `render_scale` splits logical from actual (the preview-scale design):
    /// `width`/`height` stay the LOGICAL comp dims — layer geometry, the
    /// camera and every placement matrix are in comp pixels — while the
    /// render target, the dst snapshot and the fragment's `target_size`
    /// uniform (which normalises the frag position to comp UV for matte and
    /// snapshot sampling) take the ACTUAL [`scaled_size`] dims. NDC does the
    /// rest: the same full-frame geometry lands on a smaller raster. 1.0 is
    /// the bit-identical full-size path export always takes.
    ///
    /// `samples` is the project's anti-aliasing count
    /// (docs/impl/anti-aliasing.md). 1 draws exactly as this function always did.
    /// Above 1 a multisample colour texture sits beside `target` for the whole
    /// composite and every pass resolves into `target`, so what the caller
    /// receives — and what every read-back, snapshot copy, scope trace and
    /// display blit then reads — is always the single-sample resolved picture.
    /// It is **orthogonal to `render_scale`**: a half-resolution preview is a
    /// smaller picture with the same edge treatment, and export passes the same
    /// count the Viewer does, so preview and export stay identical with AA on.
    ///
    /// The count is expected to have been through
    /// [`crate::supported_sample_count`] already — passing one the adapter
    /// cannot give would be a validation error, not a soft failure.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_seeded(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompositeLayer<'_>],
        camera: Option<Mat4>,
        seed: Option<&wgpu::Texture>,
        render_scale: f32,
        samples: u32,
        region: Option<Region>,
    ) -> wgpu::Texture {
        self.composite_cut(
            ctx,
            width,
            height,
            background,
            layers,
            camera,
            seed,
            render_scale,
            samples,
            region,
            &[],
        )
    }
}
