use super::Realiser;
use crate::draw::{CompLayerDraw, DofInputDraw, DrawSource, LayerInputDraw, NestedInputDraw};
use crate::fxops::LayerInput;

pub(super) const CLEARED: u128 = 0;

type Lie = ((f32, f32), Option<[f64; 4]>);

fn done(h: blake3::Hasher) -> u128 {
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(k)
}

fn floats(h: &mut blake3::Hasher, values: &[f32]) {
    for v in values {
        h.update(&v.to_le_bytes());
    }
}

fn named_inputs(list: &[LayerInputDraw]) -> Option<Vec<LayerInput>> {
    list.iter()
        .map(|d| match d {
            LayerInputDraw::Absent => Some(LayerInput::Absent),
            LayerInputDraw::ThisLayer => Some(LayerInput::ThisLayer),
            LayerInputDraw::EffectOutput(id) => Some(LayerInput::EffectOutput(*id)),
            LayerInputDraw::EffectKey(id) => Some(LayerInput::EffectKey(*id)),
            _ => None,
        })
        .collect()
}

pub(super) fn shows_only_moments(l: &CompLayerDraw) -> bool {
    use lumit_core::fx::effects::correction::combine::joins;
    use lumit_core::fx::schema::{BLEND_ID, MIX_ID};
    let moments = matches!(l.dof_inputs.first(), Some(LayerInputDraw::Several(list))
        if matches!(list.first(), Some(LayerInputDraw::Layer(d)) if d.moment));
    let replaced = l.fx.get(0).is_some_and(|op| {
        op.def.schema().match_name == "timewarp"
            && op.params.float(MIX_ID, 100.0) >= 100.0
            && op.params.choice(BLEND_ID, 0) == 0
    });
    let unmasked = l.mattes.iter().all(|m| matches!(m, LayerInputDraw::Absent));
    moments && replaced && unmasked && !joins(&l.fx, 1)
}

