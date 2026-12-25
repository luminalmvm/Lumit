use super::*;

pub(super) fn points_room(
    frame: (f32, f32),
    natural: (f32, f32),
    tex: (u32, u32),
    corner: (f32, f32),
) -> Option<([u32; 2], f32)> {
    let scale = tex.0 as f32 / natural.0.max(1.0);
    let side = |corner: f32, art: f32, frame: f32, tex: u32| {
        // To the further of the frame's two edges, and never past a frame's
        // width, however far off the layer has been moved.
        let px = corner.max(frame - corner - art).clamp(0.0, frame);
        lumit_core::largest_picture::room((px * scale).ceil() as u32, tex)
    };
    let room = [
        side(corner.0, natural.0, frame.0, tex.0),
        side(corner.1, natural.1, frame.1, tex.1),
    ];
    (room != [0, 0]).then_some((room, scale))
}

pub(super) fn driven_rows(
    consumer: &lumit_core::model::EffectInstance,
) -> Option<&'static [(&'static str, &'static str)]> {
    match consumer.effect.match_name.as_str() {
        "clone_to_points" => Some(lumit_core::fx::drivers::per_copy::COPY_ROWS),
        "label_points" => Some(lumit_core::fx::effects::label_points::LABEL_DRIVEN_ROWS),
        _ => None,
    }
}

/// **The stream a points consumer's wire brings it** (points-stream.md §3.3),
/// in px@comp, and which effect it came from.
///
/// # In plain terms
///
/// Clone to points needs particles, and the wire says whose. This walks the
/// layer's graph for the edge feeding the effect's Points socket, finds the
/// producer it names, and asks the engine for that producer's stream — the very
/// function the Points sample driver asks, so a consumer stamps the particles a
/// driver would have counted and the producer did draw.
///
/// **The back-samples**: a consumer that declares Trail's two rows —
/// `back_samples` and `back_step` — is asking for the same producer at
/// `t − k·step` as well, newest first. Named by their parameter ids rather than
/// by an effect's name, the way a producer's birth scan is found by its
/// `emit_rate` row, so a second consumer that wants a history declares
/// the same two ids and needs no edit here.
///
/// `(vec![], None)` — the documented calm — for every producer and for a
/// consumer with nothing wired. The effect renders as a passthrough and the box
/// wears the "no stream" mark; nothing faults, and nothing is guessed.
///
/// An empty list with the producer still named is a stream that cannot be made
/// yet, because its points depend on a picture (Scatter). The walk asks for it
/// on the card.
#[allow(clippy::too_many_arguments)]
pub(super) fn points_input_for(
    layer: &lumit_core::model::Layer,
    consumer: &lumit_core::model::EffectInstance,
    def: &'static dyn lumit_core::fx::registry::EffectDef,
    t: f64,
    dt: f64,
    projection: lumit_core::fx::points::Projection,
    context: &Arc<ExpressionContext>,
    audio: &dyn lumit_core::fx::registry::AudioTap,
    clone: (u32, u32),
    kept: &lumit_core::fx::drivers::memo::StreamMemo,
) -> PointsInput {
    let wiring = (&layer.graph, &layer.effects[..], None);
    points_input_in(
        Some(layer),
        wiring,
        consumer,
        def,
        t,
        dt,
        projection,
        context,
        audio,
        clone,
        kept,
    )
}

