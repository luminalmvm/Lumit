use super::*;

impl Particulate {
    /// The raster factor, for the one input the declaration cannot scale: the
    /// mask path arrives in px@comp, and a Mask path emitter has to place its
    /// births in the pixels the frame is actually being drawn at.
    /// Stroke's and Scribble's row, for their reason.
    pub const DERIVED_PX_SCALE: ParamId = ParamId::new("derived.px_scale");

    #[must_use]
    pub fn px_scale_of(p: Params<'_>) -> f32 {
        p.float(Self::DERIVED_PX_SCALE, 1.0)
    }

    pub const DERIVED_SPRITE_RATE: ParamId = ParamId::new("derived.sprite_rate");

    #[must_use]
    pub fn sprite_rate_of(p: Params<'_>) -> f32 {
        p.float(Self::DERIVED_SPRITE_RATE, 0.0)
    }

    #[must_use]
    pub fn density_row(&self) -> &'static str {
        if self.emitter.shape == 9 {
            "emitter_layer"
        } else {
            "density_layer"
        }
    }

    /// The bundle the closed forms read (docs/impl/effect-registry.md §2.4) —
    /// this effect's `packed`.
    ///
    /// Every distance here is in whatever the bag was resolved at: px@comp for
    /// a stream read as data, raster pixels for a stream about to be drawn.
    /// The resolve step's spatial rescale does that conversion generically, so
    /// nothing in this file has to know which it is (docs/08 §2.3).
    #[must_use]
    pub fn points(self) -> PointsParams {
        PointsParams {
            emitter: Emitter {
                shape: EmitterShape::from_code(self.emitter.shape),
                position: [
                    self.emitter.position_x,
                    self.emitter.position_y,
                    self.emitter.position_z,
                ],
                width: self.emitter.width.max(0.0),
                height: self.emitter.height.max(0.0),
                depth: self.emitter.depth.max(0.0),
                angle_deg: self.emitter.emitter_angle,
                direction_deg: self.emitter.direction,
                direction_z_deg: self.emitter.direction_z,
                spread_deg: self.emitter.spread.clamp(0.0, 360.0),
                spread_z_deg: self.emitter.spread_z.clamp(0.0, 360.0),
                speed: self.emitter.initial_speed,
                speed_jitter: (self.emitter.speed_jitter / 100.0).clamp(0.0, 1.0),
            },
            particle: ParticleLook {
                life: self.particle.life.max(0.0),
                life_jitter: (self.particle.life_jitter / 100.0).clamp(0.0, 1.0),
                size: self.particle.size.max(0.0),
                size_jitter: (self.particle.size_jitter / 100.0).clamp(0.0, 1.0),
                size_curve: cpu::curve_table(&self.particle.size_over_life),
                opacity_curve: cpu::curve_table(&self.particle.opacity_over_life),
                colour: self.particle.colour,
                end_colour: self.particle.end_colour,
                colour_ramp: self.particle.colour_over_life.tables(
                    self.particle.colour,
                    self.particle.end_colour,
                    crate::oklab::chosen(self.particle.colour_mixing, crate::oklab::OKLAB),
                ),
                rotation_deg: self.particle.rotation,
                rotation_jitter_deg: self.particle.rotation_jitter.clamp(0.0, 360.0),
                spin_deg: self.particle.spin,
                align_to_motion: self.particle.align_to_motion,
                size_by: points::Drive::from_code(self.particle.size_by),
                opacity_by: points::Drive::from_code(self.particle.opacity_by),
                colour_by: points::Drive::from_code(self.particle.colour_by),
                speed_range: [
                    self.particle.speed_min.max(0.0),
                    self.particle.speed_max.max(0.0),
                ],
            },
            forces: Forces {
                gravity: self.motion.gravity,
                wind: [self.motion.wind_x, self.motion.wind_y, self.motion.wind_z],
                drag: self.motion.drag.max(0.0),
                turbulence: self.motion.turbulence_amount.max(0.0),
                turbulence_scale: self.motion.turbulence_scale.max(1.0),
                turbulence_speed: self.motion.turbulence_speed.max(0.0),
            },
            cap: self.render.max_particles.clamp(1, points::CAP_HARD as i32) as u32,
            seed: self.seed,
            // **Flat until somebody says otherwise**: a bag of
            // parameters cannot know what the composition is looking with, so
            // the caller that does — the renderer, or the driver walk — pins it
            // with `PointsParams::projected`.
            projection: points::Projection::FLAT,
            edge: points::Edge::from_code(self.motion.edge),
            margin: self.motion.edge_margin.max(0.0),
            frame: [0.0; 2],
        }
    }

    /// The ready-made shape Sprite mode stamps, as a [`sprite_shape::key`], or
    /// `None` when it stamps the Sprite layer (or is not in Sprite mode).
    #[must_use]
    pub fn sprite_shape_key(self) -> Option<(sprite_shape::SpriteShape, u32)> {
        if !self.draws_sprites() {
            return None;
        }
        sprite_shape::key(
            sprite_shape::SpriteShape::from_code(self.render.sprite_shape),
            self.render.sprite_star_points.clamp(4, 8) as u32,
        )
    }

    #[must_use]
    pub fn draws_sprites(self) -> bool {
        self.physical_flakes.particle_shape == rows_flakes::SPRITE
    }

    /// How the stream is drawn — the Render group, reduced.
    ///
    /// **Streak length is not scaled by the raster** and must not be: it is a
    /// duration, and the tail it asks for is a position the closed form works
    /// out in whatever units the rest of the bag is already in.
    #[must_use]
    pub fn draw_style(self) -> points::DrawStyle {
        let mode = points::RenderMode::from_code(self.render.mode);
        points::DrawStyle {
            mode,
            feather: (self.render.feather / 100.0).clamp(0.0, 1.0),
            // Only Streak has a tail; the other two ask the evaluation for none
            // rather than computing a position nothing draws.
            streak_seconds: if mode == points::RenderMode::Streak {
                self.render.streak_length.max(0.0)
            } else {
                0.0
            },
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }

    /// Add `inst`'s bursts to `sched`, after the scan and before any trim.
    ///
    /// `at` answers one of the instance's rows at a layer time, the way the
    /// scan reads Emit rate. Trigger is the one a wire usually drives, so the
    /// caller that holds the layer's graph answers it with the wire's value.
    pub fn add_bursts(
        inst: &crate::model::EffectInstance,
        sched: &mut points::schedule::Schedule,
        at: &dyn Fn(&str, f64) -> f64,
    ) {
        let burst = match inst.param("burst") {
            Some(crate::model::EffectValue::Choice(c)) => points::Burst::from_code(*c),
            _ => points::Burst::Off,
        };
        sched.add_bursts(
            burst,
            &|lt| at("burst_count", lt),
            &|lt| at("burst_interval", lt),
            &|lt| at("trigger", lt),
        );
    }

    /// How many frames back a particle born then could still be alive now —
    /// the window [`points::schedule::Schedule::scan`] records births over.
    ///
    /// The longest life any particle can draw is Life plus its jitter, and the
    /// jitter is a per cent either way, so the ceiling is `life × (1 + jitter)`
    /// exactly. A frame more, because the frame the window opens on is a frame
    /// whose births are partly inside it.
    #[must_use]
    pub fn window_frames(self, dt: f64) -> i64 {
        let jitter = (self.particle.life_jitter / 100.0).clamp(0.0, 1.0);
        let longest = f64::from(self.particle.life.max(0.0) * (1.0 + jitter));
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 1.0 };
        ((longest / dt).ceil() as i64).saturating_add(1)
    }
}