impl Realiser<'_> {
    pub(super) fn nested_marks(&self) -> (u64, u64, u64, u64) {
        (
            self.fx.flare_substitutions(),
            self.ctx.frames_yielded(),
            self.ctx.frames_over_budget(),
            crate::gpufx::ofx::missed(),
        )
    }

    pub(super) fn stood_in(&self) -> (u64, u64) {
        (self.fx.flare_substitutions(), crate::gpufx::ofx::missed())
    }

    pub(super) fn keeps_composites(&self) -> bool {
        !cfg!(target_arch = "wasm32")
            && self.colour_inputs.is_none()
            && !crate::build::outlines_only()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn segment_key(
        &self,
        seed: Option<u128>,
        camera: Option<lumit_core::model::CameraPose>,
        (width, height): (u32, u32),
        background: [f64; 4],
        layers: &[CompLayerDraw],
    ) -> Option<u128> {
        let seed = seed?;
        let mut h = blake3::Hasher::new();
        h.update(b"below/1/");
        h.update(&[u8::from(lumit_gpu::same_read::asked())]);
        h.update(&seed.to_le_bytes());
        h.update(format!("{camera:?}").as_bytes());
        h.update(&width.to_le_bytes());
        h.update(&height.to_le_bytes());
        for v in background {
            h.update(&v.to_le_bytes());
        }
        h.update(&self.render_scale.to_le_bytes());
        h.update(&self.samples.to_le_bytes());
        h.update(format!("{:?}", self.ctx.working()).as_bytes());
        for l in layers {
            self.feed_draw(&mut h, l)?;
        }
        Some(done(h))
    }

    pub(super) fn adjusted_key(&self, below: Option<u128>, l: &CompLayerDraw) -> Option<u128> {
        let below = below?;
        if l.matte.is_some() || !self.plain_carriage(l) {
            return None;
        }
        let mut h = blake3::Hasher::new();
        h.update(b"adjusted/1/");
        h.update(&self.stack_key(l, below)?.to_le_bytes());
        self.feed_placement(&mut h, l);
        if let Some((rgba, w, hh)) = &l.mask_cov {
            h.update(&w.to_le_bytes());
            h.update(&hh.to_le_bytes());
            h.update(rgba.as_slice());
        }
        Some(done(h))
    }

    pub(super) fn adjust_input(below: Option<u128>, l: &CompLayerDraw) -> Option<u128> {
        (l.accumulation_below.is_none() && l.temporal_below.is_none() && l.flow_below.is_empty())
            .then_some(below)
            .flatten()
    }

    fn plain_carriage(&self, l: &CompLayerDraw) -> bool {
        l.neighbours.is_empty()
            && l.flow_fields.is_empty()
            && l.graph_fx.is_empty()
            && l.temporal_below.is_none()
            && l.accumulation_below.is_none()
            && l.flow_below.is_empty()
            && l.in_scene.is_none()
            && l.roto_mattes.iter().all(Option::is_none)
            && l.planes.iter().all(Option::is_none)
            && l.flare_lens_files.iter().all(Option::is_none)
    }

    fn feed_placement(&self, h: &mut blake3::Hasher, l: &CompLayerDraw) {
        floats(
            h,
            &[
                l.natural_size.0,
                l.natural_size.1,
                l.position.0,
                l.position.1,
                l.anchor.0,
                l.anchor.1,
                l.scale.0,
                l.scale.1,
                l.rotation_deg,
                l.opacity,
                l.z,
                l.rotation_x_deg,
                l.rotation_y_deg,
                l.fx_ref_width.unwrap_or(-1.0),
            ],
        );
        h.update(&[
            u8::from(l.three_d),
            u8::from(l.ends_run),
            u8::from(l.display_blend),
            u8::from(l.reads.source),
            u8::from(l.reads.placed),
        ]);
        h.update(format!("{:?}|{:?}", l.blend, l.pre).as_bytes());
    }

    fn feed_draw(&self, h: &mut blake3::Hasher, l: &CompLayerDraw) -> Option<()> {
        let mut inside = None;
        match &l.source {
            DrawSource::Pixels {
                tex_w,
                tex_h,
                format,
                colour_space: None,
                ..
            } => {
                h.update(b"px");
                h.update(&tex_w.to_le_bytes());
                h.update(&tex_h.to_le_bytes());
                h.update(format!("{format:?}").as_bytes());
            }
            DrawSource::Video(src, _)
            | DrawSource::Resident {
                texture: src,
                colour_space: None,
                coverage: None,
                ..
            } => {
                h.update(b"vid");
                h.update(&src.width().to_le_bytes());
                h.update(&src.height().to_le_bytes());
                h.update(format!("{:?}", src.format()).as_bytes());
            }
            DrawSource::Nested {
                width,
                height,
                background,
                camera,
                paint,
                flow: None,
                scale,
                key,
                draws,
                ..
            } if paint.is_empty() => {
                if key.is_none() {
                    let size = (*width, *height);
                    inside = Some(self.composite_name(*camera, size, *background, draws)?);
                }
                h.update(b"nest");
                h.update(&width.to_le_bytes());
                h.update(&height.to_le_bytes());
                h.update(&scale.to_le_bytes());
                for v in background {
                    h.update(&v.to_le_bytes());
                }
                h.update(format!("{camera:?}").as_bytes());
            }
            _ => return None,
        }
        if l.matte.is_some() || l.mask_cov.is_some() || !self.plain_carriage(l) {
            return None;
        }
        let input = l.fx_input_key.or(inside)?;
        h.update(&self.stack_key(l, input)?.to_le_bytes());
        self.feed_placement(h, l);
        for s in &l.mb {
            h.update(format!("{s:?}").as_bytes());
        }
        for light in &l.lights {
            h.update(format!("{light:?}").as_bytes());
        }
        h.update(format!("{:?}", l.material).as_bytes());
        Some(())
    }

    fn stack_key(&self, l: &CompLayerDraw, input: u128) -> Option<u128> {
        if l.fx.is_empty() {
            return Some(input);
        }
        let inputs = named_inputs(&l.dof_inputs)?;
        let mattes = named_inputs(&l.mattes)?;
        let tables = self.load_tables(&l.colour_tables);
        crate::fxops::keys::op_keys(
            input,
            0,
            0,
            self.fx.flare_substitutions(),
            &l.fx,
            false,
            &tables,
            &inputs,
            &[],
            &mattes,
            &l.mask_paths,
            &l.points_schedules,
            &crate::fxops::Side::NONE,
        )
        .last()
        .copied()
        .flatten()
    }

    fn nameable(&self, d: &DofInputDraw) -> bool {
        d.resident.is_none()
            && d.graph_fx.is_empty()
            && d.roto_mattes.iter().all(Option::is_none)
            && d.planes.iter().all(Option::is_none)
            && d.flare_lens_files.iter().all(Option::is_none)
            && self.keeps_composites()
    }

    fn nested_name(&self, n: &NestedInputDraw, ground: Option<[f64; 4]>) -> Option<u128> {
        if n.read.is_some() || !n.paint.is_empty() || n.mask_cov.is_some() {
            return None;
        }
        let size = (n.width, n.height);
        let ground = ground.unwrap_or(n.background);
        let below = || self.composite_name(n.camera, size, ground, &n.draws);
        let named = |key| crate::fxops::nested_texture_key(key, self.render_scale, self.samples);
        n.key.map(named).or_else(below)
    }

    fn moment_name(&self, d: &DofInputDraw, size: (u32, u32), lie: Lie) -> Option<u128> {
        if !self.nameable(d) {
            return None;
        }
        let source = if let Some(n) = &d.nested {
            self.nested_name(n, lie.1)?
        } else {
            let size = d.rgba.dimensions((d.tex_w, d.tex_h));
            let stacked = !d.fx.is_empty();
            let picture = self.kept_input(&d.rgba, size, d.format, &d.colour_space, stacked);
            self.kept_name(&picture)?
        };
        self.name_from(source, d, size, lie.0)
    }

    fn name_from(
        &self,
        source: u128,
        d: &DofInputDraw,
        (w, h): (u32, u32),
        of: (f32, f32),
    ) -> Option<u128> {
        let (inputs, mattes) = (named_inputs(&d.dof_inputs)?, named_inputs(&d.mattes)?);
        let made = if d.fx.is_empty() {
            source
        } else {
            crate::fxops::keys::op_keys(
                source,
                0,
                0,
                self.fx.flare_substitutions(),
                &d.fx,
                false,
                &self.load_tables(&d.colour_tables),
                &inputs,
                &[],
                &mattes,
                &d.mask_paths,
                &d.points_schedules,
                &crate::fxops::Side::NONE,
            )
            .last()
            .copied()
            .flatten()?
        };
        let sizes = [w, h, d.tex_w, d.tex_h].map(u32::to_le_bytes).concat();
        let place = d.place.as_ref().map(|p| (p.placed, p.ground, p.part));
        let lie = format!("{:?}", (place, d.natural, d.room(), of));
        let working = format!("{:?}{}", self.ctx.working(), lumit_gpu::same_read::asked());
        let made = crate::cache::folded(b"moment/", made, &sizes);
        let made = crate::cache::folded(b"place/", made, lie.as_bytes());
        Some(crate::cache::folded(b"working/", made, working.as_bytes()))
    }

    pub(crate) fn film_cell(
        &self,
        slot: &LayerInputDraw,
        ([w, h], [wide, tall]): ([u32; 2], [f32; 2]),
        (size, crop): ([u32; 2], [f32; 2]),
    ) -> Option<wgpu::Texture> {
        let LayerInputDraw::Layer(d) = slot else {
            return None;
        };
        let of = (wide, tall);
        let make = || {
            let slot = std::slice::from_ref(slot);
            let LayerInput::Several(mut made) = self.several(slot, w, h, of, None) else {
                return None;
            };
            let (picture, spare) = match made.pop()?.0 {
                LayerInput::Texture(t) => (t, true),
                LayerInput::Named(t, _) => (t, false),
                _ => return None,
            };
            let cell = self.fx.film_cell(&self.ctx, &picture, size, crop);
            if spare {
                self.ctx.recycle(picture);
            }
            Some(cell)
        };
        let source = match &d.nested {
            _ if !self.nameable(d) => None,
            Some(n) => self.nested_name(n, None),
            None => Some(CLEARED),
        };
        let Some(name) = source.and_then(|source| self.name_from(source, d, (w, h), of)) else {
            return make();
        };
        let laid = [size, crop.map(f32::to_bits)].concat();
        let laid: Vec<u8> = laid.into_iter().flat_map(u32::to_le_bytes).collect();
        let name = crate::cache::folded(b"film/", name, &laid);
        let read = (
            size[0],
            size[1],
            d.format,
            d.colour_space.clone(),
            false,
            false,
            Some(name),
        );
        let known = (&d.rgba, d.nested.as_ref().map(|_| name));
        if let Some(held) = self.held_picture(known, &read) {
            return Some(held);
        }
        let marks = self.nested_marks();
        let cell = make()?;
        if !crate::cancel::requested() && self.nested_marks() == marks {
            self.keep_shrunk(known, read, &cell);
        }
        Some(cell)
    }

    pub(super) fn kept_moment(
        &self,
        d: &DofInputDraw,
        size: (u32, u32),
        lie: Lie,
        make: impl FnOnce() -> LayerInput,
    ) -> LayerInput {
        let named = (!self.timing()).then(|| self.moment_name(d, size, lie));
        let Some(name) = named.flatten() else {
            return make();
        };
        if let Some(held) = self.fx_cache.borrow_mut().nested(name) {
            return LayerInput::Named(held, name);
        }
        let marks = self.nested_marks();
        match make() {
            LayerInput::Texture(made)
                if !crate::cancel::requested() && self.nested_marks() == marks =>
            {
                self.fx_cache.borrow_mut().put_nested(name, made.clone());
                LayerInput::Named(made, name)
            }
            made => made,
        }
    }

    fn composite_name(
        &self,
        camera: Option<lumit_core::model::CameraPose>,
        size: (u32, u32),
        background: [f64; 4],
        layers: &[CompLayerDraw],
    ) -> Option<u128> {
        let mut name = self.keeps_composites().then_some(CLEARED);
        let mut start = 0;
        for (i, l) in layers.iter().enumerate() {
            if matches!(l.source, DrawSource::Adjust) {
                let run = layers.get(start..i)?;
                let below = self.segment_key(name, camera, size, background, run);
                name = self.adjusted_key(Self::adjust_input(below, l), l);
                start = i + 1;
            }
        }
        self.segment_key(name, camera, size, background, layers.get(start..)?)
    }

    pub(super) fn timing(&self) -> bool {
        self.profiler
            .is_some_and(crate::profile::FrameProfiler::timing)
    }

    pub(super) fn realise_moment(
        &self,
        camera: Option<lumit_core::model::CameraPose>,
        (width, height): (u32, u32),
        background: [f64; 4],
        draws: &[CompLayerDraw],
    ) -> wgpu::Texture {
        let name = match self.timing() {
            true => None,
            false => self.composite_name(camera, (width, height), background, draws),
        };
        if let Some(held) = name.and_then(|name| self.fx_cache.borrow_mut().moment(name)) {
            return held;
        }
        if crate::cancel::requested() {
            crate::cancel::cut_short();
            return self.transparent(width, height);
        }
        let marks = self.nested_marks();
        self.fx_cache.borrow_mut().enter_nested(true);
        let made = self.realise(camera, width, height, background, draws);
        self.fx_cache.borrow_mut().enter_nested(false);
        self.ctx.flush_paced();
        self.lend(name.filter(|_| self.nested_marks() == marks), &made);
        made
    }

    pub(super) fn realise_shown(
        &self,
        key: Option<u128>,
        camera: Option<lumit_core::model::CameraPose>,
        (width, height): (u32, u32),
        background: [f64; 4],
        draws: &[CompLayerDraw],
    ) -> wgpu::Texture {
        let key = key.map(|k| crate::fxops::nested_texture_key(k, self.render_scale, self.samples));
        if let Some(held) = key
            .filter(|_| !self.timing())
            .and_then(|key| self.fx_cache.borrow_mut().nested(key))
        {
            return held;
        }
        let marks = self.nested_marks();
        let _afresh = key.map(|_| lumit_gpu::same_read::start_afresh());
        let made = self.realise_moment(camera, (width, height), background, draws);
        if let Some(key) =
            key.filter(|_| !crate::cancel::requested() && self.nested_marks() == marks)
        {
            self.fx_cache.borrow_mut().put_nested(key, made.clone());
        }
        made
    }

    fn lend(&self, name: Option<u128>, made: &wgpu::Texture) {
        let room = !crate::cancel::requested() && !self.ctx.vram_pressure().should_trim();
        if let Some(name) = name.filter(|_| room) {
            self.fx_cache.borrow_mut().carry(name, made);
        }
    }

    pub(super) fn kept_segment(
        &self,
        slot: &mut Option<u128>,
        again: bool,
        make: impl FnOnce() -> wgpu::Texture,
    ) -> wgpu::Texture {
        let lent = slot.filter(|_| again && !self.timing());
        if let Some(held) = lent.and_then(|key| self.fx_cache.borrow_mut().moment(key)) {
            return held;
        }
        let made = self.stored_segment(slot, make);
        self.lend(slot.filter(|_| lent.is_some()), &made);
        made
    }

    fn stored_segment(
        &self,
        slot: &mut Option<u128>,
        make: impl FnOnce() -> wgpu::Texture,
    ) -> wgpu::Texture {
        let Some(key) = *slot else {
            return make();
        };
        if let Some(held) = (!self.timing())
            .then(|| self.fx_cache.borrow_mut().held(&key))
            .flatten()
        {
            return held;
        }
        let marks = self.nested_marks();
        let made = make();
        if self.nested_marks() != marks {
            *slot = None;
        } else if !crate::cancel::requested()
            && self.fx_cache.borrow_mut().keep_picture(key, made.clone())
        {
            self.ctx
                .hand_off_vram(u64::from(made.width()) * u64::from(made.height()) * 8);
        }
        made
    }
}
