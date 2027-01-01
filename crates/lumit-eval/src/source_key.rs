use super::*;

#[allow(clippy::too_many_arguments)] // one hasher walk; bundling would hide it
pub(super) fn feed_source(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    // The comp the layer sits in — the expression context a text layer's words
    // may be resolved through, so the key hashes the line the rasteriser will
    // actually draw.
    owner: &Composition,
    layer: &lumit_core::model::Layer,
    lt: f64,
    comp_time: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    // The comp's own rate, which is what a flow conform rate is judged against.
    // Read from the comp the caller passes rather than carried as a parameter
    // of its own: one fewer thing two call paths can disagree about.
    let comp_fps = owner.drawn_rate().fps();
    let own = lumit_core::group::retime::GroupClocks::new(owner).comp_time(layer.id, comp_time);
    match &layer.kind {
        // The adjustment switch sets the layer's own source aside, so
        // the frame's name must not mention it: a footage layer switched on
        // and off again would otherwise be served the frame it rendered before
        // the switch. It names itself exactly as the Adjustment kind below
        // does — the same tag on purpose, because the two render alike.
        _ if layer.adjustment => {
            h.update(b"adjust");
            if let LayerKind::Sequence { clips } = &layer.kind {
                let picture = lumit_core::sequence::shown_at(clips, lt);
                if let Some((coverage, _, time)) =
                    lumit_core::sequence::effect_stack::adjustment_coverage(doc, Some(picture), lt)
                {
                    if !key_memo::seen(visited, &coverage.id) {
                        visited.push(coverage.id);
                        let key = comp_key_visited(doc, coverage, time, quality, stamper, visited);
                        visited.pop();
                        h.update(&key?.0.to_le_bytes());
                    }
                }
            }
        }
        LayerKind::Footage { item } => {
            // The retime maps local time → source time; the cache key must key
            // the RETIMED source frame, so two different ramps never collide.
            let source_time = layer.source_time_at(lt);
            // Decided before the stamp, because a flow layer decodes natively
            // and the identity embeds the width it was decoded at.
            let effective = flow_effective_at(
                &layer.interpolation,
                || layer.speed_at(lt),
                *item,
                lt,
                comp_fps,
                stamper,
            );
            let native = wants_flow(layer, effective);
            let (identity, frame) = stamper.stamp_layer(*item, source_time, native, layer)?;
            h.update(b"footage/");
            h.update(identity.as_bytes());
            h.update(&frame.to_le_bytes());
            feed_roto(h, layer, frame, stamper);
            feed_planes(h, layer, frame, stamper);
            // A non-Nearest interpolation policy synthesises different
            // in-between pixels (blend/flow), so it is content. Nearest
            // shows exactly the stamped frame — pixel-identical to no retime —
            // so it hashes nothing and those keys stay shared.
            //
            // The synthesised image depends on the *sub-frame position*, not
            // just the nearest integer frame: a flow ramp from source frame 39
            // to 40 crosses every fraction in between, and each fraction is a
            // different morph. `stamp` returns only the integer frame, so
            // without also hashing `source_time` every fraction across an
            // integer span collides onto one key and the cache holds a single
            // frame per span (the "flow only changes once in the middle" bug).
            // Hashing the exact retimed time keys each fraction distinctly;
            // identical times reuse, so it never over-renders a truly repeated
            // position.
            {
                // Flow that cannot help renders as plain Nearest, and
                // that must be what the key says: otherwise a flow layer on a
                // 100%-or-faster stretch would hash its sub-frame position and
                // re-render frames identical to ones it already holds.
                let interpolation = effective;
                if !matches!(interpolation, lumit_core::retime::Interpolation::Nearest) {
                    // The policy and, under Flow, every parameter that shapes
                    // the synthesised picture — including the conform rate,
                    // which synthesises from different source frames at the
                    // same source time.
                    feed_interp(h, interpolation, lt, stamper);
                    feed_f64(h, source_time);
                }
            }
        }
        LayerKind::Solid { def } => match doc.solid(*def) {
            None => {
                h.update(b"nosolid"); // deleted def renders as nothing
            }
            Some(sd) => {
                h.update(b"solid/");
                for c in solid_colour(doc, owner, layer, sd.colour, (lt, own)).0 {
                    h.update(&c.to_le_bytes());
                }
                h.update(&sd.width.to_le_bytes());
                h.update(&sd.height.to_le_bytes());
            }
        },
        LayerKind::Text { document } => {
            h.update(b"text/");
            // The *resolved* line, not the stored one: an expression-driven
            // caption says something different at every frame, and hashing the
            // stored text would key them all the same and freeze the first
            // frame it rendered on screen for the rest of the comp.
            let context = Arc::new(ExpressionContext {
                document: doc.clone(),
                comp: Some(owner.id),
                layer: Some(layer.id),
                comp_time: own,
                current_depth: 0,
                inputs: None,
            });
            let shades = context.clone();
            let blend = document.resolved_blend(&context);
            let (line, spoken, [x, y]) = lumit_core::captions::show::spoken(document, context);
            h.update(line.as_bytes());
            h.update(&[0]); // length delimiter: text then size never collide

            // A fade between keyed words is a new picture at every frame. A held
            // span feeds nothing here and keeps one key.
            if let Some((other, weight)) = &blend {
                h.update(b"xfade/");
                h.update(other.as_bytes());
                h.update(&[0]);
                h.update(&weight.to_le_bytes());
            }

            // A font from the library names the files it was drawn from.
            let style = &document.style;
            if let Some(font) = stamper.font_identity(&style.family, &style.face) {
                h.update(b"libfont/");
                h.update(&font);
            }
            if let Some(font) = stamper.emoji_identity(&style.emoji_family) {
                h.update(b"emojifont/");
                h.update(&font);
            }
            feed_f64(h, document.size);
            let fill = layer.shaded(document.fill, &|p| {
                p.value_at_with_context(lt, shades.clone())
            });
            for c in fill.0 {
                h.update(&c.to_le_bytes());
            }
            if !layer.own_colour_is_plain() {
                h.update(b"fillstart/");
                for c in layer.shaded(document.fill, &|p| p.value_at(0.0)).0 {
                    h.update(&c.to_le_bytes());
                }
            }
            // The style and the paragraph, once there is one. An unstyled
            // layer feeds nothing here and keeps the key it has always had.
            if !document.style.is_default() {
                h.update(b"style/");
                h.update(&document.style.key_bytes());
                h.update(&[0]);
            }
            if !document.paragraph.is_default() {
                h.update(b"paragraph/");
                h.update(&document.paragraph.key_bytes());
                h.update(&[0]);
            }
            // Text on a path: which mask it is, how far the line has been
            // slid along it, and the mask's own shape. The layer's own mask
            // walk feeds the shape too, but not when the layer is hidden or
            // is only read by another layer's effect, and Text to points
            // reads a hidden one. Without it here, moving the path left the
            // points where they were.
            if let Some(path) = document.path {
                h.update(b"onpath/");
                h.update(path.as_bytes());
                feed_f64(h, document.path_offset.value_at(lt));
                if let Some(mask) = layer.masks.iter().find(|mask| mask.id == path) {
                    let shape = mask.path_at(lt);
                    for v in &shape.vertices {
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
                    h.update(&[u8::from(shape.closed)]);
                }
            }
            // Text animators. What is fed is what actually reaches the
            // picture — each letter's resolved push, turn, size, opacity, tint
            // and box — rather than the animators' settings: two different
            // selectors that happen to move the same letters the same way draw
            // the same frame and may share it, and a swept range keys per frame
            // because its weights change per frame. A layer with no animators
            // feeds nothing at all and keeps the key it has always had.
            // A caption moved off where the layer puts it, resolved with its
            // words above. One that is not feeds nothing.
            if x != 0.0 || y != 0.0 {
                h.update(b"moved/");
                feed_f64(h, x);
                feed_f64(h, y);
            }
            // A Proximity selector's letters are weighed against where its
            // target is now, so a target dragged across the words keys each
            // frame apart.
            // During a fade the other word's letters reach the picture too.
            let words = std::iter::once(line.as_ref()).chain(blend.as_ref().map(|b| b.0.as_ref()));
            for x in words.flat_map(|words| {
                lumit_core::text::ports::layer_glyph_xforms(
                    doc,
                    owner,
                    layer,
                    document,
                    words,
                    (own, comp_time),
                    &spoken,
                )
            }) {
                h.update(&x.key_bytes());
            }
        }
        LayerKind::Precomp { comp } => {
            if crate::key_memo::seen(visited, comp) {
                h.update(b"cycle"); // renders as nothing, matches the pipeline
                return Some(());
            }
            let Some(nested) = doc.comp(*comp) else {
                h.update(b"nocomp");
                return Some(());
            };
            // A copy of a graphics template plays the document its own
            // values make, and is named from that document. So two copies
            // with two values are two names, two with the same values share
            // one, and nothing of the values is fed beside it.
            let placed =
                lumit_core::template::placed::for_layer(doc, owner, layer, lt, comp_time, None);
            let doc = placed.as_ref().unwrap_or(doc);
            let nested = doc.comp(*comp).unwrap_or(nested);
            // The nested comp is named on its own and the parent
            // folds in that 16-byte name rather than the nested walk itself.
            // The parent's semantics are unchanged — an edit inside still
            // renames every frame that shows it — but the nested frame now
            // has a key of its own, the one the renderer caches its texture
            // under, and that key is the same whichever parent asks for it.
            h.update(b"precomp/");
            // The Retime map (docs/impl/node-graph-comp.md §5.6): the moment
            // of the nested comp this layer shows, which is the moment the
            // render evaluates. The map itself feeds no byte of its own - two
            // layer times that land on one source time are one picture and
            // share one name - and an un-retimed Precomp keeps the name it had.
            //
            // On Flow between two frames the picture is made from both, so
            // both are named, with how far along and the Flow settings.
            let pair = crate::moments::flow_pair(layer, nested, (lt, comp_fps), visited);
            let st = pair.map_or_else(
                || lumit_core::model::nested_source_time(layer, nested, lt),
                |(a, _, _)| a,
            );
            visited.push(*comp);
            let r = comp_key_visited(doc, nested, st, quality, stamper, visited);
            let then = pair.map(|(_, b, phase)| {
                let r = comp_key_visited(doc, nested, b, quality, stamper, visited);
                (r, phase)
            });
            visited.pop();
            h.update(&r?.0.to_le_bytes());
            if let Some((r, phase)) = then {
                h.update(b"flow/");
                h.update(&r?.0.to_le_bytes());
                feed_interp(h, &layer.interpolation, lt, stamper);
                feed_f64(h, f64::from(phase));
            }
            // What an analysis filed for this layer, named by the nested
            // comp's own frame as a footage layer's is by the file's. Nothing
            // for a layer with no such effect, so its name stays what it was.
            let frame = lumit_core::model::nested_source_frame(layer, nested, lt);
            let frame = u64::try_from(frame).unwrap_or(0);
            feed_roto(h, layer, frame, stamper);
            feed_planes(h, layer, frame, stamper);
            // **A placed node graph's own Input values** (§5.3). The comp's
            // key above is the graph on its own defaults; what this layer
            // hands it is content beside it. Fed with the layer, so its driver
            // wires and their clock are folded too and a driven value cannot
            // hold the frame's name still.
            if let Some(inputs) = layer
                .graph_inputs
                .as_ref()
                .filter(|i| lumit_core::fx::effects::template::comp_of(i).is_none())
            {
                h.update(b"graph-inputs/");
                // With the comp it names on the chain, so the fold does not
                // walk that comp's key a second time: it is the sixteen bytes
                // just written.
                visited.push(*comp);
                let fed = feed_effect_stack(
                    h,
                    true,
                    std::slice::from_ref(inputs),
                    Some((layer, own)),
                    owner,
                    doc,
                    comp_time,
                    lt,
                    quality,
                    stamper,
                    visited,
                    true,
                );
                let fed = fed.and_then(|()| {
                    let on = ((owner, Some(layer)), inputs);
                    let times = (comp_time, st);
                    let own = (doc, nested);
                    crate::graph_time_key::feed_placed(
                        h, own.0, own.1, on, times, quality, stamper, visited,
                    )
                });
                visited.pop();
                fed?;
            }
        }
        LayerKind::Camera { .. } => {
            h.update(b"camera"); // draws nothing; pose is hashed at comp level
        }
        LayerKind::Light { light } => {
            // Nothing drawn, but the Lens flare's Lights mode reads what it *is*.
            h.update(b"light");
            if let Ok(json) = serde_json::to_vec(light) {
                h.update(&json);
            }
        }
        LayerKind::Model { .. } => {
            model::feed(h, doc, owner, layer, comp_time, quality, stamper, visited)?;
        }
        LayerKind::Mesh { shape } => model::feed_shape(h, *shape),
        LayerKind::Sequence { clips } => {
            use lumit_core::sequence::{Clip, ClipSource, Shown};
            let mut feed_clip = |h: &mut blake3::Hasher, clip: &Clip| -> Option<()> {
                overlap_key::placement(h, clip);
                let st = clip.held_source_time(lt);
                match clip.source {
                    ClipSource::Footage(item) => {
                        let seq_interp = flow_effective_at(
                            &clip.interpolation,
                            || clip.speed_at(lt),
                            item,
                            lt,
                            comp_fps,
                            stamper,
                        );
                        let native = wants_flow(layer, seq_interp);
                        let (identity, frame) = stamper.stamp_layer(item, st, native, layer)?;
                        h.update(b"seq-footage/");
                        h.update(identity.as_bytes());
                        h.update(&frame.to_le_bytes());
                        feed_roto(h, layer, frame, stamper);
                        feed_planes(h, layer, frame, stamper);
                        // Gated exactly as the Footage case: flow that cannot
                        // help keys as the Nearest it renders as. The
                        // clip's own retime supplied the speed, since a
                        // Sequence layer's clips each carry their own.
                        if !matches!(seq_interp, lumit_core::retime::Interpolation::Nearest) {
                            // The sub-frame position is content under blend/flow
                            // (see the Footage case above). The flow
                            // params — conform rate included — ride along, read
                            // at the clip's layer-local time like the footage
                            // case.
                            feed_interp(h, seq_interp, lt, stamper);
                            feed_f64(h, st);
                        }
                    }
                    ClipSource::Solid(def) => feed_solid(h, doc, (owner, layer), def, (lt, own)),
                    ClipSource::Adjustment => {
                        h.update(b"adjustment-clip");
                    }
                    ClipSource::Comp(comp) => {
                        if crate::key_memo::seen(visited, &comp) {
                            h.update(b"cycle");
                            return Some(());
                        }
                        // A multicam clip is named by its comp seen through
                        // its angle, so each angle caches as its own picture.
                        // A clip that is a copy of a graphics template plays
                        // the document its own values make, as a Precomp
                        // layer's copy does.
                        let placed = lumit_core::template::placed::for_clip(
                            doc, owner, layer, clip, lt, comp_time,
                        );
                        let doc = placed.as_ref().unwrap_or(doc);
                        let Some(nested) = lumit_core::multicam::nested_for(doc, clip) else {
                            h.update(b"nocomp");
                            return Some(());
                        };
                        // The nested comp's own name at the moment the clip
                        // shows, as a Precomp layer folds its comp's: the
                        // name the renderer keeps that frame's texture under,
                        // which moves with anything inside the comp. Not the
                        // `seq-comp/` this fed before a composition clip drew
                        // a picture, so a frame kept from then, with the clip
                        // missing from it, is not served under this name.
                        h.update(b"seq-nested/");
                        visited.push(comp);
                        let r = comp_key_visited(
                            doc,
                            &nested,
                            clip.nested_time(&nested, lt),
                            quality,
                            stamper,
                            visited,
                        );
                        visited.pop();
                        h.update(&r?.0.to_le_bytes());
                    }
                }
                Some(())
            };
            // A gap is transparent. One whole clip is named by its own bytes
            // and nothing else, the name it had before a picture row could
            // fade, so every frame cached under it is still found. A fade
            // and a dissolve are other pictures and carry the gain, and a
            // dissolve both clips (`lumit_core::sequence::shown_at`).
            match lumit_core::sequence::shown_at(clips, lt) {
                Shown::Nothing => {
                    h.update(b"gap");
                }
                Shown::One { clip, gain } => {
                    if gain < 1.0 {
                        h.update(b"seq-fade/");
                        feed_f64(h, gain);
                    }
                    feed_clip(h, clip)?;
                }
                shown @ Shown::Two {
                    outgoing, incoming, ..
                } => {
                    overlap_key::feed_overlap(h, doc, layer, shown, lt);
                    feed_clip(h, outgoing)?;
                    feed_clip(h, incoming)?;
                }
            }
        }
        LayerKind::Adjustment => {
            // No source of its own; its live effect stack, masks, transform
            // and opacity — the staging inputs (docs/06 §1.5) — are all
            // hashed at the layer level like any other layer's.
            h.update(b"adjust");
        }
        LayerKind::Shape { contents } => {
            // The art *is* the layer, so the art is what the key hashes: a
            // moved vertex or a recoloured fill must retire the cached frames
            // that drew the old one. Serialised rather than hashed field by
            // field, so a new field on a shape item cannot quietly stop
            // counting. Read at this time, as the renderer draws it, or a
            // keyed or expression-driven shape has one name for every frame.
            let context = Arc::new(ExpressionContext {
                document: doc.clone(),
                comp: Some(owner.id),
                layer: Some(layer.id),
                comp_time: own,
                current_depth: 0,
                inputs: None,
            });
            if lumit_core::reactions::shapes::drives(layer) {
                super::effect_key::feed_effect_stack(
                    h,
                    true,
                    &[],
                    Some((layer, own)),
                    owner,
                    doc,
                    comp_time,
                    lt,
                    quality,
                    stamper,
                    visited,
                    true,
                )?;
            }
            h.update(b"shape/");
            if let Some(json) = lumit_core::shape::static_json(contents, &context) {
                h.update(&json);
            } else {
                let (contents, origin) =
                    lumit_core::shape::pen::contents_drawn(contents, (lt, comp_time), &context);
                if let Ok(json) = serde_json::to_vec(&*contents) {
                    h.update(&json);
                }
                if let Some((x, y)) = origin {
                    h.update(&x.to_bits().to_le_bytes());
                    h.update(&y.to_bits().to_le_bytes());
                }
            }
        }
        LayerKind::Null => {
            // No source of its own and no pixels. Only its transform matters,
            // and the caller hashes that at the layer level like every other
            // layer's — which is what makes moving a Null retire the cached
            // frames of the layers parented to it.
            h.update(b"null");
        }
    }
    Some(())
}

/// Whether this layer needs its source measured for optical flow at all — the
/// retime Flow option engaging, or a live flow-consuming effect (Fast motion
/// blur, Datamosh) asking for a field.
///
/// Such a layer decodes at native width whatever the preview tier says.
/// The rule is deliberately "whoever asks", not "the retime option only": flow
/// measured on a shrunk decode is a *different measurement*, not the same one
/// smaller, and a preview that quietly measures differently from the export is
/// the exact fault this rule exists to remove. Making it uniform is also what
/// lets the two consumers share one cached field — they ask for the same frame
/// pair at the same resolution, so they get the same answer once.
pub(super) fn wants_flow(
    layer: &lumit_core::model::Layer,
    interpolation: &lumit_core::retime::Interpolation,
) -> bool {
    matches!(interpolation, lumit_core::retime::Interpolation::Flow(_))
        || !lumit_core::fx::temporal::stack_flow_neighbours(&layer.effects, layer.switches.fx)
            .is_empty()
}

/// The policy as it will actually render: `Flow` whose engagement gate declines
/// at this moment is the `Nearest` it degrades to, so it keys like one.
///
/// Returns a borrowed policy in the common case (nothing to decide) and the
/// `Nearest` constant when the gate declines. An unknown source rate keeps the
/// policy as written — over-keying costs a cache miss, under-keying shows a
/// stale picture, and only one of those is a bug.
fn flow_effective_at<'a>(
    interpolation: &'a lumit_core::retime::Interpolation,
    speed: impl FnOnce() -> f64,
    item: Uuid,
    lt: f64,
    comp_fps: f64,
    stamper: &dyn SourceStamper,
) -> &'a lumit_core::retime::Interpolation {
    const NEAREST: lumit_core::retime::Interpolation = lumit_core::retime::Interpolation::Nearest;
    let lumit_core::retime::Interpolation::Flow(p) = interpolation else {
        return interpolation;
    };
    let Some(native) = stamper.source_fps(item) else {
        return interpolation;
    };
    if p.engages(p.read_fps_at(lt, native), comp_fps, speed()) {
        interpolation
    } else {
        &NEAREST
    }
}

