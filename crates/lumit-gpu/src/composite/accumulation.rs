use super::*;

impl Compositor {
    /// The premultiplied weighted sum of N comp-sized textures — the
    /// accumulation motion-blur combine (docs/08 §3.26, docs/impl/
    /// temporal-rerender.md §3).
    ///
    /// Each `(texture, weight)` is drawn 1:1 (identity placement, full comp
    /// size) and its premultiplied texel, scaled by the weight, is added into a
    /// running fp32 sum (docs/06 §4), so the target holds
    /// `Σ weight_k · premul(texture_k)`. The inputs are already-premultiplied
    /// comp composites, so — unlike [`Self::motion_blur_average`], which
    /// premultiplies a straight-alpha source and re-draws ONE texture at N
    /// placements — this scales each premultiplied texel by its weight and never
    /// re-premultiplies. With equal weights `1/N` it is the arithmetic mean of
    /// the N DIFFERENT below-composites. Because the sum runs in fp32 (two
    /// ping-ponged `Rgba32Float` targets) and only the final resolve back to the
    /// working format rounds, a still scene — every texture equal — averages
    /// back to itself BIT-FOR-BIT even at fractional coverage, where an fp16
    /// accumulator would drift a LSB; a moving one smears. The caller also uses
    /// it to blend the averaged result against the frame-time composite by the
    /// effect's Mix — two weighted layers `1 − mix` and `mix`, the pure linear
    /// interpolation the summed weights give exactly.
    ///
    /// An empty `layers` returns a transparent frame (a defensive no-op, never a
    /// panic — the caller only invokes this with a non-empty set).
    pub fn accumulate(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        layers: &[(&wgpu::Texture, f32)],
    ) -> wgpu::Texture {
        let mut running = self.accumulator(ctx, width, height);
        for (texture, weight) in layers {
            self.add_into(ctx, &mut running, texture, *weight);
        }
        self.resolve(ctx, running)
    }

