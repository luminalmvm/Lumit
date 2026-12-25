use super::*;

pub(super) fn adjusts_everything(l: &CompLayerDraw, (width, height): (u32, u32)) -> bool {
    let spans = |at: f32, anchor: f32, percent: f32, size: f32, comp: u32| {
        let scale = percent / 100.0;
        let start = at - anchor * scale;
        scale > 0.0 && start <= 0.0 && start + size * scale >= comp as f32
    };
    l.opacity >= 100.0
        && l.mask_cov.is_none()
        && l.matte.is_none()
        && l.pre.is_none()
        && !l.three_d
        && [l.rotation_deg, l.rotation_x_deg, l.rotation_y_deg, l.z] == [0.0; 4]
        && spans(l.position.0, l.anchor.0, l.scale.0, l.natural_size.0, width)
        && spans(
            l.position.1,
            l.anchor.1,
            l.scale.1,
            l.natural_size.1,
            height,
        )
}

pub(super) fn stays_solid(l: &CompLayerDraw, below: &[CompLayerDraw], ground: [f64; 4]) -> bool {
    use lumit_gpu::composite::Blend;
    let cuts = |b: &CompLayerDraw| {
        b.blend == Blend::Erase || matches!(b.source, DrawSource::Model(_) | DrawSource::Haze(_))
    };
    ground[3] >= 1.0
        && l.blend == Blend::Normal
        && !below.iter().any(cuts)
        && (l.fx.iter()).all(|op| lumit_core::fx::crop_reach::keeps_solid(&op))
}