/// [`points_input_for`] over any wiring: a layer's graph and stack, or a node
/// graph's own wires and boxes, which the driver walk then finds the producer
/// among. `layer` is the layer the consumer is on, which a node graph has none of.
#[allow(clippy::too_many_arguments)]
pub(super) fn points_input_in(
    layer: Option<&lumit_core::model::Layer>,
    (graph, effects, stack): (
        &lumit_core::graph::LayerGraph,
        &[lumit_core::model::EffectInstance],
        Option<&[lumit_core::model::EffectInstance]>,
    ),
    consumer: &lumit_core::model::EffectInstance,
    def: &'static dyn lumit_core::fx::registry::EffectDef,
    t: f64,
    _dt: f64,
    projection: lumit_core::fx::points::Projection,
    context: &Arc<ExpressionContext>,
    audio: &dyn lumit_core::fx::registry::AudioTap,
    clone: (u32, u32),
    kept: &lumit_core::fx::drivers::memo::StreamMemo,
) -> PointsInput {
    use lumit_core::graph::{InputRef, NodeRef, OutputRef};
    let mut found = PointsInput::default();
    // A Bake points reading its bake is handed that in place of its wire, so
    // nothing above it has to make the stream again.
    if let Some(layer) = layer
        .filter(|_| consumer.effect.match_name == lumit_core::fx::effects::bake_points::MATCH_NAME)
    {
        let read = context
            .comp
            .and_then(|id| context.document.comp(id))
            .and_then(|comp| {
                lumit_core::fx::effects::bake_points::reading(
                    &context.document,
                    comp,
                    layer,
                    consumer,
                    t,
                )
                .stream(projection)
            });
        if let Some(stream) = read {
            found.streams.push(stream);
            found.from.push(None);
            return found;
        }
    }
    if let Some(layer) = layer.filter(|_| consumer.effect.match_name == "clone_to_points") {
        use lumit_core::fx::effects::clone_to_points::CloneToPoints;
        let made = context
            .comp
            .and_then(|id| context.document.comp(id))
            .and_then(|comp| {
                CloneToPoints::distributed(consumer, comp, layer, t, context, projection)
            });
        if let Some(mut stream) = made {
            if let Some(rows) = driven_rows(consumer) {
                lumit_core::fx::drivers::per_copy::drive_rows(
                    graph,
                    consumer.id,
                    &mut stream,
                    rows,
                    t,
                    context,
                    Some(audio),
                    projection,
                );
            }
            found.streams.push(stream);
            found.from.push(None);
            return found;
        }
    }
    // Which sockets, from the signature rather than from a name this file
    // would have to keep in step with the effect's own declaration.
    let ports: Vec<&lumit_core::fx::schema::Port> = def
        .signature()
        .inputs()
        .iter()
        .filter(|p| p.ty == lumit_core::fx::schema::PortType::Points)
        .collect();
    // Two things a points wire may come out of, and nothing else: a producer in
    // this stack, or a **cross-layer tap** naming another layer's. A
    // number or the source matte is neither; the type check refused those at
    // commit, so they are stale lines to ignore rather than cases to guess.
    enum Source {
        Effect(uuid::Uuid),
        Tap(uuid::Uuid),
    }
    for port in &ports {
        let wire = graph.wire_into(&InputRef::Param {
            node: NodeRef::Effect(consumer.id),
            port: port.id.to_owned(),
        });
        let source = match wire {
            Some(OutputRef::EffectData { effect, .. }) => Some(Source::Effect(*effect)),
            Some(OutputRef::Driver { node, .. }) => Some(Source::Tap(*node)),
            _ => None,
        };
        // **Which producer the wire names, for the frame key**: the stack
        // index of a same-layer producer, and `None` for a tap — whose own
        // node, and with it the layer it names and that layer's whole stack,
        // is already folded into this layer's key by the graph's driver-node
        // hashing (node-graph.md §2.3).
        let from = match &source {
            Some(Source::Effect(effect)) => effects
                .iter()
                .position(|e| e.id == *effect)
                .and_then(|i| u32::try_from(i).ok()),
            _ => None,
        };
        let at = |when: f64| {
            let own = lumit_core::fx::drivers::memo::StreamMemo::default();
            let kept = if when == t { kept } else { &own };
            let audio = Some(audio);
            let context = context.clone();
            // The clone number goes with it, so a producer driven by a
            // Clone index hands on the points it draws.
            let stream = match &source {
                Some(Source::Effect(id)) => {
                    kept.effect(graph, *id, when, context, audio, projection, stack, clone)
                }
                Some(Source::Tap(id)) => {
                    kept.driver(graph, *id, when, context, audio, projection, stack, clone)
                }
                None => None,
            }?;
            drop(own);
            Some(std::rc::Rc::try_unwrap(stream).unwrap_or_else(|shared| (*shared).clone()))
        };
        found.from.push(from);
        let now = at(t);
        // Several sockets: one stream each, empty where there is none, so the
        // list stays in step with the sockets.
        if ports.len() > 1 {
            found.streams.push(now.unwrap_or_default());
            continue;
        }
        // No stream yet, but the wire may still name its producer: one whose
        // points depend on a picture is asked again on the card.
        let Some(mut stream) = now else {
            break;
        };
        // Drivers wired into Clone to points' Scale, Scale x / y, Rotation,
        // Offset x / y, Opacity, Tint or Layer index give each stamp its own
        // value, and into Label points'
        // Change or Label scale each label its own.
        if let Some(rows) = driven_rows(consumer) {
            lumit_core::fx::drivers::per_copy::drive_rows(
                graph,
                consumer.id,
                &mut stream,
                rows,
                t,
                context,
                Some(audio),
                projection,
            );
        }
        found.streams.push(stream);

        // The history, if this consumer asks for one. `Samples` counts the
        // present moment as the first of them, so the walk starts at 1.
        use lumit_core::fx::effects::trail::Trail;
        let declares = |id: &str| def.schema().params.iter().any(|p| p.id == id);
        if declares(Trail::SAMPLES_PARAM) && declares(Trail::STEP_PARAM) {
            let read = |id: &str, fallback: f64| {
                consumer
                    .float_at_with_context(id, t, context.clone())
                    .unwrap_or(fallback)
            };
            // Clamped to the row's own hard ceiling here as well as at the
            // socket: every sample is another whole evaluation of the
            // producer, so this is the one number that decides what this op
            // costs.
            let samples = read(Trail::SAMPLES_PARAM, 1.0).clamp(1.0, 256.0) as usize;
            let step = read(Trail::STEP_PARAM, 0.0).max(0.0);
            for k in 1..samples {
                // Before the layer's own clock started there is nothing to ask
                // for, and a tail that stops there is the honest picture.
                let when = t - k as f64 * step;
                match (when >= 0.0).then(|| at(when)).flatten() {
                    Some(past) => found.streams.push(past),
                    None => break,
                }
            }
        }
    }
    found
}

