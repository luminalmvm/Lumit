use super::*;

struct CompRead {
    draws: Vec<CompLayerDraw>,
    camera: lumit_core::model::CameraPose,
    key: Option<u128>,
    t: f64,
}

impl GraphLower<'_> {
    /// What a background analysis filed for one box at this frame, and the
    /// Read step it was made from: a Roto brush's matte or a planes-tier
    /// plane, looked up by the box and the **source** frame of the footage its
    /// picture comes from, the lookup a layer's own carriage makes.
    ///
    /// All `None` for every other box, and for a box whose picture comes from
    /// no Read. Which kind of item the Read brings in is not asked, as a
    /// layer's carriage does not ask it: only footage can be analysed, so only
    /// footage has anything filed.
    pub(super) fn baked_for(
        &self,
        scope: &Scope<'_>,
        inst: &lumit_core::model::EffectInstance,
    ) -> (
        Option<crate::draw::RotoMatteDraw>,
        Option<crate::draw::PlaneDraw>,
        Option<usize>,
    ) {
        let brush = inst.effect.match_name == lumit_core::roto::ROTO_BRUSH;
        if !brush && lumit_core::planes::task_of(inst).is_none() {
            return (None, None, None);
        }
        let found = scope.graph.read_behind(inst.id).and_then(|(read, _)| {
            let port = lumit_core::graph::OUTPUT_PORT.id;
            let step = scope.landed(&self.at, read, port).flatten()?;
            // Nought for an item with no frames of its own, which is what a
            // layer of one reads too.
            let frame = self
                .pixels_by_layer
                .get(&read)
                .map_or(0, |px| px.source_frame);
            Some((step, frame, plane_blend(self.pixels_by_layer, read)))
        });
        let Some((step, frame, blend)) = found else {
            return (None, None, None);
        };
        if brush {
            (roto_matte_of(inst, frame), None, Some(step))
        } else {
            (None, plane_of(inst, frame, blend), Some(step))
        }
    }

    /// One Read box as the layer it behaves like (§2.1): the item at default
    /// placement, realised alone into the graph's frame.
    ///
    /// A missing item, a folder, a cyclic comp: no step at all, which every
    /// consumer reads as the transparent an unwired socket reads.
    pub(super) fn read_step(
        &self,
        scope: &Scope<'_>,
        id: Uuid,
        item: Uuid,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        use lumit_core::model::LayerKind;
        let mut layer = lumit_core::comp_graph::read_layer(id, self.doc.item(item)?, scope.comp)?;
        // **A Read box has no in and out points**: its picture is there
        // whenever the graph is asked. The synthetic layer wears the graph
        // comp's span, and the fetch below gates a solid, a text or a shape on
        // it against the host comp's time, which on a graph applied as an
        // effect can be past a short graph's end. So the span is opened first.
        if let Ok(open) = lumit_core::time::Rational::new(i64::from(u32::MAX), 1) {
            layer.out_point = lumit_core::time::CompTime(open);
        }
        let (source, natural) = match &layer.kind {
            LayerKind::Precomp { comp: nested_id } => {
                let nested = self.doc.comp(*nested_id)?;
                let read = self.comp_read(scope, nested, true)?;
                (
                    DrawSource::Nested {
                        width: nested.width,
                        height: nested.height,
                        background: [0.0, 0.0, 0.0, 0.0],
                        draws: read.draws,
                        camera: Some(read.camera),
                        // The comp's own name, whichever graph reads it - so a
                        // Read of a comp is cached exactly as a Precomp layer
                        // of it is.
                        key: read.key,
                        paint: Vec::new(),
                        paint_time: read.t,
                        flow: None,
                        scale: 1.0,
                        held: false,
                    },
                    (nested.width as f32, nested.height as f32),
                )
            }
            _ => {
                // Footage comes from this graph's own map, which two layers
                // applying it at two times do not share.
                let (rgba, tex_w, tex_h, natural, format) = match self.pixels_by_layer.get(&id) {
                    Some(lp) => (
                        Arc::clone(&lp.rgba).into(),
                        lp.width,
                        lp.height,
                        (lp.natural_w as f32, lp.natural_h as f32),
                        lp.format,
                    ),
                    None if scope.timed && matches!(layer.kind, LayerKind::Footage { .. }) => {
                        return None
                    }
                    None => (self.pixels_for)(&layer)?,
                };
                (
                    DrawSource::Pixels {
                        rgba,
                        tex_w,
                        tex_h,
                        format,
                        colour_space: crate::colour::footage_colour_space(self.doc, &layer.kind),
                    },
                    natural,
                )
            }
        };
        plan.steps.push(GraphStep::Read(Box::new(read_draw(
            &layer, source, natural,
        ))));
        Some(plan.steps.len() - 1)
    }

    fn comp_read(
        &self,
        scope: &Scope<'_>,
        nested: &lumit_core::model::Composition,
        picture: bool,
    ) -> Option<CompRead> {
        if scope.path.contains(&nested.id) {
            return None;
        }
        let fps = nested.frame_rate.fps().max(1.0);
        let (t, frame_t) = match scope.timed {
            true => self.at.read(Some(nested.duration.0.to_f64()), 1.0 / fps)?,
            false => (self.t, self.frame_t),
        };
        let at = self.at.placed(t, frame_t);
        let rebuild = self.sampled || (scope.timed && at.still());
        let forced = match at.forced.filter(|_| scope.timed) {
            Some(mb) => Some(lumit_core::fx::temporal::motion_blur_forced(nested, mb)),
            None if scope.timed && at.sample => crate::cloud::sharp_sample(nested),
            None => None,
        };
        let pixels = if scope.timed {
            self.raw
        } else {
            self.pixels_by_layer
        };
        let key = self
            .keys
            .filter(|_| picture && forced.is_none())
            .filter(|_| {
                !scope.timed
                    || !at.still()
                    || rebuilt_as_itself(self.doc, nested, t, frame_t, pixels, (0, false))
            });
        let key = key.and_then(|k| k.nested_key(self.doc, nested, t));
        let nested = forced.as_ref().unwrap_or(nested);
        let mut path = scope.path.clone();
        path.push(nested.id);
        let mut draws = match nested.graph.as_ref() {
            Some(graph) => {
                let draw = |lower: &GraphLower<'_>| {
                    let view = lumit_core::comp_graph::GraphView::DEFAULTS;
                    vec![graph_comp_draw(lower, nested, graph, view, &path)]
                };
                if at == self.at {
                    draw(self)
                } else {
                    self.with_at(at, draw)
                }
            }
            None => comp_walk(
                self.doc,
                nested,
                t,
                frame_t,
                pixels,
                &mut path,
                self.keys,
                false,
                Walk {
                    clone: self.clone,
                    rebuild,
                    sampled: self.sampled,
                    magnified: self.magnified,
                    ..Walk::PLAIN
                },
                None,
            ),
        };
        if scope.timed && at.still() {
            strip_temporal_inputs(&mut draws);
        }
        Some(CompRead {
            draws,
            camera: crate::track::camera_pose(self.doc, nested, t),
            key,
            t,
        })
    }

    /// A Read's Depth output: the comp it reads, walked as for its picture and
    /// drawn as distance. `None`, which reads as no depth, for anything that is
    /// not a layered comp.
    pub(super) fn depth_step(
        &self,
        scope: &Scope<'_>,
        id: Uuid,
        item: Uuid,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        let layer = lumit_core::comp_graph::read_layer(id, self.doc.item(item)?, scope.comp)?;
        let lumit_core::model::LayerKind::Precomp { comp: nested_id } = layer.kind else {
            return None;
        };
        let nested = self.doc.comp(nested_id)?;
        if nested.graph.is_some() {
            return None;
        }
        let read = self.comp_read(scope, nested, false)?;
        plan.steps.push(GraphStep::SceneDepth(Box::new(
            crate::draw::NestedInputDraw {
                width: nested.width,
                height: nested.height,
                background: [0.0, 0.0, 0.0, 0.0],
                draws: read.draws,
                camera: Some(read.camera),
                key: None,
                px_per_metre: nested.px_per_metre(read.t),
                read: crate::passes::depth_read(),
                trace_layers: false,
                paint: Vec::new(),
                paint_time: 0.0,
                mask_cov: None,
            },
        )));
        Some(plan.steps.len() - 1)
    }

    /// What a points box in a graph is handed beside its op, as a layer's
    /// points effects are: its birth schedule, and the streams wired into its
    /// Points sockets, made by the driver walk over the graph's own boxes.
    /// Nothing for any other box.
    pub(super) fn graph_points(
        &self,
        graph_comp: &lumit_core::model::Composition,
        projection: &lumit_core::comp_graph::Projection,
        inst: &lumit_core::model::EffectInstance,
        context: &Arc<ExpressionContext>,
    ) -> Vec<lumit_core::fx::points::schedule::PointsSchedule> {
        let Some(def) = lumit_core::fx::catalogue::BUILTIN_DEFS.get(&inst.effect.match_name) else {
            return Vec::new();
        };
        if !(lumit_core::fx::points::wants_carriage_of(def) && def.is_image_op()) {
            return Vec::new();
        }
        let (t, dt) = (self.t, 1.0 / graph_comp.frame_rate.fps().max(1.0));
        let wired = points_input_in(
            None,
            (
                &projection.drivers,
                &projection.effects,
                Some(&projection.effects),
            ),
            inst,
            def,
            t,
            dt,
            lumit_core::fx::points::Projection::FLAT,
            context,
            self.audio,
            self.clone,
            &Default::default(),
        );
        let trails = lumit_core::fx::points::stepped::sim::wanted(inst).then(|| {
            let boxes = (&projection.effects[..], &projection.drivers);
            crate::sim::stand_in::carriage(self.doc, graph_comp, boxes, inst, self.clone)
        });
        let (schedule, t) = if trails.is_some() {
            (lumit_core::fx::points::schedule::Schedule::default(), t)
        } else if def.schema().params.iter().any(|p| p.id == "emit_rate") {
            birth_schedule(inst, t, dt, context, Some(&projection.drivers), self.audio)
        } else {
            (lumit_core::fx::points::schedule::Schedule::default(), t)
        };
        vec![lumit_core::fx::points::schedule::PointsSchedule {
            schedule,
            t,
            input_from: wired.from.first().copied().flatten(),
            ports_from: wired
                .from
                .iter()
                .skip(1)
                .map(|f| f.unwrap_or(u32::MAX))
                .collect(),
            input: wired.streams,
            trails: trails.flatten(),
            ..Default::default()
        }]
    }

    /// A Repeat end: the boxes between it and its start, lowered once a time
    /// into this plan. In Feedback each time is handed the picture the time
    /// before made, and in Copies each is handed the start's own and laid
    /// over the ones before it.
    pub(super) fn repeat_step(
        &self,
        scope: &Scope<'_>,
        (r, end): (
            &lumit_core::comp_graph::Repeat,
            &lumit_core::model::EffectInstance,
        ),
        passes: lumit_core::comp_graph::passes::Passes,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        let into = scope.wired(&self.at, r.start, lumit_core::graph::INPUT_PORT.id);
        let (count, copies, mode) = (passes.count, passes.copies, passes.blend);
        let Some(of) = Loop::new(scope, r, end).filter(|_| count > 0) else {
            return into;
        };
        of.keep_passes(&self.at, passes);
        let (mut last, mut laid) = (into, None);
        for k in 0..count {
            // A document must not be able to ask for more steps than this,
            // however many times it repeats.
            if plan.steps.len() >= MAX_REPEAT_STEPS {
                break;
            }
            last = self.pass(&of, k, plan);
            laid = match laid {
                Some(below) if copies => {
                    plan.steps.push(GraphStep::Merge {
                        a: last,
                        b: Some(below),
                        mode,
                        opacity: 100.0,
                    });
                    Some(plan.steps.len() - 1)
                }
                _ => last,
            };
        }
        if copies {
            laid
        } else {
            last
        }
    }

    /// A Node graph box inside a graph: the named graph lowered into **this**
    /// plan, its Input boxes aliased to the sockets of the box that names it.
    ///
    /// A comp that is missing, is not a node graph, or is already on the
    /// visited path hands on the box's own input, which is the passthrough a
    /// dangling reference degrades to everywhere else.
    pub(super) fn nested_step(
        &self,
        scope: &Scope<'_>,
        inst: &lumit_core::model::EffectInstance,
        input: Option<usize>,
        (mode, mix): (u32, f32),
        (drivers, quiet): (
            &lumit_core::fx::drivers::ResolvedDrivers,
            Option<&graph_time::Quiet>,
        ),
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        use lumit_core::comp_graph::InputKind;
        // Missing, cyclic, or naming a comp that is not a node graph: the box
        // hands on what it was given, which is the degrade a dangling
        // reference gets everywhere else.
        let Some(inner_comp) = lumit_core::fx::effects::node_graph::comp_of(inst)
            .filter(|id| !scope.path.contains(id))
            .and_then(|id| self.doc.comp(id))
        else {
            return input;
        };
        let Some(inner) = inner_comp.graph.as_ref() else {
            return input;
        };
        // The box's own sockets, in the inner Inputs' order: the first picture
        // Input is `input`, every further one is a socket named by its id.
        let pictures: Vec<&str> = inner
            .inputs()
            .filter(|i| i.kind == InputKind::Picture)
            .map(|i| i.id.as_str())
            .collect();
        let feed = |lower: &GraphLower<'_>, nth: usize, plan: &mut GraphDraw| {
            let port = match nth {
                0 => lumit_core::graph::INPUT_PORT.id,
                n => pictures.get(n)?,
            };
            lower.port(scope, inst.id, port, plan)
        };
        let overrides =
            lumit_core::fx::effects::node_graph::overrides_of(inst, inner, Some(drivers));
        let quiet = self.quiet_values(quiet, inst, inner);
        let mut path = scope.path.clone();
        path.push(inner_comp.id);
        let out = self.lower(
            &Scope::new(
                (inner_comp, inner),
                lumit_core::comp_graph::GraphView {
                    values: &overrides,
                    quiet: &quiet,
                    // Nested as a box: its picture Inputs are the box's own
                    // sockets, so no preview item stands in.
                    pictures_fed: true,
                },
                Some(&feed),
                path,
                scope.timed,
            ),
            plan,
        );
        // An inner graph with nothing wired to its Output passes the picture
        // on, as the same graph applied to a layer does.
        let out = out.or(input);
        let matte = scope.wired(&self.at, inst.id, lumit_core::graph::MATTE_PORT.id);
        if matte.is_none() && mode == 0 && mix >= 1.0 {
            return out;
        }
        let value = |id: &str| inst.params.iter().find(|p| p.id == id).map(|p| &p.value);
        let channel = match value(lumit_core::fx::schema::MATTE_CHANNEL_PARAM) {
            Some(lumit_core::model::EffectValue::Choice(c)) => *c,
            _ => 0,
        };
        let has_channel = lumit_core::fx::builtins::def(lumit_core::comp_graph::NODE_GRAPH)
            .is_some_and(|d| d.schema().matte_channel());
        plan.steps.push(GraphStep::Dissolve {
            input,
            output: out,
            mode,
            mix,
            matte,
            channel: has_channel.then_some(channel),
            invert: matches!(
                value(lumit_core::fx::schema::MATTE_INVERT_PARAM),
                Some(lumit_core::model::EffectValue::Bool(true))
            ),
        });
        Some(plan.steps.len() - 1)
    }
}