/// Feed a frame-interpolation policy into the key: a stable one-byte tag
/// (never reuse a value), and for Flow every parameter that changes the
/// synthesised picture.
///
/// All of them do. Resolution and vector detail change the measurement,
/// smoothness changes the field, occlusion handling and the fallback change
/// what synthesis does with it, and the HUD guard changes which pixels get
/// synthesised at all — so two frames that agree on everything else but differ
/// in one knob are different pictures and must not share a name. `always` is in
/// here too, because forcing flow on where the gate would have declined it is
/// the difference between a synthesised frame and a plain nearest one. The
/// conform rate is read at `lt` and hashed as the value it takes there,
/// so an animated rate keys each frame along the ramp distinctly.
///
/// The **Roto brush's per-frame stamp** (docs/impl/roto.md §5).
///
/// A frame drawn through a propagated matte is drawn with a picture the document
/// does not contain — the matte is derived from the strokes and kept outside the
/// project — so a key made from the parameters alone would name two different
/// pictures the same, and the frame banked before a correction would be served
/// after it.
///
/// The stroke *table* must not go in whole: hashing it would rename every cached
/// frame in the shot each time one correction was made. What goes in is the
/// frame's own **chain hash** — the settings, the base, and exactly the strokes
/// between the base and this frame on this frame's side — so a stroke edit
/// retires precisely the frames it spoiled. `lumit-eval` still does not know
/// what a matte is; [`lumit_core::roto`] answers, from the document alone.
///
/// Emits nothing for a layer with no stroked Roto brush on it, which is every
/// layer of every project written before this existed.
///
/// Every brush carries one more term, from the host: what the run holds at
/// this frame, since a propagation landing changes the picture and no row of
/// the document. A brush whose seed row says **Segment** also carries which
/// pack read the base frame (docs/impl/addons.md §7).
pub(super) fn feed_roto(
    h: &mut blake3::Hasher,
    layer: &lumit_core::model::Layer,
    frame: u64,
    stamper: &dyn SourceStamper,
) {
    if !layer.switches.fx {
        return;
    }
    let frame = i64::try_from(frame).unwrap_or(i64::MAX);
    for fx in lumit_core::roto::brushes(&layer.effects) {
        feed_brush(h, fx, frame, stamper);
    }
}

