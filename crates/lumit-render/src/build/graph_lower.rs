use super::*;

impl GraphLower<'_> {

    /// Lower `graph` into `plan` and answer the step its Output shows
    /// (docs/impl/node-graph-comp.md §2.3).
    ///
    /// Only what the Output reaches is lowered, so an idle branch costs
    /// nothing, and the order is Kahn's walk in document order - vectors
    /// throughout, never a map, so the plan is the same on every machine.
    ///
    /// `scope` is the graph and how it is being looked at (§5.3): the values a
    /// host hands its Inputs, which bake into the parameters they feed and
    /// which an expression reads back through `input()`, and what the picture
    /// Inputs are fed.
    pub(super) fn lower(&self, scope: &Scope<'_>, plan: &mut GraphDraw) -> Option<usize> {
        let output = scope.graph.output_id()?;
        self.port(scope, output, lumit_core::graph::INPUT_PORT.id, plan)
    }

    pub(super) fn land(
        &self,
        scope: &Scope<'_>,
        root: Uuid,
        root_port: &str,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
        let at = self.at;
        if let Some(step) = scope.landed(&at, root, root_port) {
            return step;
        }
        if scope.has(&at, root) || (scope.timed && plan.steps.len() >= MAX_TIMED_STEPS) {
            return None;
        }
        let (graph_comp, graph, view) = (scope.comp, scope.graph, scope.view);
        use lumit_core::comp_graph::{
            GraphNode, InputKind, COMBINE_CHANNELS, NODE_GRAPH, REPEAT_END, REPEAT_START,
            SPLIT_CHANNELS, SPLIT_OUTPUTS,
        };
        use lumit_core::graph::{INPUT_PORT, MATTE_PORT, OUTPUT_PORT};

        let output = graph.output_id()?;

        // The value half, once for the whole graph (§2.2): the Inputs baked
        // into the parameters they feed, and the driver wires as the layer
        // graph the existing walk resolves.
        let projection = graph.project(view.values);
        let context = Arc::new(ExpressionContext {
            document: self.doc.clone(),
            comp: Some(graph_comp.id),
            layer: None,
            comp_time: self.t,
            current_depth: 0,
            // What `input("x")` reads inside the graph (§5.5): the host's own
            // value where it handed one over, and the Input's default
            // otherwise, which the expression module falls back to.
            inputs: (!view.values.is_empty()).then(|| view.values.into()),
        });
        let drivers = lumit_core::fx::drivers::resolve_drivers_cloned(
            &projection.drivers,
            self.t,
            context.clone(),
            Some(self.audio),
            lumit_core::fx::points::Projection::FLAT,
            self.clone,
        );
        let markers = lumit_core::fx::markers::MarkerContext::for_comp(graph_comp);
        // Spatial units are px in the graph's own frame, and the realiser
        // rescales them to whatever raster it walks at - the same correction a
        // Precomp layer's stack takes.
        let diag = ((plan.width as f32).powi(2) + (plan.height as f32).powi(2)).sqrt();
        // The socket each Switch shows at this frame, worked out before
        // anything is lowered, so what sits behind the other sockets is never
        // decoded or drawn. A bypassed Switch shows its first.
        let picks: Vec<(Uuid, i64)> = graph
            .nodes
            .iter()
            .filter_map(|node| match node {
                GraphNode::Fx(inst) if inst.effect.match_name == lumit_core::comp_graph::SWITCH => {
                    let inst = projection
                        .effects
                        .iter()
                        .find(|p| p.id == inst.id)
                        .unwrap_or(inst);
                    let index = if inst.enabled {
                        let rows = lumit_core::fx::resolved::resolve_instance(
                            inst,
                            &drivers,
                            self.t,
                            diag,
                            1.0,
                            &markers,
                            context.clone(),
                        );
                        let index = rows.iter().next().map_or(0, |op| {
                            op.params
                                .int(lumit_core::fx::params::ParamId::new("index"), 0)
                        });
                        index
                    } else {
                        0
                    };
                    Some((inst.id, i64::from(index)))
                }
                _ => None,
            })
            .collect();
        // What the Output reaches, in the order a box's sources land before
        // the box. A box nothing consumes never enters the plan, and one
        // inside a loop - refused at the edit - is simply left out.
        let quiet = scope.timed.then(|| self.quiet(scope));
        let times = quiet
            .as_ref()
            .map_or_else(Vec::new, |quiet| self.times(quiet, &markers));
        let live = if scope.timed {
            graph.cone_of(output)
        } else {
            graph.cone_picked(output, &picks)
        };
        let order: Vec<Uuid> = if scope.timed {
            graph.cone_shown(root, &picks, |e| {
                e.to_port != INPUT_PORT.id
                    || !times
                        .iter()
                        .any(|(id, times)| *id == e.to && times.moved.is_some())
            })
        } else {
            graph.cone_picked(root, &picks)
        };
        // The Repeat pairs. The boxes between each pair, and its start, are
        // lowered by its end, once a time, so the walk below steps over them.
        let repeats = graph.repeats().unwrap_or_default();
        let hidden: Vec<Uuid> = repeats
            .iter()
            .flat_map(|r| r.body.iter().copied().chain([r.start]))
            .collect();

        let wired = |node: Uuid, port: &str| scope.wired(&at, node, port);
        // One Set channels pass over `input` with `source` on its Source row,
        // which is all Split channels and Combine channels are made of.
        let channel_pass = |id: Uuid, input: Option<usize>, source, picks: [u32; 4]| {
            let mut inst = lumit_core::fx::builtins::instantiate("set_channels")?;
            inst.id = id;
            let rows = ["red_from", "green_from", "blue_from", "alpha_from"];
            for (row, pick) in rows.into_iter().zip(picks) {
                if let Some(p) = inst.params.iter_mut().find(|p| p.id == row) {
                    p.value = lumit_core::model::EffectValue::Choice(pick);
                }
            }
            Some(GraphStep::Fx {
                input,
                ops: lumit_core::fx::resolved::resolve_stack(
                    std::slice::from_ref(&inst),
                    self.t,
                    diag,
                    1.0,
                    &markers,
                    context.clone(),
                ),
                fx_ids: vec![id],
                matte: None,
                picture: source,
                picture_depth: false,
                colour_tables: vec![None],
                flare_lens_files: vec![None],
                roto: None,
                plane: None,
                baked_from: None,
                points: Vec::new(),
                mask_paths: Vec::new(),
                around: None,
            })
        };
        const RED: u32 = 0;
        const GREEN: u32 = 1;
        const BLUE: u32 = 2;
        const ALPHA: u32 = 3;
        const LUMINANCE: u32 = 4;
        // Adding this reads the same channel off the Source row.
        const SOURCE: u32 = 5;
        const FULL_ON: u32 = 10;
        const FULL_OFF: u32 = 11;

        for id in order.iter().copied() {
            if hidden.contains(&id) || scope.has(&at, id) {
                continue;
            }
            let Some(node) = graph.node(id) else { continue };
            let step = match node {
                GraphNode::Output { .. } => continue,
                GraphNode::Read { item, .. } => {
                    let depth = lumit_core::comp_graph::READ_DEPTH_PORT.id;
                    if graph
                        .edges
                        .iter()
                        .any(|e| e.from == id && e.from_port == depth && live.contains(&e.to))
                    {
                        let step = self.depth_step(scope, id, *item, plan);
                        scope.put(&at, [(id, depth.into(), step)]);
                    }
                    self.read_step(scope, id, *item, plan)
                }
                GraphNode::Input { input, .. } => {
                    if input.kind == InputKind::Picture {
                        // Which picture Input this is, counted over the whole
                        // Input list, because that is the order the feed counts in.
                        let nth = graph
                            .inputs()
                            .filter(|i| i.kind == InputKind::Picture)
                            .position(|i| i.id == input.id);
                        match (scope.feed, nth) {
                            (Some(feed), Some(nth)) => feed(self, nth, plan),
                            // Viewed on its own, or placed as a Precomp layer:
                            // the preview item stands in for the picture
                            // nobody is feeding (§5.11), and transparent when
                            // there is none.
                            _ => input
                                .preview
                                .filter(|_| !view.pictures_fed)
                                .and_then(|item| self.read_step(scope, id, item, plan)),
                        }
                    } else {
                        // A value Input carries no picture: it was baked into
                        // the parameters it feeds by the projection above.
                        None
                    }
                }
                GraphNode::Fx(inst) => {
                    let inst = projection
                        .effects
                        .iter()
                        .find(|p| p.id == inst.id)
                        .unwrap_or(inst);
                    let asked = times.iter().find(|(t, _)| *t == id).map(|(_, t)| t);
                    let input = match asked.and_then(|t| t.moved) {
                        Some(moved) => self.moved(scope, id, moved, plan),
                        None => wired(id, INPUT_PORT.id),
                    };
                    // The bypass tick. Merge, Switch and a nested Node graph
                    // box have no op for the resolver to leave out, so a
                    // bypassed box hands on its main picture here, which is
                    // where a bypassed ordinary box lands anyway. A Switch's
                    // own picture is its first socket, and a Split hands its
                    // input on at every output, as a box with views does.
                    // A bypassed Repeat end hands on what its start was
                    // given, which is what Times at nought does.
                    let repeat = repeats.iter().find(|r| r.end == id);
                    if !inst.enabled {
                        let main = if inst.effect.match_name == lumit_core::comp_graph::SWITCH {
                            wired(id, "in0")
                        } else if let Some(r) = repeat {
                            wired(r.start, INPUT_PORT.id)
                        } else {
                            input
                        };
                        let outs: &[&'static str] = if inst.effect.match_name == SPLIT_CHANNELS {
                            &SPLIT_OUTPUTS
                        } else {
                            &[OUTPUT_PORT.id]
                        };
                        let views = lumit_core::comp_graph::view_ports(inst);
                        let outs = outs.iter().map(|port| (id, (*port).into(), main));
                        let views = views.into_iter().map(|port| (id, port.id.into(), main));
                        scope.put(&at, outs.chain(views));
                        continue;
                    }
                    match inst.effect.match_name.as_str() {
                        lumit_core::comp_graph::MERGE => {
                            let rows = lumit_core::fx::resolved::resolve_instance(
                                inst,
                                &drivers,
                                self.t,
                                diag,
                                1.0,
                                &markers,
                                context.clone(),
                            );
                            let p = rows.iter().next().map(|op| op.params);
                            plan.steps.push(GraphStep::Merge {
                                a: input,
                                b: wired(id, lumit_core::comp_graph::BACKGROUND_PORT.id),
                                mode: p.map_or(0, |p| {
                                    p.choice(lumit_core::fx::params::ParamId::new("mode"), 0)
                                }),
                                opacity: p.map_or(100.0, |p| {
                                    p.float(lumit_core::fx::params::ParamId::new("opacity"), 100.0)
                                }),
                            });
                            Some(plan.steps.len() - 1)
                        }
                        lumit_core::comp_graph::SWITCH => {
                            let index = picks.iter().find(|(p, _)| *p == id).map_or(0, |p| p.1);
                            // As many sockets as are wired. Capped for the
                            // reason `ports_of` caps: the highest index comes
                            // out of a file, and a hand-edited one must not
                            // ask for a vector nobody can hold.
                            let highest = graph
                                .edges
                                .iter()
                                .filter(|e| e.to == id)
                                .filter_map(|e| e.to_port.strip_prefix("in")?.parse::<usize>().ok())
                                .max()
                                .map(|n| n.min(64));
                            let inputs = highest
                                .map(|n| (0..=n).map(|i| wired(id, &format!("in{i}"))).collect())
                                .unwrap_or_default();
                            plan.steps.push(GraphStep::Switch { inputs, index });
                            Some(plan.steps.len() - 1)
                        }
                        // Each output something in the cone reads is one pass:
                        // that channel of the straight picture in red, green
                        // and blue, and alpha full on.
                        SPLIT_CHANNELS => {
                            let mut red = None;
                            for (pick, port) in (RED..).zip(SPLIT_OUTPUTS) {
                                let read = graph.edges.iter().any(|e| {
                                    e.from == id && e.from_port == port && live.contains(&e.to)
                                });
                                if !read {
                                    continue;
                                }
                                let picks = [pick, pick, pick, FULL_ON];
                                let Some(pass) = channel_pass(id, input, None, picks) else {
                                    continue;
                                };
                                plan.steps.push(pass);
                                let step = Some(plan.steps.len() - 1);
                                if port == OUTPUT_PORT.id {
                                    red = step;
                                } else {
                                    scope.put(&at, [(id, port.into(), step)]);
                                }
                            }
                            red
                        }
                        // Three passes over the Red picture, each taking the
                        // picked channel of the next one off its Source row.
                        // An empty Source reads nothing, so an unwired Alpha
                        // is full on instead.
                        COMBINE_CHANNELS => {
                            let rows = lumit_core::fx::resolved::resolve_instance(
                                inst,
                                &drivers,
                                self.t,
                                diag,
                                1.0,
                                &markers,
                                context.clone(),
                            );
                            // A `CHANNEL_OPTIONS` pick as Set channels' own
                            // pick, Luminance first.
                            let own = |row: &str| {
                                let at = rows.iter().next().map_or(0, |op| {
                                    op.params
                                        .choice(lumit_core::fx::params::ParamId::new(row), 0)
                                });
                                [LUMINANCE, ALPHA, RED, GREEN, BLUE]
                                    .get(at as usize)
                                    .copied()
                                    .unwrap_or(LUMINANCE)
                            };
                            let alpha = wired(id, "alpha");
                            let alpha_pick = match alpha {
                                Some(_) => own("alpha_from") + SOURCE,
                                None => FULL_ON,
                            };
                            let passes = [
                                (
                                    wired(id, "green"),
                                    [
                                        own("red_from"),
                                        own("green_from") + SOURCE,
                                        FULL_OFF,
                                        FULL_ON,
                                    ],
                                ),
                                (
                                    wired(id, "blue"),
                                    [RED, GREEN, own("blue_from") + SOURCE, FULL_ON],
                                ),
                                (alpha, [RED, GREEN, BLUE, alpha_pick]),
                            ];
                            let mut last = input;
                            for (source, picks) in passes {
                                if let Some(s) = channel_pass(id, last, source, picks) {
                                    plan.steps.push(s);
                                    last = Some(plan.steps.len() - 1);
                                }
                            }
                            last
                        }
                        NODE_GRAPH => {
                            use lumit_core::fx::schema::{BLEND_ID, MIX_ID};
                            let rows = lumit_core::fx::resolved::resolve_instance(
                                inst,
                                &drivers,
                                self.t,
                                diag,
                                1.0,
                                &markers,
                                context.clone(),
                            );
                            let laid = rows.iter().next().map_or((0, 1.0), |op| {
                                let mix = op.params.float(MIX_ID, 100.0) / 100.0;
                                (op.params.choice(BLEND_ID, 0), mix.clamp(0.0, 1.0))
                            });
                            self.nested_step(
                                scope,
                                inst,
                                input,
                                laid,
                                (&drivers, quiet.as_ref()),
                                plan,
                            )
                        }
                        // A start or an end with no pair hands its picture on.
                        REPEAT_START => input,
                        REPEAT_END => match repeat {
                            Some(r) => {
                                let passes = graph.passes(
                                    r,
                                    inst,
                                    lumit_core::comp_graph::passes::PassCx {
                                        drivers: &drivers,
                                        projection: &projection,
                                        markers: &markers,
                                        context: &context,
                                        audio: Some(self.audio),
                                        clone: self.clone,
                                        size: [plan.width as f32, plan.height as f32],
                                        t: self.t,
                                    },
                                );
                                self.repeat_step(scope, (r, inst), passes, plan)
                            }
                            None => input,
                        },
                        _ => {
                            if let Some(samples) = asked.and_then(|t| t.samples.as_ref()) {
                                let step = self.averaged(scope, id, input, samples, plan);
                                scope.put(&at, [(id, OUTPUT_PORT.id.into(), step)]);
                                continue;
                            }
                            let around = asked.and_then(|t| self.around(scope, inst, t, plan));
                            let sourced = lumit_core::comp_graph::time::with_source(graph, inst);
                            let inst = &*sourced;
                            // What an analysis filed for the file this box
                            // reads, looked up once: every view of the box
                            // draws through the same matte.
                            let (roto, plane, baked_from) = self.baked_for(scope, inst);
                            let mut run = |inst: &lumit_core::model::EffectInstance| {
                                let (fx_ids, ops) =
                                    lumit_core::fx::resolved::resolve_stack_temporal_named(
                                        std::slice::from_ref(inst),
                                        &drivers,
                                        self.t,
                                        self.frame_t,
                                        diag,
                                        1.0,
                                        &markers,
                                        context.clone(),
                                    );
                                // A bypassed box, an entry this build does not
                                // know, an orchestration-only effect: no op, so
                                // the box hands on what it was given.
                                if ops.is_empty() {
                                    return input;
                                }
                                let param = lumit_core::fx::builtins::def(&inst.effect.match_name)
                                    .and_then(|d| d.graph_layer_row());
                                let picture = param.and_then(|param| wired(id, param));
                                // Whether that wire carries metres, from the
                                // socket it leaves.
                                let picture_depth = param
                                    .and_then(|param| graph.wire_into(id, param))
                                    .and_then(|(from, port)| {
                                        let node = graph.node(*from)?;
                                        lumit_core::comp_graph::ports_of(
                                            graph,
                                            node,
                                            Some(&**self.doc),
                                        )
                                        .1
                                        .into_iter()
                                        .find(|p| p.id == port)
                                    })
                                    .is_some_and(|p| {
                                        p.ty == lumit_core::fx::schema::PortType::Depth
                                    });
                                plan.steps.push(GraphStep::Fx {
                                    input,
                                    ops,
                                    fx_ids,
                                    matte: wired(id, MATTE_PORT.id),
                                    picture,
                                    picture_depth,
                                    colour_tables: colour_tables(
                                        std::slice::from_ref(inst),
                                        self.t,
                                    ),
                                    flare_lens_files: flare_lens_files(
                                        std::slice::from_ref(inst),
                                        self.t,
                                        graph_comp,
                                        self.t,
                                    ),
                                    roto: roto.clone(),
                                    plane: plane.clone().map(Box::new),
                                    baked_from,
                                    points: self.graph_points(
                                        graph_comp,
                                        &projection,
                                        inst,
                                        &context,
                                    ),
                                    mask_paths: audio_spectrum_levels::in_graph(
                                        inst,
                                        self.host,
                                        self.t,
                                        self.fps.unwrap_or_else(|| graph_comp.frame_rate.fps()),
                                        &context,
                                        self.audio,
                                    ),
                                    around: around.clone(),
                                });
                                Some(plan.steps.len() - 1)
                            };
                            // A box with a view menu draws once per socket
                            // something in the cone reads: each view with the
                            // menu held on its option, and `output` as the
                            // dropdown has it. Every other box draws once.
                            let views = lumit_core::comp_graph::view_ports(inst);
                            let read = |port: &str| {
                                graph.edges.iter().any(|e| {
                                    e.from == id && e.from_port == port && live.contains(&e.to)
                                })
                            };
                            let mut landed = Vec::new();
                            for port in views.iter().filter(|port| read(&port.id)) {
                                let held = lumit_core::comp_graph::held_on_view(inst, &port.id);
                                if let Some(held) = held {
                                    landed.push((id, port.id.clone().into(), run(&held)));
                                }
                            }
                            let main = if views.is_empty() || read(OUTPUT_PORT.id) {
                                run(inst)
                            } else {
                                None
                            };
                            scope.put(&at, landed);
                            main
                        }
                    }
                }
            };
            scope.put(&at, [(id, OUTPUT_PORT.id.into(), step)]);
        }
        scope.landed(&at, root, root_port).flatten()
    }
}
