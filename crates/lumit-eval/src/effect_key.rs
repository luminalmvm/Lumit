use super::*;
use lumit_core::expression::OnLayer;
use lumit_core::group::retime::{GroupClocks, Moment};

/// Fold an effect stack into the frame key (docs/08): each live effect's
/// identity, version and evaluated parameters, plus the local time for seeded
/// and marker-driven effects (their pixels depend on time even when parameters
/// hold). Shared by a layer's own stack and — for an effects-and-masks matte or
/// depth input — a referenced layer's stack, so editing that layer's
/// effects invalidates the consumer's cached frames. `lt` is the local time the
/// effects evaluate at (the referenced layer's own local time when hashing a
/// referenced layer); `t` is comp time, threaded through only for nested
/// layer-reference sources. `marker_layer` supplies the §1.4 marker context.
/// When `allow_after_effects_refs` is true, a Layer parameter whose source mode
/// (`EffectInstance::layer_source`) is `EffectsAndMasks` also folds the
/// referenced layer's own stack; the nested fold passes false, so a
/// referenced layer's own layer-refs stay source-only — bounding recursion to
/// one level and matching the v1 render, where a referenced layer's own
/// layer-inputs render as passthrough. Emits nothing when the fx switch is off
/// or no effect is enabled, so every pre-effects key stays valid.
#[allow(clippy::too_many_arguments)]
pub(super) fn feed_effect_stack(
    h: &mut blake3::Hasher,
    fx_on: bool,
    effects: &[lumit_core::model::EffectInstance],
    // `None` for a stack with no layer at all — a group header's
    // (docs/impl/group-effects.md §4): no driver graph to fold, and the marker
    // context is the comp's own, unshifted.
    marker: Option<(&lumit_core::model::Layer, f64)>,
    comp: &Composition,
    doc: &Arc<Document>,
    t: f64,
    lt: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
    allow_after_effects_refs: bool,
) -> Option<()> {
    let shaped = marker.is_some_and(|(l, _)| lumit_core::reactions::shapes::drives(l));
    if !(fx_on && (shaped || effects.iter().any(|e| e.enabled))) {
        return Some(());
    }
    h.update(b"effects/");
    let marker_layer = marker.map(|(layer, _)| layer);
    let context = Arc::new(ExpressionContext {
        document: marker_layer.map_or_else(
            || doc.clone(),
            |l| lumit_core::grade::groups::with_layer(doc, comp.id, l),
        ),
        comp: Some(comp.id),
        layer: marker_layer.map(|l| l.id),
        comp_time: marker.map_or(t, |(_, time)| time),
        current_depth: 0,
        inputs: None,
    });

    // **The driver graph.** A wire substitutes a value where a keyframe would
    // have been read, so the pixels depend on it and the key must too. The
    // drivers are hashed as the effects are — identity, version and evaluated
    // parameters, through the very same arms below — which is what folds Audio
    // level's referenced layer, and with it its audio fingerprint, into the key
    // for free.
    //
    // Three things a driver needs that an effect does not:
    //
    // - **The layer time**, because a driver's output moves with it even when
    //   every stored number holds still. Wiggle wobbles and Colour cycle turns
    //   on a stack whose parameters are all static, and without this two frames
    //   of such a layer would share a name.
    // - **The declared temporal window** (§2.3), so the *range* Smooth averages
    //   over and Audio level measures across is in the key, not merely the
    //   number that sets it.
    // - **The wires themselves**, since moving one changes which parameter
    //   follows what while changing no stored value anywhere.
    //
    // What this does NOT do is substitute: the *stored* value of a driven
    // parameter is still hashed by the loop below, though the picture no longer
    // uses it. That costs a needless miss when somebody edits a keyframe under
    // a live wire, and it can never cause a stale hit — the safe direction, and
    // far cheaper than running the whole graph inside the key walk.
    let driven_layer = marker_layer.filter(|l| !l.graph.edges.is_empty());
    let drivers: &[lumit_core::model::EffectInstance] = match driven_layer {
        Some(l) => &l.graph.nodes,
        None => &[],
    };
    if let Some(l) = driven_layer {
        h.update(b"graph/");
        feed_f64(h, lt);
        feed_f64(
            h,
            lumit_core::fx::drivers::temporal_window(&l.graph, lt, context.clone()),
        );
        for edge in &l.graph.edges {
            edge_key::feed_edge(h, edge);
        }
    }

    // The §1.4 marker context, built lazily (only marker-driven effects read
    // it) by the same shared constructor resolution uses, so the key
    // hashes exactly the beat times resolution sees.
    let mut mctx: Option<lumit_core::fx::markers::MarkerContext> = None;
    // **A Posterize time on this layer holds the graph it applies**
    // (docs/impl/node-graph-comp.md §5.2): the builder and the planner both
    // lower a Node graph effect at the time this stack's own ops resolve at,
    // so the name has to be read there too. Equal to `lt` for every stack that
    // carries no Posterize, which is every key ever made.
    let graph_lt = {
        let _on = OnLayer::at(context.clone(), lt);
        lumit_core::fx::temporal::this_layer_effect_time(
            effects,
            fx_on,
            lt,
            marker_layer.map_or(lumit_core::time::Rational::ZERO, |l| l.start_offset.0),
        )
    };
    for e in effects.iter().chain(drivers).filter(|e| e.enabled) {
        effect_key::header(h, e);
        // **An LFX effect's own files**: its shader, passes and version live
        // in the extension, so editing the plugin must rename its frames.
        // The instance supplies the shader's seed; its clock only matters
        // when the shader reads it, or a static Precomp is named anew every frame.
        if e.effect.namespace == lumit_core::model::EffectNamespace::Lfx {
            h.update(b"lfx/");
            let (shader, reads_time) = lumit_core::fx::lfx::render_state(&e.effect.match_name);
            h.update(&shader.to_le_bytes());
            h.update(e.id.as_bytes());
            if reads_time {
                feed_f64(h, lt);
            }
        }
        if e.effect.namespace == lumit_core::model::EffectNamespace::Ofx
            && lumit_core::fx::builtins::def(&e.effect.match_name).is_none()
        {
            h.update(b"not-here/");
        }
        // **The Custom shader's own text** (custom-shader.md §2.4). The
        // loop below hashes every stored parameter, which covers a shader's
        // derived controls for free; what it does not cover is the shader
        // itself, which lives in `extra` and which this walk has never looked
        // at. Without this line, editing a shader would change the picture and
        // not its name, and the Viewer would show a cached frame of the previous
        // source with no indication anything was wrong — the single most
        // dangerous sentence in that note.
        //
        // The whole block is fed rather than a parse of it. The derived *shape*
        // the note asks for is a pure function of the source, so the source
        // covers it; and the block additionally carries the inner graph, which
        // is master when it is there and which the cached source can drift
        // from. `origin` is left out for the reason a node's canvas position is:
        // where a file came from moves no pixel. The map is a `BTreeMap`, so
        // the walk is in key order on every machine.
        if let Some(serde_json::Value::Object(shader)) = e.extra.get("shader") {
            h.update(b"shader/");
            for (name, value) in shader {
                if name == "origin" {
                    continue;
                }
                // The inner graph's `layout` and `ties` (CS4, §4.2) are
                // presentation state, absent from the key for the reason
                // `LayerGraph::layout` is — moving a box changes no pixel.
                let text = if name == "graph" {
                    match value {
                        serde_json::Value::Object(graph) => serde_json::Value::Object(
                            graph
                                .iter()
                                .filter(|(k, _)| !matches!(k.as_str(), "layout" | "ties"))
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect(),
                        )
                        .to_string(),
                        _ => value.to_string(),
                    }
                } else {
                    value.to_string()
                };
                h.update(&(name.len() as u64).to_le_bytes());
                h.update(name.as_bytes());
                h.update(&(text.len() as u64).to_le_bytes());
                h.update(text.as_bytes());
            }
        }
        // A lens kept in the effect lives in `extra` too, and changes the
        // picture as much as a different Lens row does. Its name moves no
        // pixel.
        if let Some((_, text)) = lumit_core::fx::lens::embedded(e) {
            h.update(b"lens/");
            h.update(&(text.len() as u64).to_le_bytes());
            h.update(text.as_bytes());
        }
        // A Sprite flare's design lives there as well.
        if let Some(text) = lumit_core::fx::flare::design::embedded_text(e) {
            h.update(b"flare/");
            h.update(&(text.len() as u64).to_le_bytes());
            h.update(text.as_bytes());
        }
        // Across a blurred shutter it draws the light where it is either
        // side of the frame, which this frame's rows alone don't say.
        let shutter =
            comp.motion_blur.enabled && marker_layer.is_some_and(|l| l.switches.motion_blur);
        let moves = || {
            lumit_core::fx::builtins::def(e.effect.match_name.as_str())
                .is_some_and(|def| def.moves_with_time(e))
        };
        if e.effect.match_name == "sprite_flare" && (shutter || moves()) {
            h.update(b"flare-time");
            feed_f64(h, lt);
        } else if moves() {
            h.update(b"fx-time");
            feed_f64(h, lt);
        }
        // Track points draws nothing until its analysis lands, and a landing
        // changes no row. Whether one is in hand for these rows joins the key,
        // so frames cached before it are not served after.
        if e.effect.match_name == lumit_core::fx::effects::track_points::MATCH_NAME
            && marker_layer
                .is_some_and(|l| lumit_core::fx::effects::track_points::fresh(e, l).is_some())
        {
            h.update(b"tracked/");
        }
        // Stabilise draws from an analysis kept outside the document and the
        // points dropped from it, neither of which is a row, and from the warp
        // resolved from them, which reads its rows at other moments and, for
        // Reverse, another layer's rows and where both layers sit.
        if e.effect.match_name == lumit_core::fx::effects::stabilise::MATCH_NAME {
            let stamp = marker_layer
                .and_then(|l| lumit_core::fx::effects::stabilise::stamp(doc, comp, l, e, lt));
            if let Some(stamp) = stamp {
                h.update(b"stabilised/");
                h.update(&stamp);
            }
        }
        // Bake points draws from a bake kept outside the document, and one
        // landing changes no row. Which bake a frame reads, and which frame
        // of it, joins the key, so a frame drawn before it is not served.
        if e.effect.match_name == lumit_core::fx::effects::bake_points::MATCH_NAME {
            use lumit_core::fx::effects::bake_points::{reading, Reading};
            match marker_layer.map(|l| reading(doc, comp, l, e, lt)) {
                Some(Reading::Baked(baked, frame, next, between)) => {
                    h.update(b"baked/");
                    h.update(&baked.content);
                    h.update(&frame.to_le_bytes());
                    h.update(&next.to_le_bytes());
                    h.update(&between.to_le_bytes());
                }
                Some(Reading::Nothing) => {
                    h.update(b"unbaked/");
                }
                _ => {}
            }
        }
        // **The Node graph effect's own graph** (docs/impl/node-graph-comp.md
        // §2.5), for the Custom shader's reason above: the loop below hashes
        // every stored parameter, which covers the graph's Inputs for free,
        // and what it does not cover is the graph itself. Without this line an
        // edit inside the graph would change the picture and not its name.
        //
        // The named comp's own key at this layer time, under the guard a
        // Precomp layer takes - so the graph is named once, the same whichever
        // stack applies it.
        if e.effect.match_name == lumit_core::comp_graph::NODE_GRAPH {
            h.update(b"node-graph/");
            match lumit_core::fx::effects::node_graph::comp_of(e) {
                Some(id) if crate::key_memo::seen(visited, &id) => {
                    h.update(b"cycle"); // renders as a passthrough, as the walk does
                }
                Some(id) => match doc.comp(id) {
                    Some(named) => {
                        // The values this host hands the graph's Inputs, and
                        // the fact that its pictures arrive on sockets so no
                        // preview item stands in (§5.3, §5.11). The driver
                        // wires are left out of `overrides_of` here: a
                        // substituted number never reaches this key, but the
                        // wire, the driver and the layer's clock are folded by
                        // the graph block above, which is what gives each
                        // frame of a driven stack its own name.
                        let values = named.graph.as_ref().map_or_else(Vec::new, |g| {
                            lumit_core::fx::effects::node_graph::overrides_of(e, g, None)
                        });
                        visited.push(id);
                        let quiet = named
                            .graph
                            .as_ref()
                            .filter(|g| lumit_core::comp_graph::time::reads_other_times(doc, g))
                            .map_or_else(Vec::new, |g| {
                                let host = (comp, marker_layer);
                                let times = (t, graph_lt);
                                let docs = doc.into();
                                lumit_core::comp_graph::demands::host_values(
                                    docs, host, e, g, times,
                                )
                            });
                        let view = lumit_core::comp_graph::GraphView {
                            values: &values,
                            quiet: &quiet,
                            pictures_fed: true,
                        };
                        let r = crate::graph_time_key::applied((comp, marker_layer), || {
                            comp_key_viewed(doc, named, graph_lt, view, quality, stamper, visited)
                        });
                        visited.pop();
                        h.update(&r?.0.to_le_bytes());
                        if let Some(graph) = &named.graph {
                            crate::graph_host_key::feed(
                                h,
                                doc,
                                comp,
                                marker_layer,
                                graph,
                                t,
                                stamper,
                            );
                        }
                    }
                    None => {
                        h.update(b"nocomp");
                    }
                },
                None => {
                    h.update(b"nocomp");
                }
            }
        }
        // **A birth schedule.** An effect with an Emit rate row is born from
        // the whole of that track: every frame's rate up to this one decides
        // how many particles there are and which is which, and the loop below
        // feeds the rate at this frame only. So a keyed or expression-driven
        // track is fed whole, as a keyed mask is. That renames a frame for an
        // edit after it, which costs a render and can never serve a stale one.
        // A still rate is named by its one value already. Found by the row and
        // not by Particulate, as the builder finds it. A layer read through a
        // Layer points tap has its stack folded by the Layer arm below, so its
        // track comes through here too.
        // The burst rows are read over the frames a particle can still be
        // seen from, so they are fed whole beside it.
        if e.param("emit_rate").is_some() {
            for (id, tag) in [
                ("emit_rate", &b"emit-track/"[..]),
                ("burst_count", b"burst-count-track/"),
                ("burst_interval", b"burst-interval-track/"),
                ("trigger", b"trigger-track/"),
            ] {
                if let Some(lumit_core::model::EffectValue::Float(track)) = e.param(id) {
                    if !matches!(track.animation, lumit_core::anim::Animation::Static(_)) {
                        h.update(tag);
                        lumit_core::feed_json::feed_json(h, track);
                    }
                }
            }
        }
        // **A Particulate walk** reads every row, every wire and the collider
        // at every frame from the in point, so all of what it reads is fed,
        // under the name its kept walks go by. Trails draw every frame from
        // the in point too.
        if let Some(layer) =
            marker_layer.filter(|_| lumit_core::fx::points::stepped::carried(comp, e))
        {
            use lumit_core::fx::points::stepped::{definition, target};
            h.update(b"stepped/");
            h.update(&definition(doc, comp, layer, e, target(comp, e)));
            // A 3D layer's trail is seen through the camera at every frame
            // before this one.
            if layer.switches.three_d && lumit_core::fx::points::stepped::trails(comp, e) {
                for cam in comp
                    .layers
                    .iter()
                    .filter(|l| matches!(l.kind, lumit_core::model::LayerKind::Camera { .. }))
                {
                    lumit_core::feed_json::feed_json(h, cam);
                    for id in lumit_core::model::layer_parent_chain(comp, cam.id) {
                        if let Some(parent) = comp.layers.iter().find(|l| l.id == id) {
                            lumit_core::feed_json::feed_json(h, parent);
                        }
                    }
                }
            }
        }
        // **Beat trigger counts from the start.** Its events up to this frame
        // come from every moment before it: the keys of its rows there, and
        // every beat marker passed. So both are fed whole, as an Emit rate
        // track is. A marker or a key after this frame renames it too, which
        // costs a render and never serves a stale one.
        if [
            lumit_core::fx::drivers::beat_trigger::MATCH_NAME,
            lumit_core::fx::drivers::frequency_band::MATCH_NAME,
        ]
        .contains(&e.effect.match_name.as_str())
        {
            h.update(b"beat-trigger/");
            lumit_core::feed_json::feed_json(h, &e.params);
            let markers = match marker_layer {
                Some(l) => lumit_core::fx::markers::MarkerContext::for_layer(comp, l),
                None => lumit_core::fx::markers::MarkerContext::for_comp(comp),
            };
            for beat in &markers.beats {
                feed_f64(h, *beat);
            }
            let clocks = lumit_core::group::retime::GroupClocks::new(comp);
            for group in marker_layer.map_or(&[][..], |l| clocks.groups(l.id)) {
                let _ = serde_json::to_writer(&mut *h, &group.retime);
            }
        }
        // **A points history.** An effect that declares Trail's two rows reads
        // the stream wired into it again at earlier times, one for each
        // sample, and every row above is fed at this frame's time only. A
        // keyframe that moves a producer at one of those times and not at this
        // one would change the tail and not the name. So what a stream is made
        // from is fed again at each: the points effects of this stack, its
        // drivers, its animated masks, and the same of any layer a Layer
        // points tap names. Named by the two rows and not by Trail, as the
        // builder finds them.
        {
            use lumit_core::fx::effects::trail::Trail;
            let declares = |id: &str| {
                lumit_core::fx::builtins::schema(&e.effect.match_name)
                    .is_some_and(|s| s.params.iter().any(|p| p.id == id))
            };
            if declares(Trail::SAMPLES_PARAM) && declares(Trail::STEP_PARAM) {
                // Read as the builder reads them, with the same clamps.
                let row = |id: &str| e.float_at_with_context(id, lt, context.clone());
                let samples = row(Trail::SAMPLES_PARAM).unwrap_or(1.0).clamp(1.0, 256.0) as usize;
                let step = row(Trail::STEP_PARAM).unwrap_or(0.0).max(0.0);
                h.update(b"points-history/");
                let clocks = GroupClocks::new(comp);
                let starts = marker_layer.map_or(0.0, |l| l.start_offset.0.to_f64());
                let _on = OnLayer::at(context.clone(), lt);
                for k in 1..samples {
                    let when = lt - k as f64 * step;
                    if when < 0.0 {
                        break;
                    }
                    feed_f64(h, when);
                    let masks = marker_layer.map_or(&[][..], |l| &l.masks[..]);
                    feed_points_rows_at(h, effects, drivers, masks, when);
                    for tap in drivers.iter().filter(|d| {
                        d.enabled
                            && d.effect.match_name
                                == lumit_core::fx::drivers::layer_points::MATCH_NAME
                    }) {
                        let named = tap
                            .layer_ref(lumit_core::fx::drivers::layer_points::SOURCE_PARAM)
                            .and_then(|id| comp.layers.iter().find(|l| l.id == id));
                        if let Some(far) = named {
                            let reader = marker_layer.map(|l| l.id);
                            let shown = clocks.comp_time_from(reader, far.id, when + starts);
                            let when = lumit_core::time::layer_time(shown, far.start_offset.0);
                            let _on = OnLayer::of(far, when);
                            feed_points_rows_at(
                                h,
                                &far.effects,
                                &far.graph.nodes,
                                &far.masks,
                                when,
                            );
                        }
                    }
                }
            }
        }
        // **Clone to points' other moments.** A time offset stamps a clone
        // layer as it was at other times, and the Layer arm below feeds each
        // layer at this frame's time only. So every other picture the builder
        // renders joins the key: the layer, the time, its source there and
        // its stack there. The list is the builder's own, from the same code.
        //
        // Whether the copies are rendered one per clone joins too. A Clone
        // index nobody has wired changes which render a stamp takes, and
        // changes no stored value this walk reads. The clone numbers
        // themselves need nothing: they follow from this flag, this effect's
        // own rows and the wired stream, which are all in the key already.
        //
        // Not for a referenced layer's own stack, whose layer rows render as
        // a passthrough.
        if allow_after_effects_refs && e.effect.match_name == "clone_to_points" {
            use lumit_core::fx::effects::clone_to_points::CloneToPoints;
            h.update(b"clone-moments/");
            let clocks = GroupClocks::new(comp);
            let planned = {
                let _on = OnLayer::at(context.clone(), lt);
                h.update(&[u8::from(
                    CloneToPoints::stored(e, lt).per_clone_in(e, doc, comp),
                )]);
                CloneToPoints::planned(e, doc, comp, &clocks, (t, t), lt, None)
            };
            let mut fed: Vec<(Uuid, u64)> = Vec::new();
            for m in planned.into_iter().flatten() {
                let at = (m.layer, m.at.time.to_bits());
                // This layer is the effect's own input, which has no other
                // moment, and a moment fed once is fed.
                if m.at == Moment::plain(t)
                    || marker_layer.is_some_and(|l| l.id == m.layer)
                    || fed.contains(&at)
                {
                    continue;
                }
                fed.push(at);
                let Some(src) = comp.layers.iter().find(|l| l.id == m.layer) else {
                    continue;
                };
                h.update(src.id.as_bytes());
                let (at, comp) = (m.at.time, &*clocks.on_clock(comp, m.at.on));
                let clocks = GroupClocks::new(comp);
                feed_f64(h, at);
                if !clocks.in_span(src, at) {
                    h.update(&[0]);
                    continue;
                }
                h.update(&[1]);
                let slt = clocks.local_time(src, at);
                let src = &*lumit_core::grade::groups::seen_at(doc, src, slt);
                feed_source(h, doc, comp, src, slt, at, quality, stamper, visited)?;
                if e.layer_source(m.row).folds_effects() {
                    effect_key::input(
                        h,
                        src,
                        comp,
                        doc,
                        (at, clocks.comp_time(src.id, at), slt),
                        quality,
                        stamper,
                        visited,
                    )?;
                }
            }
        }
        // Time loop shows its Source layer at the loop's moments, which the
        // row values alone do not name: the source at those moments joins.
        if allow_after_effects_refs && e.effect.match_name == "time_loop" {
            h.update(b"time-loop/");
            let clocks = GroupClocks::new(comp);
            use lumit_core::fx::effects::time_loop::TimeLoop;
            let planned = {
                let _on = OnLayer::at(context.clone(), lt);
                TimeLoop::planned(e, comp, &clocks, (t, t), lt)
            };
            for (layer, m) in planned {
                let (at, comp) = (m.time, &*clocks.on_clock(comp, m.on));
                let clocks = GroupClocks::new(comp);
                feed_f64(h, at);
                let Some(src) = comp.layers.iter().find(|l| l.id == layer) else {
                    continue;
                };
                if !clocks.in_span(src, at) {
                    h.update(&[0]);
                    continue;
                }
                h.update(&[1]);
                let slt = clocks.local_time(src, at);
                let src = &*lumit_core::grade::groups::seen_at(doc, src, slt);
                feed_source(h, doc, comp, src, slt, at, quality, stamper, visited)?;
                effect_key::input(
                    h,
                    src,
                    comp,
                    doc,
                    (at, clocks.comp_time(src.id, at), slt),
                    quality,
                    stamper,
                    visited,
                )?;
                let tr = &src.transform;
                let context = Arc::new(ExpressionContext {
                    layer: Some(src.id),
                    ..(*lumit_core::model::comp_context(doc, comp, at)).clone()
                });
                let read =
                    |p: &lumit_core::anim::Property| p.value_at_with_context(slt, context.clone());
                for v in [
                    read(&tr.position_x),
                    read(&tr.position_y),
                    read(&tr.position_z),
                    read(&tr.anchor_x),
                    read(&tr.anchor_y),
                    read(&tr.scale_x),
                    read(&tr.scale_y),
                    read(&tr.rotation),
                    read(&tr.rotation_x),
                    read(&tr.rotation_y),
                    read(&tr.opacity),
                ] {
                    feed_f64(h, v);
                }
                feed_depth(h, tr, slt, &read);
                if src.parent.is_some() {
                    feed_parents(h, doc, comp, src, at, stamper);
                }
            }
        }
        if allow_after_effects_refs && e.effect.match_name == "particulate" {
            use lumit_core::fx::effects::particulate::sprite_time;
            let clocks = GroupClocks::new(comp);
            let plan = {
                let _on = OnLayer::at(context.clone(), lt);
                sprite_time::planned(e, comp, &clocks, (t, t), lt)
            };
            let src = plan
                .as_ref()
                .and_then(|p| comp.layers.iter().find(|l| l.id == p.layer));
            let others: Vec<Moment> = plan.iter().flat_map(|p| p.others()).collect();
            if let (Some(src), Some(first)) = (src, others.first()) {
                h.update(b"sprite-time/");
                let comp = &*clocks.on_clock(comp, first.on);
                let clocks = GroupClocks::new(comp);
                for at in others.iter().map(|m| m.time) {
                    feed_f64(h, at);
                    let slt = clocks.local_time(src, at);
                    let src = &*lumit_core::grade::groups::seen_at(doc, src, slt);
                    feed_source(h, doc, comp, src, slt, at, quality, stamper, visited)?;
                    if e.layer_source("sprite_layer").folds_effects() {
                        effect_key::input(
                            h,
                            src,
                            comp,
                            doc,
                            (at, clocks.comp_time(src.id, at), slt),
                            quality,
                            stamper,
                            visited,
                        )?;
                    }
                }
            }
        }
        // An expression is read about its layer at this moment, as the builder
        // reads it. Without that it ran detached, so `time` and anything naming
        // a layer gave the same number on every frame, and the stale frame was
        // served until some other row moved.
        let at = |v: &lumit_core::anim::Property| v.value_at_with_context(lt, context.clone());
        for p in &e.params {
            h.update(p.id.as_bytes());
            use lumit_core::model::EffectValue;
            match &p.value {
                EffectValue::Float(v) => {
                    feed_f64(h, at(v));
                    for travelled in lumit_core::anim::travelled(e, p, lt, &context) {
                        h.update(b"travelled/");
                        feed_f64(h, travelled);
                    }
                }
                EffectValue::Point(x, y) => {
                    feed_f64(h, at(x));
                    feed_f64(h, at(y));
                }
                EffectValue::Colour(c) => {
                    let mut v = c.each_ref().map(at);
                    lumit_core::oklab::mix_keys(c, &mut v, lt, context.document.colour_mixing, &at);
                    for ch in v {
                        feed_f64(h, ch);
                    }
                }
                EffectValue::Bool(b) => {
                    h.update(&[u8::from(*b)]);
                }
                EffectValue::Choice(v) => {
                    h.update(&v.to_le_bytes());
                }
                EffectValue::Seed(v) => {
                    h.update(&p.seed_at(lt).unwrap_or(*v).to_le_bytes());
                }
                EffectValue::File(f) => {
                    // Which file is live at this time (the hold-keyed index
                    // selects it); an unset param feeds a distinct 0 marker.
                    // The path string is hashed length-prefixed, and with it
                    // the file's **size and last-modified time** — so
                    // editing a .lens or a .cube on disk renames every frame
                    // that reads it.
                    //
                    // Path alone was a real hole rather than a theoretical
                    // one: the Lens flare's bake keys on the file's CONTENT
                    // (`lens_text_hash`), so an edited prescription rebaked
                    // and drew different optics under the name the old file
                    // had — a cached frame that could never be cleared. Not
                    // the content itself, because a LUT is megabytes and this
                    // runs for every frame key; a stat is microseconds, and a
                    // file rewritten inside one filesystem tick at exactly
                    // the same length is the recorded limit.
                    match f.path_at(lt) {
                        Some(p) => {
                            h.update(&[1]);
                            h.update(&(p.len() as u64).to_le_bytes());
                            h.update(p.as_bytes());
                            file_stamp::feed_row_file(h, stamper, p);
                        }
                        None => {
                            h.update(&[0]);
                        }
                    }
                }
                EffectValue::Text(name) => {
                    // The config's name, length-prefixed. The config itself is
                    // already in the key (`frame_identity`), so a name and the
                    // file it is looked up in both rename the frame.
                    h.update(&(name.len() as u64).to_le_bytes());
                    h.update(name.as_bytes());
                }
                EffectValue::MaskPath(named) => {
                    // **Which** mask, by its position on the layer — never its
                    // id, because identity never feeds a key (a duplicated comp
                    // shares its original's cache). The mask's own vertices are
                    // already here: `feed_layer` hashes every mask, so editing
                    // the shape renames the frame whether or not an effect
                    // walks it. And the flattening tolerance is a constant, so
                    // the polyline cannot vary a frame's identity on its own —
                    // which is the whole of "the frame key covers it for free".
                    // What is left is the choice, and a choice that changed the
                    // picture without changing the key would be a stale frame
                    // nobody could explain.
                    //
                    // Asked of **this row**, not of the effect's first one: the
                    // Matte key declares two path rows, and its garbage mattes
                    // are `self_default = false` where the line-drawing
                    // effects' single row is true — reading the first row's
                    // answer for the second would key an unset hold-out as
                    // though it named the layer's first mask.
                    let self_default = lumit_core::fx::catalogue::BUILTINS
                        .iter()
                        .find(|s| s.match_name == e.effect.match_name)
                        .and_then(|s| s.mask_paths().find(|(id, _)| *id == p.id))
                        .is_some_and(|(_, sd)| sd);
                    match lumit_core::mask::mask_index_for_path_param(
                        // A group header owns no masks, so a path row on one
                        // reads as unset — the documented no-op.
                        marker_layer.map_or(&[][..], |l| &l.masks[..]),
                        *named,
                        self_default,
                    ) {
                        Some(i) => {
                            h.update(&[1]);
                            h.update(&(i as u32).to_le_bytes());
                        }
                        None => {
                            h.update(&[0]);
                        }
                    }
                }
                EffectValue::Layer(lref) => {
                    // The referenced layer is rendered alone at comp size as
                    // this effect's auxiliary input (docs/impl/layer-input.md
                    // §4), content the parameter hash cannot otherwise see.
                    // Rendered source-only, the key is its source, its paint
                    // and its evaluated transform, and a layer reference
                    // cannot recurse; `visited` still guards any precomp cycle
                    // inside that source. An unset or dangling reference
                    // feeds a distinct 0 marker (the effect is a no-op).
                    //
                    // **This layer** feeds its own marker and stops.
                    // The reference names the effect's own input, not a
                    // second render, and that input is already in the key:
                    // this layer's source and the stack above this effect
                    // are hashed by the walk we are inside, and on an
                    // adjustment layer the composite below is hashed by the
                    // other layers' own `feed_layer` calls (draw order is
                    // content). Recursing here would re-hash the same
                    // source for no gain.
                    //
                    // **Audio level's Audio row is a reading, not a picture**
                    // (docs/impl/audio-nodes.md §3). Every source the node offers
                    // is the comp's mix under a filter, so a fader anywhere can
                    // move the number the picture follows and the named layer's
                    // file says nothing about it. The mix's fingerprint does. Asked
                    // for this row alone, and Beat trigger's. Depth points' Camera
                    // row owes the name where its camera is.
                    if p.id == "audio" && crate::graph_host_key::is_spectrum(e) {
                        crate::graph_host_key::feed_clock(h, comp, t);
                    }
                    let mix = (e.effect.namespace == lumit_core::model::EffectNamespace::Builtin
                        && (crate::graph_host_key::is_spectrum(e)
                            || lumit_core::fx::drivers::audio_level::LISTENERS
                                .contains(&e.effect.match_name.as_str()))
                        && p.id == "audio")
                        .then(|| stamper.mix_fingerprint(doc, comp))
                        .flatten()
                        .or_else(|| points_stamp(doc, comp, marker_layer, e, &p.id, t));
                    if let Some(sig) = mix {
                        h.update(&sig.to_le_bytes());
                    }
                    if marker_layer.is_some_and(|l| *lref == Some(l.id)) {
                        h.update(&[2]);
                        continue;
                    }
                    match lref.as_ref().and_then(|id| {
                        comp.layers.iter().find(|l| {
                            l.id == *id
                                || lumit_core::sequence::list::picture_clip(l, *id, t).is_some()
                        })
                    }) {
                        Some(src) => {
                            h.update(&[1]);
                            h.update(src.id.as_bytes());
                            let clocks = GroupClocks::new(comp);
                            let on = marker_layer.and_then(|l| clocks.on(l.id, t));
                            let own = on.map(|on| (on.frame, clocks.on_clock(comp, Some(on))));
                            let plain = (t, std::borrow::Cow::Borrowed(comp));
                            for (t, comp) in std::iter::once(plain).chain(own) {
                                let comp = &*comp;
                                let clocks = GroupClocks::new(comp);
                                h.update(&[u8::from(clocks.in_span(src, t))]);
                                let slt = clocks.local_time(src, t);
                                let src = &*lumit_core::grade::groups::seen_at(doc, src, slt);
                                feed_source(h, doc, comp, src, slt, t, quality, stamper, visited)?;
                                if !src.paint.is_empty() {
                                    crate::paint_key::feed(h, doc, comp, src, slt);
                                }
                                let comp_time = clocks.comp_time(src.id, t);
                                feed_placement(h, doc, comp, src, slt, comp_time);
                                if src.parent.is_some() {
                                    feed_parents(h, doc, comp, src, t, stamper);
                                }
                                h.update(&[u8::from(src.switches.three_d)]);
                                // Layer-input source mode: None / Masks /
                                // Effects and masks. The discriminant is content
                                // (switching modes changes the sampled input), so it
                                // joins the key.
                                let mode = e.layer_source(&p.id);
                                h.update(&[mode.key_byte()]);
                                if mode.applies_masks() && !src.masks.is_empty() {
                                    matte::feed_masks(h, doc, comp, src, slt);
                                }
                                puppet_key::feed_puppet(h, src, slt);
                                // Effects-and-masks input: the referenced layer is
                                // consumed *after* its own stack, so that stack is
                                // content. Fold it once — the nested call disables
                                // further effect-refs, so the source's own
                                // layer-inputs stay source-only, matching the render
                                // (they resolve to passthrough) and bounding recursion.
                                if allow_after_effects_refs && mode.folds_effects() {
                                    h.update(b"ref-fx/");
                                    effect_key::input(
                                        h,
                                        src,
                                        comp,
                                        doc,
                                        (t, comp_time, slt),
                                        quality,
                                        stamper,
                                        visited,
                                    )?;
                                }
                            }
                        }
                        None => {
                            h.update(&[if lref.is_some() { 3 } else { 0 }]);
                        }
                    }
                }
                EffectValue::Clip(named) => {
                    // Which clip a node listens to
                    // (docs/impl/audio-nodes.md §3). The id itself, as the
                    // layer reference above feeds its own: two clips of one
                    // layer share every other fact in this key, so nothing
                    // else here tells them apart. Unset feeds the same
                    // distinct 0 marker every reference does.
                    match named {
                        Some(id) => {
                            h.update(&[1]);
                            h.update(id.as_bytes());
                        }
                        None => {
                            h.update(&[0]);
                        }
                    }
                }
                EffectValue::Curve(points) => {
                    // The shape itself, straightened exactly as the render
                    // straightens it — so two point lists that draw
                    // the same curve key the same frame, and a list a hand
                    // wrote out of order does not key a second one.
                    let curve = lumit_core::fx::params::CurvePoints::sanitised(points);
                    h.update(&(curve.points().len() as u32).to_le_bytes());
                    for xy in curve.points() {
                        feed_f64(h, f64::from(xy[0]));
                        feed_f64(h, f64::from(xy[1]));
                    }
                }
                EffectValue::Shape(points) => {
                    // The outline as the render reads it, so a point the
                    // read drops keys nothing.
                    let shape = lumit_core::fx::shape_points::ShapePoints::sanitised(points);
                    h.update(&(shape.len() as u32).to_le_bytes());
                    for xy in shape.points() {
                        feed_f64(h, f64::from(xy[0]));
                        feed_f64(h, f64::from(xy[1]));
                    }
                }
                // The stops as the render reads them at this time.
                EffectValue::Gradient(ramp) => {
                    lumit_core::fx::colour_stops::ColourStops::of(
                        ramp,
                        lt,
                        context.document.colour_mixing,
                    )
                    .feed_hash(&mut |b| {
                        h.update(b);
                    });
                }
            }
        }
        // A seeded effect (docs/08 §1.3 Randomness) draws from
        // hash(seed, time, …) generators (§2.4): its pixels are a
        // function of the layer's local time even while every
        // parameter holds constant — a Shake wobbles a static solid
        // differently every frame. The local time therefore joins the
        // key for exactly these effects; everything else keeps its
        // time-free keys (a blurred solid still shares one cached
        // frame across its whole span).
        // An OFX plug-in can't say whether it moves with time, and Sapphire's
        // Shake does on a still frame, so its key always takes the time. So
        // does whether it is registered yet: a frame drawn before the plug-in
        // scan reached it went through untouched.
        if e.effect.namespace == lumit_core::model::EffectNamespace::Ofx {
            h.update(b"ofx-time");
            feed_f64(h, lt);
            let plugin = lumit_core::fx::catalogue::BUILTIN_DEFS.get(&e.effect.match_name);
            h.update(&[plugin.map_or(0, |def| 1 + u8::from(def.switched_off()))]);
            h.update(&plugin.map_or(0, |def| def.build()).to_le_bytes());
        }
        if e.effect.namespace == lumit_core::model::EffectNamespace::Builtin {
            if let Some(s) = lumit_core::fx::builtins::schema(&e.effect.match_name) {
                if s.traits.seeded {
                    h.update(b"fx-time");
                    feed_f64(h, lt);
                }
                // A marker-driven effect (docs/08 §1.3 Marker input,
                // §1.4) reads beat markers the parameter hash cannot
                // see, so its key gains the layer's local time plus
                // the §1.4 window it consumes — the same trigger
                // times, through the same shared context constructor,
                // that resolution reads. The window, not the
                // whole marker list: a marker edit that cannot change
                // this frame's envelope leaves its key alone. A
                // Manual-mode Flash is named by how much of its hits is left.
                if s.traits.beat_input {
                    let ctx = mctx.get_or_insert_with(|| match marker_layer {
                        Some(l) => lumit_core::fx::markers::MarkerContext::for_layer(comp, l),
                        None => lumit_core::fx::markers::MarkerContext::for_comp(comp),
                    });
                    let _on = OnLayer::at(context.clone(), lt);
                    if let Some(w) = lumit_core::fx::markers::marker_window(e, lt, ctx) {
                        h.update(b"fx-markers");
                        feed_f64(h, lt);
                        feed_f64(h, w.fps);
                        for side in [w.before, w.after] {
                            match side {
                                Some(t) => {
                                    h.update(&[1]);
                                    feed_f64(h, t);
                                }
                                None => {
                                    h.update(&[0]);
                                }
                            }
                        }
                    } else if e.effect.match_name == "flash" {
                        let read = |id: &str| e.float_at_with_context(id, lt, context.clone());
                        let left = lumit_core::fx::markers::manual_flash(e, lt, &read) as f32;
                        h.update(b"fx-hit");
                        h.update(&left.to_le_bytes());
                    }
                }
            }
        }
    }
    Some(())
}