fn feed_brush(
    h: &mut blake3::Hasher,
    fx: &lumit_core::model::EffectInstance,
    frame: i64,
    stamper: &dyn SourceStamper,
) {
    if let Some(chain) = lumit_core::roto::frame_stamp(fx, frame) {
        h.update(b"roto/");
        h.update(&chain);
        let segments = lumit_core::roto::RotoSettings::of(fx).segments();
        if let Some(identity) = stamper.roto_identity(fx.id, frame, segments) {
            h.update(&identity);
        }
    }
}

/// The **planes tier's per-frame stamp** (docs/impl/addons.md §6.1), beside
/// [`feed_roto`] and for its reason.
///
/// A frame drawn through a plane of depth is drawn with a picture the document
/// does not contain, so a key made from the rows alone would name two different
/// pictures the same. Two things decide the plane and both go in: the rows the
/// analysis reads, from the document alone
/// ([`lumit_core::planes::frame_stamp`]), and which pack read the frames, from
/// the host, because that is a fact about the machine. A pack installed or
/// updated therefore renames exactly the frames drawn through it and nothing
/// else.
///
/// Emits nothing for a layer with no such effect, which is every layer of every
/// project written before this existed.
pub(super) fn feed_planes(
    h: &mut blake3::Hasher,
    layer: &lumit_core::model::Layer,
    frame: u64,
    stamper: &dyn SourceStamper,
) {
    if !layer.switches.fx {
        return;
    }
    let frame = i64::try_from(frame).unwrap_or(i64::MAX);
    for fx in lumit_core::planes::analyses(&layer.effects) {
        feed_plane(h, fx, frame, stamper);
    }
}

