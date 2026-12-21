use super::*;

/// Feed what a points stream is made from, at layer time `when`: every row
/// that can animate on each enabled points effect of `effects` and on each
/// enabled driver, and the shape of every animated mask.
///
/// For an effect that reads its stream at other times than the frame's own.
/// More than any one wire carries, which costs a needless miss and can never
/// cause a stale hit.
pub(super) fn feed_points_rows_at(
    h: &mut blake3::Hasher,
    effects: &[lumit_core::model::EffectInstance],
    drivers: &[lumit_core::model::EffectInstance],
    masks: &[lumit_core::mask::Mask],
    when: f64,
) {
    use lumit_core::model::EffectValue;
    let makes_points = |e: &&lumit_core::model::EffectInstance| {
        lumit_core::fx::catalogue::BUILTIN_DEFS
            .get(&e.effect.match_name)
            .is_some_and(|def| lumit_core::fx::points::wants_carriage(def.signature()))
    };
    for e in effects
        .iter()
        .filter(makes_points)
        .chain(drivers)
        .filter(|e| e.enabled)
    {
        for p in &e.params {
            match &p.value {
                EffectValue::Float(v) => feed_f64(h, v.value_at(when)),
                EffectValue::Point(x, y) => {
                    feed_f64(h, x.value_at(when));
                    feed_f64(h, y.value_at(when));
                }
                EffectValue::Colour(c) => {
                    for ch in c {
                        feed_f64(h, ch.value_at(when));
                    }
                }
                EffectValue::Seed(_) if p.keyed_seed().is_some() => {
                    h.update(&p.seed_at(when).unwrap_or(0).to_le_bytes());
                }
                _ => {}
            }
        }
    }
    for mask in masks.iter().filter(|m| m.path_is_animated()) {
        let path = mask.path_at(when);
        for v in &path.vertices {
            for c in [
                v.pos.0,
                v.pos.1,
                v.tan_in.0,
                v.tan_in.1,
                v.tan_out.0,
                v.tan_out.1,
            ] {
                feed_f64(h, c);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn feed_layer_clocked(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    t: f64,
    lt: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
    clocks: &lumit_core::group::retime::GroupClocks<'_>,
) -> Option<()> {
    h.update(b"layer/");
    feed_source(h, doc, comp, layer, lt, t, quality, stamper, visited)?;

    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp.id),
        layer: Some(layer.id),
        comp_time: clocks.comp_time(layer.id, t),
        current_depth: 0,
        inputs: None,
    });

    let tr = &layer.transform;
    for v in [
        tr.position_x.value_at_with_context(lt, context.clone()),
        tr.position_y.value_at_with_context(lt, context.clone()),
        tr.position_z.value_at_with_context(lt, context.clone()),
        tr.anchor_x.value_at_with_context(lt, context.clone()),
        tr.anchor_y.value_at_with_context(lt, context.clone()),
        tr.scale_x.value_at_with_context(lt, context.clone()),
        tr.scale_y.value_at_with_context(lt, context.clone()),
        tr.rotation.value_at_with_context(lt, context.clone()),
        tr.rotation_x.value_at_with_context(lt, context.clone()),
        tr.rotation_y.value_at_with_context(lt, context.clone()),
        tr.opacity.value_at_with_context(lt, context.clone()),
    ] {
        feed_f64(h, v);
    }
    feed_depth(h, tr, lt, &|p| p.value_at_with_context(lt, context.clone()));
    // The parent chain's inherited placement: a parented layer is drawn inside
    // its ancestors' coordinate space, so every ancestor's evaluated transform
    // is content for THIS layer's pixels.
    //
    // **Why it cannot be left to the ancestors' own contributions.** An ancestor
    // that draws is hashed in its own right, so moving a visible parent already
    // changed the comp's key. A *hidden* one is not: `feed_comp` skips it, exactly
    // as the renderer draws nothing for it — while its children still follow it.
    // Without this the pixels moved and the name did not, so the children served
    // frames from before the move. A Null is the layer a user hides most readily
    // (there is nothing to look at), which makes that the common case
    // rather than a corner.
    //
    // Read through the same parent walk the renderer places with
    // ([`lumit_core::model::parent_placements`]), expressions and all, so a
    // two-node camera's aim and a 2D ancestor's flattening are content too.
    // Hashed only for a layer that HAS a parent, so an unparented layer's
    // contribution is unchanged.
    if layer.parent.is_some() {
        h.update(b"parents/");
        feed_parents(h, doc, comp, layer, t, stamper);
    }
    h.update(&[u8::from(layer.switches.three_d)]);
    h.update(&[blend_tag::blend_tag(layer.blend)]);
    // Accepts lights only matters where there is a light to accept.
    // Hashed only when the comp has one and the switch is OFF — the default is
    // on, so this is the state that departs from what a pre-lighting key
    // described, and gating it that way keeps every one of those keys valid.
    if !layer.switches.accepts_lights && comp.layers.iter().any(|l| l.is_light()) {
        h.update(b"unlit");
    }
    material::feed(h, comp, layer, lt);
    // Collapse changes how a Precomp composites (docs/06 §1.4), so it is
    // content. Hashed only when set, so every pre-collapse key stays valid.
    if layer.switches.collapse && matches!(layer.kind, LayerKind::Precomp { .. }) {
        h.update(b"collapsed");
    }

    // Per-layer motion blur (docs/06 §4): the layer's switch is content
    // only while the comp master is on (else the layer renders normally). When
    // it blurs, the pixels are the layer's transform sampled across the open
    // shutter and averaged — so the evaluated sub-frame transforms join the
    // key. Two comp times sharing this frame's instantaneous transform but
    // differing in motion (a same-position/different-velocity frame) smear
    // differently and MUST key apart; hashing only the frame-time transform
    // would collide them (the sub-frame lesson at the shutter samples).
    // Hashed only when the layer actually blurs, so every non-blurring key
    // stays valid, and a static blurring layer (constant transform) hashes the
    // same constant samples across its span — no over-invalidation.
    if comp.motion_blur.enabled && layer.switches.motion_blur {
        let offsets = comp.motion_blur.sample_offsets();
        if !offsets.is_empty() {
            h.update(b"mblur-layer/");
            let dt = 1.0 / comp.frame_rate.fps().max(1.0);
            for off in offsets {
                let slt = lt + off * dt;
                for v in [
                    tr.position_x.value_at(slt),
                    tr.position_y.value_at(slt),
                    tr.position_z.value_at(slt),
                    tr.anchor_x.value_at(slt),
                    tr.anchor_y.value_at(slt),
                    tr.scale_x.value_at(slt),
                    tr.scale_y.value_at(slt),
                    tr.rotation.value_at(slt),
                    tr.rotation_x.value_at(slt),
                    tr.rotation_y.value_at(slt),
                ] {
                    feed_f64(h, v);
                }
                feed_depth(h, tr, slt, &|p| p.value_at(slt));
                // Its parents and the camera move the copies too, and how far
                // they all go picks how many there are.
                let st = t + off * dt;
                if layer.parent.is_some() {
                    feed_parents(h, doc, comp, layer, st, stamper);
                }
                if layer.switches.three_d {
                    if let Some(pose) = stamper.camera(doc, comp, st) {
                        for v in [
                            pose.zoom,
                            pose.position.0,
                            pose.position.1,
                            pose.position.2,
                            pose.rotation_deg.0,
                            pose.rotation_deg.1,
                            pose.rotation_deg.2,
                        ] {
                            feed_f64(h, v);
                        }
                    }
                }
            }
        }
    }

    // The effect stack (docs/08): each live effect's identity, version and
    // evaluated parameters are content — the version bump is what retires
    // cached frames when an effect's maths change. Hashed only when
    // a live stack exists, so every pre-effects key stays valid. A bypassed
    // effect (or an fx-switched-off layer) contributes nothing, exactly as
    // it renders nothing.
    feed_effect_stack(
        h,
        layer.switches.fx,
        &layer.effects,
        Some((layer, context.comp_time)),
        comp,
        doc,
        t,
        lt,
        quality,
        stamper,
        visited,
        true,
    )?;

    // The **style stack** and a Model layer's material rows, which draw
    // whatever the fx switch says, through the same fold. Nothing at all for
    // an empty list, so every older key is still that layer's.
    feed_effect_stack(
        h,
        layer.switches.fx,
        &layer.styles,
        Some((layer, context.comp_time)),
        comp,
        doc,
        t,
        lt,
        quality,
        stamper,
        visited,
        true,
    )?;
    let (m, l) = (lumit_core::model_material::stored(layer), Some((layer, t)));
    let named = lumit_core::model_material::unheld(&m, comp, lt);
    feed_effect_stack(
        h, true, &named, l, comp, doc, t, lt, quality, stamper, visited, true,
    )?;
    projection::feed_projections(h, doc, comp, &m, (t, lt), quality, stamper, visited)?;

    // A temporal effect (echo) reads the layer's neighbour source frames, which
    // the parameter hash cannot see: two comp times sharing the current frame
    // can differ in their neighbours, so their echoes differ. Key the stamped
    // neighbour frames, exactly the ones the render decodes (same window, same
    // retime mapping, same comp frame step). Footage layers only, as the render
    // decodes; a plain layer's key is untouched.
    // **A time effect that follows the layer's motion** (Echo, Motion blur,
    // Timewarp, Posterize time) reads the layer as the effects above it leave
    // it, where it was at each moment it reads, so that layer at each of
    // those moments is part of this frame's name: a key moved a frame back
    // changes the trail.
    if let Some((at, how)) = lumit_core::fx::follow::split(layer) {
        let above = lumit_core::fx::follow::inner(layer, at, how);
        h.update(b"follow/");
        for (i, tau) in lumit_core::fx::follow::times(comp, layer, t)
            .into_iter()
            .enumerate()
        {
            let llt = clocks.local_time(layer, tau);
            h.update(&(i as u32).to_le_bytes());
            feed_layer_clocked(
                h, doc, comp, &above, tau, llt, quality, stamper, visited, clocks,
            )?;
        }
    }
    if lumit_core::fx::temporal::stack_is_temporal(&layer.effects, layer.switches.fx) {
        if let LayerKind::Footage { item, .. } = &layer.kind {
            let comp_dt = 1.0 / comp.frame_rate.fps().max(1.0);
            h.update(b"temporal/");
            // Asked at the layer's frame, which is the unit a plugin counts in.
            for o in lumit_core::fx::temporal::stack_temporal_window(
                &layer.effects,
                layer.switches.fx,
                lt / comp_dt,
                1.0 / comp_dt,
            )
            .into_iter()
            .filter(|&o| o != 0)
            {
                let nlt = lt + f64::from(o) * comp_dt;
                let nst = layer.source_time_at(nlt);
                // These neighbours are what the flow field is measured
                // against, so they follow the same native-decode rule.
                let native = wants_flow(layer, &layer.interpolation);
                if let Some((identity, frame)) = stamper.stamp(*item, nst, native) {
                    h.update(&o.to_le_bytes());
                    h.update(identity.as_bytes());
                    h.update(&frame.to_le_bytes());
                }
            }
        }
        // An adjustment layer and a Precomp have no source frames to stamp.
        // Their neighbours are their own picture built again a frame away
        // (`lumit-render`'s `rebuild_offsets`), so that picture is named:
        // the layers below at the neighbour time, or the nested comp's frame
        // there. Two times that share this frame and not the one before it
        // are then two names.
        let comp_dt = 1.0 / comp.frame_rate.fps().max(1.0);
        let window = || {
            lumit_core::fx::temporal::stack_temporal_window(
                &layer.effects,
                layer.switches.fx,
                lt / comp_dt,
                1.0 / comp_dt,
            )
            .into_iter()
            .filter(|&o| o != 0)
        };
        // And on the frame before a cut, the frame on the other side that
        // Motion blur is measured against instead.
        let turned = |crosses: &dyn Fn(i32) -> bool| {
            lumit_core::fx::temporal::stack_flow_sides(&layer.effects, layer.switches.fx, crosses)
                .into_iter()
                .filter(|(o, side)| o != side)
                .map(|(_, side)| side)
        };
        if layer.is_adjustment() {
            h.update(b"temporal-below/");
            let any_solo = lumit_core::model::any_picture_solo(comp);
            let below = comp.layers.iter().skip_while(|l| l.id != layer.id).skip(1);
            let under = comp
                .layers
                .iter()
                .position(|l| l.id == layer.id)
                .map_or(&[][..], |i| &comp.layers[i + 1..]);
            let crosses = |o| {
                lumit_core::fx::temporal::cut_between(
                    under,
                    t,
                    lumit_core::time::frames_on(t, o, comp_dt),
                )
            };
            for o in window().chain(turned(&crosses)) {
                let tau = lumit_core::time::frames_on(t, o, comp_dt);
                h.update(&o.to_le_bytes());
                // The gates `feed_comp` puts in front of a layer, at `tau`.
                for l in below.clone().filter(|l| {
                    !l.audio_only
                        && l.switches.visible
                        && !l.graph.out_unwired
                        && clocks.in_span(l, tau)
                        && !(any_solo && !l.switches.solo)
                        && !matches!(l.kind, LayerKind::Camera { .. })
                }) {
                    let llt = clocks.local_time(l, tau);
                    feed_layer_clocked(
                        h, doc, comp, l, tau, llt, quality, stamper, visited, clocks,
                    )?;
                }
            }
        } else if let LayerKind::Precomp { comp: nested_id } = &layer.kind {
            if let Some(nested) = doc
                .comp(*nested_id)
                .filter(|_| !crate::key_memo::seen(visited, nested_id))
            {
                h.update(b"temporal-nested/");
                let nested_at = |o: i32| {
                    lumit_core::model::nested_source_time(
                        layer,
                        nested,
                        clocks.local_time(layer, t + f64::from(o) * comp_dt),
                    )
                };
                let crosses = |o| {
                    lumit_core::fx::temporal::cut_between(
                        &nested.layers,
                        nested_at(0),
                        nested_at(o),
                    )
                };
                for o in window().chain(turned(&crosses)) {
                    let nt = nested_at(o);
                    // A template's copy, under the values it has at that
                    // neighbour's moment.
                    let at = t + f64::from(o) * comp_dt;
                    let placed = lumit_core::template::placed::for_layer(
                        doc,
                        comp,
                        layer,
                        clocks.local_time(layer, at),
                        at,
                        None,
                    );
                    let doc = placed.as_ref().unwrap_or(doc);
                    let nested = doc.comp(*nested_id).unwrap_or(nested);
                    visited.push(*nested_id);
                    let r = comp_key_visited(doc, nested, nt, quality, stamper, visited);
                    visited.pop();
                    h.update(&o.to_le_bytes());
                    h.update(&r?.0.to_le_bytes());
                }
            }
        } else if let LayerKind::Sequence { clips } = &layer.kind {
            // A Sequence layer's neighbours are whichever clip is live then,
            // across an edit point too, and a gap is no neighbour. A
            // neighbour inside a fade or a dissolve adds the gain and the
            // other clip, and a plain one feeds what it always has.
            use lumit_core::sequence::{Clip, ClipSource, Shown};
            h.update(b"temporal-clips/");
            let native = wants_flow(layer, &lumit_core::retime::Interpolation::Nearest);
            for o in window() {
                h.update(&o.to_le_bytes());
                let at = lumit_core::time::frames_on(lt, o, comp_dt);
                let feed_clip = |h: &mut blake3::Hasher, clip: &Clip| {
                    let stamp = match clip.source {
                        ClipSource::Footage(item) => {
                            stamper.stamp(item, clip.held_source_time(at), native)
                        }
                        ClipSource::Comp(_) => None,
                        ClipSource::Solid(def) => {
                            feed_solid(h, doc, def);
                            return;
                        }
                    };
                    match stamp {
                        Some((identity, frame)) => {
                            h.update(identity.as_bytes());
                            h.update(&frame.to_le_bytes());
                        }
                        None => {
                            h.update(b"gap");
                        }
                    }
                };
                match lumit_core::sequence::shown_at(clips, at) {
                    Shown::Nothing => {
                        h.update(b"gap");
                    }
                    Shown::One { clip, gain } => {
                        feed_clip(h, clip);
                        if gain < 1.0 {
                            h.update(b"fade/");
                            feed_f64(h, gain);
                        }
                    }
                    Shown::Two {
                        outgoing,
                        incoming,
                        gain,
                        ..
                    } => {
                        feed_clip(h, outgoing);
                        h.update(b"dissolve/");
                        feed_f64(h, gain);
                        feed_clip(h, incoming);
                    }
                }
            }
        }
    }

    // Paint: strokes are stamped into the layer's own pixels before its masks
    // gate them, so they are content in exactly the way masks are — a
    // brush drag must retire the frames that were named before it.
    //
    // Hashed only when the layer carries paint, unlike masks above, which feed
    // a `nomask` marker either way. That is deliberate: an unpainted layer —
    // which is nearly every layer in nearly every project — has to keep the
    // name it already had, or adding this would have thrown away every frame
    // banked by an earlier version.
    if !layer.paint.is_empty() {
        h.update(b"paint");
        // Serialised straight into the hasher (it is an `io::Write`): the same
        // bytes `to_string` built, with no intermediate String per layer per
        // frame key. Serialising plain data cannot fail.
        let _ = serde_json::to_writer(&mut *h, &layer.paint);
    }

    // Puppet: the block warps the layer's own pixels at the same seam paint and
    // masks act on, so it is content in exactly the way they are — unlike
    // Volume and Pan, which are sound and stay out of a picture's name
    // (docs/impl/puppet.md §2.5).
    //
    // The pins' **evaluated** values go in beside the serialised block, for the
    // reason an animated mask's shape does: a keyframed pin serialises
    // identically at every frame, and this key carries no time of its own, so
    // the stored keys alone would give every frame of a moving puppet the same
    // name and the cache would hand back the first one for the whole of
    // playback. Hashed only when the layer carries a block, so every layer
    // nobody has pinned — which is nearly all of them — keeps the name it had.
    puppet_key::feed_puppet(h, layer, lt);

    // Masks: static paths are plain data, so the serialised list names them.
    //
    // A *keyframed* path serialises identically at every frame, and this key
    // deliberately carries no time of its own (see the module header: no
    // timeline position), so the stored keys alone would give every frame of an
    // animated mask the same name — the mask would sit still through playback
    // while the cache handed back the first frame it drew. The evaluated shape
    // is therefore fed as well, at the layer's own local time. Only for masks
    // that are actually animated: an unanimated mask must keep the exact name it
    // already had, or every frame every existing project has banked is retired.
    if layer.masks.is_empty() {
        h.update(b"nomask");
    } else {
        h.update(b"masks");
        let _ = serde_json::to_writer(&mut *h, &layer.masks);
        for mask in layer.masks.iter().filter(|m| m.path_is_animated()) {
            h.update(b"maskpath");
            let path = mask.path_at(lt);
            for v in &path.vertices {
                for c in [
                    v.pos.0,
                    v.pos.1,
                    v.tan_in.0,
                    v.tan_in.1,
                    v.tan_out.0,
                    v.tan_out.1,
                ] {
                    feed_f64(h, c);
                }
            }
            h.update(&[u8::from(path.closed)]);
        }
        // The same argument, for the same reason, about the three numbers a
        // mask can now animate: a keyed opacity serialises identically
        // at every frame, so without its evaluated value here the mask would
        // hold one opacity for the whole of playback. Fed only when the
        // property actually holds keys, so a still mask keeps the exact name it
        // already had and nothing banked is retired.
        for mask in &layer.masks {
            for property in [&mask.opacity, &mask.feather, &mask.expansion] {
                if matches!(property.animation, lumit_core::anim::Animation::Static(_)) {
                    continue;
                }
                h.update(b"maskvalue");
                feed_f64(h, property.value_at(lt));
            }
        }
    }

    // Matte: the matte source's content at this time, plus the mode flags.
    // The source layer's own visibility is irrelevant (mattes render alone).
    match &layer.matte {
        None => {
            h.update(b"nomatte");
        }
        Some(mr) => match comp.layers.iter().find(|l| l.id == mr.layer) {
            None => {
                h.update(b"nomatte"); // dangling ref degrades to no matte
            }
            Some(src) => {
                h.update(b"matte");
                h.update(&[
                    u8::from(matches!(mr.channel, MatteChannel::Luma)),
                    u8::from(mr.inverted),
                    // The three-way source mode: switching None / Masks /
                    // Effects and masks must retire stale frames, so the mode
                    // discriminant joins the key (replacing the older bool byte).
                    mr.source.key_byte(),
                ]);
                let mlt = clocks.local_time(src, t);
                feed_source(h, doc, comp, src, mlt, t, quality, stamper, visited)?;
                let mtr = &src.transform;
                for v in [
                    mtr.position_x.value_at(mlt),
                    mtr.position_y.value_at(mlt),
                    mtr.position_z.value_at(mlt),
                    mtr.anchor_x.value_at(mlt),
                    mtr.anchor_y.value_at(mlt),
                    mtr.scale_x.value_at(mlt),
                    mtr.scale_y.value_at(mlt),
                    mtr.rotation.value_at(mlt),
                    mtr.rotation_x.value_at(mlt),
                    mtr.rotation_y.value_at(mlt),
                    mtr.opacity.value_at(mlt),
                ] {
                    feed_f64(h, v);
                }
                feed_depth(h, mtr, mlt, &|p| p.value_at(mlt));
                h.update(&[u8::from(src.switches.three_d)]);
                // Effects-and-masks matte: the matte gates by the
                // source's *processed* pixels, so the source's own effect stack
                // is content — fold it into the key at the source's local time,
                // the same way the source's own draw would. None / Masks leave
                // the key untouched (a bypassed source stack too).
                if mr.source.folds_effects() {
                    // false: the matte render runs the source's stack with no
                    // layer-inputs (v1), so the source's own layer-input refs
                    // are passthrough — don't fold them, matching the render.
                    feed_effect_stack(
                        h,
                        src.switches.fx,
                        &src.effects,
                        Some((src, t)),
                        comp,
                        doc,
                        t,
                        mlt,
                        quality,
                        stamper,
                        visited,
                        false,
                    )?;
                    feed_effect_stack(
                        h,
                        src.switches.fx,
                        &src.styles,
                        Some((src, t)),
                        comp,
                        doc,
                        t,
                        mlt,
                        quality,
                        stamper,
                        visited,
                        false,
                    )?;
                }
            }
        },
    }
    Some(())
}
