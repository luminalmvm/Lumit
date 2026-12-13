use super::{GraphClosure, Realiser};
use crate::draw::LayerInputDraw;
use crate::fxops::LayerInput;

impl Realiser<'_> {
    pub(crate) fn render_layer_inputs(
        &self,
        inputs: &[LayerInputDraw],
        w: u32,
        h: u32,
        of: (f32, f32),
        below: Option<&wgpu::Texture>,
    ) -> Vec<crate::fxops::LayerInput> {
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
            LayerInputDraw::Below(_) => {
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
            None => crate::fxops::layer_input::render_layer_input(
                self.compositor,
                &self.ctx,
                w,
                h,
                linear,
                d.nested.is_some() || !d.fx.is_empty(),
                d.tex_w as f32,
                d.tex_h as f32,
            ),
        };
        let linear = if let Some(n) = d.nested.as_ref().filter(|n| n.reads_depth()) {
            let mut scene = None;
            let depth = self.realise_scene_depth(n, n.trace_layers.then_some(&mut scene));
            return LayerInput::Depth(set_down(&depth), scene.map(std::sync::Arc::new));
        } else if let Some((n, read)) = d.nested.as_ref().and_then(|n| Some((n, n.read.as_ref()?)))
        {
            return match self.realise_scene_pass(n, read) {
                Some(pass) => LayerInput::Texture(set_down(&pass)),
                None => LayerInput::Absent,
            };
        } else if let Some(n) = &d.nested {
            self.painted_input(n)
        } else if let Some(input) = &d.resident {
            self.linear_resident(&input.texture, &d.colour_space, input.coverage.as_deref())
        } else {
            let upload =
                |rgba: &[u8], w, h| self.upload_source(rgba, w, h, d.format, &d.colour_space);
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
                roto: &roto,
                planes: &planes,
                late: None,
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
            let mut fx = d.fx.clone();
            fx.rescale_spatial(lw as f32 / d.tex_w.max(1) as f32);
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
        };
        let linear = lumit_gpu::fx::fit_centred(&self.ctx, linear, lw, lh);
        LayerInput::Texture(set_down(&linear))
    }

    pub(super) fn matte_texture(
        &self,
        width: u32,
        height: u32,
        cam_mat: Option<glam::Mat4>,
        m: &crate::draw::MatteDraw,
        region: Option<lumit_gpu::composite::Region>,
    ) -> wgpu::Texture {
        let premultiplied = m.nested.is_some()
            || m.resident
                .as_ref()
                .is_some_and(crate::draw::ResidentInput::premultiplied);
        let linear = if let Some(n) = &m.nested {
            self.realise_nested(n.key, n.camera, n.width, n.height, n.background, &n.draws)
        } else if let Some(input) = &m.resident {
            self.linear_resident(&input.texture, &m.colour_space, input.coverage.as_deref())
        } else {
            let upload =
                |rgba: &[u8], w, h| self.upload_source(rgba, w, h, m.format, &m.colour_space);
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
            let linear = if premultiplied {
                linear
            } else {
                self.fx.premultiply(&self.ctx, &linear)
            };
            let tables = self.load_tables(&m.colour_tables);
            let roto: Vec<Option<wgpu::Texture>> = m
                .roto_mattes
                .iter()
                .map(|s| s.as_ref().map(|r| self.roto_texture(r, m.tex_w, m.tex_h)))
                .collect();
            let planes: Vec<Option<wgpu::Texture>> = m
                .planes
                .iter()
                .map(|slot| {
                    slot.as_ref()
                        .map(|p| self.plane_texture(p, m.tex_w, m.tex_h))
                })
                .collect();
            let side = crate::fxops::Side {
                roto: &roto,
                planes: &planes,
                late: None,
            };
            let px = if m.natural_size.0 > 0.0 {
                m.tex_w as f32 / m.natural_size.0
            } else {
                1.0
            };
            let plans: Vec<GraphClosure<'_>> = m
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
                m.tex_w,
                m.tex_h,
                &m.fx,
                &[],
                &[],
                &tables,
                &[],
                &self.load_flare_lens(&m.flare_lens_files),
                &[],
                &m.mask_paths,
                &m.points_schedules,
                &side,
                &graphs,
                None,
                None,
            )
        };
        let linear = lumit_gpu::fx::fit_centred(&self.ctx, linear, lw, lh);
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
                matte: None,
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