fn feed_plane(
    h: &mut blake3::Hasher,
    fx: &lumit_core::model::EffectInstance,
    frame: i64,
    stamper: &dyn SourceStamper,
) {
    let (Some(task), Some(stamp)) = (
        lumit_core::planes::task_of(fx),
        lumit_core::planes::frame_stamp(fx, frame),
    ) else {
        return;
    };
    h.update(b"planes/");
    h.update(&stamp);
    if let Some(identity) = stamper.planes_identity(task, fx.id) {
        h.update(&identity);
    }
}

/// The stamps of what a background analysis filed for a node graph's boxes
/// (docs/impl/roto.md §5, docs/impl/addons.md §6.1).
///
/// A Roto brush or a planes-tier box draws through a picture the document does
/// not contain, exactly as it does on a layer, so the frame's name needs the
/// same two terms. What differs is whose frames they describe: a box has no
/// layer, so it reads the footage its picture comes from
/// ([`lumit_core::comp_graph::CompGraph::read_behind`]), and the stamp is made
/// at that footage's source frame.
///
/// Emits nothing for a graph with no such box, which is every graph written
/// before this existed.
pub(super) fn feed_graph_analyses(
    h: &mut blake3::Hasher,
    doc: &Document,
    comp: &Composition,
    graph: &lumit_core::comp_graph::CompGraph,
    t: f64,
    stamper: &dyn SourceStamper,
) {
    for (fx, read, item) in graph.analysis_boxes() {
        let Some(layer) = doc
            .item(item)
            .and_then(|i| lumit_core::comp_graph::read_layer(read, i, comp))
        else {
            continue;
        };
        if !matches!(layer.kind, LayerKind::Footage { .. }) {
            continue;
        }
        // Unprobed media has no frame to name yet; the Read's own arm has
        // already made the whole key unknowable in that case.
        let Some((_, frame)) = stamper.stamp(item, layer.source_time_at(t), false) else {
            continue;
        };
        let frame = i64::try_from(frame).unwrap_or(i64::MAX);
        feed_brush(h, fx, frame, stamper);
        feed_plane(h, fx, frame, stamper);
    }
}