impl Realiser<'_> {
    /// Accumulation motion blur (docs/08 §3.26, docs/impl/temporal-rerender.md
    /// §3): render each sub-frame below-stack through the same realise path,
    /// average the N finished composites with the hardware additive-at-`1/N` pass
    /// ([`lumit_gpu::composite::Compositor::accumulate`]), then blend that average against
    /// the frame-time below-composite `below` by `mix` (a linear interpolation
    /// the additive blend gives exactly). The result stands in for the
    /// below-composite the adjustment's own effects and coverage blend see. A
    /// still scene averages back to `below` bit-for-bit; a moving one smears.
    /// Export runs the identical combine, so the two agree.
    pub(super) fn accumulate_below(
        &self,
        width: u32,
        height: u32,
        background: [f64; 4],
        ab: &AccumulationBelow,
        below: &wgpu::Texture,
    ) -> wgpu::Texture {
        if ab.samples.is_empty() {
            // No samples (N < 2) degrades to the plain below — never a panic.
            return below.clone();
        }
        // The sub-frames and `below` are all at the ACTUAL raster size; the
        // combine is a full-frame identity pass, so it runs at that size too.
        let (tw, th) = lumit_gpu::composite::scaled_size(width, height, self.render_scale);
        // **The Matte scales Shutter angle per pixel**. With none bound
        // — the default, and every project saved before this — the equal-weight
        // hardware pass below runs exactly as it always did, byte for byte.
        // With one, each pixel's weights come from how far open its
        // own shutter is, and the average is taken over a shorter slice of the
        // same N moments, shrunk toward the frame's own instant.
        let matte = self
            .render_layer_inputs(
                std::slice::from_ref(&ab.matte),
                tw,
                th,
                (width as f32, height as f32),
                None,
            )
            .into_iter()
            .next()
            .and_then(|slot| slot.texture(below).cloned());
        // Each sample is rendered, folded into the running average, and let go
        // of before the next one starts.
        //
        // **This is the whole shape of the thing.** The samples used to be
        // collected into a `Vec` and handed to the combine in one go, which
        // meant N finished composites alive together: a thirty-two-sample
        // shutter at 4K is two gigabytes of them, waiting for a pass that reads
        // each exactly once and never looks at it again. Both combines were
        // already one-sample-at-a-time internally; all that was needed was to
        // let the samples arrive that way.
        //
        // Peak memory is now flat in N — the accumulator plus whichever sample
        // is in hand — and the arithmetic is unchanged, which is the part that
        // had to be got right rather than merely made smaller. The equal-weight
        // path still sums in fp32 across the same two ping-ponged targets, in
        // the same order, resolving once at the end;
        // `streaming_accumulation_matches_the_one_shot` in `lumit-gpu` holds
        // that byte for byte against the previous implementation.
        let n = ab.samples.len();
        let sample_at = |k: usize| -> Option<wgpu::Texture> {
            let sample = ab.samples.get(k)?;
            let (draws, camera) = (&sample.draws, sample.camera);
            if let Some(name) = sample.name.get() {
                return Some(self.realise_nested(
                    Some(*name),
                    None,
                    camera,
                    width,
                    height,
                    background,
                    draws,
                ));
            }
            let frame = self.realise(camera, width, height, background, draws);
            // Hand this sample's work to the card, no more than a batch behind.
            // A frame is one batch, and nothing a batch allocates comes back
            // until it has run: with the N samples inside it, every sample's
            // intermediates stayed alive together. Eight samples over one
            // 1080p layer held 2.1 GB against 200 MB for the frame alone,
            // which is enough to take a card down. A card short of memory is
            // waited for after every sample.
            self.ctx.flush_paced();
            Some(frame)
        };

        let shutter = crate::graph_draw::Shutter {
            mix: ab.mix,
            matte_channel: ab.matte_channel,
            matte_invert: ab.matte_invert,
            anchor: ab.anchor,
        };
        self.averaged((tw, th), n, sample_at, matte, &shutter, below)
    }

    pub(super) fn averaged(
        &self,
        (tw, th): (u32, u32),
        n: usize,
        mut sample_at: impl FnMut(usize) -> Option<wgpu::Texture>,
        matte: Option<wgpu::Texture>,
        shutter: &crate::graph_draw::Shutter,
        below: &wgpu::Texture,
    ) -> wgpu::Texture {
        let average = if let Some(matte) = matte {
            // Channel and Invert, once, before anything reads it. The
            // dispatch seam does this for every other effect; this one has no
            // dispatch, so it does it here.
            let matte = if lumit_core::fx::cpu::matte_needs_prepare(
                shutter.matte_channel,
                shutter.matte_invert,
            ) {
                self.fx.matte_prepare(
                    &self.ctx,
                    &matte,
                    tw,
                    th,
                    shutter.matte_channel,
                    shutter.matte_invert,
                )
            } else {
                matte
            };
            let mut acc: Option<wgpu::Texture> = None;
            for k in 0..n {
                let Some(frame) = sample_at(k) else { continue };
                acc = Some(self.fx.with_headroom(&self.ctx, |fx| {
                    let (ctx, acc, n) = (&self.ctx, acc.as_ref(), n as f32);
                    fx.accumulate_shutter_step(
                        ctx,
                        acc,
                        &frame,
                        &matte,
                        tw,
                        th,
                        shutter.anchor,
                        n,
                        k,
                    )
                }));
            }
            // `n` is not zero — the empty case returned above — so the loop ran
            // at least once unless every sample failed to render, which is the
            // plain below rather than a panic.
            match acc {
                Some(acc) => self.fx.at_working_depth(&self.ctx, acc),
                None => return below.clone(),
            }
        } else {
            let weight = 1.0 / n as f32;
            let mut running = self.compositor.accumulator(&self.ctx, tw, th);
            for k in 0..n {
                let Some(frame) = sample_at(k) else { continue };
                self.compositor
                    .add_into(&self.ctx, &mut running, &frame, weight);
            }
            self.compositor.resolve(&self.ctx, running)
        };
        let (mode, mix) = shutter.mix;
        if mode != 0 {
            self.fx
                .blend_mix(&self.ctx, below, &average, tw, th, mode, mix)
        } else if mix >= 1.0 {
            average
        } else {
            self.compositor
                .accumulate(&self.ctx, tw, th, &[(below, 1.0 - mix), (&average, mix)])
        }
    }

    /// The adjustment layer's comp-space coverage (docs/06 §1.5): its mask
    /// raster — white where the effects apply — placed by its transform,
    /// so the transform moves the coverage map, never the picture. No
    /// masks means full coverage (a white quad over the whole comp).
    /// One matte source rendered alone into comp space.
    ///
    /// Deliberately at FULL comp resolution whatever the render scale: the
    /// fragment samples the matte by normalised comp UV, so any size is
    /// correct — shrink it later if it ever shows in a profile.
    ///
    /// Both places a matte gates something come through here — an ordinary
    /// layer's picture, and an adjustment layer's coverage — so the two can
    /// never disagree about what a matte source looks like.
    ///
    /// `region` is the window the layer it gates is drawn into. The matte is
    /// read by where it sits in that target, so it has to cover the same window
    /// or the whole comp gets squeezed into it.
    pub(super) fn matte_texture(
        &self,
        width: u32,
        height: u32,
        cam_mat: Option<glam::Mat4>,
        m: &crate::draw::MatteDraw,
        region: Option<lumit_gpu::composite::Region>,
    ) -> wgpu::Texture {
        let mut held = None;
        for source in m.sources.iter().rev() {
            let texture = self.matte_source(width, height, cam_mat, source, region, held.as_ref());
            held = Some((texture, source.luma, source.inverted));
        }
        self.matte_source(width, height, cam_mat, m, region, held.as_ref())
    }

    fn matte_source(
        &self,
        width: u32,
        height: u32,
        cam_mat: Option<glam::Mat4>,
        m: &crate::draw::MatteDraw,
        region: Option<lumit_gpu::composite::Region>,
        held: Option<&(wgpu::Texture, bool, bool)>,
    ) -> wgpu::Texture {
        let linear = if let Some(n) = &m.nested {
            self.painted_input(n)
        } else {
            // Through the matte source's own colour space,
            // as its own picture would be: log footage read as
            // sRGB gates by the wrong shape, and a matte is
            // nothing but a shape.
            let size = m.rgba.size((m.tex_w, m.tex_h));
            self.kept_input(&m.rgba, size, m.format, &m.colour_space, !m.fx.is_empty())
        };
        // As for a layer input: a comp comes out at the render scale.
        let (lw, lh) = match &m.nested {
            Some(_) => (linear.width(), linear.height()),
            None => (m.tex_w, m.tex_h),
        };
        let linear = if m.fx.is_empty() {
            linear
        } else {
            let tables = self.load_tables(&m.own.colour_tables);
            // The matte source's **own** baked pictures, uploaded exactly as
            // the layer-input path uploads a referenced layer's. Without them
            // a track matte whose source wears a Roto brush or a Depth gated
            // the consumer with the source's plain footage.
            let roto: Vec<Option<wgpu::Texture>> = m
                .own
                .roto_mattes
                .iter()
                .map(|s| s.as_ref().map(|r| self.roto_texture(r, lw, lh)))
                .collect();
            let planes: Vec<Option<wgpu::Texture>> = m
                .own
                .planes
                .iter()
                .map(|slot| slot.as_ref().map(|p| self.plane_texture(p, lw, lh)))
                .collect();
            let side = crate::fxops::Side {
                roto: &roto,
                planes: &planes,
                late: None,
                neighbour: None,
                most: None,
                names: &[],
                from: 0,
            };
            // The graphs the matte source's own Node graph effects apply,
            // at the raster its stack runs on.
            let px = if m.natural_size.0 > 0.0 {
                lw as f32 / m.natural_size.0
            } else {
                1.0
            };
            let plans: Vec<GraphClosure<'_>> = m
                .own
                .graph_fx
                .iter()
                .map(|plan| {
                    Box::new(move |tex: wgpu::Texture, gw: u32, gh: u32| {
                        self.realise_graph(plan, Some(&tex), gw, gh, px)
                    }) as GraphClosure<'_>
                })
                .collect();
            let graphs: Vec<&dyn Fn(wgpu::Texture, u32, u32) -> wgpu::Texture> =
                plans.iter().map(|f| &**f).collect();
            let rescaled = (m.nested.is_some() && lw != m.tex_w && m.tex_w > 0).then(|| {
                let mut ops = m.fx.clone();
                ops.rescale_spatial(lw as f32 / m.tex_w as f32);
                ops
            });
            crate::fxops::run_ops(
                self.fx,
                &self.ctx,
                linear,
                lw,
                lh,
                rescaled.as_ref().unwrap_or(&m.fx),
                &[],
                &[],
                &tables,
                &self.render_op_inputs(&m.fx, &m.own.dof_inputs, (lw, lh), m.natural_size, None),
                &self.load_flare_lens(&m.own.flare_lens_files),
                &self.render_layer_inputs(&m.own.mattes, lw, lh, m.natural_size, None),
                &m.own.mask_paths,
                &m.own.points_schedules,
                &side,
                &graphs,
                // A matte's own stack is part of the layer it
                // gates, not a row of its own.
                None,
                None,
            )
        };
        // A stack that grew the raster (a Stroke outside, a
        // glow) is placed as the layer's own grown picture is,
        // so the matte reaches as far as the layer does.
        let grow = (
            linear.width() as f32 / lw as f32,
            linear.height() as f32 / lh as f32,
        );
        let (dx, dy) = grow_offset(m.natural_size, grow);
        self.compositor.composite_seeded(
            &self.ctx,
            width,
            height,
            [0.0, 0.0, 0.0, 0.0],
            &[lumit_gpu::composite::CompositeLayer {
                texture: &linear,
                size: grow_size(m.natural_size, grow),
                position: m.position,
                anchor: (m.anchor.0 + dx, m.anchor.1 + dy),
                scale: m.scale,
                rotation_deg: m.rotation_deg,
                opacity: m.opacity,
                matte: held.map(
                    |(texture, luma, inverted)| lumit_gpu::composite::MatteInput {
                        texture,
                        luma: *luma,
                        inverted: *inverted,
                    },
                ),
                blend: lumit_gpu::composite::Blend::Normal,
                z: m.z,
                rotation_x_deg: m.rotation_x_deg,
                rotation_y_deg: m.rotation_y_deg,
                three_d: m.three_d,
                layer_mask: None,
                pre: m.pre,
                premultiplied: m.nested.is_some() || !m.fx.is_empty(),
            }],
            cam_mat,
            None,
            1.0,
            1,
            region,
        )
    }

    pub(super) fn coverage_texture(
        &self,
        camera: Option<lumit_core::model::CameraPose>,
        width: u32,
        height: u32,
        l: &CompLayerDraw,
    ) -> wgpu::Texture {
        let src = match &l.mask_cov {
            Some((rgba, w, h)) => self.kept_codes(rgba, *w, *h),
            None => self.engine.upload_srgb8(&self.ctx, &[255; 4], 1, 1),
        };
        let linear = self.engine.linearise(&self.ctx, &src);
        let cam_mat = camera.map(|pose| crate::export::camera_mat(width, height, pose));
        // **The adjustment layer's own Matte**. An adjustment has no
        // picture for a matte to gate — what it has is coverage, which is
        // exactly where the effect lands, so the matte multiplies into that.
        // The result reads the way it does on any other layer: the stack
        // applies where the matte says and nowhere else. `None` on every
        // adjustment without one, which composites as it always did.
        let matte_tex = l
            .matte
            .as_ref()
            // No region: a comp with an adjustment layer never gets one.
            .map(|m| self.matte_texture(width, height, cam_mat, m, None));
        let matte = matte_tex
            .as_ref()
            .map(|mt| lumit_gpu::composite::MatteInput {
                texture: mt,
                luma: l.matte.as_ref().is_some_and(|m| m.luma),
                inverted: l.matte.as_ref().is_some_and(|m| m.inverted),
            });
        // Rendered at the render scale: `adjust_blend` reads coverage texel by
        // texel against the below/processed rasters, so they must match.
        self.compositor.composite_seeded(
            &self.ctx,
            width,
            height,
            [0.0, 0.0, 0.0, 0.0],
            &[lumit_gpu::composite::CompositeLayer {
                texture: &linear,
                size: l.natural_size,
                position: l.position,
                anchor: l.anchor,
                scale: l.scale,
                rotation_deg: l.rotation_deg,
                // Layer opacity is applied once, in the blend itself.
                opacity: 100.0,
                matte,
                blend: lumit_gpu::composite::Blend::Normal,
                z: l.z,
                rotation_x_deg: l.rotation_x_deg,
                rotation_y_deg: l.rotation_y_deg,
                three_d: l.three_d,
                layer_mask: None,
                pre: l.pre,
                premultiplied: false,
            }],
            cam_mat,
            None,
            self.render_scale,
            self.samples,
            // Coverage is only asked for by an adjustment layer, and a region
            // is refused whenever the comp has one — see `realise_region`.
            None,
        )
    }
}