/// The births a producer with an Emit rate row can still see at layer time
/// `t`, scanned from the layer's in point, and the time to draw them at. Trigger follows its wire in
/// `graph` over the frames its bursts look back on, as the driver walk reads it.
pub(super) fn birth_schedule(
    e: &lumit_core::model::EffectInstance,
    t: f64,
    dt: f64,
    context: &Arc<ExpressionContext>,
    graph: Option<&lumit_core::graph::LayerGraph>,
    audio: &dyn lumit_core::fx::registry::AudioTap,
) -> (lumit_core::fx::points::schedule::Schedule, f64) {
    let (upto, t) = lumit_core::fx::points::schedule::frame_at(t, dt);
    let rate_at = |lt: f64| -> f64 {
        e.float_at_with_context("emit_rate", lt, context.clone())
            .unwrap_or(150.0)
    };
    // How far back a particle born then could still be alive now:
    // Life plus its jitter is the ceiling exactly, and a frame more
    // because the frame the window opens on is one whose births are
    // partly inside it.
    let at = |id: &str, fallback: f64| -> f64 {
        e.float_at_with_context(id, t, context.clone())
            .unwrap_or(fallback)
    };
    let jitter = (at("life_jitter", 30.0) / 100.0).clamp(0.0, 1.0);
    let longest = at("life", 2.0).max(0.0) * (1.0 + jitter);
    let window = ((longest / dt).ceil() as i64).saturating_add(1);
    let mut schedule = lumit_core::fx::points::schedule::Schedule::scan(dt, upto, window, &rate_at);
    // Bursts read their rows over the window, and Trigger
    // follows its wire there: the driver walk reads the same.
    let row_at = |id: &str, lt: f64| -> f64 {
        let wired = graph.filter(|_| id == "trigger").and_then(|graph| {
            lumit_core::fx::drivers::driven_param(graph, e.id, id, lt, context.clone(), Some(audio))
        });
        wired.unwrap_or_else(|| {
            e.float_at_with_context(id, lt, context.clone())
                .unwrap_or(0.0)
        })
    };
    lumit_core::fx::effects::particulate::Particulate::add_bursts(e, &mut schedule, &row_at);
    schedule.trim_to_newest(lumit_gpu::fx::particulate::MAX_CANDIDATES);
    (schedule, t)
}