/// Callers hash the sub-frame `source_time` *after* this.
pub(super) fn feed_interp(
    h: &mut blake3::Hasher,
    i: &lumit_core::retime::Interpolation,
    lt: f64,
    stamper: &dyn SourceStamper,
) {
    use lumit_core::retime::Interpolation;
    match i {
        Interpolation::Nearest => {
            h.update(&[1]);
        }
        Interpolation::Blend => {
            h.update(&[2]);
        }
        Interpolation::Flow(p) => {
            // Tag 3 was half-res flow and 4 full-res flow before the params
            // existed; both are retired rather than reused, and the
            // fixed-width block that follows makes a new Flow key strictly
            // longer than either, so no old key can be re-addressed.
            h.update(&[5]);
            h.update(&[
                p.resolution.code() as u8,
                p.detail.code() as u8,
                p.occlusion.code() as u8,
                p.fallback.code() as u8,
                u8::from(p.hud_guard),
                u8::from(p.always),
                // Which engine paints the frame, which is the algorithm
                // version byte docs/04 §11.7 asks for: two engines never share
                // a comp frame name.
                p.engine.code() as u8,
            ]);
            // And, for a model engine, which model. The pack is not in the
            // document, so it comes from the host; nothing installed folds
            // nothing, which is honest because that layer previews with the
            // built-in engine (docs/impl/addons.md §6.3).
            if p.engine == lumit_core::retime::FlowEngineChoice::Rife {
                if let Some(identity) = stamper.synthesis_identity() {
                    h.update(b"synth/");
                    h.update(&identity);
                }
            }
            feed_f64(h, p.smoothness);
            if let Some(fps) = p.input_fps_at(lt) {
                h.update(b"conform");
                feed_f64(h, fps);
            }
        }
    };
}

