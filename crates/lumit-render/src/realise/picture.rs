use super::{straight_to_composite, upload_roto_matte, Realiser};
use crate::draw::{CompLayerDraw, DrawSource, LayerInputDraw};
use lumit_gpu::fx::phys_map::OwnLight;

impl Realiser<'_> {
    /// A roto matte, filed at the file's own size, stretched to the `w × h`
    /// raster the stack runs on. A preview tier decodes below the file's
    /// size, and a matte cut round its centre there sat in the wrong place.
    pub(super) fn roto_texture(
        &self,
        m: &crate::draw::RotoMatteDraw,
        w: u32,
        h: u32,
    ) -> wgpu::Texture {
        let uploaded = upload_roto_matte(&self.ctx, m);
        if let Some(place) = &m.place {
            return self.baked_texture(&uploaded, place, w, h);
        }
        if (m.width, m.height) == (w, h) {
            return uploaded;
        }
        crate::fxops::layer_input::render_layer_input(
            self.compositor,
            &self.ctx,
            w,
            h,
            &uploaded,
            // Grey in all four channels reads as premultiplied, so a soft
            // edge keeps its value rather than being multiplied by itself.
            true,
            m.width as f32,
            m.height as f32,
        )
    }

    /// A Precomp layer read as another's input: its comp with the strokes on
    /// the layer itself over it and its masks cutting it.
    pub(super) fn painted_input(&self, n: &crate::draw::NestedInputDraw) -> wgpu::Texture {
        let nested = self.realise_nested(
            n.key,
            None,
            n.camera,
            n.width,
            n.height,
            n.background,
            &n.draws,
        );
        let (w, h) = (f64::from(n.width), f64::from(n.height));
        let painted = self.paint_over(nested, w, h, &n.paint, n.paint_time);
        self.cut(painted, n.mask_cov.as_ref())
    }

    fn flow_between(
        &self,
        layer: uuid::Uuid,
        (a, b): (&wgpu::Texture, &wgpu::Texture),
        names: Option<[u128; 2]>,
        phase: f32,
        params: &lumit_core::retime::FlowParams,
    ) -> wgpu::Texture {
        let (w, h) = (a.width(), a.height());
        if let (lumit_core::retime::FlowEngineChoice::Rife, Some(held)) = (params.engine, self.flow)
        {
            match self.model_between(held, a, b, phase) {
                Ok(painted) => {
                    crate::decode::note_synthesis(layer, None);
                    return painted;
                }
                Err(why) if held.borrow().refuse => {
                    held.borrow_mut().refused = Some(crate::decode::refusal_sentence(&why));
                }
                Err(why) => crate::decode::note_synthesis(layer, Some(why)),
            }
        }
        let painted = || {
            let set = crate::decode::flow_settings(params);
            let mut held = self.flow?.borrow_mut();
            let engine = held.engine.get_or_insert_with(|| {
                lumit_flow::FlowEngine::with_context(&self.ctx).stopping(crate::cancel::requested)
            });
            engine.between_pictures(&self.ctx, (a, b), names, phase, &set)
        };
        painted().unwrap_or_else(|| {
            self.compositor
                .accumulate(&self.ctx, w, h, &[(a, 1.0 - phase), (b, phase)])
        })
    }

    /// The picture between `a` and `b` as the model paints it, or why it did
    /// not. The model reads eight-bit colour, so a picture with anything above
    /// white is refused as a float source is. It has no alpha either, so a
    /// picture with gaps in it has its coverage painted again as grey.
    fn model_between(
        &self,
        held: &std::cell::RefCell<super::CompositeFlow>,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        phase: f32,
    ) -> Result<wgpu::Texture, crate::decode::SynthesisRefusal> {
        use lumit_core::pixels::{srgb_decode, srgb_encode};
        let (w, h) = (a.width(), a.height());
        // Asked first, so a machine with no pack reads nothing back.
        crate::decode::opened(&mut held.borrow_mut().synthesis)?;
        self.ctx.flush();
        let read = |t: &wgpu::Texture| {
            let px = self.engine.readback_linear_f32(&self.ctx, t);
            px.map_err(|e| crate::decode::SynthesisRefusal::Failed(e.to_string()))
        };
        let (pa, pb) = (read(a)?, read(b)?);
        let both = || pa.chunks_exact(4).chain(pb.chunks_exact(4));
        if both().any(|p| p[..3].iter().any(|v| *v > 1.0)) {
            return Err(crate::decode::SynthesisRefusal::FloatSource);
        }
        let colour = |px: &[f32]| -> Vec<u8> {
            let rgb = |p: &[f32]| [srgb_encode(p[0]), srgb_encode(p[1]), srgb_encode(p[2]), 255];
            px.chunks_exact(4).flat_map(rgb).collect()
        };
        let cover = |px: &[f32]| -> Vec<u8> {
            let grey = |p: &[f32]| [(p[3].clamp(0.0, 1.0) * 255.0).round() as u8; 4];
            px.chunks_exact(4).flat_map(grey).collect()
        };
        let (pw, ph) = (w as usize, h as usize);
        let mut flow = held.borrow_mut();
        let door = &mut flow.synthesis;
        let paint = |x: &[u8], y: &[u8], door: &mut _| {
            crate::decode::synthesised(door, x, y, pw, ph, phase, false)
        };
        let rgb = paint(&colour(&pa), &colour(&pb), door)?;
        let opaque = both().all(|p| p[3] >= 1.0);
        // An Add blend can leave colour above alpha, which is kept.
        let bounded = both().all(|p| p[..3].iter().all(|v| *v <= p[3]));
        let alpha = if opaque {
            None
        } else {
            Some(paint(&cover(&pa), &cover(&pb), door)?)
        };
        let px: Vec<u8> = rgb
            .chunks_exact(4)
            .enumerate()
            .flat_map(|(i, p)| {
                let al = alpha
                    .as_ref()
                    .and_then(|m| m.get(i * 4))
                    .map_or(1.0, |v| f32::from(*v) / 255.0);
                let c = |v: u8| srgb_decode(v).min(if bounded { al } else { 1.0 });
                [c(p[0]), c(p[1]), c(p[2]), al]
            })
            .flat_map(f32::to_le_bytes)
            .collect();
        Ok(self.engine.upload_float_frame(&self.ctx, &px, w, h))
    }

    /// `l`'s picture before it is lit or placed, how much its effects grew
    /// it, and the depth the mesh pass drew beside it when it is a model,
    /// which takes `shadows` and the comp's environment. `fx_ms` gathers each effect's own time when the
    /// frame is profiled. `seen` is what of the comp can show it.
    pub(super) fn layer_picture(
        &self,
        l: &CompLayerDraw,
        camera: Option<lumit_core::model::CameraPose>,
        (width, height): (u32, u32),
        shadows: (
            Option<&lumit_gpu::fx::lighting::casters::ShadowCasters>,
            Option<&lumit_gpu::mesh::shadow::ShadowMaps>,
            Option<&lumit_gpu::fx::environment::EnvironmentLight>,
        ),
        fx_ms: &mut Option<Vec<f32>>,
        seen: Option<[f32; 4]>,
    ) -> (wgpu::Texture, (f32, f32), Option<wgpu::Texture>) {
        let model = matches!(l.source, DrawSource::Model(_));
        if l.opacity <= 0.0 && !model && !super::scene::draws_in_scene(l) {
            return (self.transparent(1, 1), (1.0, 1.0), None);
        }
        let mut model_depth = None;
        let stood_in = self.stood_in();
        let looped = super::looped::looped_at(l);
        let tex = match &l.source {
            DrawSource::Video(src, _) => {
                if straight_to_composite(l, camera) && (shadows.2.is_none() || !l.three_d) {
                    src.clone()
                } else if l.fx.is_empty() {
                    self.engine.linearise(&self.ctx, src)
                } else {
                    self.engine
                        .linearise_premultiplied(&self.ctx, src, None, false)
                }
            }
            DrawSource::Pixels {
                rgba,
                tex_w,
                tex_h,
                format,
                colour_space,
            } => {
                // Nothing between here and the composite draw, so the
                // eight-bit upload goes there as it arrived. The sampler
                // decodes sRGB in hardware, which is the decode the
                // linearise pass was asking it for anyway, so the picture
                // is the same one and the working-format copy is never
                // made.
                let raw = straight_to_composite(l, camera)
                    && (shadows.2.is_none() || !l.three_d)
                    && matches!(format, lumit_media::decode::PixelFormat::Srgb8)
                    && self.input_transform(colour_space).is_none();
                let (w, h) = rgba.size((*tex_w, *tex_h));
                self.kept_source(l, (rgba, l.fx_input_key), w, h, raw)
            }
            DrawSource::Nested {
                width,
                height,
                scale,
                ..
            } if looped.is_some() => self.magnified(*scale).blank_nested(*width, *height),
            DrawSource::Nested {
                width,
                height,
                background,
                draws,
                camera,
                key,
                paint,
                paint_time,
                flow,
                scale,
                held,
            } => {
                let at = self.magnified(*scale);
                let marks = self.nested_marks();
                let mut nested = if key.is_none() && super::kept::shows_only_moments(l) {
                    at.realise_nested(None, None, *camera, *width, *height, *background, &[])
                } else if l.flow_below.is_empty() && !held {
                    at.realise_nested(
                        *key,
                        Some(l.layer),
                        *camera,
                        *width,
                        *height,
                        *background,
                        draws,
                    )
                } else {
                    at.realise_shown(*key, *camera, (*width, *height), *background, draws)
                };
                if let Some(f) = flow {
                    let then = at.realise_nested(
                        f.key,
                        None,
                        f.camera,
                        *width,
                        *height,
                        *background,
                        &f.draws,
                    );
                    let whole = !crate::cancel::requested() && self.nested_marks() == marks;
                    let name = |k| crate::fxops::nested_texture_key(k, at.render_scale, at.samples);
                    let names = key.zip(f.key).filter(|_| whole);
                    let names = names.map(|(a, b)| [name(a), name(b)]);
                    nested =
                        self.flow_between(l.layer, (&nested, &then), names, f.phase, &f.params);
                }
                if let Some(ab) = &l.accumulation_below {
                    nested = at.accumulate_below(*width, *height, *background, ab, &nested);
                }
                self.paint_over(
                    nested,
                    f64::from(*width),
                    f64::from(*height),
                    paint,
                    *paint_time,
                )
            }
            // **A node graph composition** (docs/impl/node-graph-comp.md
            // §2.3). Its frame is allocated at the render scale like every
            // comp's, and the walk places its Read boxes in the graph's
            // own pixels, so the scale applies once and a graph renders at
            // half preview what a layer comp of the same picture does.
            DrawSource::Graph(plan) => {
                let (gw, gh) =
                    lumit_gpu::composite::scaled_size(plan.width, plan.height, self.render_scale);
                self.realise_graph(plan, None, (gw, gh), self.render_scale)
            }
            DrawSource::Model(m) => {
                match self.model_picture(l, m, camera, (width, height), shadows) {
                    Some(p) => {
                        if super::scene::draws_in_scene(l) {
                            super::scene::join(
                                p.depth.clone(),
                                glam::Vec3::ZERO,
                                None,
                                OwnLight::None,
                            );
                        }
                        model_depth = Some(p.depth);
                        p.colour
                    }
                    None => self.transparent(1, 1),
                }
            }
            DrawSource::Adjust | DrawSource::Haze(_) | DrawSource::Environment(_) => {
                // realise splits segments at every Adjust draw, so none
                // reaches here; a transparent texel keeps the no-panic
                // rule (and draws nothing) if that ever regresses.
                let src = self.engine.upload_srgb8(&self.ctx, &[0, 0, 0, 0], 1, 1);
                self.engine.linearise(&self.ctx, &src)
            }
        };
        // The raster the stack starts from, kept because one effect can
        // grow it and the composite must then place a picture wider
        // than the layer it came from.
        let (source_w, source_h) = match &l.source {
            DrawSource::Pixels { tex_w, tex_h, .. } => (*tex_w, *tex_h),
            _ => (tex.width(), tex.height()),
        };
        // The effect stack runs on the linear source, after masks and
        // before the transform (docs/08 §1.5; docs/06 render order).
        let tex = if l.fx.is_empty() {
            tex
        } else {
            let (w, h) = (source_w, source_h);
            // Neighbour source frames a temporal effect (echo) reads;
            // empty for a plain stack, so this uploads nothing then.
            // **A Precomp measures its own motion** (docs/08 §3.2).
            // A comp has no decoded frames either, so a Motion blur or
            // Datamosh on a Precomp layer bound nothing and passed through;
            // the nested picture was built again at each neighbour time, and
            // the pair is compared here. Every other kind takes the decoded
            // route below, unchanged.
            let one_by_one = super::neighbour_textures::one_at_a_time(l);
            let cut = |picture| self.cut(picture, l.mask_cov.as_ref());
            let fetch = |offset: i32| match &l.source {
                DrawSource::Nested {
                    width,
                    height,
                    background,
                    scale,
                    ..
                } => self
                    .magnified(*scale)
                    .rebuilt_neighbour(l, offset, (*width, *height), *background)
                    .map(cut),
                _ => self.decoded_neighbour(l, offset),
            };
            let (neighbours, flow) = match &l.source {
                _ if one_by_one => (Vec::new(), Vec::new()),
                DrawSource::Nested {
                    width,
                    height,
                    background,
                    scale,
                    ..
                } if !l.flow_below.is_empty() => {
                    self.magnified(*scale)
                        .measure_below_flow(l, &tex, *width, *height, *background)
                }
                _ => {
                    // A neighbour is the same footage at another moment, so it
                    // is read the way the frame it sits beside was: a float
                    // plate stays float and a tagged one goes through its
                    // input transform, or the trail is another colour.
                    let neighbours = l
                        .neighbours
                        .iter()
                        .map(|(offset, rgba, nw, nh)| {
                            let rgba = match &l.before {
                                Some(before) if *offset == -1 => before.clone(),
                                _ => std::sync::Arc::clone(rgba).into(),
                            };
                            let (pw, ph) = rgba.size((*nw, *nh));
                            let then = self.kept_source(l, (&rgba, None), pw, ph, false);
                            if l.before.is_none() {
                                return (*offset, then);
                            }
                            let (tw, th) = (tex.width(), tex.height());
                            (*offset, lumit_gpu::fx::fit_centred(&self.ctx, then, tw, th))
                        })
                        .collect();
                    // The dense motion fields, one per offset a
                    // flow-consuming effect asked for.
                    let flow: Vec<(i32, wgpu::Texture)> = l
                        .flow_fields
                        .iter()
                        .filter_map(|(offset, f)| {
                            Some((*offset, self.decoded_field(l, *offset, f)?))
                        })
                        .collect();
                    (neighbours, flow)
                }
            };
            let cut_too = neighbours.into_iter().map(|(offset, p)| (offset, cut(p)));
            let neighbours: Vec<(i32, wgpu::Texture)> = cut_too.collect();
            let tex = cut(tex);
            // The parsed-and-uploaded `.cube` LUTs, 1:1 with the stack's
            // `lut` ops (§3.11); the same load export uses.
            let tables = self.load_tables(&l.colour_tables);
            // The layer inputs — a depth pass, a Light wrap background —
            // resampled to this layer's working raster (w, h), 1:1 with the
            // stack's consuming ops (§3.22, §3.28); the same render export
            // runs.
            let (iw, ih, of) = roomed(l.fx.room(), (w, h), l.natural_size);
            let layer_inputs = self.render_op_inputs(&l.fx, &l.dof_inputs, (iw, ih), of, None);
            let mattes = self.render_layer_inputs(&l.mattes, iw, ih, of, None);
            let flare_lens = self.load_flare_lens(&l.flare_lens_files);
            // A stack resolved against a raster wider than the one it is
            // about to run on (a Precomp layer's, under reduced-resolution
            // preview) has its px@comp parameters rescaled to this raster,
            // the same correction the adjustment path applies. `None` —
            // every other kind — resolved at its own decode scale already,
            // so nothing moves.
            let mut fx_ops = std::borrow::Cow::Borrowed(&l.fx);
            if let Some(ref_w) = l.fx_ref_width.filter(|&v| v > 0.0 && v != w as f32) {
                fx_ops.to_mut().rescale_spatial(w as f32 / ref_w);
            }
            // The baked pictures a background analysis filed, each resampled
            // to the working raster: a roto matte by `roto_texture`, since a
            // preview tier decodes below the file's size, and a plane by
            // `plane_texture`, because it is at the model's own
            // few-hundred-pixel raster. Empty on every layer with no such
            // effect, which costs nothing at all.
            let roto_mattes: Vec<Option<wgpu::Texture>> = l
                .roto_mattes
                .iter()
                .map(|slot| slot.as_ref().map(|m| self.roto_texture(m, w, h)))
                .collect();
            // The graphs this layer's Node graph effects apply
            // (docs/impl/node-graph-comp.md §2.4): `run_ops` cannot reach
            // the realiser, so it is handed one closure per enabled
            // instance and calls the k-th where the k-th such op would
            // have dispatched a kernel.
            let plans = self.graph_closures(l, w);
            let graphs: Vec<&dyn Fn(wgpu::Texture, [u32; 4]) -> wgpu::Texture> =
                plans.iter().map(|f| &**f).collect();
            let planes: Vec<Option<wgpu::Texture>> = l
                .planes
                .iter()
                .map(|slot| slot.as_ref().map(|p| self.plane_texture(p, w, h)))
                .collect();
            let late = |slot: usize, points: usize| {
                self.late_clones(l.dof_inputs.get(slot), points, w, h, l.natural_size)
            };
            let names: Vec<Option<u128>> = (l.dof_inputs.iter())
                .map(|slot| match slot {
                    LayerInputDraw::Layer(d) => d.name_at(self.ctx.working(), (iw, ih), of),
                    _ => None,
                })
                .collect();
            let side = crate::fxops::Side {
                names: &names,
                roto: &roto_mattes,
                planes: &planes,
                late: Some(&late),
                neighbour: one_by_one.then_some(super::neighbour_textures::fetching(l, &fetch)),
                most: seen.and_then(|seen| super::grow::shown_room(l, (w, h), seen)),
                from: looped.unwrap_or(0),
            };
            crate::fxops::run_ops(
                self.fx,
                &self.ctx,
                tex,
                w,
                h,
                &fx_ops,
                &neighbours,
                &flow,
                &tables,
                &layer_inputs,
                &flare_lens,
                &mattes,
                &l.mask_paths,
                &l.points_schedules,
                &side,
                &graphs,
                fx_ms.as_mut(),
                // The per-effect cache, for a source the builder
                // could name; one it could not runs as before.
                l.fx_input_key
                    .filter(|_| self.stood_in() == stood_in)
                    .map(|key| (self.fx_cache, self.fx_store_key(key, &l.source))),
            )
        };
        // How much its effects grew the picture, which the depth of field
        // reads to place each pixel.
        let grow = (
            tex.width() as f32 / source_w as f32,
            tex.height() as f32 / source_h as f32,
        );
        (tex, grow, model_depth)
    }

    pub(crate) fn fx_store_key(&self, key: u128, source: &DrawSource) -> u128 {
        let working = self.ctx.working();
        let key = if working == lumit_gpu::WORKING_FORMAT {
            key
        } else {
            crate::cache::folded(b"working/", key, format!("{working:?}").as_bytes())
        };
        let Some(config) = self.colour_config else {
            return key;
        };
        let space = match source {
            DrawSource::Pixels { colour_space, .. } => colour_space.as_deref(),
            _ => None,
        };
        let colour = format!("{}/{space:?}", config.hash);
        crate::cache::folded(b"colour/", key, colour.as_bytes())
    }
}

fn roomed(room: [u32; 2], (w, h): (u32, u32), (nw, nh): (f32, f32)) -> (u32, u32, (f32, f32)) {
    let per = nw.max(1.0) / w.max(1) as f32;
    (
        w + room[0] * 2,
        h + room[1] * 2,
        (
            nw + (room[0] * 2) as f32 * per,
            nh + (room[1] * 2) as f32 * per,
        ),
    )
}
