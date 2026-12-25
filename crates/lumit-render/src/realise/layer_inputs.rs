use super::{auxiliary_cache, GraphClosure, Realiser};
use crate::draw::{LayerInputDraw, MatteDraw};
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

fn reusable_matte(matte: &MatteDraw) -> Option<u128> {
    auxiliary_cache::key(
        &matte.fx,
        (matte.tex_w, matte.tex_h),
        false,
        matte.sources.is_empty()
            && matte.nested.is_none()
            && matte.resident.is_none()
            && matte.own.colour_tables.iter().all(Option::is_none)
            && matte.own.flare_lens_files.iter().all(Option::is_none)
            && matte.own.roto_mattes.is_empty()
            && matte.own.planes.is_empty()
            && matte.own.graph_fx.is_empty()
            && matte.own.mask_paths.is_empty()
            && matte.own.points_schedules.is_empty(),
    )
    .map(|key| key.full)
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
            let Some(matte) = &layer.matte else {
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
        below: Option<&wgpu::Texture>,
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

    pub(crate) fn render_layer_inputs(
        &self,
        inputs: &[LayerInputDraw],
        w: u32,
        h: u32,
        of: (f32, f32),
        below: Option<&wgpu::Texture>,
    ) -> Vec<crate::fxops::LayerInput> {
        self.render_each(inputs.iter(), w, h, of, below)
    }

    fn render_each<'a>(
        &self,
        inputs: impl ExactSizeIterator<Item = &'a LayerInputDraw>,
        w: u32,
        h: u32,
        of: (f32, f32),
        below: Option<&wgpu::Texture>,
    ) -> Vec<crate::fxops::LayerInput> {
        let _trace = (inputs.len() != 0).then(|| self.ctx.trace_span("effect inputs"));
        let mut rendered: Vec<LayerInput> = Vec::with_capacity(inputs.len());
        for slot in inputs {
            let input = match slot {
                LayerInputDraw::Reused(index) => match rendered.get(*index) {
                    Some(LayerInput::Texture(tex)) => LayerInput::Texture(tex.clone()),
                    Some(LayerInput::Depth(tex, scene)) => {
                        LayerInput::Depth(tex.clone(), scene.clone())
                    }
                    _ => LayerInput::Absent,
                },
                _ => self.render_layer_input(slot, w, h, of, below),
            };
            rendered.push(input);
        }
        rendered
    }

    fn render_layer_input(
        &self,
        slot: &LayerInputDraw,
        w: u32,
        h: u32,
        of: (f32, f32),
        below: Option<&wgpu::Texture>,
    ) -> LayerInput {
        let d = match slot {
            LayerInputDraw::Absent | LayerInputDraw::Reused(_) => {
                return LayerInput::Absent;
            }
            LayerInputDraw::ThisLayer => return LayerInput::ThisLayer,
            LayerInputDraw::Below(..) => {
                return below.map_or(LayerInput::Absent, |d| {
                    LayerInput::Depth(lumit_gpu::fx::fit_centred(&self.ctx, d.clone(), w, h), None)
                })
            }
            LayerInputDraw::EffectOutput(id) => return LayerInput::EffectOutput(*id),
            LayerInputDraw::EffectKey(id) => return LayerInput::EffectKey(*id),
            LayerInputDraw::Late(_) => return LayerInput::Late,
            LayerInputDraw::Several(list) => return self.several(list, w, h, of, below),
            LayerInputDraw::Layer(d) => d,
        };
        let premultiplied = d.nested.is_some()
            || d.resident
                .as_ref()
                .is_some_and(crate::draw::ResidentInput::premultiplied);
        let set_down = |linear: &wgpu::Texture| match &d.place {
            Some(place) => crate::fxops::layer_input::place_layer_input(
                self.compositor,
                &self.ctx,
                w,
                h,
                linear,
                premultiplied || !d.fx.is_empty(),
                d.natural,
                place,
                of,
            ),
            None => Some((
                crate::fxops::layer_input::render_layer_input(
                    self.compositor,
                    &self.ctx,
                    w,
                    h,
                    linear,
                    d.nested.is_some() || !d.fx.is_empty(),
                    d.tex_w as f32,
                    d.tex_h as f32,
                ),
                None,
            )),
        };
        let placed = |tex: &wgpu::Texture| match set_down(tex) {
            Some((made, Some(part))) => LayerInput::Part(made, part),
            Some((made, None)) => LayerInput::Texture(made),
            None => LayerInput::Absent,
        };
        let linear = if let Some(n) = d.nested.as_ref().filter(|n| n.reads_depth()) {
            let mut scene = None;
            let depth = self.realise_scene_depth(n, n.trace_layers.then_some(&mut scene));
            return set_down(&depth).map_or(LayerInput::Absent, |(tex, _)| {
                LayerInput::Depth(tex, scene.map(std::sync::Arc::new))
            });
        } else if let Some((n, read)) = d.nested.as_ref().and_then(|n| Some((n, n.read.as_ref()?)))
        {
            return match self.realise_scene_pass(n, read) {
                Some(pass) => placed(&pass),
                None => LayerInput::Absent,
            };
        } else if let Some(n) = &d.nested {
            self.painted_input(n)
        } else if let Some(input) = &d.resident {
            self.linear_resident(&input.texture, &d.colour_space, input.coverage.as_deref())
        } else {
            let upload = |rgba: &[u8], w, h| {
                self.upload_source(rgba, w, h, d.format, &d.colour_space, false)
            };
            self.kept_source(
                &d.rgba,
                d.tex_w,
                d.tex_h,
                d.format,
                &d.colour_space,
                false,
                upload,
            )
        };
        let (lw, lh) = (linear.width(), linear.height());
        let linear = if d.fx.is_empty() {
            linear
        } else {
            let mut fx = d.fx.clone();
            fx.rescale_spatial(lw as f32 / d.tex_w.max(1) as f32);
            let key = auxiliary_cache::key(
                &fx,
                (lw, lh),
                premultiplied,
                d.nested.is_none()
                    && d.colour_tables.iter().all(Option::is_none)
                    && d.flare_lens_files.iter().all(Option::is_none)
                    && d.roto_mattes.is_empty()
                    && d.planes.is_empty()
                    && d.graph_fx.is_empty()
                    && d.mask_paths.is_empty()
                    && d.points_schedules.is_empty(),
            );
            self.fold_auxiliary(key, linear, |linear, auxiliary| {
                let linear = if premultiplied {
                    linear
                } else {
                    self.fx.premultiply(&self.ctx, &linear)
                };
                let tables = self.load_tables(&d.colour_tables);
                let roto: Vec<Option<wgpu::Texture>> = d
                    .roto_mattes
                    .iter()
                    .map(|s| s.as_ref().map(|m| self.roto_texture(m, lw, lh)))
                    .collect();
                let planes: Vec<Option<wgpu::Texture>> = d
                    .planes
                    .iter()
                    .map(|slot| {
                        slot.as_ref()
                            .map(|p| self.plane_texture(p, d.tex_w, d.tex_h))
                    })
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
                let px = if d.natural[0] > 0.0 {
                    d.tex_w as f32 / d.natural[0]
                } else {
                    1.0
                };
                let plans: Vec<GraphClosure<'_>> = d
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
                    &[],
                    &self.load_flare_lens(&d.flare_lens_files),
                    &[],
                    &d.mask_paths,
                    &d.points_schedules,
                    &side,
                    &graphs,
                    None,
                    None,
                )
            })
        };
        let linear = lumit_gpu::fx::fit_centred(&self.ctx, linear, lw, lh);
        let cov = d.nested.as_ref().and_then(|n| n.mask_cov.as_ref());
        let linear = match cov.map(|cov| self.mask_texture(cov, (1.0, 1.0))) {
            Some(mask) => {
                crate::fxops::layer_input::masked(self.compositor, &self.ctx, &linear, &mask)
            }
            None => linear,
        };
        placed(&linear)
    }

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
            self.painted_input(n)
        } else if let Some(input) = &m.resident {
            self.linear_resident(&input.texture, &m.colour_space, input.coverage.as_deref())
        } else {
            let upload = |rgba: &[u8], w, h| {
                self.upload_source(rgba, w, h, m.format, &m.colour_space, false)
            };
            self.kept_source(
                &m.rgba,
                m.tex_w,
                m.tex_h,
                m.format,
                &m.colour_space,
                false,
                upload,
            )
        };
        let (lw, lh) = (linear.width(), linear.height());
        let linear = if m.fx.is_empty() {
            linear
        } else {
            let key = auxiliary_cache::key(
                &m.fx,
                (lw, lh),
                premultiplied,
                m.nested.is_none()
                    && m.own.colour_tables.iter().all(Option::is_none)
                    && m.own.flare_lens_files.iter().all(Option::is_none)
                    && m.own.roto_mattes.is_empty()
                    && m.own.planes.is_empty()
                    && m.own.graph_fx.is_empty()
                    && m.own.mask_paths.is_empty()
                    && m.own.points_schedules.is_empty(),
            );
            self.fold_auxiliary(key, linear, |linear, auxiliary| {
                let linear = if premultiplied {
                    linear
                } else {
                    self.fx.premultiply(&self.ctx, &linear)
                };
                let tables = self.load_tables(&m.own.colour_tables);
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
                    &[],
                    &self.load_flare_lens(&m.own.flare_lens_files),
                    &[],
                    &m.own.mask_paths,
                    &m.own.points_schedules,
                    &side,
                    &graphs,
                    None,
                    None,
                )
            })
        };
        let linear = lumit_gpu::fx::fit_centred(&self.ctx, linear, lw, lh);
        let mask = m
            .nested
            .as_ref()
            .and_then(|n| n.mask_cov.as_ref())
            .map(|cov| self.mask_texture(cov, (1.0, 1.0)));
        self.compositor.composite_seeded(
            &self.ctx,
            width,
            height,
            [0.0, 0.0, 0.0, 0.0],
            &[lumit_gpu::composite::CompositeLayer {
                texture: &linear,
                size: m.natural_size,
                position: m.position,
                anchor: m.anchor,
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
                layer_mask: mask.as_ref(),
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