pub(super) fn feed_placement(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    lt: f64,
    comp_time: f64,
) {
    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp.id),
        layer: Some(layer.id),
        comp_time,
        current_depth: 0,
        inputs: None,
    });
    let read = |p: &lumit_core::anim::Property| p.value_at_with_context(lt, context.clone());
    let tr = &layer.transform;
    for p in [
        &tr.position_x,
        &tr.position_y,
        &tr.position_z,
        &tr.anchor_x,
        &tr.anchor_y,
        &tr.scale_x,
        &tr.scale_y,
        &tr.rotation,
        &tr.rotation_x,
        &tr.rotation_y,
        &tr.opacity,
    ] {
        feed_f64(h, read(p));
    }
    feed_depth(h, tr, lt, &read);
    let _on = lumit_core::expression::OnLayer::at(context.clone(), lt);
    let (dx, dy) = lumit_core::model::art_shift(layer, lt);
    if (dx, dy) != (0.0, 0.0) {
        h.update(b"art-shift/");
        feed_f64(h, dx);
        feed_f64(h, dy);
    }
}

/// A layer's Orientation, Anchor Z and Scale Z at layer time `lt`, each read
/// by `read`, and the order its rotations turn in. Hashed only once one of
/// them is off its default, so every key from before they existed stays
/// valid.
pub(super) fn feed_depth(
    h: &mut blake3::Hasher,
    tr: &lumit_core::model::TransformGroup,
    lt: f64,
    read: &dyn Fn(&lumit_core::anim::Property) -> f64,
) {
    orient::feed(h, tr, lt, read);
    let (x, y, z) = tr.orientation_at(lt, read);
    let values = [x, y, z, read(&tr.anchor_z), read(&tr.scale_z)];
    if values != [0.0, 0.0, 0.0, 0.0, 100.0] || tr.after_effects_order {
        h.update(if tr.after_effects_order {
            b"depth-ae/"
        } else {
            b"depth/"
        });
        for v in values {
            feed_f64(h, v);
        }
    }
}

fn solid_colour(
    doc: &Arc<Document>,
    owner: &Composition,
    layer: &lumit_core::model::Layer,
    base: lumit_core::model::LinearColour,
    (lt, comp_time): (f64, f64),
) -> lumit_core::model::LinearColour {
    if layer.own_colour_is_plain() {
        return base;
    }
    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(owner.id),
        layer: Some(layer.id),
        comp_time,
        current_depth: 0,
        inputs: None,
    });
    layer.clip_colour(doc, base, &|p| p.value_at_with_context(lt, context.clone()))
}

pub(super) fn feed_solid(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    (owner, layer): (&Composition, &lumit_core::model::Layer),
    def: uuid::Uuid,
    times: (f64, f64),
) {
    h.update(b"seq-solid/");
    match doc.solid(def) {
        Some(sd) => {
            for ch in solid_colour(doc, owner, layer, sd.colour, times).0 {
                h.update(&ch.to_le_bytes());
            }
            h.update(&sd.width.to_le_bytes());
            h.update(&sd.height.to_le_bytes());
        }
        None => {
            h.update(b"nosolid");
        }
    }
}
