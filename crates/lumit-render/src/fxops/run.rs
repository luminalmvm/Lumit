use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn run_ops(
    fx: &FxEngine,
    ctx: &GpuContext,
    tex: Tex,
    w: u32,
    h: u32,
    ops: &lumit_core::fx::params::ResolvedStack,
    neighbours: &[(i32, Tex)],
    flow_fields: &[(i32, Tex)],
    tables: &[Option<ColourTable>],
    layer_inputs: &[LayerInput],
    flare_lens: &[Option<(u64, String)>],
    mattes: &[LayerInput],
    mask_paths: &[lumit_core::mask::MaskPolyline],
    points_schedules: &[lumit_core::fx::points::schedule::PointsSchedule],
    side: &Side<'_>,
    graphs: &[&dyn Fn(Tex, [u32; 4]) -> Tex],
    mut timings: Option<&mut crate::profile::clock::LayerClock<'_>>,
    cache: Option<(&std::cell::RefCell<FxCache>, u128)>,
) -> Tex {
    let mut tex = tex;
    let (stamps, moved_by) = ((w, h), ops.room());
    let (mut w, mut h) = (w + moved_by[0] * 2, h + moved_by[1] * 2);
    // How many texels the ops so far have spread or grown the picture by on
    // the left and top, and its size counting that. A later op's places are
    // moved this far in to stay on the picture where they were.
    let (inset, lean) = (ops.laid().inset, ops.laid().lean());
    let laid = ops.laid().with_room(moved_by);
    let (mut moved, mut tiled) = ([0, 1].map(|k| moved_by[k] + inset[k]), [0, 0]);
    let (mut spread_w, mut spread_h) = (w, h);
    // The name of each op's output: the input's name, the raster, the flare
    // substitution count, then op after op. `None` from the first op that binds
    // a picture the name cannot cover onwards.
    let subs_before = fx.flare_substitutions();
    let missed_before = crate::gpufx::ofx::missed();
    let active_cache = cache.filter(|(store, _)| store.borrow().enabled());
    let refused_before = ctx.frames_undrawable();
    let most = side
        .most
        .filter(|_| ops.iter().last().is_some_and(|op| op.def.spills()));
    let mut keys: Vec<Option<u128>> = active_cache.map_or_else(Vec::new, |(_, input_key)| {
        keys::op_keys(
            input_key,
            w,
            h,
            subs_before,
            ops,
            !neighbours.is_empty() || side.neighbour.is_some(),
            tables,
            layer_inputs,
            flare_lens,
            mattes,
            mask_paths,
            points_schedules,
            side,
        )
    });
    if let (Some(key), Some([across, down])) = (keys.last_mut(), most) {
        let sides = [across.to_le_bytes(), down.to_le_bytes()].concat();
        *key = key.map(|key| crate::cache::folded(b"trimmed/", key, &sides));
    }
    // The longest held prefix, found from the *last* op backwards: an edit
    // to the last effect is the common case, and it is answered by the op
    // before it in one lookup.
    let mut start = 0usize;
    let RequiredInputs {
        late_wanted,
        kept_for,
        own_at,
        held_limit,
    } = required_inputs(ops, mattes, points_schedules);
    let mut own: Option<Tex> = None;
    let mut own_name: Option<u128> = None;
    let input_name = |i: usize, sides: [[u32; 2]; 3]| {
        let (_, input_key) = cache.filter(|_| fx.flare_substitutions() == subs_before)?;
        let key = match i.checked_sub(1) {
            Some(before) => keys.get(before).copied().flatten()?,
            None => input_key,
        };
        let sides = sides.as_flattened().iter().flat_map(|n| n.to_le_bytes());
        let sides: Vec<u8> = sides.collect();
        Some(crate::cache::folded(b"opinput/", key, &sides))
    };
    let mut late_streams: Vec<(u32, lumit_core::fx::points::PointsStream)> = Vec::new();
    if let Some((store, _)) = active_cache {
        let mut store = store.borrow_mut();
        for i in (0..held_limit).rev() {
            let Some(key) = keys.get(i).copied().flatten() else {
                continue;
            };
            // A run's joining node reads the run's input, which a held picture
            // does not carry.
            if lumit_core::fx::effects::correction::combine::joins(ops, i + 1) {
                continue;
            }
            if let Some(held) = store.held(&key) {
                tex = held;
                // The held picture may have been made by a growing op,
                // in which case the ops that follow it run at *its* raster and
                // not the layer's.
                w = tex.width();
                h = tex.height();
                start = i + 1;
                store.hits += start as u64;
                break;
            }
        }
    }
    start = start.max(side.from);
    if start == 0 && held_limit != 0 {
        if let Some(held) = side.auxiliary.and_then(|picture| picture.held()) {
            w = held.width();
            h = held.height();
            tex = held;
            start = 1;
        }
    }
    if start == 0 && moved_by != [0, 0] {
        tex = lumit_gpu::fx::fit_centred(ctx, tex, w, h);
    }
    // Whether the pictures this walk makes are going into the cache. One that
    // is filed is read again on a later frame, so it is never handed back to
    // the frame's texture pool; one that is not is dead the moment the op after
    // it has read it.
    //
    // **Under pressure it is nobody's**: the first rung of the degradation
    // ladder (docs/13 §4) is "pause background cache fill", and an
    // intermediate is kept for the seconds between two edits of the same
    // stack — worth having, never worth the last of the card. Lookups are
    // untouched, because what is already held is free to read. The picture
    // that comes out is the same either way, which is what lets this be
    // decided on the memory the machine happens to have: a cache is invisible
    // by construction, and steps that are *not* (the resolution tier, the flow
    // swap) stay off this path and out of export entirely.
    let filing = cache.is_some_and(|(store, _)| store.borrow().files())
        && !ctx.vram_pressure().should_trim();
    let wanted: Vec<bool> = match cache {
        Some((store, _)) if filing => {
            let store = store.borrow();
            keys.iter()
                .map(|k| k.is_some_and(|k| store.wanted(k)))
                .collect()
        }
        _ => Vec::new(),
    };
    let mut kept: Vec<(uuid::Uuid, Tex)> = Vec::new();
    if let Some(op) = start.checked_sub(1).and_then(|i| ops.iter().nth(i)) {
        if kept_for.contains(&op.instance) {
            kept.push((op.instance, tex.clone()));
        }
    }
    let mut spent: Option<Tex> = None;
    let mut run = combine::Run::default();
    let mut made: Vec<(u128, Tex)> = Vec::new();
    let room = if filing {
        cache.map_or(0, |(store, _)| store.borrow().room())
    } else {
        0
    };
    let mut queued = 0usize;
    // The k-th `lut` op consumes the k-th `tables` slot (the whole threading
    // contract — see `build.rs`'s `lut_files` and CompLayerDraw's lut_files); a
    // slot is present only when its `.cube` file loaded. The k-th
    // layer-input-consuming op consumes the k-th `layer_inputs` slot the same
    // way. Both share one counter because `build.rs`'s `layer_inputs_for`
    // enumerates them with one predicate, in one order; two counters would let
    // the two sides drift apart silently.
    //
    // An effect names its list rather than carrying an arm of its own
    // (`GpuEffect::aux`), and the loop below advances the counter it
    // names — so the ops that count along a list are counted in one place, in
    // stack order. The whole-list kinds take no counter because they were never
    // per-op.
    let mut lut_i = 0usize;
    let mut dof_i = 0usize;
    let mut flare_i = 0usize;
    // The Matte's own counter. Deliberately *not* `dof_i`: the two lists
    // are enumerated by two different predicates — one effect takes a background
    // plate, every effect takes a matte — and sharing one index would bind a
    // matte to whichever Light wrap happened to sit above it. Same contract,
    // second predicate; it advances outside the GPU lookup below because
    // `build.rs` fills a slot per *op*, not per kernel.
    let mut matte_i = 0usize;
    // The mask path's own counter, for the same reason:
    // `build.rs` flattens one polyline per path **row** of every op that
    // declares any, and this advances on exactly that count —
    // `EffectSchema::mask_paths`, the one enumeration both sides run, so there
    // is no second rule to keep in step.
    let mut path_i = 0usize;
    // The points carriage's own counter (points-stream.md §3.3), on the
    // signature's own points predicate — the one `build.rs` fills by, which
    // answers for a **consumer** as well as a producer. Neither the layer's
    // clock, nor the whole Emit rate track, nor a stream a wire brings in is a
    // number in the bag, so they ride beside the op the way a polyline does.
    let mut sched_i = 0usize;
    // The roto carriage's own counter, on its own predicate — one slot
    // per `roto_brush` op, which is the enumeration `build.rs`'s
    // `roto_mattes_for` fills by. Its own rather than shared for the mask
    // path's reason: almost no op is a Roto brush, and one shared index would
    // hand a matte to whichever effect happened to sit above.
    let mut roto_i = 0usize;
    // The node graph carriage's own counter, on its own predicate again: one
    // closure per `node_graph` op, which is the enumeration `build.rs`'s
    // `graph_fx_for` fills by.
    let mut graph_i = 0usize;
    // The planes carriage's own counter, for the same reason again: one slot
    // per op whose effect asks a model for a plane, which is what
    // `build.rs`'s `planes_for` fills by.
    let mut plane_i = 0usize;
    // The size the picture had before it was given the room a points effect
    // asks for round a Shape or Text layer's art. `None` while there is none.
    let mut unroomed: Option<(u32, u32)> = None;
    for (i, resolved) in ops.iter().enumerate() {
        let role = resolved.def.schema().matte;
        let paths_n = resolved.def.schema().mask_path_count();
        let mask_paths_of_op = mask_paths
            .get(path_i..(path_i + paths_n).min(mask_paths.len()))
            .unwrap_or(&[]);
        path_i += paths_n;
        let (slot, schedule) = if lumit_core::fx::points::wants_carriage_of(resolved.def) {
            let slot = points_schedules.get(sched_i);
            sched_i += 1;
            (u32::try_from(sched_i - 1).ok(), slot)
        } else {
            (None, None)
        };
        // A stream an op above made on the card takes the place of the empty
        // one the builder had to leave.
        let late_input = schedule.filter(|s| !s.late.is_empty()).and_then(|s| {
            let mut filled = s.clone();
            let mut joined: Vec<usize> = Vec::new();
            for (entry, slot) in &s.late {
                let Some((_, stream)) = late_streams.iter().find(|(k, _)| k == slot) else {
                    continue;
                };
                let entry = *entry as usize;
                if filled.input.len() <= entry {
                    filled.input.resize(entry + 1, Default::default());
                }
                let n = joined.iter().filter(|e| **e == entry).count() as u64;
                filled.input[entry].join(stream, n);
                joined.push(entry);
            }
            joined.dedup();
            for &entry in &joined {
                // The drivers wired into this consumer's rows,
                // which could not see the stream until now.
                if let (0, Some(drive)) = (entry, &s.late_drive) {
                    (drive.0)(&mut filled.input[entry]);
                }
                // The op above may have drawn before the room was made, and
                // this one draws inside it.
                if s.grow != [0, 0] {
                    filled.input[entry].projection = s.projection.unwrap_or_default();
                }
            }
            (!joined.is_empty()).then_some(filled)
        });
        let schedule = late_input.as_ref().or(schedule);
        let asks = schedule.map(|s| s.grow).filter(|g| *g != [0, 0]);
        if let Some(carriage) = schedule {
            WATCHED.with(|w| {
                if let Some((_, seen)) = w
                    .borrow_mut()
                    .as_mut()
                    .filter(|(id, _)| *id == resolved.instance)
                {
                    *seen = Some(carriage.input.first().cloned().unwrap_or_default());
                }
            });
        }
        let matte = if role.param().is_some() {
            let slot = mattes.get(matte_i);
            matte_i += 1;
            slot
        } else {
            None
        };
        // The auxiliary layer's own counter, on the schema's own
        // `layer_input` predicate — the one `build.rs` fills by. It is read
        // here rather than inside the `AuxKind` match below because an effect
        // may want a layer input *and* something else: Motion blur reads a
        // whole flow field and a Motion vectors layer, and a variant per pair
        // is the combinatorial seam the matte was kept out of.
        let mut layer_name = None;
        let layer_input = if lumit_core::fx::moments::takes_layer_pictures(resolved.def) {
            let slot = layer_inputs.get(dof_i);
            layer_name = side.names.get(dof_i).copied().flatten();
            dof_i += 1;
            slot
        } else {
            None
        };
        let roto = if resolved.def.schema().match_name == lumit_core::roto::ROTO_BRUSH {
            let slot = side.roto.get(roto_i).and_then(|o| o.as_ref());
            roto_i += 1;
            Some(slot)
        } else {
            None
        };
        let graph = if resolved.def.schema().match_name == lumit_core::comp_graph::NODE_GRAPH {
            let slot = graphs.get(graph_i).copied();
            graph_i += 1;
            slot
        } else {
            None
        };
        // The task comes back with the slot because the two effects on this
        // tier draw their plane differently: one is a reading of the picture
        // and the other is a coverage of it.
        let plane = if let Some(task) =
            lumit_core::planes::task_of_name(resolved.def.schema().match_name)
        {
            let slot = side.planes.get(plane_i).and_then(|o| o.as_ref());
            plane_i += 1;
            Some((task, slot))
        } else {
            None
        };
        let gpu = crate::gpufx::gpu_effect(resolved.def.schema().match_name);
        // An op whose output is already held: its counters still advance (the
        // lists are 1:1 with the ops, held or not; the matte, mask-path and
        // layer-input slots were read above), its timing is still pushed (the
        // profiler pairs the list with the stack's ids), and nothing else
        // happens.
        if i < start {
            match gpu.map(|g| g.aux()) {
                Some(AuxKind::Lut) => lut_i += 1,
                Some(AuxKind::LensFile) => flare_i += 1,
                _ => {}
            }
            // `roto_i`, `graph_i` and `plane_i` were advanced above with the other per-op
            // slot reads, so nothing more is owed here.
            if let Some(into) = timings.as_mut() {
                into.held();
            }
            // What a held op spread or grew into is in its picture; later ops are that far in.
            let [across, down] = spread_room(
                resolved.def,
                resolved.params,
                spread_w,
                spread_h,
                moved,
                tiled,
                laid,
            );
            let slid = places_moved(resolved.def, resolved.params, moved);
            let [gw, gh] = resolved.def.grows(
                lumit_core::fx::params::Params::new(&slid),
                spread_w,
                spread_h,
            );
            moved = [moved[0] + across + gw / 2, moved[1] + down + gh / 2];
            tiled = [tiled[0] + gw / 2, tiled[1] + gh / 2];
            spread_w += across * 2 + gw;
            spread_h += down * 2 + gh;
            // A picture held from inside a run was made with its room.
            unroomed = asks.map(|[across, down]| {
                unroomed.unwrap_or((
                    w.saturating_sub(across.saturating_mul(2)),
                    h.saturating_sub(down.saturating_mul(2)),
                ))
            });
            continue;
        }
        // Room round the art for a run of points effects to draw in, grown the
        // way Tile grows the picture. It lasts only as long as the run: an op
        // that does not ask for it was placed on the art's own picture, so it
        // is handed the picture cut back to that size, and every position on
        // it is where it always was. A held op's picture has all this done.
        match (asks, unroomed) {
            (Some([across, down]), None) => {
                unroomed = Some((w, h));
                w = w.saturating_add(across.saturating_mul(2));
                h = h.saturating_add(down.saturating_mul(2));
                tex = combine::resize(ctx, tex, w, h, &mut spent);
            }
            (None, Some(before)) => {
                unroomed = None;
                (w, h) = before;
                tex = combine::resize(ctx, tex, w, h, &mut spent);
            }
            _ => {}
        }
        // An op that spreads past the edge of its picture, a blur with Repeat
        // edge pixels off, is given the room to spread into first. The picture
        // is grown the way Tile grows it, so the ops after it run on the wider
        // one and the composite places it by its centre. Zero for every other
        // op, and nothing happens.
        let [across, down] = match most.filter(|_| i + 1 == ops.len()) {
            Some([0, 0]) => [0, 0],
            Some(most) => {
                let room = spread_room(resolved.def, resolved.params, w, h, moved, tiled, laid);
                [0, 1].map(|k| room[k].min((most[k] + inset[k]).saturating_sub(moved[k])))
            }
            None => spread_room(resolved.def, resolved.params, w, h, moved, tiled, laid),
        };
        if [across, down] != [0, 0] {
            w += across * 2;
            h += down * 2;
            tex = combine::resize(ctx, tex, w, h, &mut spent);
            moved = [moved[0] + across, moved[1] + down];
            spread_w += across * 2;
            spread_h += down * 2;
        }
        // What this op places goes that far in with the picture: its points
        // through the camera, its mask paths, and every place it names. All
        // three are the op's own once nothing has spread, which is nearly
        // every stack.
        let px_scale = resolved
            .params
            .float(
                lumit_core::fx::params::ParamId::new("derived.px_scale"),
                1.0,
            )
            .max(1e-6);
        let inset = [moved[0] as f32 / px_scale, moved[1] as f32 / px_scale];
        let moved_schedule = schedule.filter(|_| moved != [0, 0]).map(|s| {
            let mut s = s.clone();
            if !crate::realise::scene::placed_in_scene(&resolved) {
                s.projection = Some(s.projection.unwrap_or_default().moved_by(inset));
            }
            for stream in &mut s.input {
                stream.projection = stream.projection.moved_by(inset);
            }
            s
        });
        let still = moved == [0, 0] || slot.is_some() && !slides(resolved.def, false);
        let moved_paths: Vec<lumit_core::mask::MaskPolyline> = if still {
            Vec::new()
        } else {
            mask_paths_of_op
                .iter()
                .map(|path| {
                    let mut path = path.clone();
                    for point in &mut path.points {
                        point[0] += inset[0];
                        point[1] += inset[1];
                    }
                    path
                })
                .collect()
        };
        let mask_paths_of_op = if still {
            mask_paths_of_op
        } else {
            &moved_paths[..]
        };
        // A points op's places are read through the camera, which has moved.
        let (by, flat) = lines_in(&resolved, slot.is_none(), moved, unroomed, (w, h));
        let placed_in = by != [0, 0] || lean != [0, 0];
        let moved_places = (placed_in && slides(resolved.def, flat)).then(|| {
            let mut entries = places_moved(resolved.def, resolved.params, by);
            let frame = frame_of(resolved.def.schema(), by, tiled, (w, h), laid);
            framed_in(&mut entries, frame);
            entries
        });
        let op_params = moved_places.as_ref().map_or(resolved.params, |entries| {
            lumit_core::fx::params::Params::new(entries)
        });
        let schedule = moved_schedule.as_ref().or(schedule);
        // The picture this op is handed, kept for the recycling below: an op
        // that passes its input straight through has made nothing, and the one
        // texture must not be offered to the pool while the chain still holds
        // it.
        tex = run.begin(ctx, ops, i, tex, w, h, &mut spent);
        let given = tex.clone();
        if own_at == Some(i) {
            spent.take_if(|spent| *spent == tex);
            own = Some(tex.clone());
            own_name = input_name(i, [stamps.into(), [w, h], moved]);
        }
        // Only a bound matte costs anything: the input texture is held (a
        // cheap handle clone) so the dissolve below has something to lerp
        // back towards, and nothing at all happens when the row is unset.
        let matte = matte
            .and_then(|m| match m {
                LayerInput::EffectOutput(from) => {
                    kept.iter().find(|(id, _)| id == from).map(|(_, t)| t)
                }
                LayerInput::EffectKey(from) => run.key_of(from),
                _ => m.texture(&tex),
            })
            .cloned()
            .or_else(|| outer_style::shape(&resolved, &tex, &mut spent, &mut kept));
        // The mattes and layer inputs were all rendered at the layer's own
        // raster, before the walk started. Once an op has grown it they
        // no longer line up with the picture, so they are grown into the same
        // margin — a no-op, and not even a copy, on every stack that has no
        // growing op in it.
        let matte = matte.map(|m| lumit_gpu::fx::fit_centred(ctx, m, w, h));
        // The Channel pick and Invert, once, before anyone reads the matte: a
        // bound matte on an effect that carries the injected Channel row is
        // rewritten to a grey of the chosen channel, inverted here and nowhere
        // else. Luminance with Invert off runs no pass, which is what keeps
        // that case byte for byte; an effect that owns its channel choice (no
        // Channel row) reads the raw RGBA as it always has, Invert included.
        let schema = resolved.def.schema();
        let matte = matte.map(|m| {
            let channel = resolved
                .params
                .choice(lumit_core::fx::schema::MATTE_CHANNEL_ID, 0);
            let invert = resolved
                .params
                .bool(lumit_core::fx::schema::MATTE_INVERT_ID, false);
            if schema.matte_channel() && lumit_core::fx::cpu::matte_needs_prepare(channel, invert) {
                fx.matte_prepare(ctx, &m, w, h, channel, invert)
            } else {
                m
            }
        });
        // **Who gets it** — the one branch. A generic effect's matte is
        // spent in the dissolve after the kernel, and must therefore not reach
        // the kernel; an override's is spent inside the kernel, and must
        // therefore not be dissolved again afterwards. Splitting the same
        // `Option` two ways here is what keeps that a single decision rather
        // than a rule each effect could disagree with.
        let (own_matte, generic_matte) = if role.generic() {
            (None, matte.as_ref())
        } else {
            (matte.as_ref(), None)
        };
        let mut unmatted_input = generic_matte.map(|_| tex.clone());
        // Rebound only when an op grows the raster, so that the dissolve
        // below reads a matte the same size as the picture it is dissolving.
        let mut grown_matte: Option<Tex> = None;
        let started = timings.as_ref().map(|t| t.begin_effect(ctx));
        let gpu_span = ctx.trace_span(schema.match_name);
        // The parameters come out of the stack's arena and the kernel out of
        // the GPU table, looked up by the effect's own name. An op with no
        // table entry (an orchestration-only effect) passes the texture through
        // — the convention a missing LUT or flow field already uses, never a
        // fault (engine crates do not panic, 14-ENGINEERING-RULES §4).
        let mut lent: Option<Tex> = None;
        if let Some(gpu) = gpu.filter(|_| !run.layers()) {
            // The Blend row: anything but Normal runs the kernel at
            // Mix 100 and applies the blend and the Mix itself, afterwards and
            // once — the same decision `cpu::apply_stack` makes, read from
            // the same function. Normal leaves the kernel's own Mix alone and
            // runs no pass.
            let blend = lumit_core::fx::cpu::blend_seam(schema, op_params);
            let params = match &blend {
                Some((_, _, entries)) => lumit_core::fx::params::Params::new(entries),
                None => op_params,
            };
            let mut blend_input = blend.as_ref().map(|_| tex.clone());
            // As above: a Light wrap's background plate, sized to the
            // layer, grown into the margin an earlier op added. One picture
            // for most effects, a list for one with several layer rows.
            // Inside the room a points effect was given, a picture that is
            // stamped keeps the size it was made at, or every stamp would
            // show it shrunk into the wider raster. One that is read under
            // the points is read in place, and takes the room with the rest.
            let stamped = (moved_by != [0, 0] && schedule.is_some()).then_some(stamps);
            let (lw, lh) = match unroomed.or(stamped) {
                Some(before) if !resolved.def.points_need_picture(params) => before,
                _ => (w, h),
            };
            let on_particles = schema.match_name == "particulate";
            let fitted = |l: &LayerInput, size: Option<[f32; 2]>| {
                let (lw, lh) = match l {
                    LayerInput::ThisLayer => (lw, lh),
                    _ if on_particles => stamps,
                    _ => (lw, lh),
                };
                let part = match l {
                    LayerInput::Part(_, part) => Some(part.fitted(lw, lh)),
                    _ => None,
                };
                l.texture(&tex).cloned().map(|t| LayerPicture {
                    tex: match part {
                        Some(_) => t,
                        None => lumit_gpu::fx::fit_centred(ctx, t, lw, lh),
                    },
                    part,
                    size,
                    depth: matches!(l, LayerInput::Depth(..)),
                    scene: match l {
                        LayerInput::Depth(_, scene) => scene.clone(),
                        _ => None,
                    },
                    name: match l {
                        LayerInput::Named(_, name) => Some(*name),
                        _ => None,
                    },
                })
            };
            let late = match layer_input {
                Some(LayerInput::Late) => {
                    let points = schedule
                        .and_then(|s| s.input.first())
                        .map_or(0, |s| s.len());
                    side.late
                        .filter(|_| points > 0)
                        .map(|make| make(dof_i.saturating_sub(1), points))
                }
                _ => None,
            };
            let layer_input = late.as_ref().or(layer_input);
            let mut layer_pictures: Vec<Option<LayerPicture>> = match layer_input {
                Some(LayerInput::Several(list)) => {
                    list.iter().map(|(l, size)| fitted(l, *size)).collect()
                }
                Some(l) => {
                    let named = |p: LayerPicture| LayerPicture {
                        name: layer_name.or(p.name),
                        ..p
                    };
                    vec![fitted(l, None).map(named)]
                }
                None => Vec::new(),
            };
            if let Some(slot) = crate::sim::maps::own_slot(&resolved)
                .and_then(|k| layer_pictures.get_mut(k))
                .filter(|slot| slot.is_none())
            {
                let picture = own.clone().unwrap_or_else(|| tex.clone());
                let name = match own {
                    Some(_) => own_name,
                    None => input_name(i, [stamps.into(), [w, h], moved]),
                };
                *slot = Some(LayerPicture {
                    tex: lumit_gpu::fx::fit_centred(ctx, picture, lw, lh),
                    part: None,
                    size: None,
                    depth: false,
                    scene: None,
                    name,
                });
            }
            let flows = matches!(gpu.aux(), AuxKind::FlowField | AuxKind::FlowFields);
            let grown = |list: &[(i32, Tex)]| -> Vec<(i32, Tex)> {
                let fit = |t: &Tex| lumit_gpu::fx::fit_centred(ctx, t.clone(), w, h);
                list.iter().map(|(o, t)| (*o, fit(t))).collect()
            };
            let room = (flows && (w, h) != stamps).then(|| (grown(neighbours), grown(flow_fields)));
            let (neighbours, flow_fields) = room
                .as_ref()
                .map_or((neighbours, flow_fields), |(n, f)| (&n[..], &f[..]));
            let data = match gpu.aux() {
                AuxKind::None => AuxData::None,
                AuxKind::Lut => {
                    let slot = tables.get(lut_i).and_then(|o| o.as_ref());
                    lut_i += 1;
                    AuxData::Lut(slot)
                }
                AuxKind::LensFile => {
                    let lens = flare_lens.get(flare_i).and_then(|o| o.as_ref());
                    flare_i += 1;
                    AuxData::LensFile(lens)
                }
                AuxKind::Neighbours => side
                    .neighbour
                    .map_or(AuxData::Neighbours(neighbours), AuxData::Fetch),
                // Which measurement this op reads is the effect's own, from the
                // one table in lumit-core that the decode worker also asks -
                // so the field an effect is handed is the one it asked
                // to have measured, and a stack with both consumers no longer
                // gives the second one whatever the first happened to want.
                AuxKind::FlowField => AuxData::FlowField {
                    field: lumit_core::fx::temporal::effect_flow_field_keys(gpu.match_name())
                        .and_then(|keys| {
                            flow_fields
                                .iter()
                                .find(|(o, _)| keys.contains(o))
                                .map(|(_, t)| t)
                        }),
                    neighbours,
                },
                AuxKind::FlowFields => AuxData::FlowFields(flow_fields, neighbours),
            };
            let aux = AuxSlot::new(
                data,
                own_matte,
                matte.as_ref(),
                &layer_pictures,
                mask_paths_of_op,
                schedule,
                resolved.instance,
                resolved.lt,
            )
            .from_corner(ops.laid().corner);
            // Asked before the op draws, because its points are read off the
            // picture it is handed.
            if let Some(slot) = slot.filter(|s| late_wanted.contains(s)) {
                if let Some(stream) = gpu.points_out(fx, ctx, &tex, w, h, params, aux) {
                    late_streams.push((slot, stream));
                }
            }
            tex = crate::gpufx_headroom::run(gpu, fx, ctx, &tex, [across, down], w, h, params, aux);
            let mut pictures = layer_pictures.into_iter().flatten().map(|p| p.tex);
            lent = pictures.find(|p| *p == tex);
            // A raster grown about its middle. The passes below and every op
            // after this one read texel by texel, so what they compare against
            // (the Blend row's input, the generic matte's input, the matte) is
            // grown into the same margin, and the places later ops name go in by
            // half the growth. `fit_centred` returns its argument when the size
            // already matches, so the ordinary path is byte for byte what it was.
            if tex.width() != w || tex.height() != h {
                let (gw, gh) = (tex.width().max(w) - w, tex.height().max(h) - h);
                if !crate::realise::scene::is_scene_op(&resolved) {
                    moved = [moved[0] + gw / 2, moved[1] + gh / 2];
                    tiled = [tiled[0] + gw / 2, tiled[1] + gh / 2];
                }
                (spread_w, spread_h) = (spread_w + gw, spread_h + gh);
                (w, h) = (tex.width(), tex.height());
                blend_input = blend_input.map(|t| lumit_gpu::fx::fit_centred(ctx, t, w, h));
                unmatted_input = unmatted_input.map(|t| lumit_gpu::fx::fit_centred(ctx, t, w, h));
                grown_matte = matte
                    .clone()
                    .map(|t| lumit_gpu::fx::fit_centred(ctx, t, w, h));
            }
            if let (Some((mode, mix, _)), Some(input)) = (blend, blend_input) {
                tex = fx.blend_mix(ctx, &input, &tex, w, h, mode, mix);
            }
        }
        tex = run.end(fx, ctx, tex, w, h, &resolved, own_matte);
        run.keep_key(fx, ctx, mattes, &resolved, &given, own_matte, w, h);

        // **The Node graph effect** (docs/impl/node-graph-comp.md §2.4). It has
        // no kernel either: what it does is another walk of the engine, which
        // this function cannot reach, so the realiser hands one closure per
        // enabled instance and the op calls it here, in the place a dispatch
        // would have been.
        //
        // The Mix and the injected Blend are applied here rather than inside a
        // kernel, for the plain reason that there is no kernel to apply them
        // in. `blend_mix` at Normal is the straight lerp every kernel's own Mix
        // is, so Mix 100 at Normal - the overwhelming case - runs no pass at
        // all and the picture is the graph's own, to the bit. The matte
        // dissolve below then runs as it runs after any kernel.
        if let Some(run) = graph {
            let mode = resolved.params.choice(lumit_core::fx::schema::BLEND_ID, 0);
            let mix = (resolved.params.float(lumit_core::fx::schema::MIX_ID, 100.0) / 100.0)
                .clamp(0.0, 1.0);
            let seam = mode != 0 || mix < 1.0;
            let input = seam.then(|| tex.clone());
            let out = run(tex, framed::within(moved, (w, h), lean));
            tex = match input {
                Some(input) => fx.blend_mix(ctx, &input, &out, w, h, mode, mix),
                None => out,
            };
        }

        // **The Roto brush** (docs/impl/roto.md §5). It has no entry in
        // the GPU table — there is no kernel to write — because what it does is
        // Set matte's arithmetic over a picture nobody picked: multiply this
        // layer's alpha by the propagation's matte, leaving the colour alone
        // (§2.2's straight-alpha rule, which `set_matte` already fuses into its
        // one pass). Matte mode inverts it; the Matte view shows the matte
        // itself, because that is how a matte is judged; Boundary keeps the
        // picture for the viewer's overlay to draw an edge over, and at the
        // stack seam is Result.
        //
        // An **empty slot passes through**, running no pass at all: outside the
        // propagated span there is no matte, and holding a neighbour's would be
        // a wrong answer wearing a right one's face.
        if let Some(Some(plane)) = roto {
            let plane = lumit_gpu::fx::fit_centred(ctx, plane.clone(), w, h);
            let view = resolved
                .params
                .choice(lumit_core::fx::effects::roto_brush::VIEW_ID, 0);
            let invert = resolved
                .params
                .choice(lumit_core::fx::effects::roto_brush::MODE_ID, 0)
                == 1;
            tex = if view == 1 {
                fx.matte_prepare(ctx, &plane, w, h, 0, invert)
            } else {
                fx.set_matte(
                    ctx,
                    &tex,
                    w,
                    h,
                    Some(&plane),
                    &lumit_gpu::fx::utility::SetMatteOp {
                        channel: 0,
                        // Intersect with the layer's own alpha rather than
                        // replace it: a matte says which of *this* picture
                        // to keep, and a layer that was already partly
                        // transparent stays so.
                        combine: true,
                        invert,
                        mix: 1.0,
                    },
                )
            };
        }

        // **The planes tier** (docs/impl/addons.md §6.1). None has an entry in the
        // GPU table, for the Roto brush's reason: each draws the plane its analysis
        // filed. Depth points draws it as points.
        let picture = (&mut tex, &mut w, &mut h);
        let draw = crate::realise::scene::depth_points::draw;
        let plane = draw(fx, ctx, picture, &resolved, layer_input, plane);
        // An **empty slot passes through**: drawing a neighbour's plane would be a
        // wrong answer wearing a right one's face.
        if let Some((task, Some(plane))) = plane {
            // `matte_prepare` is the pass that turns a plane into an opaque grey
            // picture of one channel, inverted if asked. It is run even with
            // Invert off for a reason of this tier's own: a plane is uploaded
            // with its own number in the alpha as well as the colour, so that a
            // consumer can read it either way, and a *picture* has to be opaque.
            // It is also what keeps the carriage's own texture out of the walk's
            // recycling, which would hand a memoised plane back to the pool.
            //
            // `fit_centred` hands its argument straight back when the size
            // already matches, which it does on every ordinary frame: the plane
            // arrived resampled to the working raster. It is here for the op
            // that grew the raster under it.
            match task {
                // **Depth**: nearer is brighter, because the plane was quantised
                // that way; Invert turns it over; Source view leaves the layer
                // alone so it can be looked at while the plane rides to whatever
                // is reading it.
                lumit_core::planes::PlaneTask::Depth => {
                    let view = resolved
                        .params
                        .choice(lumit_core::fx::effects::depth::VIEW_ID, 0);
                    if view == 0 {
                        let plane = lumit_gpu::fx::fit_centred(ctx, plane.clone(), w, h);
                        let invert = resolved
                            .params
                            .bool(lumit_core::fx::effects::depth::INVERT_ID, false);
                        tex = fx.matte_prepare(ctx, &plane, w, h, 0, invert);
                    }
                }
                // **Remove background**: Composite view multiplies the coverage
                // into the layer's own alpha, leaving the colour alone, which is
                // the Roto brush's pass exactly; Matte view draws the coverage
                // itself as a grey picture, which is how a matte is judged.
                // Invert keeps the background and cuts the subject away instead.
                lumit_core::planes::PlaneTask::Matte => {
                    use lumit_core::fx::effects::remove_background as rb;
                    let plane = lumit_gpu::fx::fit_centred(ctx, plane.clone(), w, h);
                    let invert = resolved.params.bool(rb::INVERT_ID, false);
                    tex = if resolved.params.choice(rb::VIEW_ID, 0) == 1 {
                        fx.matte_prepare(ctx, &plane, w, h, 0, invert)
                    } else {
                        fx.set_matte(
                            ctx,
                            &tex,
                            w,
                            h,
                            Some(&plane),
                            &lumit_gpu::fx::utility::SetMatteOp {
                                channel: 0,
                                // Intersect with the layer's own alpha rather
                                // than replace it: a matte says which of *this*
                                // picture to keep, and a layer that was already
                                // partly transparent stays so.
                                combine: true,
                                invert,
                                mix: 1.0,
                            },
                        )
                    };
                }
            }
        }

        // The generic strength semantic, one implementation for every
        // effect that has not claimed the matte for itself: after the effect's
        // own Mix (inside its kernel, or the blend pass above), dissolve back
        // to the picture it was handed, by the matte's luma. Invert is passed
        // only when the prepare pass above did not already apply it — an
        // effect with no Channel row — so it is applied exactly once.
        if let (Some(m), Some(input)) = (grown_matte.as_ref().or(generic_matte), unmatted_input) {
            let invert = !schema.matte_channel()
                && resolved
                    .params
                    .bool(lumit_core::fx::schema::MATTE_INVERT_ID, false);
            tex = fx.matte_mix(ctx, &input, &tex, m, w, h, invert);
        }

        let keep = kept_for.contains(&resolved.instance);
        if keep {
            kept.push((resolved.instance, tex.clone()));
        }

        let named = keys.get(i).copied().flatten();
        // Queued for the store, while the store has room for it. An output
        // bigger than the whole budget is never queued at all — the store
        // refuses it on arrival, so holding it would buy a certain eviction.
        let mut queueing = false;
        // Only a picture this op *made* is queued — `tex != given`, the same
        // test the recycling below runs on. An op that passed its input
        // through produced nothing to file: what it holds is the store's own
        // held prefix, the layer's source, or the entry queued one op ago.
        // Queuing it anyway would put a texture the walk does not own into
        // `made`, where dropping it from the front records a clear over a
        // picture something else is still reading, and handing it to the
        // store charges the frame for bytes it never paid. Not filing it
        // costs nothing either: the next walk hits one op earlier and re-runs
        // a pass that draws nothing.
        let named = named.filter(|_| wanted.get(i).copied().unwrap_or(false));
        let made_here = tex != given && lent.as_ref() != Some(&tex);
        if let (Some(key), true, true) = (named, filing, made_here) {
            let bytes = intermediate_bytes(tex.width(), tex.height());
            if bytes <= room {
                // Make room the way the store would, from the front: this
                // output is worth more than the ones before it, so they are
                // the ones that go. Each is handed back to the frame's pool
                // on the way out, which is the whole point of dropping it.
                while queued.saturating_add(bytes) > room && !made.is_empty() {
                    let (_, dropped) = made.remove(0);
                    queued = queued
                        .saturating_sub(intermediate_bytes(dropped.width(), dropped.height()));
                    // Safe to hand back: every entry in `made` is a picture
                    // this walk made (the guard above), held nowhere else in
                    // the queue (each op's output is queued once), and read
                    // only by the op after it, which has run. The one thing
                    // left to check is that it is not the picture the chain
                    // holds right now.
                    if dropped != tex
                        && !kept.iter().any(|(_, k)| *k == dropped)
                        && own.as_ref() != Some(&dropped)
                        && !run.holds(&dropped)
                    {
                        ctx.recycle(dropped);
                    }
                }
                queued = queued.saturating_add(bytes);
                made.push((key, tex.clone()));
                queueing = true;
            }
        }

        // The picture the op before this one made has now been read, so hand it
        // back for a later pass to write into. Only what this walk made itself
        // is ever offered: never the layer's source, never one the cache gave us
        // or is about to take, and never one an op passed straight through.
        let done_with = spent.take();
        if !queueing
            && made_here
            && !keep
            && !(i == 0 && side.auxiliary.is_some_and(|p| p.keep(ctx, &tex)))
        {
            spent = Some(tex.clone());
        }
        if let Some(done_with) = done_with {
            if done_with != tex {
                ctx.recycle(done_with);
            }
        }

        drop(gpu_span);
        if let (Some(started), Some(into)) = (started, timings.as_mut()) {
            into.end_effect(ctx, started);
        }
        if ctx.flush_is_due() || ctx.vram_pressure() == lumit_budget::Pressure::Full {
            // **Submission lifetime** (issue #132 finding 15). Handing a
            // texture back to the frame's pool is an engine-side promise; the
            // driver only stops holding what a recorded command still refers to
            // once that command has actually been submitted. A forty-effect
            // stack recorded into one batch therefore keeps every transient in
            // the driver until the frame closes, which on a card that is
            // already full is the difference between finishing and not.
            //
            // So a frame at the ceiling gives its batching up, effect by
            // effect — the same trade the lens flare makes between its own batches. It costs
            // round trips, which is a cost paid in time; it bounds what the
            // driver holds, which is the thing that has run out. **The picture
            // is identical either way**: submission order is the recording
            // order, so this changes when the work is handed over and nothing
            // about what it computes.
            ctx.flush();
        }
    }
    if let Some((store, _)) = cache {
        let mut store = store.borrow_mut();
        store.runs += ops.len().saturating_sub(start) as u64;
        // A frame asked to stop may hold a picture drawn short, such as a
        // trail that stopped walking, so nothing of it is filed.
        let whole = fx.flare_substitutions() == subs_before
            && crate::gpufx::ofx::missed() == missed_before
            && ctx.frames_undrawable() == refused_before
            && !crate::cancel::requested();
        if store.files() && whole {
            for (key, out) in made {
                // The picture leaves the frame that made it and joins the
                // store, and its charge goes with it: the frame puts it down,
                // the store takes it up. Counted once at every moment, which is
                // the whole of docs/13 §3's "the ledger MUST equal reality" —
                // and only when the store actually took it, since a refused
                // output dies here with the rest of the frame's textures.
                let bytes = intermediate_bytes(out.width(), out.height()) as u64;
                if store.file(key, out) {
                    ctx.hand_off_vram(bytes);
                }
            }
        }
        store.saw(keys.iter().skip(start).flatten().copied());
    }
    tex
}