    /// A running weighted sum, fed one texture at a time.
    ///
    /// # In plain terms
    ///
    /// [`Self::accumulate`] takes every texture at once, which means the caller
    /// has to be holding every texture at once. For motion blur that is the
    /// whole point of the cost: a thirty-two-sample shutter at 4K is
    /// thirty-two finished composites alive together — two gigabytes of them —
    /// waiting for a pass that reads each one exactly once and never looks at
    /// it again.
    ///
    /// This is the same sum with the samples arriving one at a time. The caller
    /// renders a sample, adds it, and lets it go; peak memory becomes the two
    /// fp32 targets plus a few samples, whatever N is.
    ///
    /// **The arithmetic is identical**, which is the part that matters. The sum
    /// still runs entirely in fp32 across the same two ping-ponged targets, in
    /// the same left-to-right order, and only [`Self::resolve`] rounds to the
    /// working format — so a still scene still averages back to itself
    /// bit-for-bit. Accumulating through the working format instead would have
    /// been far simpler and would have thrown that away at the first fp16
    /// intermediate.
    #[must_use]
    pub fn accumulator(&self, ctx: &GpuContext, width: u32, height: u32) -> Accumulator {
        let make_f32 = |label: &str| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let a = make_f32("accumulate-f32-a");
        let b = make_f32("accumulate-f32-b");

        let mut encoder = ctx.encoder("accumulate-clear");
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("accumulate-clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &a.create_view(&Default::default()),
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        drop(encoder);

        Accumulator {
            waiting: Vec::with_capacity(AT_ONCE),
            a,
            b,
            sum_is_a: true,
            width,
            height,
        }
    }

    /// Add `weight · premul(texture)` into a running sum, [`AT_ONCE`] of them to
    /// a pass, or each on its own on a card short of memory.
    pub fn add_into(
        &self,
        ctx: &GpuContext,
        running: &mut Accumulator,
        texture: &wgpu::Texture,
        weight: f32,
    ) {
        let weight = weight.clamp(0.0, 1.0);
        running.waiting.push((texture.clone(), weight));
        let vram = lumit_budget::Tier::Vram;
        let short = ctx.ledger().pressure(vram) != lumit_budget::Pressure::Easy;
        if short || running.waiting.len() >= AT_ONCE {
            self.add_waiting(ctx, running);
        }
    }

    /// One pass: it reads the target holding the sum and writes the other,
    /// which is why there are two.
    fn add_waiting(&self, ctx: &GpuContext, running: &mut Accumulator) {
        if running.waiting.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut running.waiting);
        let weight = |i: usize| waiting.get(i).map_or(0.0, |(_, weight)| *weight);
        let weights = [weight(0), weight(1), weight(2), weight(3)];
        let buffer = self.accum_uniform(ctx, running.width, running.height, weights);
        let (sum, dst) = if running.sum_is_a {
            (&running.a, &running.b)
        } else {
            (&running.b, &running.a)
        };
        let view = |i: usize| {
            let texture = waiting.get(i).map_or(&self.white, |(texture, _)| texture);
            texture.create_view(&Default::default())
        };
        let views = [view(0), view(1), view(2), view(3)];
        let sum = sum.create_view(&Default::default());
        let picture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("accumulate"),
            layout: &self.adding.0,
            entries: &[
                picture(0, &views[0]),
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer.as_entire_binding(),
                },
                picture(6, &sum),
                picture(7, &views[1]),
                picture(8, &views[2]),
                picture(9, &views[3]),
            ],
        });
        let mut encoder = ctx.encoder("accumulate-f32");
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("accumulate-f32"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &dst.create_view(&Default::default()),
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            rpass.set_pipeline(&self.adding.1);
            rpass.set_bind_group(0, &bind, &[]);
            rpass.draw(0..6, 0..1);
        }
        drop(encoder);
        drop(buffer);
        running.sum_is_a = !running.sum_is_a;
    }

    /// The finished sum, rounded once into the working format.
    ///
    /// The only rounding in the whole accumulation, which is what lets a still
    /// scene average back to itself exactly.
    #[must_use]
    pub fn resolve(&self, ctx: &GpuContext, mut running: Accumulator) -> wgpu::Texture {
        self.add_waiting(ctx, &mut running);
        let (width, height) = (running.width, running.height);
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("accumulate"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ctx.working(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let sum = if running.sum_is_a {
            &running.a
        } else {
            &running.b
        };
        let buffer = self.accum_uniform(ctx, width, height, [1.0, 0.0, 0.0, 0.0]);
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("accumulate-copy"),
            layout: &self.accum_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &self.white.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(
                        &sum.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let mut encoder = ctx.encoder("accumulate-copy");
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("accumulate-copy"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.create_view(&Default::default()),
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            rpass.set_pipeline(&self.accum_copy(ctx));
            rpass.set_bind_group(0, &bind, &[]);
            rpass.draw(0..6, 0..1);
        }
        drop(encoder);
        drop(buffer);
        target
    }

    /// The identity full-frame uniform every accumulation pass uses: the matrix
    /// maps the unit quad across the whole target and the weights ride in
    /// `params`.
    pub(super) fn accum_uniform(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        params: [f32; AT_ONCE],
    ) -> wgpu::Buffer {
        let uniform = LayerUniform {
            matrix: self.full_frame_matrix(width, height, None),
            params,
            target: [width as f32, height as f32, -1.0, 0.0],
            cut: [0.0; 4],
            piece: [[0.0; 4]; PIECE_CORNERS / 2],
        };
        wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("accumulate-uniform"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        )
    }

    /// The previous implementation, kept as a test oracle only.
    ///
    /// [`Self::accumulate`] is now the streaming one, and the two must agree
    /// byte for byte — the streaming version exists to change *when* memory is
    /// held, never what comes out. `streaming_accumulation_matches_the_one_shot`
    /// is that assertion, and this is the thing it asserts against.
    #[cfg(test)]
    pub(super) fn accumulate_all_at_once(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        layers: &[(&wgpu::Texture, f32)],
    ) -> wgpu::Texture {
        // Identity full-frame placement, shared by every pass: the matrix maps
        // the unit quad across the whole target; the weight rides in params.x.
        let ident_matrix = self.full_frame_matrix(width, height, None);
        let uniform_for = |weight: f32| {
            let uniform = LayerUniform {
                matrix: ident_matrix,
                params: [weight, 0.0, 0.0, 0.0],
                target: [width as f32, height as f32, -1.0, 0.0],
                cut: [0.0; 4],
                piece: [[0.0; 4]; PIECE_CORNERS / 2],
            };
            wgpu::util::DeviceExt::create_buffer_init(
                &ctx.device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("accumulate-uniform"),
                    contents: bytemuck::bytes_of(&uniform),
                    usage: wgpu::BufferUsages::UNIFORM,
                },
            )
        };

        // Two fp32 ping-pong targets hold the running sum (docs/06 §4): each
        // pass reads one and writes the other, so the sum stays exact in fp32
        // and only the final resolve to the working format rounds.
        let make_f32 = |label: &str| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let accum_a = make_f32("accumulate-f32-a");
        let accum_b = make_f32("accumulate-f32-b");
        let a_view = accum_a.create_view(&Default::default());
        let b_view = accum_b.create_view(&Default::default());

        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("accumulate"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ctx.working(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_view = target.create_view(&Default::default());
        let white_view = self.white.create_view(&Default::default());

        // Buffers must outlive the encoder they feed; hold them until submit.
        let mut keep: Vec<wgpu::Buffer> = Vec::with_capacity(layers.len() + 1);
        let mut encoder = ctx.encoder("accumulate");

        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("accumulate-clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &a_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });

        let mut prev_is_a = true;
        let binds: Vec<wgpu::BindGroup> = layers
            .iter()
            .map(|(texture, weight)| {
                let buffer = uniform_for(weight.clamp(0.0, 1.0));
                let prev_view = if prev_is_a { &a_view } else { &b_view };
                let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("accumulate"),
                    layout: &self.accum_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(
                                &texture.create_view(&Default::default()),
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: wgpu::BindingResource::TextureView(prev_view),
                        },
                    ],
                });
                keep.push(buffer);
                prev_is_a = !prev_is_a;
                bind
            })
            .collect();

        let mut target_is_b = true;
        for bind in &binds {
            let dst = if target_is_b { &b_view } else { &a_view };
            {
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("accumulate-f32"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: dst,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                rpass.set_pipeline(&self.pipeline_add_f32);
                rpass.set_bind_group(0, bind, &[]);
                rpass.draw(0..6, 0..1);
            }
            target_is_b = !target_is_b;
        }

        let sum_view = if target_is_b { &a_view } else { &b_view };
        let copy_uniform = uniform_for(1.0);
        let copy_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("accumulate-copy"),
            layout: &self.accum_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: copy_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(sum_view),
                },
            ],
        });
        keep.push(copy_uniform);
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("accumulate-copy"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            rpass.set_pipeline(&self.accum_copy(ctx));
            rpass.set_bind_group(0, &copy_bind, &[]);
            rpass.draw(0..6, 0..1);
        }
        drop(encoder);
        drop(keep);
        target
    }

    pub(super) fn accum_copy(&self, ctx: &GpuContext) -> std::sync::Arc<wgpu::RenderPipeline> {
        let build = || {
            std::sync::Arc::new(Self::accum_copy_pipeline(
                ctx,
                &self.shader,
                &self.accum_pipeline_layout,
            ))
        };
        match self.pipeline_accum_copy.lock() {
            Ok(mut copies) => {
                std::sync::Arc::clone(copies.entry(ctx.working()).or_insert_with(build))
            }
            Err(_) => build(),
        }
    }

    pub(super) fn accum_copy_pipeline(
        ctx: &GpuContext,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
    ) -> wgpu::RenderPipeline {
        ctx.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("composite-accum-copy"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_layer"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs_copy_f32"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: ctx.working(),
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: ctx.pipeline_cache(),
            })
    }
}
