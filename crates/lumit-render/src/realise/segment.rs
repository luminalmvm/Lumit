use super::*;

impl Realiser<'_> {
    // One more argument than clippy likes. The alternative is a struct that
    // exists only to be unpacked at the single call site.
    #[allow(clippy::too_many_arguments)]
    /// Composite one adjustment-free run of draws; `seed` (a previous
    /// stage's output) replaces the cleared background when present.
    pub(crate) fn realise_segment(
        &self,
        camera: Option<lumit_core::model::CameraPose>,
        width: u32,
        height: u32,
        background: [f64; 4],
        layers: &[CompLayerDraw],
        seed: &Option<wgpu::Texture>,
        region: Option<lumit_gpu::composite::Region>,
        scene_depth: Option<f32>,
        capture: Option<&mut Option<lumit_gpu::fx::lens_blur_rays::SceneLayers>>,
        mut below: Option<below::Scene<'_>>,
        ground: Option<ViewGround>,
        environment: Option<&lumit_gpu::fx::environment::EnvironmentLight>,
    ) -> wgpu::Texture {
        let (haze, layers) = crate::haze::peel(layers);
        let in_space =
            camera.is_some_and(|c| c.dof.is_some()) || capture.is_some() || environment.is_some();
        let whole = capture.is_some() || haze.is_some() || below.is_some();
        let mut linear_textures: Vec<wgpu::Texture> = Vec::with_capacity(layers.len());
        // A layer's picture before the camera blurred it, for the depth pass,
        // where a small solid far off focus would otherwise fade out of it.
        let mut sharp: Vec<Option<(wgpu::Texture, (f32, f32))>> = Vec::new();
        // How much wider and taller each layer's finished picture is than the
        // source it started from. `(1.0, 1.0)` for every layer whose
        // stack holds no Tile above 100 % output, which is every layer until one
        // does — and multiplying a placement by 1.0 moves nothing, so the
        // composite below is byte for byte what it was.
        let mut grown: Vec<(f32, f32)> = Vec::with_capacity(layers.len());
        // Where a highlight is seen from: the camera the frame is drawn
        // through, which is the default one when the comp has no camera.
        let eye = camera
            .unwrap_or_else(|| {
                lumit_core::camera::default_pose(f64::from(width), f64::from(height))
            })
            .position;
        let eye = [eye.0, eye.1, eye.2].map(|v| v as f32);
        // A shadow needs every caster's picture before anything is lit, so
        // where this segment has one, the lighting waits for the whole list.
        let shadowed = casts_shadows(layers) || crate::cloud::shades_any(haze, layers);
        let model_maps = self.shadow_maps(layers, haze);
        let mut maps = None;
        // There, a model is drawn after the 3D layers, whose casters it takes.
        let order = shadows::models_last(layers, shadowed);
        let mut early = None;
        let mut waiting = Vec::new();
        let mut model_depths = Vec::new();
        // Particles in the scene: each one's depth by layer, and where its
        // emitter is, by its place in the list.
        let (seen, mut made) = self.scene_frame(camera, (width, height), layers);
        let mut scene_depths = Vec::with_capacity(layers.len());
        let mut emitters = Vec::new();
        let cam_mat = camera.map(|pose| crate::export::camera_mat(width, height, pose));
        let lets_go = haze.is_none() && scene_depth.is_none() && capture.is_none();
        let mut averaged: Vec<Option<Smear>> = Vec::with_capacity(layers.len());
        for &i in &order {
            if region.is_none()
                && self
                    .profiler
                    .is_some_and(crate::profile::FrameProfiler::timing)
                && crate::cancel::requested()
            {
                crate::cancel::cut_short();
                return self.transparent(width, height);
            }
            let l = &layers[i];
            // One row's own cost: its source uploaded and linearised (or its
            // Precomp realised entire) and then its effect stack. The composite
            // that follows is one pass over the whole segment rather than a
            // per-layer act, so it lands in the frame total instead
            // (crate::profile).
            let (started, mut fx_ms) = self.layer_clock();
            let entered = seen
                .as_ref()
                .filter(|_| scene::draws_in_scene(l))
                .map(|frame| scene::Seen::enter(frame, l));
            let (mut tex, mut grow, model_depth) = match made.get_mut(i).and_then(Option::take) {
                Some(made) => made.reuse(),
                None => {
                    let model = matches!(l.source, DrawSource::Model(_));
                    let casters = (shadowed && model).then(|| {
                        let (sets, each) = early.get_or_insert_with(|| {
                            let so_far = (&order[..], &linear_textures[..], &grown[..]);
                            self.casters_so_far(layers, so_far, (width, height), eye)
                        });
                        each[i].0.and_then(|k| sets.get(k))
                    });
                    let maps = (shadowed && model).then(|| {
                        maps.get_or_insert_with(|| {
                            let mut grows = vec![(1.0, 1.0); layers.len()];
                            for (&k, g) in order.iter().zip(&grown) {
                                grows[k] = *g;
                            }
                            let view = (eye, (width, height));
                            self.with_cloud_shades(model_maps.clone(), haze, layers, &grows, view)
                        })
                        .as_ref()
                    });
                    let maps = maps.unwrap_or(model_maps.as_ref());
                    let shadows = (casters.flatten(), maps, environment);
                    let seen = (!shadowed).then(|| {
                        let (w, h) = (width as f32, height as f32);
                        region.map_or([0.0, 0.0, w, h], |r| {
                            [
                                r.x.min(0.0),
                                r.y.min(0.0),
                                (r.x + r.w).max(w),
                                (r.y + r.h).max(h),
                            ]
                        })
                    });
                    self.layer_picture(l, camera, (width, height), shadows, &mut fx_ms, seen)
                }
            };
            drop(entered);
            if !l.premultiplied() && l.fx.is_empty() && l.picture_premultiplied(in_space) {
                tex = self.fx.premultiply(&self.ctx, &tex);
            }
            let claimed = scene::claim(l).map(|(laid, emitter)| {
                emitters.push((linear_textures.len(), emitter));
                model_depths.push((
                    linear_textures.len(),
                    laid.0.clone(),
                    (false, Some(laid.1.clone())),
                ));
                laid
            });
            let joined = claimed.is_some() || model_depth.is_some();
            if let Some(depth) = model_depth.filter(|_| claimed.is_none()) {
                let holdout = matches!(&l.source, DrawSource::Model(m) if m.holds_out());
                model_depths.push((linear_textures.len(), depth, (holdout, None)));
            }
            let mut average = None;
            if shadowed {
                // Timed now and finished once it is lit, below, so its row
                // still shows the whole of its cost.
                let so_far = started.map(|started| {
                    self.ctx.flush();
                    self.ctx.device.poll(wgpu::Maintain::Wait);
                    started.elapsed()
                });
                waiting.push((so_far, fx_ms));
            } else {
                let blurred;
                (tex, grow, blurred) = self.lit(
                    l,
                    tex,
                    eye,
                    camera,
                    (None, None, None, environment),
                    grow,
                    (width, height),
                    claimed.as_ref(),
                    whole || !l.mb.is_empty(),
                );
                if scene_depth.is_some() || below.is_some() {
                    sharp.resize(linear_textures.len() + 1, None);
                    sharp[linear_textures.len()] = blurred;
                }
                if lets_go && !joined && !l.mb.is_empty() && !(l.three_d && below.is_some()) {
                    let cov = l.mask_cov.as_ref().filter(|_| l.fx.is_empty());
                    let mask = cov.map(|c| self.mask_texture(c, grow));
                    let (at, own) = ((width, height), (in_space, mask.as_ref()));
                    let smear = self.mb_average(l, &tex, grow, at, (cam_mat, None), own);
                    tex = smear.0.clone();
                    average = Some(smear);
                }
                self.layer_done(l, started, fx_ms);
            }
            grown.push(grow);
            linear_textures.push(tex);
            scene_depths.push(claimed);
            averaged.push(average);
            self.ctx.flush_if_heavy();
        }
        let averaged = shadows::unpermute(averaged, &order);
        linear_textures = shadows::unpermute(linear_textures, &order);
        grown = shadows::unpermute(grown, &order);
        let waiting = shadows::unpermute(waiting, &order);
        let scene_depths = shadows::unpermute(scene_depths, &order);
        let model_depths = model_depths
            .into_iter()
            .map(|(k, d, h)| (order[k], d, h))
            .collect();
        let emitters: Vec<_> = emitters.into_iter().map(|(k, e)| (order[k], e)).collect();
        let maps = maps.unwrap_or_else(|| {
            let view = (eye, (width, height));
            self.with_cloud_shades(model_maps, haze, layers, &grown, view)
        });
        if shadowed {
            let (sets, each) = early.unwrap_or_else(|| {
                self.shadow_casters(layers, &linear_textures, &grown, width, height, eye)
            });
            let lit: Vec<_> = linear_textures
                .into_iter()
                .zip(layers)
                .zip(each)
                .zip(waiting)
                .zip(&grown)
                .zip(&scene_depths)
                .map(
                    |(((((tex, l), (set, own)), (so_far, fx_ms)), grow), depth)| {
                        let started = so_far.and_then(|d| web_time::Instant::now().checked_sub(d));
                        let casters = set.and_then(|k| sets.get(k));
                        let size = (width, height);
                        let lit = self.lit(
                            l,
                            tex,
                            eye,
                            camera,
                            (casters, own, maps.as_ref(), environment),
                            *grow,
                            size,
                            depth.as_ref(),
                            whole || !l.mb.is_empty(),
                        );
                        self.layer_done(l, started, fx_ms);
                        lit
                    },
                )
                .collect();
            let keep_sharp = scene_depth.is_some() || below.is_some();
            linear_textures = Vec::with_capacity(lit.len());
            grown.clear();
            for (tex, grow, blurred) in lit {
                if keep_sharp {
                    sharp.push(blurred);
                }
                grown.push(grow);
                linear_textures.push(tex);
            }
        }
        let models = crate::model_layer::joined(&self.ctx, &mut linear_textures, model_depths);
        let gas = haze
            .filter(|_| scene_depth.is_none())
            .and_then(|h| self.cloud_gas(h, camera, (width, height), region, environment));
        // Layer-space mask textures (Precomp masks — GPU mask pass). No colour
        // space is applied to one and none ever will be: this raster is a
        // shape's coverage, drawn here from the mask's own geometry, not image
        // content that arrived in somebody's colour space.
        let mask_textures: Vec<Option<wgpu::Texture>> = layers
            .iter()
            .zip(&grown)
            .zip(&averaged)
            .map(|((l, g), average)| {
                let own = |_: &_| average.is_none() && l.fx.is_empty();
                let cov = l.mask_cov.as_ref().filter(own)?;
                Some(self.mask_texture(cov, *g))
            })
            .collect();
        // Per-layer motion blur (docs/06 §4): a blurring layer's
        // fx-processed texture is drawn at each sub-frame placement and
        // averaged into one smear by the shared helper both preview and export
        // call. The layer's real blend/opacity/matte then apply once to the
        // averaged image, at the 1:1 composite below.
        let mb_textures: Vec<Option<Smear>> = linear_textures
            .iter()
            .zip(layers)
            .zip(&grown)
            .zip(&mask_textures)
            .zip(averaged)
            .map(|((((tex, l), g), mask), average)| {
                (!l.mb.is_empty()).then(|| {
                    average.unwrap_or_else(|| {
                        let (at, own) = ((width, height), (in_space, mask.as_ref()));
                        let seen = (cam_mat, gas.as_ref().filter(|_| l.three_d));
                        self.mb_average(l, tex, *g, at, seen, own)
                    })
                })
            })
            .collect();
        let matte_textures: Vec<Option<wgpu::Texture>> = layers
            .iter()
            .map(|l| {
                let matte = l.matte.as_ref().filter(|_| l.opacity > 0.0);
                matte.map(|m| self.matte_texture(width, height, cam_mat, m, region))
            })
            .collect();
        let comp_layers: Vec<lumit_gpu::composite::CompositeLayer> = linear_textures
            .iter()
            .zip(layers)
            .zip(&matte_textures)
            .zip(&mask_textures)
            .zip(&mb_textures)
            .zip(&grown)
            .map(|(((((texture, l), matte_tex), mask_tex), mb_tex), g)| {
                let matte = matte_tex
                    .as_ref()
                    .map(|mt| lumit_gpu::composite::MatteInput {
                        texture: mt,
                        luma: l.matte.as_ref().is_some_and(|m| m.luma),
                        inverted: l.matte.as_ref().is_some_and(|m| m.inverted),
                    });
                match mb_tex {
                    // Motion-blurred: composite the averaged smear 1:1 where it
                    // was drawn, the layer's real blend, opacity and matte
                    // applied once to the averaged image.
                    Some((avg, at)) => lumit_gpu::composite::CompositeLayer {
                        texture: avg,
                        size: (at.w, at.h),
                        position: (at.x, at.y),
                        anchor: (0.0, 0.0),
                        scale: (100.0, 100.0),
                        rotation_deg: 0.0,
                        opacity: l.opacity,
                        z: 0.0,
                        rotation_x_deg: 0.0,
                        rotation_y_deg: 0.0,
                        three_d: false,
                        matte,
                        blend: l.blend,
                        layer_mask: None,
                        pre: None,
                        // An average of copies is premultiplied, whatever they were.
                        premultiplied: true,
                    },
                    None => lumit_gpu::composite::CompositeLayer {
                        texture,
                        // A picture its stack grew covers more of layer
                        // space than the layer's own rectangle, evenly on all
                        // four sides — so the quad is that much bigger and the
                        // anchor moves with it, which leaves every pixel of the
                        // original exactly where it was.
                        size: grow_size(l.natural_size, *g),
                        position: l.position,
                        anchor: {
                            let (dx, dy) = grow_offset(l.natural_size, *g);
                            (l.anchor.0 + dx, l.anchor.1 + dy)
                        },
                        scale: l.scale,
                        rotation_deg: l.rotation_deg,
                        opacity: l.opacity,
                        z: l.z,
                        rotation_x_deg: l.rotation_x_deg,
                        rotation_y_deg: l.rotation_y_deg,
                        three_d: l.three_d,
                        matte,
                        blend: l.blend,
                        layer_mask: mask_tex.as_ref(),
                        pre: l.pre,
                        premultiplied: l.picture_premultiplied(in_space),
                    },
                }
            })
            .collect();
        let eye = camera.map(|pose| {
            [
                pose.position.0 as f32,
                pose.position.1 as f32,
                pose.position.2 as f32,
            ]
        });
        let mut drawn = draw_order(
            layers,
            &linear_textures,
            &grown,
            cam_mat.zip(eye),
            &emitters,
        );
        if let Some(scene) = &mut below {
            self.separate_particles(
                scene,
                &mut drawn,
                &models,
                &comp_layers,
                layers,
                camera,
                (width, height),
            );
        }
        let (order, cuts): (Vec<usize>, Vec<Option<lumit_gpu::composite::Cut>>) =
            drawn.into_iter().unzip();
        let comp_layers: Vec<lumit_gpu::composite::CompositeLayer> =
            order.iter().map(|&i| comp_layers[i].clone()).collect();
        // The depth pass reads each layer's coverage before the camera blurred
        // it.
        let depth_layers: Vec<lumit_gpu::composite::CompositeLayer> = order
            .iter()
            .zip(&comp_layers)
            .map(|(&i, c)| {
                let l = &layers[i];
                let own = sharp.get(i).and_then(Option::as_ref);
                if l.mb.is_empty() {
                    return match own {
                        Some((texture, g)) => lumit_gpu::composite::CompositeLayer {
                            texture,
                            size: grow_size(l.natural_size, *g),
                            anchor: {
                                let (dx, dy) = grow_offset(l.natural_size, *g);
                                (l.anchor.0 + dx, l.anchor.1 + dy)
                            },
                            ..c.clone()
                        },
                        None => c.clone(),
                    };
                }
                if !l.three_d {
                    return c.clone();
                }
                let (texture, g) = own.map_or((&linear_textures[i], grown[i]), |(t, g)| (t, *g));
                let (dx, dy) = grow_offset(l.natural_size, g);
                lumit_gpu::composite::CompositeLayer {
                    texture,
                    size: grow_size(l.natural_size, g),
                    position: l.position,
                    anchor: (l.anchor.0 + dx, l.anchor.1 + dy),
                    scale: l.scale,
                    rotation_deg: l.rotation_deg,
                    z: l.z,
                    rotation_x_deg: l.rotation_x_deg,
                    rotation_y_deg: l.rotation_y_deg,
                    three_d: true,
                    pre: l.pre,
                    premultiplied: l.picture_premultiplied(in_space),
                    layer_mask: mask_textures[i].as_ref(),
                    ..c.clone()
                }
            })
            .collect();
        let depth_runs = runs_of(layers, &order, &depth_layers);
        let depth_runs: Vec<&[lumit_gpu::composite::CompositeLayer]> =
            depth_runs.iter().map(Vec::as_slice).collect();
        // The depth of everything so far, for an adjustment layer above that
        // reads it, laid over what the segments below left.
        if let (Some(scene), Some(cam)) = (below, cam_mat) {
            *scene.depth = Some(self.compositor.composite_depth_joined(
                &self.ctx,
                width,
                height,
                &depth_runs,
                cam,
                scene.metres_per_w,
                0.0,
                self.render_scale,
                scene.depth.as_ref(),
                &models,
            ));
        }
        if let (Some(metres_per_w), Some(cam)) = (scene_depth, cam_mat) {
            let depth = self.compositor.composite_depth_joined(
                &self.ctx,
                width,
                height,
                &depth_runs,
                cam,
                metres_per_w,
                0.0,
                self.render_scale,
                None,
                &models,
            );
            // The 3D layers themselves too, for rays to meet: each picture and
            // its plane in the camera's frame, and the 2D layers drawn flat
            // behind everything.
            if let (Some(out), Some(pose)) = (capture, camera) {
                let frame = lumit_gpu::composite::camera_frame(
                    width as f32,
                    height as f32,
                    pose.zoom as f32,
                    (
                        pose.position.0 as f32,
                        pose.position.1 as f32,
                        pose.position.2 as f32,
                    ),
                    (
                        pose.rotation_deg.0 as f32,
                        pose.rotation_deg.1 as f32,
                        pose.rotation_deg.2 as f32,
                    ),
                );
                let mut planes = Vec::new();
                let mut textures = Vec::new();
                for ((texture, l), g) in linear_textures.iter().zip(layers).zip(&grown) {
                    if !l.three_d || shadow_only(l) || models.iter().any(|m| &m.colour == texture) {
                        continue;
                    }
                    let m = frame * placed_in_3d(texture, l, *g).world();
                    planes.push(lumit_gpu::fx::lens_blur_rays::ScenePlane {
                        u: m.col(0).truncate().to_array(),
                        v: m.col(1).truncate().to_array(),
                        origin: m.col(3).truncate().to_array(),
                        opacity: (l.opacity / 100.0).clamp(0.0, 1.0),
                    });
                    textures.push(texture.clone());
                }
                let flat: Vec<lumit_gpu::composite::CompositeLayer> =
                    comp_layers.into_iter().filter(|c| !c.three_d).collect();
                let backdrop = (!flat.is_empty()).then(|| {
                    self.compositor.composite_seeded(
                        &self.ctx,
                        width,
                        height,
                        [0.0; 4],
                        &flat,
                        None,
                        None,
                        self.render_scale,
                        self.samples,
                        None,
                    )
                });
                *out = Some(lumit_gpu::fx::lens_blur_rays::SceneLayers {
                    planes,
                    textures,
                    backdrop,
                    comp: (width as f32, height as f32),
                    zoom: pose.zoom as f32,
                    px_per_metre: pose.zoom as f32 / metres_per_w.max(1e-9),
                });
            }
            return depth;
        }
        // A cropped frame has no whole floor to draw, so a region goes without.
        let ground = match (ground, camera, cam_mat) {
            (Some(ground), Some(pose), Some(cam)) if region.is_none() => Some((ground, pose, cam)),
            _ => None,
        };
        // The floor goes in after the 3D layers, so 2D layers stacked above
        // them, titles and the like, draw over it.
        let split = match ground {
            Some(_) => comp_layers
                .iter()
                .rposition(|l| l.three_d)
                .map_or(0, |i| i + 1),
            None => comp_layers.len(),
        };
        let display = layers.iter().any(|l| l.display_blend);
        let below = match &gas {
            Some(gas) => self.compositor.composite_gassed(
                &self.ctx,
                width,
                height,
                background,
                &comp_layers[..split],
                cam_mat,
                seed.as_ref(),
                self.render_scale,
                self.samples,
                region,
                &cuts[..split],
                &models,
                display,
                (gas, gas_under(&comp_layers[..split], layers, &order)),
            ),
            None => self.compositor.composite_joined(
                &self.ctx,
                width,
                height,
                background,
                &comp_layers[..split],
                cam_mat,
                seed.as_ref(),
                self.render_scale,
                self.samples,
                region,
                &cuts[..split],
                &models,
                display,
            ),
        };
        let below = self.haze_over(
            below,
            haze,
            (layers, &linear_textures, &grown),
            &comp_layers[..split],
            (&models, maps.as_ref()),
            camera,
            (width, height),
        );
        let Some((ground, pose, cam)) = ground else {
            return below;
        };
        let floored = self.ground_over(
            below,
            &comp_layers,
            &models,
            cam,
            &pose,
            (width, height),
            ground,
        );
        if split == comp_layers.len() {
            return floored;
        }
        self.compositor.composite_joined(
            &self.ctx,
            width,
            height,
            background,
            &comp_layers[split..],
            cam_mat,
            Some(&floored),
            self.render_scale,
            self.samples,
            region,
            &cuts[split..],
            &models,
            display,
        )
    }

    pub(super) fn cut(
        &self,
        picture: wgpu::Texture,
        cov: Option<&(crate::draw::Bytes, u32, u32)>,
    ) -> wgpu::Texture {
        let Some(cov) = cov else {
            return picture;
        };
        let mask = self.mask_texture(cov, (1.0, 1.0));
        crate::fxops::layer_input::masked(self.compositor, &self.ctx, &picture, &mask)
    }

    pub(super) fn mask_texture(
        &self,
        (rgba, w, h): &(crate::draw::Bytes, u32, u32),
        grow: (f32, f32),
    ) -> wgpu::Texture {
        // A grown picture is placed over a wider quad, and the mask is sampled
        // across that quad, so a mask left at the layer's own size would
        // stretch, and its edge would move. Grown into the same margin with
        // nothing in it.
        let (mw, mh) = (
            ((*w as f32 * grow.0).round() as u32).max(*w),
            ((*h as f32 * grow.1).round() as u32).max(*h),
        );
        let src = self.kept_codes(rgba, *w, *h);
        if (mw, mh) == (*w, *h) {
            return src;
        }
        let linear = self.engine.linearise(&self.ctx, &src);
        lumit_gpu::fx::fit_centred(&self.ctx, linear, mw, mh)
    }

    fn mb_average(
        &self,
        l: &CompLayerDraw,
        tex: &wgpu::Texture,
        g: (f32, f32),
        (width, height): (u32, u32),
        (cam_mat, gas): (Option<glam::Mat4>, Option<&lumit_gpu::fx::cloud::Gas>),
        (in_space, mask): (bool, Option<&wgpu::Texture>),
    ) -> Smear {
        // A grown picture is placed by the grown transform at every
        // sub-frame too, or the smear would be of a layer
        // in a different place from the one the composite draws.
        let mb: Vec<lumit_gpu::composite::MbSample> = if g == (1.0, 1.0) {
            Vec::new()
        } else {
            let (dx, dy) = grow_offset(l.natural_size, g);
            l.mb.iter()
                .map(|smp| lumit_gpu::composite::MbSample {
                    anchor: (smp.anchor.0 + dx, smp.anchor.1 + dy),
                    ..*smp
                })
                .collect()
        };
        self.compositor.motion_blur_average(
            &self.ctx,
            width,
            height,
            tex,
            l.picture_premultiplied(in_space),
            grow_size(l.natural_size, g),
            if mb.is_empty() { &l.mb } else { &mb },
            l.three_d,
            l.pre,
            cam_mat,
            self.render_scale,
            self.samples,
            gas,
            mask,
        )
    }

    /// A 3D viewport's ground laid over `frame`, hidden wherever one of
    /// `layers` is nearer the eye.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ground_over(
        &self,
        frame: wgpu::Texture,
        layers: &[lumit_gpu::composite::CompositeLayer<'_>],
        models: &[lumit_gpu::mesh::ModelPicture],
        cam: glam::Mat4,
        pose: &lumit_core::model::CameraPose,
        (width, height): (u32, u32),
        ground: ViewGround,
    ) -> wgpu::Texture {
        let (depth, near) = self.view_depth(layers, models, cam, (width, height), false);
        let [right, up, forward] = lumit_core::camera::axes(pose.rotation_deg);
        let v = |p: (f64, f64, f64)| [p.0 as f32, p.1 as f32, p.2 as f32];
        let (tw, th) = (frame.width(), frame.height());
        let op = lumit_gpu::fx::ground::GroundOp {
            eye: v(pose.position),
            right: v(right),
            up: v(up),
            forward: v(forward),
            zoom: pose.zoom.max(1.0) as f32,
            comp: (width as f32, height as f32),
            floor: ground.floor,
            middle: (ground.middle, 0.0),
            step: ground.step,
            scale: tw as f32 / width.max(1) as f32,
            near,
            colour: ground.colour,
        };
        self.fx.ground(&self.ctx, &frame, &depth, tw, th, &op)
    }
}

type Smear = (wgpu::Texture, lumit_gpu::composite::Region);
