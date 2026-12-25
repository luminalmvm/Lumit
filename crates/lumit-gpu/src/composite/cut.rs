use super::display::{display_colour, Seed};
use super::{
    edges, scaled_size, Blend, CompositeLayer, Compositor, Cut, LayerUniform, Region, CUT_DEPTH,
    PIECE_CORNERS,
};
use crate::fx::cloud::Gas;
use crate::mesh::ModelPicture;
use crate::GpuContext;
use glam::Mat4;

const SOLID: f32 = 0.99;

impl Compositor {
    /// **Scene depth**: how far from the camera each pixel of the 3D layers is,
    /// metres, so an effect can read it. Each run of 3D layers keeps its
    /// nearest layer at each pixel, so layers that pass through each other cut
    /// as they do in the picture, and a run higher in the stack replaces what
    /// is below it wherever it covers, as it does in the picture. A pixel no
    /// 3D layer covers at least half reads as far as a half float goes, or as
    /// `under` where that is given: the depth of the layers below these.
    /// `metres_per_w` is the camera's zoom over its pixels per metre.
    /// Distance is counted from a clip w of `near`, so a scene far from the
    /// eye keeps its precision.
    ///
    /// 2D layers draw nothing here, so a 3D layer still reads through a 2D
    /// one in front of it. A 2D layer inside a collapsed 3D precomp lies on the
    /// precomp's plane, so it has a distance like any 3D layer.
    ///
    /// ponytail: track mattes and blend modes are not read here, so a layer
    /// a matte cuts away still has a distance. Read them if a scene needs it.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_depth(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        runs: &[&[CompositeLayer<'_>]],
        camera: Mat4,
        metres_per_w: f32,
        near: f32,
        render_scale: f32,
        under: Option<&wgpu::Texture>,
    ) -> wgpu::Texture {
        self.composite_depth_joined(
            ctx,
            width,
            height,
            runs,
            camera,
            metres_per_w,
            near,
            render_scale,
            under,
            &[],
        )
    }

    /// As [`Self::composite_depth`], with `models`: a layer whose picture is
    /// one of theirs is a model's, placed full frame, and lays down the
    /// model's own depth at each pixel.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_depth_joined(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        runs: &[&[CompositeLayer<'_>]],
        camera: Mat4,
        metres_per_w: f32,
        near: f32,
        render_scale: f32,
        under: Option<&wgpu::Texture>,
        models: &[ModelPicture],
    ) -> wgpu::Texture {
        let format = ctx.working();
        let (run, view) = ((width, height, runs), (camera, metres_per_w, near));
        self.depth_as(ctx, (format, false), run, view, render_scale, under, models)
    }

    /// As [`Self::composite_depth_joined`] over nothing, in half floats whatever
    /// the project's depth: at 8 bits a depth past one would read as one.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_depth_wide(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        runs: &[&[CompositeLayer<'_>]],
        camera: Mat4,
        near: f32,
        render_scale: f32,
        models: &[ModelPicture],
    ) -> wgpu::Texture {
        let format = wgpu::TextureFormat::Rgba16Float;
        let (run, view) = ((width, height, runs), (camera, 1.0, near));
        self.depth_as(ctx, (format, true), run, view, render_scale, None, models)
    }

    #[allow(clippy::too_many_arguments)]
    fn depth_as(
        &self,
        ctx: &GpuContext,
        (format, past_light): (wgpu::TextureFormat, bool),
        (width, height, runs): (u32, u32, &[&[CompositeLayer<'_>]]),
        (camera, metres_per_w, near): (Mat4, f32, f32),
        render_scale: f32,
        under: Option<&wgpu::Texture>,
        models: &[ModelPicture],
    ) -> wgpu::Texture {
        let (tw, th) = scaled_size(width, height, render_scale);
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("comp-depth"),
            size: wgpu::Extent3d {
                width: tw,
                height: th,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let under = under.filter(|u| (u.width(), u.height()) == (tw, th));
        let build = || {
            std::sync::Arc::new(Self::build_set(
                &ctx.device,
                &self.shader,
                &self.pipeline_layout,
                1,
                format,
                None,
                "fs_layer",
            ))
        };
        let pipelines = match self.pipelines.lock() {
            Ok(mut map) => {
                std::sync::Arc::clone(map.entry((1, format, None)).or_insert_with(build))
            }
            Err(_) => build(),
        };
        let joins = (!models.is_empty()).then(|| self.join_set_as(ctx, 1, format));
        let bind = |layer: &CompositeLayer<'_>, clear: bool| {
            if let Some(model) = models.iter().find(|m| &m.colour == layer.texture) {
                let params = [
                    (layer.opacity / 100.0).clamp(0.0, 1.0),
                    0.0,
                    near,
                    metres_per_w,
                ];
                let holdout = f32::from(u8::from(model.holdout));
                let past = f32::from(u8::from(past_light));
                let flags = [f32::from(u8::from(clear)), holdout, 0.0, past];
                let matrix = self.full_frame_matrix(width, height, None);
                return (
                    true,
                    self.join_group(ctx, model, matrix, params, flags, None),
                );
            }
            let uniform = LayerUniform {
                matrix: layer
                    .matrix(width as f32, height as f32, Some(&camera), None)
                    .to_cols_array_2d(),
                params: [
                    (layer.opacity / 100.0).clamp(0.0, 1.0),
                    f32::from(u8::from(clear)),
                    0.0,
                    0.0,
                ],
                target: [tw as f32, th as f32, near, metres_per_w],
                cut: [0.0; 4],
                piece: [[0.0; 4]; PIECE_CORNERS / 2],
            };
            let buffer = wgpu::util::DeviceExt::create_buffer_init(
                &ctx.device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("layer-depth-uniform"),
                    contents: bytemuck::bytes_of(&uniform),
                    usage: wgpu::BufferUsages::UNIFORM,
                },
            );
            let view = |t: &wgpu::Texture| t.create_view(&Default::default());
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("composite-depth-layer"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view(layer.texture)),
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
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&view(&self.white)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&view(&self.black)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&view(
                            layer.layer_mask.unwrap_or(&self.white),
                        )),
                    },
                ],
            });
            (false, group)
        };
        // Each run's 3D layers, after a clear of where they cover when the run
        // lies over something. The first run over nothing needs no clear.
        let mut over = under.is_some();
        type Draws = Vec<(bool, wgpu::BindGroup)>;
        let mut draws: Vec<(Draws, Draws)> = Vec::new();
        for run in runs {
            let solid: Vec<&CompositeLayer<'_>> = run.iter().filter(|l| l.three_d).collect();
            if solid.is_empty() {
                continue;
            }
            let clears = if over {
                solid.iter().map(|l| bind(l, true)).collect()
            } else {
                Vec::new()
            };
            draws.push((clears, solid.iter().map(|l| bind(l, false)).collect()));
            over = true;
        }
        let target_view = target.create_view(&Default::default());
        let mut encoder = ctx.encoder("composite-depth");
        if let Some(u) = under {
            encoder.copy_texture_to_texture(
                u.as_image_copy(),
                target.as_image_copy(),
                wgpu::Extent3d {
                    width: tw,
                    height: th,
                    depth_or_array_layers: 1,
                },
            );
        }
        {
            let far = f64::from(half::f16::MAX.to_f32());
            let load = match under {
                Some(_) => wgpu::LoadOp::Load,
                None => wgpu::LoadOp::Clear(wgpu::Color {
                    r: far,
                    g: far,
                    b: far,
                    a: 1.0,
                }),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite-depth"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if let (Some(depth), Some(clear)) = (&pipelines.depth, &pipelines.depth_clear) {
                for (clears, binds) in &draws {
                    for (join, (pipeline, list)) in
                        [4, 3].into_iter().zip([(clear, clears), (depth, binds)])
                    {
                        if list.is_empty() {
                            continue;
                        }
                        for (model, bind) in list {
                            match joins.as_ref().filter(|_| *model) {
                                Some(j) => {
                                    pass.set_pipeline(&j[join]);
                                    pass.set_bind_group(0, bind, &[]);
                                }
                                None => {
                                    pass.set_pipeline(pipeline);
                                    pass.set_bind_group(0, bind, &[0]);
                                }
                            }
                            pass.draw(0..6, 0..1);
                        }
                    }
                }
            }
        }
        drop(encoder);
        target
    }

    /// As [`Self::composite_seeded`], with `cuts` (one per layer, or empty)
    /// from [`super::order::depth_order`]. A piece draws only that part of
    /// its layer. An unbroken run of layers cut by depth cuts where its
    /// layers meet, and a layer not cut that way ends the run.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_cut(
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
        cuts: &[Option<Cut>],
    ) -> wgpu::Texture {
        self.composite_joined(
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
            cuts,
            &[],
            false,
        )
    }

    /// As [`Self::composite_cut`], with `models`: a layer whose picture is one
    /// of theirs is a model's, placed full frame. In a run cut by depth each
    /// of its pixels sits at the model's own depth there, so models and 3D
    /// layers cut through each other.
    ///
    /// ponytail: a model draws Normal in a run cut by depth, whatever its
    /// blend mode, and takes no track matte or mask there.
    ///
    /// With `display` the layers mix in display values, as a comp that blends
    /// in display asks: the target holds display values while they go in, and
    /// what comes back is linear, as it is otherwise.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_joined(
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
        cuts: &[Option<Cut>],
        models: &[ModelPicture],
        display: bool,
    ) -> wgpu::Texture {
        self.composite_drawn(
            ctx,
            (width, height),
            background,
            layers,
            camera,
            seed,
            render_scale,
            samples,
            region,
            cuts,
            models,
            display,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn composite_drawn(
        &self,
        ctx: &GpuContext,
        (width, height): (u32, u32),
        background: [f64; 4],
        layers: &[CompositeLayer<'_>],
        camera: Option<Mat4>,
        seed: Option<&wgpu::Texture>,
        render_scale: f32,
        samples: u32,
        region: Option<Region>,
        cuts: &[Option<Cut>],
        models: &[ModelPicture],
        display: bool,
        gas: Option<&Gas>,
    ) -> wgpu::Texture {
        let shown = f32::from(u8::from(display));
        let background = if display {
            display_colour(background)
        } else {
            background
        };
        let model_of = |l: &CompositeLayer<'_>| models.iter().find(|m| &m.colour == l.texture);
        let cut_of = |i: usize| cuts.get(i).copied().flatten();
        let (tw, th) = match region {
            Some(r) => r.target_size(render_scale),
            None => scaled_size(width, height, render_scale),
        };
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("comp-frame"),
            size: wgpu::Extent3d {
                width: tw,
                height: th,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ctx.working(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        // The multisample colour attachment, when anti-aliasing is on: one
        // texture for the whole composite, whose contents persist between the
        // pass segments below (docs/impl/anti-aliasing.md §3). Nothing samples
        // it, but it is made readable anyway: AMD's Vulkan driver resolves a
        // render-only one about 3 ms slower at 4K.
        // A run cut by depth needs a depth texture at the same count.
        let samples = if cuts.iter().any(|c| matches!(c, Some(Cut::Depth(_)))) {
            ctx.cut_sample_count(samples)
        } else if cuts.iter().all(Option::is_none)
            && models.is_empty()
            && gas.is_none()
            && layers.iter().all(|l| {
                let matrix = l.matrix(width as f32, height as f32, camera.as_ref(), region);
                edges::meet_pixels(&matrix, (tw, th))
            })
        {
            1
        } else {
            samples
        }
        .max(1);
        let msaa = (samples > 1).then(|| {
            self.attachment(
                ctx,
                &wgpu::TextureDescriptor {
                    label: Some("comp-frame-msaa"),
                    size: wgpu::Extent3d {
                        width: tw,
                        height: th,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format: ctx.working(),
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
            )
        });
        let msaa_view = msaa.as_ref().map(|t| t.create_view(&Default::default()));
        let pipelines = self.pipelines(ctx, samples, None);
        // Where a pass draws, and where its result lands. Without MSAA the two
        // are the same texture and there is no resolve; with it, geometry goes
        // to the multisample attachment and each pass resolves into `target` —
        // which is what keeps the snapshot copy and the caller reading a
        // single-sample picture (trap 3).
        let attachment = |load: wgpu::LoadOp<wgpu::Color>| match &msaa_view {
            Some(ms) => wgpu::RenderPassColorAttachment {
                view: ms,
                resolve_target: Some(&view),
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            },
            None => wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            },
        };
        // Snapshot of the accumulation for shader-computed blends: one
        // per-frame scratch, copied into just before each such layer draws.
        // A holdout's plate is another, copied as its run starts.
        let needs_snapshot = layers.iter().any(|l| l.blend.uses_snapshot());
        let holdouts = models.iter().any(|m| m.holdout);
        let [snapshot, plate] = [needs_snapshot, holdouts].map(|needed| {
            needed.then(|| {
                ctx.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("comp-dst-snapshot"),
                    size: wgpu::Extent3d {
                        width: tw,
                        height: th,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: ctx.working(),
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            })
        });

        let size = std::mem::size_of::<LayerUniform>() as u64;
        let stride = wgpu::util::align_to(
            size,
            u64::from(ctx.device.limits().min_uniform_buffer_offset_alignment),
        );
        let mut bytes = vec![0u8; (stride * layers.len().max(1) as u64) as usize];
        for (i, layer) in layers.iter().enumerate() {
            let uniform = LayerUniform {
                matrix: match model_of(layer) {
                    Some(_) => self.full_frame_matrix(width, height, region),
                    None => layer
                        .matrix(width as f32, height as f32, camera.as_ref(), region)
                        .to_cols_array_2d(),
                },
                params: [
                    (layer.opacity / 100.0).clamp(0.0, 1.0),
                    f32::from(layer.matte.is_some()),
                    f32::from(layer.matte.as_ref().is_some_and(|m| m.luma)),
                    f32::from(layer.matte.as_ref().is_some_and(|m| m.inverted)),
                ],
                target: [
                    tw as f32,
                    th as f32,
                    layer.blend.snapshot_mode(),
                    f32::from(layer.premultiplied),
                ],
                cut: match cut_of(i) {
                    Some(Cut::Depth(z)) => [z, 0.0, shown, 0.0],
                    Some(Cut::Piece { count, .. }) => [0.0, count as f32, shown, 0.0],
                    None => [0.0, 0.0, shown, 0.0],
                },
                piece: match cut_of(i) {
                    Some(Cut::Piece { corners, .. }) => std::array::from_fn(|k| {
                        let (a, b) = (corners[2 * k], corners[2 * k + 1]);
                        [a[0], a[1], b[0], b[1]]
                    }),
                    _ => [[0.0; 4]; PIECE_CORNERS / 2],
                },
            };
            bytes[i * stride as usize..][..size as usize]
                .copy_from_slice(bytemuck::bytes_of(&uniform));
        }
        let uniforms = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("layer-uniforms"),
                contents: &bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        type Picture = (
            wgpu::Texture,
            Option<wgpu::Texture>,
            Option<wgpu::Texture>,
            bool,
        );
        // A texture hashes by its id, which never changes.
        #[allow(clippy::mutable_key_type)]
        let mut pictures: std::collections::HashMap<Picture, usize> =
            std::collections::HashMap::new();
        let mut groups: Vec<wgpu::BindGroup> = Vec::new();
        let picture_of: Vec<usize> = layers
            .iter()
            .map(|layer| {
                let key = (
                    layer.texture.clone(),
                    layer.matte.as_ref().map(|m| m.texture.clone()),
                    layer.layer_mask.cloned(),
                    layer.blend.uses_snapshot(),
                );
                *pictures.entry(key).or_insert_with(|| {
                    groups.push(
                        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("composite-layer"),
                            layout: &self.layout,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: wgpu::BindingResource::TextureView(
                                        &layer.texture.create_view(&Default::default()),
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                        buffer: &uniforms,
                                        offset: 0,
                                        size: wgpu::BufferSize::new(size),
                                    }),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 3,
                                    resource: wgpu::BindingResource::TextureView(
                                        &layer
                                            .matte
                                            .as_ref()
                                            .map(|m| m.texture)
                                            .unwrap_or(&self.white)
                                            .create_view(&Default::default()),
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 5,
                                    resource: wgpu::BindingResource::TextureView(
                                        &layer
                                            .layer_mask
                                            .unwrap_or(&self.white)
                                            .create_view(&Default::default()),
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 4,
                                    resource: wgpu::BindingResource::TextureView(
                                        &if layer.blend.uses_snapshot() {
                                            snapshot.as_ref().unwrap_or(&self.black)
                                        } else {
                                            &self.black
                                        }
                                        .create_view(&Default::default()),
                                    ),
                                },
                            ],
                        }),
                    );
                    groups.len() - 1
                })
            })
            .collect();

        let seen_at =
            |l: &CompositeLayer<'_>| l.matrix(width as f32, height as f32, camera.as_ref(), region);
        let placed = layers.iter().map(|l| (l, model_of(l), seen_at(l)));
        let fronts = self.gas_fronts(ctx, gas, (tw, th), placed);
        let front_of = |idx: usize| fronts.get(idx).and_then(Option::as_ref);
        let mut encoder = ctx.encoder("composite");

        // Draw in pass segments: shader-computed blends need the accumulated
        // target copied out first (a copy cannot happen inside a pass).
        let clear = wgpu::LoadOp::Clear(wgpu::Color {
            r: background[0],
            g: background[1],
            b: background[2],
            a: background[3],
        });
        // A seed replaces the clear: the target starts as the previous
        // stage's pixels, and every pass loads instead of clearing.
        //
        // Without MSAA that is a straight texture copy, as it always was. With
        // it the copy is invalid — `copy_texture_to_texture` cannot cross sample
        // counts (trap 1) — so the seed is *drawn* full-frame into the
        // multisample attachment instead, by `fs_seed`, which reads its own
        // pixel with `textureLoad` and so reproduces the seed exactly.
        // A comp that blends in display draws it too, as display values.
        // `seed_keep` holds the uniform buffer and bind group alive until submit.
        let mut seed_keep: Option<(wgpu::Buffer, wgpu::BindGroup)> = None;
        if let Some(s) = seed {
            match (&msaa_view, display) {
                (None, false) => encoder.copy_texture_to_texture(
                    s.as_image_copy(),
                    target.as_image_copy(),
                    wgpu::Extent3d {
                        width: tw,
                        height: th,
                        depth_or_array_layers: 1,
                    },
                ),
                _ => {
                    seed_keep = Some(self.seed_draw(
                        ctx,
                        &mut encoder,
                        pipelines.seed.as_ref(),
                        s,
                        attachment(wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)),
                        (width, height),
                        if display { Seed::ToDisplay } else { Seed::Copy },
                    ));
                }
            }
        }
        // A run cut by depth draws in three goes. Each layer lays its depth
        // down, so the nearest one at every pixel is known. Then all that
        // lies behind that nearest one draws, farthest first, and then the
        // nearest one over it. What is solid comes out right whatever the
        // order, and where see-through layers meet, all but the front one go
        // by the sort.
        #[derive(Clone, Copy, PartialEq)]
        enum Go {
            Plain,
            Depth,
            Behind,
            Front,
            Over,
            Veil,
        }
        let by_depth = |j: usize| matches!(cut_of(j), Some(Cut::Depth(_)));
        let mut draws: Vec<(usize, Go, Option<usize>)> = Vec::with_capacity(layers.len());
        let mut i = 0usize;
        while i < layers.len() {
            let end = (i..layers.len())
                .find(|&j| !by_depth(j))
                .unwrap_or(layers.len());
            if end == i {
                draws.push((i, Go::Plain, None));
                i += 1;
                continue;
            }
            let veils = |j: &usize| model_of(&layers[*j]).is_some_and(|m| m.veil.is_some());
            for go in [Go::Depth, Go::Behind] {
                draws.extend((i..end).map(|j| (j, go, Some(i))));
            }
            draws.extend(
                (i..end)
                    .filter(|j| !veils(j))
                    .map(|j| (j, Go::Front, Some(i))),
            );
            for go in [Go::Over, Go::Veil] {
                draws.extend((i..end).filter(veils).map(|j| (j, go, Some(i))));
            }
            i = end;
        }
        let cut_depth = (draws.len() > layers.len()).then(|| {
            let depth =
                ctx.pool
                    .depth_attachment(ctx, tw, th, CUT_DEPTH, samples, "comp-cut-depth");
            (
                self.pipelines(ctx, samples, Some(wgpu::CompareFunction::Less)),
                self.pipelines(ctx, samples, Some(wgpu::CompareFunction::Equal)),
                depth.create_view(&Default::default()),
                depth,
            )
        });
        let joins = (cut_depth.is_some() && !models.is_empty()).then(|| match gas {
            Some(g) => self.gas_join_set(ctx, samples, g),
            None => self.join_set(ctx, samples),
        });
        let gassed = gas.map(|g| {
            let sets = [
                None,
                Some(wgpu::CompareFunction::Less),
                Some(wgpu::CompareFunction::Equal),
            ]
            .map(|cut| self.gas_set(ctx, samples, cut, g));
            (sets, g)
        });
        let joined: Vec<Option<wgpu::BindGroup>> = match joins {
            Some(_) => layers
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    let (Some(Cut::Depth(z)), Some(model)) = (cut_of(i), model_of(l)) else {
                        return None;
                    };
                    let params = [(l.opacity / 100.0).clamp(0.0, 1.0), z, 0.0, 0.0];
                    let matrix = self.full_frame_matrix(width, height, region);
                    let laid = if model.veil.is_some() { SOLID } else { 0.0 };
                    let flags = [0.0, f32::from(u8::from(model.holdout)), shown, laid];
                    let under = plate.as_ref().filter(|_| model.holdout);
                    Some(self.join_group(ctx, model, matrix, params, flags, under))
                })
                .collect(),
            None => Vec::new(),
        };
        // A draw that reads the snapshot, which has to be taken first, unless
        // it is the next piece of the picture just drawn: pieces of a layer
        // never overlap, so they read the same one.
        let piece = |idx: usize| matches!(cut_of(idx), Some(Cut::Piece { .. }));
        let snaps = |k: usize| {
            let (idx, go, _) = draws[k];
            go != Go::Depth
                && layers[idx].blend.uses_snapshot()
                && !(k > 0 && piece(idx) && piece(draws[k - 1].0) && {
                    let before = draws[k - 1].0;
                    picture_of[before] == picture_of[idx] && before != idx
                })
        };
        let plate_at = |k: usize| {
            let run = draws[k].2;
            run.is_some()
                && (k == 0 || draws[k - 1].2 != run)
                && draws.iter().any(|&(j, _, r)| {
                    r == run
                        && models
                            .iter()
                            .any(|m| m.holdout && &m.colour == layers[j].texture)
                })
        };
        let mut cleared: Option<usize> = None;
        let mut first_pass = seed.is_none();
        let mut k = 0usize;
        while k < draws.len() {
            let run = draws[k].2;
            for (wanted, into) in [(snaps(k), &snapshot), (plate_at(k), &plate)] {
                if let (true, Some(snap)) = (wanted, into) {
                    if first_pass {
                        // Materialise the background before snapshotting. With
                        // MSAA this pass resolves too, so the snapshot copy
                        // below reads a real single-sample background.
                        let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("composite-clear"),
                            color_attachments: &[Some(attachment(clear))],
                            ..Default::default()
                        });
                        first_pass = false;
                    }
                    encoder.copy_texture_to_texture(
                        target.as_image_copy(),
                        snap.as_image_copy(),
                        wgpu::Extent3d {
                            width: tw,
                            height: th,
                            depth_or_array_layers: 1,
                        },
                    );
                }
            }
            let mut end = k + 1;
            while end < draws.len() && !snaps(end) && draws[end].2 == run {
                end += 1;
            }
            let resolve = end == draws.len() || snaps(end) || plate_at(end);
            let depth = match (run, &cut_depth) {
                (Some(run), Some((_, _, view, _))) => {
                    let load = if cleared == Some(run) {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(0.0)
                    };
                    cleared = Some(run);
                    Some(wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    })
                }
                _ => None,
            };
            let marches = draws[k..end].iter().filter(|d| layers[d.0].three_d);
            let tiles = self.gas_tiles(ctx, (tw, th), gas, marches.count());
            for (n, &[x, y, w, h]) in tiles.iter().enumerate() {
                let mut depth = depth.clone();
                if n > 0 {
                    drop(encoder);
                    ctx.flush();
                    encoder = ctx.encoder("composite");
                    if let Some(ops) = depth.as_mut().and_then(|d| d.depth_ops.as_mut()) {
                        ops.load = wgpu::LoadOp::Load;
                    }
                }
                let resolve = resolve && n + 1 == tiles.len();
                // `LoadOp::Load` loads the MULTISAMPLE attachment, whose
                // contents persist between passes — not the resolve target,
                // which the API offers no way to load from and which is not
                // what is wanted anyway (docs/impl/anti-aliasing.md §3).
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("composite"),
                    color_attachments: &[Some({
                        let mut colour = attachment(if first_pass {
                            clear
                        } else {
                            wgpu::LoadOp::Load
                        });
                        colour.resolve_target = colour.resolve_target.filter(|_| resolve);
                        colour
                    })],
                    depth_stencil_attachment: depth,
                    ..Default::default()
                });
                first_pass = false;
                rpass.set_scissor_rect(x, y, w, h);
                for &(idx, go, _) in &draws[k..end] {
                    if let (Some(Some(group)), Some(j)) = (joined.get(idx), &joins) {
                        let holdout = model_of(&layers[idx]).is_some_and(|m| m.holdout);
                        rpass.set_pipeline(
                            &j[match (go, holdout) {
                                (Go::Depth, _) => 0,
                                (Go::Veil, _) if layers[idx].blend == Blend::Erase => 10,
                                (Go::Veil, _) => 9,
                                (Go::Over, _) if layers[idx].blend == Blend::Erase => 12,
                                (Go::Over, _) => 11,
                                (Go::Front, _) if layers[idx].blend == Blend::Erase => 7,
                                _ if layers[idx].blend == Blend::Erase => 8,
                                (Go::Front, false) => 1,
                                (Go::Front, true) => 5,
                                (_, false) => 2,
                                (_, true) => 6,
                            }],
                        );
                        rpass.set_bind_group(0, group, &[]);
                        if let Some(g) = gas {
                            rpass.set_bind_group(1, front_of(idx).unwrap_or(&g.group), &[]);
                        }
                        rpass.draw(0..6, 0..1);
                        continue;
                    }
                    let which = match (go, &cut_depth) {
                        (Go::Behind, Some(_)) => 1,
                        (Go::Depth | Go::Front | Go::Over | Go::Veil, Some(_)) => 2,
                        _ => 0,
                    };
                    let through = gassed
                        .as_ref()
                        .filter(|_| layers[idx].three_d && model_of(&layers[idx]).is_none());
                    let set = match (through, &cut_depth) {
                        (Some((sets, _)), _) => &sets[which],
                        (None, Some((behind, _, _, _))) if which == 1 => behind,
                        (None, Some((_, front, _, _))) if which == 2 => front,
                        _ => &pipelines,
                    };
                    let pipeline = match (go, layers[idx].blend) {
                        (Go::Depth, _) => set.depth.as_ref(),
                        (_, Blend::Normal) => Some(&set.normal),
                        (_, Blend::Add) => Some(&set.add),
                        (_, Blend::Multiply) => Some(&set.multiply),
                        (_, Blend::Plus) => Some(&set.plus),
                        (_, Blend::Erase) => Some(&set.erase),
                        _ => Some(&set.snapshot),
                    };
                    let Some(pipeline) = pipeline else {
                        continue;
                    };
                    let vertices = match cut_of(idx) {
                        Some(Cut::Piece { count, .. }) => count.saturating_sub(2) as u32 * 3,
                        _ => 6,
                    };
                    rpass.set_pipeline(pipeline);
                    rpass.set_bind_group(
                        0,
                        &groups[picture_of[idx]],
                        &[(idx as u64 * stride) as u32],
                    );
                    if let Some((_, g)) = through {
                        rpass.set_bind_group(1, front_of(idx).unwrap_or(&g.group), &[]);
                    }
                    rpass.draw(0..vertices, 0..1);
                    if go != Go::Depth && layers[idx].blend == Blend::Multiply {
                        rpass.set_pipeline(&set.uncovered);
                        rpass.draw(0..vertices, 0..1);
                    }
                }
            }
            k = end;
        }
        if first_pass {
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("composite-clear"),
                color_attachments: &[Some(attachment(clear))],
                ..Default::default()
            });
        }
        // A target of display values goes back to linear before anyone reads it.
        let (target, linear_keep) = if display {
            let (linear, keep) = self.to_linear(ctx, &mut encoder, &target, (width, height));
            (linear, Some(keep))
        } else {
            (target, None)
        };
        // Recording ends here; whether the buffer goes to the driver now or at
        // the end of the frame's batch is the encoder guard's business.
        // The seed's buffer and bind group are released after it either way —
        // the recorded commands hold their own references to what they use, so
        // the deferred submission still has them.
        drop(encoder);
        drop(seed_keep);
        drop(linear_keep);
        if let Some((.., depth)) = cut_depth.filter(|_| ctx.in_frame()) {
            ctx.pool.put(depth);
        }
        if let Some(msaa) = msaa {
            self.give_back(ctx, msaa);
        }
        target
    }
}