pub(super) fn header(h: &mut blake3::Hasher, e: &lumit_core::model::EffectInstance) {
    h.update(&[match e.effect.namespace {
        lumit_core::model::EffectNamespace::Builtin => 0,
        lumit_core::model::EffectNamespace::Ofx => 1,
        lumit_core::model::EffectNamespace::Lfx => 2,
        lumit_core::model::EffectNamespace::Placeholder => 3,

        lumit_core::model::EffectNamespace::Clap => 4,
    }]);
    h.update(e.effect.match_name.as_bytes());
    h.update(&e.effect.version.to_le_bytes());

    if !e.sample_temporally {
        h.update(b"no-temporal-sample/");
    }
    if lumit_core::sequence::effect_stack::is_intrinsic(e) {
        h.update(b"clip-placement/");
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn input(
    h: &mut blake3::Hasher,
    src: &lumit_core::model::Layer,
    comp: &super::Composition,
    doc: &std::sync::Arc<super::Document>,
    (t, own, lt): (f64, f64, f64),
    quality: super::Quality,
    stamper: &dyn super::SourceStamper,
    visited: &mut Vec<uuid::Uuid>,
) -> Option<()> {
    if !src.switches.fx {
        return Some(());
    }
    let effective = lumit_core::sequence::transition::read_at(doc, src, lt);
    let source = effective.as_ref().unwrap_or(src);
    for stack in [&source.effects, &source.styles] {
        super::feed_effect_stack(
            h,
            true,
            stack,
            Some((source, own)),
            comp,
            doc,
            t,
            lt,
            quality,
            stamper,
            visited,
            false,
        )?;
    }
    Some(())
}
