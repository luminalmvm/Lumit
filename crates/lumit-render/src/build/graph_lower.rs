use super::*;

impl GraphLower<'_> {

    /// Lower `graph` into `plan` and answer the step its Output shows
    /// (docs/impl/node-graph-comp.md §2.3).
    ///
    /// Only what the Output reaches is lowered, so an idle branch costs
    /// nothing, and the order is Kahn's walk in document order - vectors
    /// throughout, never a map, so the plan is the same on every machine.
    ///
    /// `graph_comp` is the comp that owns `graph`, which is where its markers
    /// and its expressions are read from. `visited` is the ancestor chain of
    /// comps, so a graph that reads itself stops at the cycle.
    ///
    /// `view` is how the graph is being looked at (§5.3): the values a host
    /// hands its Inputs, which bake into the parameters they feed and which an
    /// expression reads back through `input()`, and whether the picture Inputs
    /// are fed from outside at all.
    pub(super) fn lower(
        &self,
        graph_comp: &lumit_core::model::Composition,
        graph: &lumit_core::comp_graph::CompGraph,
        view: lumit_core::comp_graph::GraphView<'_>,
        feeds: &mut [GraphFeed],
        visited: &mut Vec<Uuid>,
        plan: &mut GraphDraw,
    ) -> Option<usize> {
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
        let order = graph.cone_picked(output, &picks);
        // The Repeat pairs. The boxes between each pair, and its start, are
        // lowered by its end, once a time, so the walk below steps over them.
        let repeats = graph.repeats().unwrap_or_default();
        let hidden: Vec<Uuid> = repeats
            .iter()
            .flat_map(|r| r.body.iter().copied().chain([r.start]))
            .collect();

        // Which step each box's output landed on, in the order they were
        // lowered. Keyed by socket too, since a Split channels box has four
        // and a box with a view menu has one per view.
        let mut steps: Vec<Landed> = Vec::with_capacity(order.len());
        let wired = |steps: &[Landed], node: Uuid, port: &str| -> Option<usize> {
            let (from, from_port) = graph.wire_into(node, port)?;
            steps
                .iter()
                .find(|(id, out, _)| id == from && out == from_port)
                .and_then(|(_, _, step)| *step)
        };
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
            if hidden.contains(&id) {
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
                        .any(|e| e.from == id && e.from_port == depth && order.contains(&e.to))
                    {
                        let step = self.depth_step(graph_comp, id, *item, visited, plan);
                        steps.push((id, depth.into(), step));
                    }
                    self.read_step(graph_comp, id, *item, visited, plan)
                }
                GraphNode::Input { input, .. } => {
                    if input.kind == InputKind::Picture {
                        // Which picture Input this is, counted over the whole
                        // Input list, because that is the order `feeds` is in.
                        let nth = graph
                            .inputs()
                            .filter(|i| i.kind == InputKind::Picture)
                            .position(|i| i.id == input.id);
                        // Taken rather than borrowed: a picture is a
                        // rendered layer's own pixels, one Input reads it, and
                        // copying a frame of them to satisfy the borrow
                        // checker is a frame of them copied.
                        match nth.and_then(|n| feeds.get_mut(n)) {
                            Some(feed) => match std::mem::replace(feed, GraphFeed::Step(None)) {
                                GraphFeed::Provided => {
                                    plan.steps.push(GraphStep::Provided);
                                    Some(plan.steps.len() - 1)
                                }
                                GraphFeed::Picture(p) => {
                                    plan.steps.push(GraphStep::Picture(*p));
                                    Some(plan.steps.len() - 1)
                                }
                                GraphFeed::Step(s) => s,
                            },
                            // Viewed on its own, or placed as a Precomp layer:
                            // the preview item stands in for the picture
                            // nobody is feeding (§5.11), and transparent when
                            // there is none.
                            None => input
                                .preview
                                .filter(|_| !view.pictures_fed)
                                .and_then(|item| {
                                    self.read_step(graph_comp, id, item, visited, plan)
                                }),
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
                    let input = wired(&steps, id, INPUT_PORT.id);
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
                            wired(&steps, id, "in0")
                        } else if let Some(r) = repeat {
                            wired(&steps, r.start, INPUT_PORT.id)
                        } else {
                            input
                        };
                        let outs: &[&'static str] = if inst.effect.match_name == SPLIT_CHANNELS {
                            &SPLIT_OUTPUTS
                        } else {
                            &[OUTPUT_PORT.id]
                        };
                        steps.extend(outs.iter().map(|port| (id, (*port).into(), main)));
                        steps.extend(
                            lumit_core::comp_graph::view_ports(inst)
                                .into_iter()
                                .map(|port| (id, port.id.into(), main)),
                        );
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
                                b: wired(&steps, id, lumit_core::comp_graph::BACKGROUND_PORT.id),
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
                                .map(|n| {
                                    (0..=n)
                                        .map(|i| wired(&steps, id, &format!("in{i}")))
                                        .collect()
                                })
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
                                    e.from == id && e.from_port == port && order.contains(&e.to)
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
                                    steps.push((id, port.into(), step));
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
                            let alpha = wired(&steps, id, "alpha");
                            let alpha_pick = match alpha {
                                Some(_) => own("alpha_from") + SOURCE,
                                None => FULL_ON,
                            };
                            let passes = [
                                (
                                    wired(&steps, id, "green"),
                                    [
                                        own("red_from"),
                                        own("green_from") + SOURCE,
                                        FULL_OFF,
                                        FULL_ON,
                                    ],
                                ),
                                (
                                    wired(&steps, id, "blue"),
                                    [RED, GREEN, own("blue_from") + SOURCE, FULL_ON],
                                ),
                                (alpha, [RED, GREEN, BLUE, alpha_pick]),
                            ];
                            let mut at = input;
                            for (source, picks) in passes {
                                if let Some(s) = channel_pass(id, at, source, picks) {
                                    plan.steps.push(s);
                                    at = Some(plan.steps.len() - 1);
                                }
                            }
                            at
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
                                inst, graph, id, input, laid, &steps, &drivers, visited, plan,
                            )
                        }
                        // A start or an end with no pair hands its picture on.
                        REPEAT_START => input,
                        REPEAT_END => match repeat {
                            Some(r) => self.repeat_step(
                                graph_comp,
                                graph,
                                view,
                                r,
                                inst,
                                &steps,
                                (&drivers, &projection),
                                diag,
                                &context,
                                visited,
                                plan,
                            ),
                            None => input,
                        },
                        _ => {
                            // What an analysis filed for the file this box
                            // reads, looked up once: every view of the box
                            // draws through the same matte.
                            let (roto, plane, baked_from) = self.baked_for(graph, inst, &steps);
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
                                let picture = param.and_then(|param| wired(&steps, id, param));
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
                                    matte: wired(&steps, id, MATTE_PORT.id),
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
                                    e.from == id && e.from_port == port && order.contains(&e.to)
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
                            steps.extend(landed);
                            main
                        }
                    }
                }
            };
            steps.push((id, OUTPUT_PORT.id.into(), step));
        }
        wired(&steps, output, INPUT_PORT.id)
    }
}