impl EffectDef for ParticulateDef {
    fn follows_lens(
        &self,
        inst: &crate::model::EffectInstance,
    ) -> &'static [(&'static str, crate::fx::optics::state::LensRole)] {
        use crate::fx::optics::state::LensRole as R;
        use crate::model::EffectValue as V;
        let camera = matches!(
            inst.param("depth_of_field"),
            None | Some(V::Choice(super::rows_lens::DOF_CAMERA))
        );
        if !camera || !inst.bool_of("in_scene").unwrap_or(false) {
            return &[];
        }
        &[
            ("disc_blades", R::Blades),
            ("disc_rotation", R::IrisRotation),
            ("disc_roundness", R::RoundnessNow),
            ("disc_squeeze", R::BokehSqueeze),
            ("disc_cat_eye", R::EdgeSquash),
            ("disc_swirl", R::Swirl),
        ]
    }

    fn schema(&self) -> &'static EffectSchema {
        &<Particulate as EffectMetadata>::SCHEMA
    }

    fn signature(&self) -> Signature {
        Signature::Image {
            inputs: &[],
            extra: POINTS_OUT,
        }
    }

    fn shape_inputs(&self) -> &'static [&'static str] {
        &["physical_collide_with"]
    }

    fn view(&self) -> Option<&'static str> {
        Some("display")
    }

    fn view_types(&self) -> &'static [PortType] {
        &[PortType::Image, PortType::Depth, PortType::Image]
    }

    fn presets(&self) -> &'static [crate::fx::presets::EffectPreset] {
        super::presets::PRESETS
    }

    fn row_state_on(
        &self,
        inst: &crate::model::EffectInstance,
        picture: bool,
    ) -> crate::fx::registry::RowState {
        use crate::model::EffectValue;
        let varies = |id| match inst.param(id) {
            Some(EffectValue::Curve(p)) => p.windows(2).any(|w| w[0][1] != w[1][1]),
            _ => true,
        };
        let colour = inst.param("colour") != inst.param("end_colour")
            || matches!(inst.param("colour_over_life"), Some(EffectValue::Gradient(s)) if !s.is_empty());
        let mut hidden: Vec<_> = convert::ROWS.iter().map(|(id, _)| *id).collect();
        let mut speed = false;
        for (id, on) in [
            ("size_by", varies("size_over_life")),
            ("opacity_by", varies("life_opacity")),
            ("colour_by", colour),
        ] {
            if on {
                speed |= matches!(inst.param(id), Some(EffectValue::Choice(1)));
            } else {
                hidden.push(id);
            }
        }
        if !speed {
            hidden.extend(["speed_min", "speed_max"]);
        }
        crate::fx::registry::RowState {
            disabled: if picture {
                Vec::new()
            } else {
                vec!["in_scene"]
            },
            hidden,
            ..Default::default()
        }
    }

    fn hides_disabled_rows(&self, _: &crate::model::EffectInstance) -> bool {
        true
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        push(Particulate::DERIVED_PX_SCALE, Value::Float(cx.px_scale));
        let doc = &cx.context.document;
        let rate = cx
            .context
            .comp
            .and_then(|id| doc.comp(id))
            .and_then(|comp| {
                let t = cx.context.comp_time;
                sprite_time::planned(cx.inst, comp, &Default::default(), (t, t), cx.lt)
            })
            .map_or(0.0, |plan| plan.rate);
        push(Particulate::DERIVED_SPRITE_RATE, Value::Float(rate));
    }
}
