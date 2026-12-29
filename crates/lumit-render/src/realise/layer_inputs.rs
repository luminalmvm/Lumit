use super::{auxiliary_cache, grow_offset, grow_size, Realiser};
use crate::draw::{DofInputDraw, LayerInputDraw, MatteDraw};
use crate::fxops::LayerInput;

pub(super) struct MatteTextures<'a> {
    ctx: &'a lumit_gpu::GpuContext,
    pub(super) textures: Vec<Option<wgpu::Texture>>,
    owned: Vec<usize>,
}

impl Drop for MatteTextures<'_> {
    fn drop(&mut self) {
        for index in self.owned.drain(..) {
            if let Some(texture) = self.textures[index].take() {
                self.ctx.recycle(texture);
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Behind<'a> {
    pub(crate) depth: Option<&'a wgpu::Texture>,
    pub(crate) ground: Option<[f64; 4]>,
}

fn reusable_matte(matte: &MatteDraw) -> Option<u128> {
    auxiliary_cache::key(
        &matte.fx,
        (matte.tex_w, matte.tex_h),
        false,
        matte.sources.is_empty()
            && matte.nested.is_none()
            && matte.resident.is_none()
            && needs_nothing_else(matte),
    )
    .map(|key| key.full)
}

fn needs_nothing_else(matte: &MatteDraw) -> bool {
    let own = &matte.own;
    own.colour_tables.iter().all(Option::is_none)
        && own.flare_lens_files.iter().all(Option::is_none)
        && own.roto_mattes.is_empty()
        && own.planes.is_empty()
        && own.graph_fx.is_empty()
        && own.mask_paths.is_empty()
        && own.points_schedules.is_empty()
        && (own.dof_inputs.iter().chain(&own.mattes))
            .all(|slot| matches!(slot, LayerInputDraw::Absent))
}

fn shows_nothing(d: &DofInputDraw) -> bool {
    d.fx.is_empty()
        && d.place.as_ref().is_none_or(|p| p.ground == [0.0; 4])
        && d.nested.as_ref().is_some_and(|n| {
            n.key.is_none()
                && n.read.is_none()
                && n.draws.is_empty()
                && n.paint.is_empty()
                && n.background == [0.0; 4]
        })
}

fn same_matte_raster(a: &MatteDraw, b: &MatteDraw) -> bool {
    a.rgba.same_raster(&b.rgba)
        && (a.tex_w, a.tex_h, a.format) == (b.tex_w, b.tex_h, b.format)
        && a.colour_space == b.colour_space
        && a.natural_size == b.natural_size
        && a.position == b.position
        && a.anchor == b.anchor
        && a.scale == b.scale
        && a.rotation_deg == b.rotation_deg
        && a.opacity == b.opacity
        && a.z == b.z
        && a.rotation_x_deg == b.rotation_x_deg
        && a.rotation_y_deg == b.rotation_y_deg
        && a.three_d == b.three_d
        && a.pre == b.pre
}

impl Realiser<'_> {
    pub(super) fn render_mattes(
        &self,
        layers: &[crate::draw::CompLayerDraw],
        width: u32,
        height: u32,
        cam_mat: Option<glam::Mat4>,
        region: Option<lumit_gpu::composite::Region>,
    ) -> MatteTextures<'_> {
        let mut output = MatteTextures {
            ctx: &self.ctx,
            textures: Vec::with_capacity(layers.len()),
            owned: Vec::new(),
        };
        let mut made = std::collections::HashMap::<_, (usize, &MatteDraw)>::new();
        for layer in layers {
            let Some(matte) = layer.matte.as_ref().filter(|_| layer.opacity > 0.0) else {
                output.textures.push(None);
                continue;
            };
            let key = reusable_matte(matte)
                .map(|name| (name, matte.position.0.to_bits(), matte.position.1.to_bits()));
            if let Some((index, _)) = key
                .and_then(|key| made.get(&key))
                .filter(|(_, other)| same_matte_raster(matte, other))
            {
                output.textures.push(output.textures[*index].clone());
                continue;
            }
            let _trace = self.ctx.trace_span("layer matte");
            let index = output.textures.len();
            output.textures.push(Some(
                self.matte_texture(width, height, cam_mat, matte, region),
            ));
            output.owned.push(index);
            if let Some(key) = key {
                made.entry(key).or_insert((index, matte));
            }
        }
        output
    }

    pub(super) fn render_op_inputs(
        &self,
        ops: &lumit_core::fx::params::ResolvedStack,
        inputs: &[LayerInputDraw],
        (w, h): (u32, u32),
        of: (f32, f32),
        below: Option<Behind<'_>>,
    ) -> Vec<crate::fxops::LayerInput> {
        let takes = |def| lumit_core::fx::moments::takes_layer_pictures(def);
        let reads = ops.iter().filter(|op| takes(op.def));
        let mut reads = reads.map(|op| op.def.reads_layer(op.params));
        let read = |d| match reads.next() {
            Some(false) => &LayerInputDraw::Absent,
            _ => d,
        };
        self.render_each(inputs.iter().map(read), w, h, of, below)
    }

    /// [`LayerInputDraw::ThisLayer`] renders nothing here: it names the texture
    /// `run_ops` is carrying, so it passes through as [`LayerInput::ThisLayer`].
    ///
    /// `of` is the consuming layer's own size, px at comp size, which a map
    /// set down where its layer sits is measured against. `below` is the
    /// depth of the layers below an adjustment layer, when it was made.
    pub(crate) fn render_layer_inputs(
        &self,
        inputs: &[LayerInputDraw],
        w: u32,
        h: u32,
        of: (f32, f32),
        below: Option<Behind<'_>>,
    ) -> Vec<crate::fxops::LayerInput> {
        self.render_each(inputs.iter(), w, h, of, below)
    }

    fn render_each<'a>(
        &self,
        inputs: impl ExactSizeIterator<Item = &'a LayerInputDraw>,
        w: u32,
        h: u32,
        of: (f32, f32),
        below: Option<Behind<'_>>,
    ) -> Vec<crate::fxops::LayerInput> {
        let _trace = (inputs.len() != 0).then(|| self.ctx.trace_span("effect inputs"));
        let mut blank = None;
        let mut plain = std::collections::HashMap::<u128, (&DofInputDraw, LayerInput)>::new();
        let mut rendered: Vec<LayerInput> = Vec::with_capacity(inputs.len());
        let ground = |d: &DofInputDraw| below.filter(|_| d.moment)?.ground;
        for slot in inputs {
            let input = match slot {
                LayerInputDraw::Absent => LayerInput::Absent,
                LayerInputDraw::Reused(index) => {
                    rendered.get(*index).cloned().unwrap_or(LayerInput::Absent)
                }
                LayerInputDraw::ThisLayer => LayerInput::ThisLayer,
                LayerInputDraw::Below(..) => {
                    below.and_then(|b| b.depth).map_or(LayerInput::Absent, |d| {
                        LayerInput::Depth(
                            lumit_gpu::fx::fit_centred(&self.ctx, d.clone(), w, h),
                            None,
                        )
                    })
                }
                LayerInputDraw::EffectOutput(id) => LayerInput::EffectOutput(*id),
                LayerInputDraw::EffectKey(id) => LayerInput::EffectKey(*id),
                LayerInputDraw::Late(_) => LayerInput::Late,
                LayerInputDraw::Several(list) => self.several(list, w, h, of, below),
                LayerInputDraw::Layer(d) if ground(d).is_none() && shows_nothing(d) => {
                    LayerInput::Texture(blank.get_or_insert_with(|| self.transparent(w, h)).clone())
                }
                LayerInputDraw::Layer(d) => {
                    let name = d.plain_name();
                    let same = name
                        .and_then(|n| plain.get(&n))
                        .filter(|(first, _)| first.lies_like(d));
                    match same {
                        Some((_, made)) => made.clone(),
                        None => {
                            let made = self.render_layer_input(d, (w, h), of, ground(d));
                            if let Some(name) = name {
                                plain.insert(name, (d, made.clone()));
                            }
                            made
                        }
                    }
                }
            };
            rendered.push(input);
        }
        rendered
    }

    fn render_layer_input(
        &self,
        d: &DofInputDraw,
        (w, h): (u32, u32),
        of: (f32, f32),
        ground: Option<[f64; 4]>,
    ) -> LayerInput {
        let premultiplied = d.nested.is_some()
            || d.resident
                .as_ref()
                .is_some_and(crate::draw::ResidentInput::premultiplied);
        let past = match &d.place {
            Some(_) => d.room(),
            None => [0; 2],
        };
        let (natural, place) = d.past_edges(past);
        let set_down = |linear: &wgpu::Texture| match &place {
            Some(place) => crate::fxops::layer_input::place_layer_input(
                self.compositor,
                &self.ctx,
                w,
                h,
                linear,
                premultiplied || !d.fx.is_empty(),
                natural,
                place,
                of,
            )
            .map_or(LayerInput::Absent, |(made, part)| match part {
                Some(part) => LayerInput::Part(made, part),
                None => LayerInput::Texture(made),
            }),
            None => LayerInput::Texture(crate::fxops::layer_input::render_layer_input(
                self.compositor,
                &self.ctx,
                w,
                h,
                linear,
                premultiplied || !d.fx.is_empty(),
                d.tex_w as f32,
                d.tex_h as f32,
            )),
        };
        let linear = if let Some(n) = d.nested.as_ref().filter(|n| n.reads_depth()) {
            // Distance, not a picture, so the referenced layer's own
            // stack below has nothing to work on.
            let mut scene = None;
            let depth = self.realise_scene_depth(n, n.trace_layers.then_some(&mut scene));
            return match set_down(&depth) {
                LayerInput::Texture(t) => LayerInput::Depth(t, scene.map(std::sync::Arc::new)),
                other => other,
            };
        } else if let Some((n, read)) = d.nested.as_ref().and_then(|n| Some((n, n.read.as_ref()?)))
        {
            return match self.realise_scene_pass(n, read) {
                Some(pass) => set_down(&pass),
                None => LayerInput::Absent,
            };
        } else if let Some(n) = &d.nested {
            self.painted_input(n, ground)
        } else if let Some(input) = &d.resident {
            let stacked = !d.fx.is_empty();
            let coverage = input.coverage.as_deref();
            self.resident_picture(&input.texture, &d.colour_space, coverage, stacked)
        } else {
            // Through the referenced layer's own colour space:
            // a background plate is a picture like any other, and it is
            // read as what it is rather than as what the layer reading
            // it happens to be.
            let size = d.rgba.dimensions((d.tex_w, d.tex_h));
            self.kept_input(&d.rgba, size, d.format, &d.colour_space, !d.fx.is_empty())
        };
        // The size it came out at. A comp is realised at the render
        // scale, so in a zoomed-out Viewer it is smaller than `d.tex_w`.
        let raster = (linear.width(), linear.height());
        let (lw, lh) = match d.nested.is_some() || d.resident.is_some() {
            true => raster,
            false => (d.tex_w, d.tex_h),
        };
        let linear = if d.fx.is_empty() {
            linear
        } else {
            // A comp comes out at the render scale, so its stack runs
            // at that size, its distances scaled to match.
            let mut fx = d.fx.clone();
            fx.rescale_spatial(lw as f32 / d.tex_w.max(1) as f32);
            fx.set_room(d.room());
            let key = auxiliary_cache::key(
                &fx,
                raster,
                premultiplied,
                d.nested.is_none()
                    && d.colour_tables.iter().all(Option::is_none)
                    && d.flare_lens_files.iter().all(Option::is_none)
                    && d.roto_mattes.is_empty()
                    && d.planes.is_empty()
                    && d.graph_fx.is_empty()
                    && d.mask_paths.is_empty()
                    && d.dof_inputs.is_empty()
                    && d.mattes.is_empty()
                    && d.points_schedules.is_empty(),
            );
            self.fold_auxiliary(key, linear, |linear, auxiliary| {
                let tables = self.load_tables(&d.colour_tables);
                // The referenced layer's **own** baked pictures. Without
                // these its stack ran with every carriage empty, so a Roto
                // brush or a Depth on the layer somebody pointed a Matte
                // row at rendered as a passthrough and the consumer read
                // the plain footage instead (docs/impl/addons.md §13). The
                // carriage is filled by the same predicate and the same
                // (instance, source frame) lookup the layer's own is.
                let roto: Vec<Option<wgpu::Texture>> = d
                    .roto_mattes
                    .iter()
                    .map(|s| s.as_ref().map(|m| self.roto_texture(m, lw, lh)))
                    .collect();
                let planes: Vec<Option<wgpu::Texture>> = d
                    .planes
                    .iter()
                    .map(|slot| slot.as_ref().map(|p| self.plane_texture(p, lw, lh)))
                    .collect();
                let side = crate::fxops::Side {
                    names: &[],
                    auxiliary,
                    roto: &roto,
                    planes: &planes,
                    late: None,
                    neighbour: None,
                    from: 0,
                    most: None,
                };
                // The graphs the referenced layer's own Node graph
                // effects apply, at the raster its stack runs on.
                let px = if d.natural[0] > 0.0 {
                    lw as f32 / d.natural[0]
                } else {
                    1.0
                };
                let plans = self.graphs_at(&d.graph_fx, px);
                let inner = (d.natural[0], d.natural[1]);
                let graphs: Vec<&dyn Fn(wgpu::Texture, [u32; 4]) -> wgpu::Texture> =
                    plans.iter().map(|f| &**f).collect();
                crate::fxops::run_ops(
                    self.fx,
                    &self.ctx,
                    linear,
                    lw,
                    lh,
                    &fx,
                    &[],
                    &[],
                    &tables,
                    &self.render_op_inputs(&d.fx, &d.dof_inputs, (lw, lh), inner, None),
                    &self.load_flare_lens(&d.flare_lens_files),
                    &self.render_layer_inputs(&d.mattes, lw, lh, inner, None),
                    &d.mask_paths,
                    // Its own birth schedules, so a Particulate in the
                    // referenced layer's stack draws its particles.
                    &d.points_schedules,
                    &side,
                    &graphs,
                    // A matte's own stack is part of the effect that reads
                    // it, not a row of its own: its cost is inside that
                    // layer's span already.
                    None,
                    None,
                )
            })
        };
        // The referenced layer is placed by `d.tex_w × d.tex_h`
        // just below, so its own stack is cropped back to that
        // raster rather than growing it, unlike a track matte's.
        let (lw, lh) = (lw + past[0] * 2, lh + past[1] * 2);
        let linear = lumit_gpu::fx::fit_centred(&self.ctx, linear, lw, lh);
        set_down(&linear)
    }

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
        let premultiplied = m.nested.is_some()
            || m.resident
                .as_ref()
                .is_some_and(crate::draw::ResidentInput::premultiplied);
        let linear = if let Some(n) = &m.nested {
            self.painted_input(n, None)
        } else if let Some(input) = &m.resident {
            let stacked = !m.fx.is_empty();
            let coverage = input.coverage.as_deref();
            self.resident_picture(&input.texture, &m.colour_space, coverage, stacked)
        } else {
            // Through the matte source's own colour space,
            // as its own picture would be: log footage read as
            // sRGB gates by the wrong shape, and a matte is
            // nothing but a shape.
            let size = m.rgba.dimensions((m.tex_w, m.tex_h));
            self.kept_input(&m.rgba, size, m.format, &m.colour_space, !m.fx.is_empty())
        };
        // As for a layer input: a comp comes out at the render scale.
        let raster = (linear.width(), linear.height());
        let (lw, lh) = match m.nested.is_some() || m.resident.is_some() {
            true => raster,
            false => (m.tex_w, m.tex_h),
        };
        let linear = if m.fx.is_empty() {
            linear
        } else {
            let key = auxiliary_cache::key(
                &m.fx,
                raster,
                premultiplied,
                m.nested.is_none() && needs_nothing_else(m),
            );
            self.fold_auxiliary(key, linear, |linear, auxiliary| {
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
                    names: &[],
                    auxiliary,
                    roto: &roto,
                    planes: &planes,
                    late: None,
                    neighbour: None,
                    from: 0,
                    most: None,
                };
                // The graphs the matte source's own Node graph effects apply,
                // at the raster its stack runs on.
                let px = if m.natural_size.0 > 0.0 {
                    lw as f32 / m.natural_size.0
                } else {
                    1.0
                };
                let plans = self.graphs_at(&m.own.graph_fx, px);
                let graphs: Vec<&dyn Fn(wgpu::Texture, [u32; 4]) -> wgpu::Texture> =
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
                    &self.render_op_inputs(
                        &m.fx,
                        &m.own.dof_inputs,
                        (lw, lh),
                        m.natural_size,
                        None,
                    ),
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
            })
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
                premultiplied: premultiplied || !m.fx.is_empty(),
            }],
            cam_mat,
            None,
            1.0,
            1,
            region,
        )
    }
}
