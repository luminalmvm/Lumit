use super::*;

impl Realiser<'_> {
    /// Realise a draw list into a linear comp texture (recursive for
    /// Nested), staging at each Adjust draw (docs/06 §1.5): everything
    /// before it composites into an intermediate, the adjustment's stack
    /// runs on that, and the two blend by coverage; the draws after
    /// composite straight onto the blended result (seeded, no resample).
    pub fn realise(
        &self,
        camera: Option<lumit_core::model::CameraPose>,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompLayerDraw],
    ) -> wgpu::Texture {
        self.realise_region(camera, width, height, background, layers, None, None)
    }

    pub(crate) fn magnified(&self, k: f32) -> Realiser<'_> {
        Realiser {
            ctx: self.handle_after_flush(),
            render_scale: self.render_scale * k,
            ..*self
        }
    }

    pub(super) fn within_limit(&self, width: u32, height: u32) -> Option<Realiser<'_>> {
        let most = crate::build::raster_scale::most(width, height) as f32;
        (self.render_scale > most).then(|| Realiser {
            ctx: self.handle_after_flush(),
            render_scale: most,
            ..*self
        })
    }

    /// A nested comp's picture: the texture held under its frame key
    /// when there is one, else [`Self::realise`] and — on a committed render —
    /// file it. The three places a Precomp is realised (a layer, a matte, a
    /// layer input) all come through here, so "the same nested comp used in
    /// five places renders once" (docs/06 §5.2) holds for every one of them.
    /// The texture is read-only downstream — the stack and the composite both
    /// make new textures — so handing the same one out twice is safe.
    pub fn realise_nested(
        &self,
        key: Option<u128>,
        camera: Option<lumit_core::model::CameraPose>,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompLayerDraw],
    ) -> wgpu::Texture {
        let Some(key) = key else {
            self.fx_cache.borrow_mut().enter_nested(true);
            let made = self.realise(camera, width, height, background, layers);
            self.fx_cache.borrow_mut().enter_nested(false);
            // Unnamed, so made again every time it is asked for (a rebuild at
            // another moment, as Time loop's next lap): what it made on the way
            // is let go now, or a comp with many such Precomps holds every one
            // of their working pictures until the whole frame is submitted.
            self.ctx.flush();
            return made;
        };
        let key = crate::fxops::nested_texture_key(key, self.render_scale, self.samples);
        // A measured walk (docs/13 §7.1) wants a number on every row inside
        // the Precomp too, so it realises the nested comp whether or not the
        // picture is held — and still files what it made.
        let timing = self
            .profiler
            .is_some_and(crate::profile::FrameProfiler::timing);
        if !timing {
            if let Some(held) = self.fx_cache.borrow_mut().nested(key) {
                return held;
            }
        }
        if crate::cancel::requested() {
            crate::cancel::cut_short();
            return self.transparent(width, height);
        }
        let marks = self.nested_marks();
        self.fx_cache.borrow_mut().enter_nested(true);
        let made = self.realise(camera, width, height, background, layers);
        self.fx_cache.borrow_mut().enter_nested(false);
        // Handed to the card now rather than with the rest of the frame: a
        // frame of heavy Precomps recorded as one batch is one job seconds long,
        // and Windows resets a card whose job runs past its limit (TDR), taking
        // the renderer with it. Each Precomp is a job of its own instead, and
        // the card is kept close behind so what it finishes with is freed.
        self.ctx.flush_paced();
        // A frame asked to stop may have drawn this short.
        if !crate::cancel::requested() && self.nested_marks() == marks {
            self.fx_cache.borrow_mut().put_nested(key, made.clone());
        }
        made
    }

    /// The closures [`crate::fxops::run_ops`] calls in place of a `node_graph`
    /// op's kernel: one per plan the draw carries, in the same stack order
    /// (docs/impl/node-graph-comp.md §2.4).
    ///
    /// The graph is walked at the raster the host stack is running on, and its
    /// own boxes are rescaled by the very factor the host's px parameters were:
    /// `fx_ref_width` where the builder resolved against a wider raster (a
    /// Precomp layer's, an adjustment's), and the layer's own natural width
    /// otherwise, which is the scale its decode already applied.
    ///
    /// Empty on every layer that applies no graph, which allocates nothing.
    pub(super) fn graph_closures<'b>(
        &'b self,
        l: &'b CompLayerDraw,
        w: u32,
    ) -> Vec<GraphClosure<'b>> {
        let ref_w = l.fx_ref_width.unwrap_or(l.natural_size.0);
        let px = if ref_w > 0.0 { w as f32 / ref_w } else { 1.0 };
        l.graph_fx
            .iter()
            .map(|plan| {
                Box::new(move |tex: wgpu::Texture, gw: u32, gh: u32| {
                    self.realise_graph(plan, Some(&tex), gw, gh, px)
                }) as GraphClosure<'b>
            })
            .collect()
    }

    /// A transparent picture at `w` × `h` - what an unwired socket reads, and
    /// what a graph with nothing in it shows.
    ///
    /// The compositor with no layers, which is a clear to the background and
    /// nothing else, so the size is exactly the one asked for.
    pub(super) fn transparent(&self, w: u32, h: u32) -> wgpu::Texture {
        self.compositor
            .composite_with_camera(&self.ctx, w, h, [0.0, 0.0, 0.0, 0.0], &[], None)
    }

    /// **A node graph's picture** (docs/impl/node-graph-comp.md §2.3): the
    /// plan's steps walked in order, one texture kept per step, and the one
    /// the Output names handed back.
    ///
    /// `w` and `h` are the raster every step is made at. `scale` is how many of
    /// those raster pixels one of the graph's own frame pixels is, which is the
    /// render scale when the graph **is** the comp and the host stack's own
    /// px_scale when it is applied as an effect. One number for both, because
    /// both ask the same question: a Read box is placed in the graph's pixels,
    /// and a box's px parameters were resolved in them.
    ///
    /// `provided` is the picture handed in from outside - the layer's own at
    /// that point in the stack. `None` is the comp viewed on its own, where
    /// the first picture Input reads transparent (§1.5).
    ///
    /// **What the walk does not carry in v1** (§2.3), each the same boundary a
    /// group header takes: neighbour frames, flow fields, the below-stack,
    /// paint, lighting and all but Audio spectrum's mask paths. Each is a
    /// carriage a step would grow, and none blocks what the graph is for.
    ///
    /// Each step keeps its picture with its [`Bounds`], which can reach past
    /// the frame. Only the Output is cut back to it.
    pub fn realise_graph(
        &self,
        plan: &GraphDraw,
        provided: Option<&wgpu::Texture>,
        w: u32,
        h: u32,
        scale: f32,
    ) -> wgpu::Texture {
        use crate::fxops::LayerInput;
        let frame = Bounds::frame(w, h);
        let place = |(tex, from): (wgpu::Texture, Bounds), to: Bounds| {
            lumit_gpu::fx::fit_at(&self.ctx, tex, to.w, to.h, [from.x - to.x, from.y - to.y])
        };
        // One picture per step, `None` where the step reads transparent - an
        // unwired socket, a Read of an item somebody deleted, a Switch pointed
        // past its last picture. Nothing is allocated for one until a consumer
        // actually needs a picture to work on.
        let mut made: Vec<Option<(wgpu::Texture, Bounds)>> = Vec::with_capacity(plan.steps.len());
        let held = |made: &[Option<(wgpu::Texture, Bounds)>],
                    step: &Option<usize>|
         -> Option<(wgpu::Texture, Bounds)> {
            made.get((*step)?).cloned().flatten()
        };
        for step in &plan.steps {
            let tex = match step {
                GraphStep::Provided => provided.cloned().map(|t| (t, frame)),
                GraphStep::SceneDepth(n) => {
                    let depth = self.realise_scene_depth(n, None);
                    Some((
                        crate::fxops::layer_input::render_layer_input(
                            self.compositor,
                            &self.ctx,
                            w,
                            h,
                            &depth,
                            false,
                            n.width as f32,
                            n.height as f32,
                        ),
                        frame,
                    ))
                }
                // A further picture Input: a layer rendered alone, on the
                // depth pass's own road.
                GraphStep::Picture(input) => {
                    match self
                        .render_layer_inputs(
                            std::slice::from_ref(input),
                            w,
                            h,
                            (w as f32, h as f32),
                            None,
                        )
                        .into_iter()
                        .next()
                    {
                        Some(LayerInput::Texture(t) | LayerInput::Depth(t, _)) => Some((t, frame)),
                        // `ThisLayer` cannot reach here: a graph has no layer
                        // for a reference to name.
                        _ => None,
                    }
                }
                // A project item at default placement, realised alone - the
                // matte path's "render alone at comp size", in the graph's
                // frame.
                GraphStep::Read(draw) => {
                    let linear = match &draw.source {
                        DrawSource::Video(src, _) => self.engine.linearise(&self.ctx, src),
                        DrawSource::Pixels {
                            rgba,
                            tex_w,
                            tex_h,
                            format,
                            colour_space,
                        } => self.kept_input(rgba, (*tex_w, *tex_h), *format, colour_space, false),
                        DrawSource::Nested {
                            width,
                            height,
                            background,
                            draws,
                            camera,
                            key,
                            ..
                        } => {
                            self.realise_nested(*key, *camera, *width, *height, *background, draws)
                        }
                        DrawSource::Adjust
                        | DrawSource::Graph(_)
                        | DrawSource::Haze(_)
                        | DrawSource::Environment(_)
                        | DrawSource::Model(_) => self.transparent(1, 1),
                    };
                    // The placement is in the graph's own pixels, so it is
                    // carried into the raster by the one factor everything
                    // else in this walk is.
                    let size = (draw.natural_size.0 * scale, draw.natural_size.1 * scale);
                    let position = (draw.position.0 * scale, draw.position.1 * scale);
                    let anchor = (draw.anchor.0 * scale, draw.anchor.1 * scale);
                    // The whole picture is kept, wherever it lands, so a
                    // file bigger than the frame can still be scaled down
                    // into it by a box further on.
                    let m = lumit_gpu::composite::place_matrix(
                        position,
                        anchor,
                        draw.scale,
                        draw.rotation_deg,
                        0.0,
                        0.0,
                        0.0,
                    );
                    let mut reach = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                    for (x, y) in [(0.0, 0.0), (size.0, 0.0), (0.0, size.1), size] {
                        let px = m[0][0] * x + m[1][0] * y + m[3][0];
                        let py = m[0][1] * x + m[1][1] * y + m[3][1];
                        reach = [
                            reach[0].min(px),
                            reach[1].min(py),
                            reach[2].max(px),
                            reach[3].max(py),
                        ];
                    }
                    let bounds = Bounds::covering(reach, w, h, plan.room);
                    Some((
                        self.compositor.composite_seeded(
                            &self.ctx,
                            w,
                            h,
                            [0.0, 0.0, 0.0, 0.0],
                            &[lumit_gpu::composite::CompositeLayer {
                                texture: &linear,
                                size,
                                position,
                                anchor,
                                scale: draw.scale,
                                rotation_deg: draw.rotation_deg,
                                opacity: draw.opacity,
                                matte: None,
                                blend: lumit_gpu::composite::Blend::Normal,
                                z: 0.0,
                                rotation_x_deg: 0.0,
                                rotation_y_deg: 0.0,
                                three_d: false,
                                layer_mask: None,
                                pre: None,
                                premultiplied: draw.premultiplied(),
                            }],
                            None,
                            None,
                            1.0,
                            1,
                            (bounds != frame).then(|| bounds.region()),
                        ),
                        bounds,
                    ))
                }
                GraphStep::Fx {
                    input,
                    ops,
                    matte,
                    picture,
                    picture_depth,
                    colour_tables,
                    flare_lens_files,
                    roto,
                    plane,
                    baked_from,
                    points,
                    mask_paths,
                    ..
                } => {
                    let (tex, from) =
                        held(&made, input).unwrap_or_else(|| (self.transparent(w, h), frame));
                    // The box's px parameters were resolved in the graph's own
                    // frame; this is the raster they run on.
                    let mut ops = ops.clone();
                    ops.rescale_spatial(scale);
                    // Where the box's picture can reach, asked of each op with
                    // its places still measured from the frame's corner. The
                    // box runs on a raster that holds both that and what it
                    // was handed, with every place moved in to match.
                    let mut probe = ops.clone();
                    probe.set_in([0.0, 0.0], [0.0, 0.0, w as f32, h as f32]);
                    let want = Bounds::covering(
                        probe
                            .iter()
                            .fold(from.rect(), |rect, op| op.def.bounds(op.params, rect)),
                        w,
                        h,
                        plan.room,
                    );
                    let room = from.union(want);
                    let mut moved_paths = None;
                    if room != frame {
                        let (x, y) = (-room.x as f32, -room.y as f32);
                        ops.set_in([x, y], [x, y, w as f32, h as f32]);
                        moved_paths = ops.get(0).filter(|_| !mask_paths.is_empty()).map(|op| {
                            crate::build::audio_spectrum_levels::moved(
                                mask_paths,
                                op.params,
                                [x, y],
                            )
                        });
                    }
                    let tex = place((tex, from), room);
                    let luts = self.load_tables(colour_tables);
                    let flare_lens = self.load_flare_lens(flare_lens_files);
                    let bind = |step: &Option<usize>| match held(&made, step) {
                        Some(t) => LayerInput::Texture(place(t, room)),
                        None => LayerInput::Absent,
                    };
                    // What an analysis filed for the file this box reads, laid
                    // where that file's own picture is laid: the Read step it
                    // was made from says where. One op, so one slot apiece.
                    let read = baked_from.and_then(|i| match plan.steps.get(i) {
                        Some(GraphStep::Read(draw)) => Some(&**draw),
                        _ => None,
                    });
                    let roto = [roto.as_ref().zip(read).map(|(m, read)| {
                        let matte = upload_roto_matte(&self.ctx, m);
                        let laid = self.lay_as_read(&matte, (m.width, m.height), read, w, h, scale);
                        place((laid, frame), room)
                    })];
                    let planes = [plane.as_ref().zip(read).map(|(p, read)| {
                        let plane = self.upload_plane(p);
                        let laid = self.lay_as_read(&plane, (p.width, p.height), read, w, h, scale);
                        place((laid, frame), room)
                    })];
                    let out = crate::fxops::run_ops(
                        self.fx,
                        &self.ctx,
                        tex,
                        room.w,
                        room.h,
                        &ops,
                        &[],
                        &[],
                        &luts,
                        &[match bind(picture) {
                            LayerInput::Texture(t) if *picture_depth => LayerInput::Depth(t, None),
                            other => other,
                        }],
                        &flare_lens,
                        &[bind(matte)],
                        // A graph has no graph of its own to run here: a
                        // nested graph was lowered into these very steps
                        // rather than left as an op.
                        moved_paths.as_deref().unwrap_or(mask_paths),
                        points,
                        &crate::fxops::Side {
                            roto: &roto,
                            planes: &planes,
                            ..crate::fxops::Side::NONE
                        },
                        &[],
                        None,
                        None,
                    );
                    // An op that spreads, a blur, grows the raster evenly on
                    // each side. The picture keeps that, and what the ops
                    // said it reaches, and no more.
                    let grown = Bounds {
                        x: room.x - lumit_gpu::fx::centred(out.width(), room.w),
                        y: room.y - lumit_gpu::fx::centred(out.height(), room.h),
                        w: out.width(),
                        h: out.height(),
                    };
                    let [x0, y0, x1, y1] = want.rect();
                    let (gx, gy) = ((room.x - grown.x) as f32, (room.y - grown.y) as f32);
                    let keep =
                        Bounds::covering([x0 - gx, y0 - gy, x1 + gx, y1 + gy], w, h, plan.room);
                    Some((place((out, grown), keep), keep))
                }
                // A over B, both full-frame at identity on a transparent
                // ground: B first at Normal and full opacity, then A with the
                // mode and the opacity. An unwired A gives B; an unwired B
                // gives A over nothing.
                GraphStep::Dissolve {
                    input,
                    output,
                    mode,
                    mix,
                    matte,
                    channel,
                    invert,
                } => {
                    let masked = matte.is_some();
                    let pictures = [held(&made, input), held(&made, output), held(&made, matte)];
                    let room = pictures
                        .iter()
                        .flatten()
                        .fold(frame, |all, (_, at)| all.union(*at));
                    let [input, output, matte] = pictures.map(|p| match p {
                        Some(p) => place(p, room),
                        None => self.transparent(room.w, room.h),
                    });
                    let output = if *mode == 0 && *mix >= 1.0 {
                        output
                    } else {
                        self.fx
                            .blend_mix(&self.ctx, &input, &output, room.w, room.h, *mode, *mix)
                    };
                    let matte = match channel {
                        Some(c) if lumit_core::fx::cpu::matte_needs_prepare(*c, *invert) => self
                            .fx
                            .matte_prepare(&self.ctx, &matte, room.w, room.h, *c, *invert),
                        _ => matte,
                    };
                    let invert = channel.is_none() && *invert;
                    let (w, h) = (room.w, room.h);
                    let fx = self.fx;
                    let laid = if masked {
                        fx.matte_mix(&self.ctx, &input, &output, &matte, w, h, invert)
                    } else {
                        output
                    };
                    Some((laid, room))
                }
                GraphStep::Merge {
                    a,
                    b,
                    mode,
                    opacity,
                } => {
                    let (a, b) = (held(&made, a), held(&made, b));
                    if a.is_none() && b.is_none() {
                        None
                    } else {
                        fn full(
                            (texture, at): &(wgpu::Texture, Bounds),
                            blend: lumit_gpu::composite::Blend,
                            opacity: f32,
                        ) -> lumit_gpu::composite::CompositeLayer<'_> {
                            lumit_gpu::composite::CompositeLayer {
                                texture,
                                size: (at.w as f32, at.h as f32),
                                position: (at.x as f32, at.y as f32),
                                anchor: (0.0, 0.0),
                                scale: (100.0, 100.0),
                                rotation_deg: 0.0,
                                opacity,
                                matte: None,
                                blend,
                                z: 0.0,
                                rotation_x_deg: 0.0,
                                rotation_y_deg: 0.0,
                                three_d: false,
                                layer_mask: None,
                                pre: None,
                                // Every picture in a graph has been composited.
                                premultiplied: true,
                            }
                        }
                        let bounds = [&a, &b]
                            .into_iter()
                            .flatten()
                            .fold(frame, |all, (_, at)| all.union(*at));
                        let mut layers = Vec::with_capacity(2);
                        if let Some(b) = &b {
                            layers.push(full(b, lumit_gpu::composite::Blend::Normal, 100.0));
                        }
                        if let Some(a) = &a {
                            let mode = lumit_core::model::BlendMode::ALL
                                .get(*mode as usize)
                                .copied()
                                .unwrap_or(lumit_core::model::BlendMode::Normal);
                            layers.push(full(a, crate::build::blend_of(mode), *opacity));
                        }
                        Some((
                            self.compositor.composite_seeded(
                                &self.ctx,
                                w,
                                h,
                                [0.0, 0.0, 0.0, 0.0],
                                &layers,
                                None,
                                None,
                                1.0,
                                1,
                                (bounds != frame).then(|| bounds.region()),
                            ),
                            bounds,
                        ))
                    }
                }
                // The picture the Index names, and transparent when that
                // socket is unwired or the index is out of range.
                GraphStep::Switch { inputs, index } => usize::try_from(*index)
                    .ok()
                    .and_then(|i| inputs.get(i))
                    .and_then(|step| held(&made, step)),
            };
            made.push(tex);
        }
        let shown = plan
            .output
            .and_then(|step| made.get(step).cloned().flatten());
        // A graph walked as a composition of its own tells the Viewer how far
        // its picture reaches. One applied to a layer has no outline to draw.
        if let (None, Some(cell)) = (provided, self.graph_reach) {
            let scale = scale.max(1e-6);
            cell.set(
                shown
                    .as_ref()
                    .map(|(_, bounds)| *bounds)
                    .filter(|bounds| *bounds != frame)
                    .map(|bounds| Reach {
                        rect: bounds.rect().map(|v| v / scale),
                        at_limit: bounds.at_limit(w, h, plan.room),
                    }),
            );
        }
        match plan.output {
            // Cut back to the frame, the one place that happens.
            Some(_) => shown.map_or_else(|| self.transparent(w, h), |pic| place(pic, frame)),
            // Nothing wired to the Output, and the passthrough a dangling
            // Node graph effect degrades to.
            None => provided.cloned().unwrap_or_else(|| self.transparent(w, h)),
        }
    }
}