/// What Text to points and Label points are handed beside the op: the letters
/// of the Text layer their row names as that layer draws them at this frame,
/// or the layer's document with its words as they read now. Nothing for any
/// other effect, and nothing when the layer named is not text.
pub(super) fn text_carriage(
    comp: &lumit_core::model::Composition,
    owner: &lumit_core::model::Layer,
    e: &lumit_core::model::EffectInstance,
    t_comp: f64,
    doc: &Arc<lumit_core::model::Document>,
) -> (
    Vec<lumit_core::fx::points::schedule::TextGlyph>,
    Option<Box<lumit_core::model::TextDocument>>,
) {
    let name = e.effect.match_name.as_str();
    if name != "text_to_points" && name != "label_points" && name != "type_fill" {
        return Default::default();
    }
    // An unset row means the layer the effect is on.
    let layer = match e.layer_ref("text_layer") {
        Some(id) => comp.layers.iter().find(|l| l.id == id),
        None => Some(owner),
    };
    let Some((layer, document)) = layer.and_then(|l| match &l.kind {
        lumit_core::model::LayerKind::Text { document } => Some((l, document)),
        _ => None,
    }) else {
        return Default::default();
    };
    // The same clock and the same words the layer's own picture is drawn at.
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let own = clocks.comp_time(layer.id, t_comp);
    let lt = clocks.local_time(layer, t_comp);
    let (line, spoken, _) = lumit_core::captions::show::spoken(
        document,
        Arc::new(ExpressionContext {
            document: doc.clone(),
            comp: Some(comp.id),
            layer: Some(layer.id),
            comp_time: own,
            current_depth: 0,
            inputs: None,
        }),
    );
    if name == "label_points" || name == "type_fill" {
        // A label is set straight and still, so the path and the animators
        // are left behind.
        let label = lumit_core::model::TextDocument {
            text: line.into_owned(),
            expression: None,
            path: None,
            animators: Vec::new(),
            ..document.clone()
        };
        return (Vec::new(), Some(Box::new(label)));
    }

    let xforms = lumit_core::text::ports::layer_glyph_xforms(
        doc,
        comp,
        layer,
        document,
        &line,
        (own, t_comp),
        &spoken,
    );
    let spine = document
        .path
        .map(|id| lumit_core::mask::mask_path_at(&layer.masks, Some(id), false, lt))
        .filter(|p| !p.is_empty());
    // Animated letters on a straight line sit in from the layer's edge. On a
    // path they do not.
    let laid = lumit_text::layout(
        &lumit_text::TextBlock::of(document, &line),
        spine.is_none() && !xforms.is_empty(),
    );
    let chars: Vec<char> = line.chars().collect();
    let (words, _) =
        lumit_core::text::unit_indices(&line, lumit_core::text::selector::SelectorBasis::Words);
    let half = (laid.ascent - laid.descent) * 0.5;
    let mut along = document.path_offset.value_at(lt) as f32;
    let mut glyphs = Vec::new();
    // Include spaces hands a space over as a letter, which only a point per
    // character can use: in a word or a line it would shift the middle.
    let spaces = e.bool_of("include_spaces").unwrap_or(false)
        && !matches!(
            e.param("per"),
            Some(lumit_core::model::EffectValue::Choice(1 | 2))
        );
    for (line_no, row) in laid.lines.iter().enumerate() {
        let first = row.carets.first().copied().unwrap_or(0.0);
        for (k, pair) in row.carets.windows(2).enumerate() {
            let ch = row.start + k;
            let ink = chars
                .get(ch)
                .is_some_and(|c| !c.is_whitespace() || (spaces && !matches!(c, '\n' | '\r')));
            if !ink || glyphs.len() >= lumit_core::fx::points::CAP_HARD as usize {
                continue;
            }
            let (pen, tan) = match &spine {
                None => ([pair[0], row.baseline], [1.0, 0.0]),
                Some(path) => {
                    let total = path.length();
                    let mut s = along + pair[0] - first;
                    if path.closed && total > 0.0 {
                        s = s.rem_euclid(total);
                    } else if !(0.0..=total).contains(&s) {
                        continue;
                    }
                    (path.point_at(s), path.tangent_at(s))
                }
            };
            let nrm = [-tan[1], tan[0]];
            let push = xforms.get(ch).map_or([0.0; 2], |x| x.position);
            let origin = [
                pen[0] + push[0] * tan[0] + push[1] * nrm[0],
                pen[1] + push[0] * tan[1] + push[1] * nrm[1],
            ];
            let advance = pair[1] - pair[0];
            glyphs.push(lumit_core::fx::points::schedule::TextGlyph {
                origin,
                end: [origin[0] + advance * tan[0], origin[1] + advance * tan[1]],
                up: [-nrm[0] * half, -nrm[1] * half],
                word: words.get(ch).copied().unwrap_or(0) as u32,
                line: line_no as u32,
            });
        }
        along += row.carets.last().copied().unwrap_or(first) - first;
    }
    (glyphs, None)
}
