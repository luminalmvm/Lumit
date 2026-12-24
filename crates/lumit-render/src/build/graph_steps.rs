use super::*;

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
        graph: &lumit_core::comp_graph::CompGraph,
        inst: &lumit_core::model::EffectInstance,
        steps: &[Landed],
    ) -> (
        Option<crate::draw::RotoMatteDraw>,
        Option<crate::draw::PlaneDraw>,
        Option<usize>,
    ) {
        let brush = inst.effect.match_name == lumit_core::roto::ROTO_BRUSH;
        if !brush && lumit_core::planes::task_of(inst).is_none() {
            return (None, None, None);
        }
        let found = graph.read_behind(inst.id).and_then(|(read, _)| {
            let step = steps
                .iter()
                .find(|(id, port, _)| *id == read && port == lumit_core::graph::OUTPUT_PORT.id)
                .and_then(|(_, _, step)| *step)?;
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
        graph_comp: &lumit_core::model::Composition,
        id: Uuid,
        item: Uuid,
        visited: &mut Vec<Uuid>,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        use lumit_core::model::LayerKind;
        let mut layer = lumit_core::comp_graph::read_layer(id, self.doc.item(item)?, graph_comp)?;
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
                if visited.contains(nested_id) {
                    return None;
                }
                let nested = self.doc.comp(*nested_id)?;
                visited.push(*nested_id);
                let draws = match nested.graph.as_ref() {
                    Some(graph) => vec![graph_comp_draw(
                        self,
                        nested,
                        graph,
                        lumit_core::comp_graph::GraphView::DEFAULTS,
                        visited,
                    )],
                    None => comp_walk(
                        self.doc,
                        nested,
                        self.t,
                        self.frame_t,
                        self.pixels_by_layer,
                        visited,
                        self.keys,
                        false,
                        Walk {
                            clone: self.clone,
                            rebuild: self.sampled,
                            sampled: self.sampled,
                            magnified: self.magnified,
                            ..Walk::PLAIN
                        },
                        None,
                    ),
                };
                visited.pop();
                (
                    DrawSource::Nested {
                        width: nested.width,
                        height: nested.height,
                        background: [0.0, 0.0, 0.0, 0.0],
                        draws,
                        camera: Some(crate::track::camera_pose(self.doc, nested, self.t)),
                        // The comp's own name, whichever graph reads it - so a
                        // Read of a comp is cached exactly as a Precomp layer
                        // of it is.
                        key: self
                            .keys
                            .and_then(|k| k.nested_key(self.doc, nested, self.t)),
                        paint: Vec::new(),
                        paint_time: self.t,
                        flow: None,
                        scale: 1.0,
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

    /// A Read's Depth output: the comp it reads, walked as for its picture and
    /// drawn as distance. `None`, which reads as no depth, for anything that is
    /// not a layered comp.
    pub(super) fn depth_step(
        &self,
        graph_comp: &lumit_core::model::Composition,
        id: Uuid,
        item: Uuid,
        visited: &mut Vec<Uuid>,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        let layer = lumit_core::comp_graph::read_layer(id, self.doc.item(item)?, graph_comp)?;
        let lumit_core::model::LayerKind::Precomp { comp: nested_id } = layer.kind else {
            return None;
        };
        let nested = self.doc.comp(nested_id)?;
        if visited.contains(&nested_id) || nested.graph.is_some() {
            return None;
        }
        visited.push(nested_id);
        let draws = comp_walk(
            self.doc,
            nested,
            self.t,
            self.frame_t,
            self.pixels_by_layer,
            visited,
            self.keys,
            false,
            Walk {
                clone: self.clone,
                rebuild: self.sampled,
                sampled: self.sampled,
                magnified: self.magnified,
                ..Walk::PLAIN
            },
            None,
        );
        visited.pop();
        plan.steps.push(GraphStep::SceneDepth(Box::new(
            crate::draw::NestedInputDraw {
                width: nested.width,
                height: nested.height,
                background: [0.0, 0.0, 0.0, 0.0],
                draws,
                camera: Some(crate::track::camera_pose(self.doc, nested, self.t)),
                key: None,
                px_per_metre: nested.px_per_metre(self.t),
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
        let (schedule, t) = if def.schema().params.iter().any(|p| p.id == "emit_rate") {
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
            ..Default::default()
        }]
    }

    /// A Repeat end: the boxes between it and its start, lowered once a time
    /// into this plan. In Feedback each time is handed the picture the time
    /// before made, and in Copies each is handed the start's own and laid
    /// over the ones before it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn repeat_step(
        &self,
        graph_comp: &lumit_core::model::Composition,
        graph: &lumit_core::comp_graph::CompGraph,
        view: lumit_core::comp_graph::GraphView<'_>,
        r: &lumit_core::comp_graph::Repeat,
        end: &lumit_core::model::EffectInstance,
        steps: &[Landed],
        (drivers, projection): (
            &lumit_core::fx::drivers::ResolvedDrivers,
            &lumit_core::comp_graph::Projection,
        ),
        diag: f32,
        context: &Arc<ExpressionContext>,
        visited: &mut Vec<Uuid>,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        use lumit_core::comp_graph::GraphNode;
        use lumit_core::fx::effects::repeat::{
            Element, FOR_PATHS, FOR_POINTS, MODE_COPIES, POINTS_PORT, SHAPES_PORT,
        };
        use lumit_core::fx::params::ParamId;
        let landed = |node: Uuid, port: &str| {
            steps
                .iter()
                .find(|(id, out, _)| *id == node && out == port)
                .and_then(|(_, _, step)| *step)
        };
        let into = graph
            .wire_into(r.start, lumit_core::graph::INPUT_PORT.id)
            .and_then(|(from, port)| landed(*from, port));
        let markers = lumit_core::fx::markers::MarkerContext::for_comp(graph_comp);
        let rows = lumit_core::fx::resolved::resolve_instance(
            end,
            drivers,
            self.t,
            diag,
            1.0,
            &markers,
            context.clone(),
        );
        let p = rows.iter().next().map(|op| op.params);
        let times = p.map_or(0, |p| p.int(ParamId::new("times"), 4)).max(0) as u32;
        // What each time is handed: a point of the stream on the start's
        // Points socket, a path of the Read on its Shapes socket, or nothing.
        let source = |port: &str| graph.wire_into(r.start, port);
        let elements: Option<Vec<Element>> = match p
            .map_or(0, |p| p.choice(ParamId::new("for_each"), 0))
        {
            FOR_POINTS => {
                let stream = source(POINTS_PORT).and_then(|(from, _)| {
                    lumit_core::fx::drivers::effect_stream_in(
                        &projection.drivers,
                        *from,
                        self.t,
                        context.clone(),
                        Some(self.audio),
                        lumit_core::fx::points::Projection::FLAT,
                        Some(&projection.effects),
                        self.clone,
                    )
                });
                Some(stream.map_or_else(Vec::new, |s| {
                    (0..s.len())
                        .map(|i| {
                            let c = s.colour.get(i).copied().unwrap_or([1.0; 4]);
                            let a = if c[3] > 0.0 { c[3] } else { 1.0 };
                            Element {
                                at: s.projected(i),
                                size: s.size.get(i).copied().unwrap_or(0.0),
                                rotation: s.rotation.get(i).copied().unwrap_or(0.0).to_degrees(),
                                colour: [c[0] / a, c[1] / a, c[2] / a, c[3]],
                            }
                        })
                        .collect()
                }))
            }
            FOR_PATHS => {
                let item = source(SHAPES_PORT).and_then(|(from, _)| match graph.node(*from) {
                    Some(GraphNode::Read { item, .. }) => Some(*item),
                    _ => None,
                });
                let size = [plan.width as f32, plan.height as f32];
                Some(item.map_or_else(Vec::new, |item| {
                    lumit_core::comp_graph::read_paths(context, item, size, self.t)
                        .into_iter()
                        .map(|[l, t, r, b]| Element {
                            at: [(l + r) * 0.5, (t + b) * 0.5],
                            size: (r - l).max(b - t),
                            ..Element::default()
                        })
                        .collect()
                }))
            }
            _ => None,
        };
        let times = elements
            .as_ref()
            .map_or(times, |e| u32::try_from(e.len()).unwrap_or(u32::MAX));
        let element = |k: u32| {
            elements
                .as_ref()
                .and_then(|e| e.get(k as usize).copied())
                .unwrap_or_default()
        };
        let copies = p.map_or(0, |p| p.choice(ParamId::new("mode"), 0)) == MODE_COPIES;
        let blend = p.map_or(0, |p| p.choice(ParamId::new("copies_blend"), 0));
        let Some(start) = projection.effects.iter().find(|e| e.id == r.start) else {
            return into;
        };
        let seed = lumit_core::fx::resolved::resolve_instance(
            start,
            drivers,
            self.t,
            diag,
            1.0,
            &markers,
            context.clone(),
        )
        .iter()
        .next()
        .map(|op| op.params.int(ParamId::new("seed"), 0) as u32)
        .or_else(|| start.seed_at("seed", self.t))
        .unwrap_or(0);
        let (inner, fed) = graph.repeat_graph(r);
        let outside: Vec<Option<usize>> = fed.iter().map(|(n, port)| landed(*n, port)).collect();
        let (mut last, mut laid) = (into, None);
        for k in 0..times {
            // A document must not be able to ask for more steps than this,
            // however many times it repeats.
            if plan.steps.len() >= MAX_REPEAT_STEPS {
                break;
            }
            let mut values = view.values.to_vec();
            let more = lumit_core::comp_graph::repeat_values(start.id, seed, k, times, &element(k));
            values.extend(more);
            let mut feeds = vec![GraphFeed::Step(if copies { into } else { last })];
            feeds.extend(outside.iter().map(|s| GraphFeed::Step(*s)));
            let out = self.lower(
                graph_comp,
                &inner,
                lumit_core::comp_graph::GraphView {
                    values: &values,
                    pictures_fed: true,
                },
                &mut feeds,
                visited,
                plan,
            );
            last = out;
            laid = match laid {
                Some(below) if copies => {
                    plan.steps.push(GraphStep::Merge {
                        a: out,
                        b: Some(below),
                        mode: blend,
                        opacity: 100.0,
                    });
                    Some(plan.steps.len() - 1)
                }
                _ => out,
            };
        }
        if times == 0 {
            return into;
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
    #[allow(clippy::too_many_arguments)]
    pub(super) fn nested_step(
        &self,
        inst: &lumit_core::model::EffectInstance,
        graph: &lumit_core::comp_graph::CompGraph,
        id: Uuid,
        input: Option<usize>,
        (mode, mix): (u32, f32),
        steps: &[Landed],
        drivers: &lumit_core::fx::drivers::ResolvedDrivers,
        visited: &mut Vec<Uuid>,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        use lumit_core::comp_graph::InputKind;
        // Missing, cyclic, or naming a comp that is not a node graph: the box
        // hands on what it was given, which is the degrade a dangling
        // reference gets everywhere else.
        let Some(inner_id) = lumit_core::fx::effects::node_graph::comp_of(inst) else {
            return input;
        };
        if visited.contains(&inner_id) {
            return input;
        }
        let Some(inner_comp) = self.doc.comp(inner_id) else {
            return input;
        };
        let Some(inner) = inner_comp.graph.as_ref() else {
            return input;
        };
        let socket = |port: &str| -> Option<usize> {
            let (from, from_port) = graph.wire_into(id, port)?;
            steps
                .iter()
                .find(|(node, out, _)| node == from && out == from_port)
                .and_then(|(_, _, step)| *step)
        };
        // The box's own sockets, in the inner Inputs' order: the first picture
        // Input is `input`, every further one is a socket named by its id.
        let mut feeds = Vec::new();
        for picture in inner.inputs().filter(|i| i.kind == InputKind::Picture) {
            feeds.push(GraphFeed::Step(if feeds.is_empty() {
                input
            } else {
                socket(&picture.id)
            }));
        }
        let overrides =
            lumit_core::fx::effects::node_graph::overrides_of(inst, inner, Some(drivers));
        visited.push(inner_id);
        let out = self.lower(
            inner_comp,
            inner,
            lumit_core::comp_graph::GraphView {
                values: &overrides,
                // Nested as a box: its picture Inputs are the box's own
                // sockets, so no preview item stands in.
                pictures_fed: true,
            },
            &mut feeds,
            visited,
            plan,
        );
        visited.pop();
        // An inner graph with nothing wired to its Output passes the picture
        // on, as the same graph applied to a layer does.
        let out = out.or(input);
        let matte = socket(lumit_core::graph::MATTE_PORT.id);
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
