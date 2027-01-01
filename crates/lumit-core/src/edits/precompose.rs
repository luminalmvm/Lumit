use lumit_core::model::{Layer, LayerKind, ProjectItem};
use lumit_core::ops::{AutoFolderKind, Op, OpError};
use lumit_core::time::{CompTime, Rational};
use uuid::Uuid;

use super::{
    base_layer, centred_transform, ensure_auto_folder_ops, file_into_folder_op, link_copies,
    precompose_group::{GroupPack, Nested},
    repoint_effects, solo_on_arrival, Precompose,
};

fn local(layer: &Layer, t: CompTime) -> Result<Rational, OpError> {
    let local = t.0.checked_sub(layer.start_offset.0);
    local.map_err(|_| OpError::InvalidSpan)
}

fn shared<T: PartialEq>(packed: &[Layer], of: impl Fn(&Layer) -> T) -> Option<T> {
    let mut heard = packed.iter().filter(|l| {
        !matches!(
            l.kind,
            LayerKind::Camera { .. } | LayerKind::Light { .. } | LayerKind::Text { .. }
        )
    });
    let first = of(heard.next()?);
    heard.all(|l| of(l) == first).then_some(first)
}

fn art_reach(
    comp: &lumit_core::model::Composition,
    layer: &Layer,
    length: lumit_core::time::Duration,
    lead: Rational,
) -> Option<(u32, u32)> {
    const MOST_LOOKS: usize = 2000;
    let LayerKind::Shape { contents } = &layer.kind else {
        return None;
    };
    let bounds = |t: f64| {
        let _on = lumit_core::expression::OnLayer::of(layer, t);
        lumit_core::shape::contents_bounds(contents, t)
    };
    let (left, top, ..) = bounds(0.0)?;
    let fps = comp.frame_rate.fps();
    let frames = (length.0.to_f64() * fps).ceil() as usize;
    let (w, h) = (0..=frames)
        .step_by((frames / MOST_LOOKS).max(1))
        .filter_map(|frame| bounds(frame as f64 / fps - lead.to_f64()))
        .fold((0.0f64, 0.0f64), |(w, h), (_, _, right, bottom)| {
            (w.max(right - left), h.max(bottom - top))
        });
    Some((w.ceil() as u32, h.ceil() as u32))
}

pub(super) fn precompose_ops(
    doc: &lumit_core::model::Document,
    comp: &lumit_core::model::Composition,
    asked: Precompose<'_>,
) -> Result<(Vec<Op>, Uuid), lumit_core::ops::OpError> {
    use lumit_core::model::{Composition, MotionBlur};
    use lumit_core::ops::OpError;

    let Precompose {
        layers: layer_ids,
        name,
        leave_attributes,
        adjust_duration,
        group,
        keep_group,
        source_length,
        source_size,
    } = asked;

    let mut group = group.map(|id| GroupPack::new(comp, id)).transpose()?;
    let (inner_groups, root_header) = match &group {
        Some(pack) if !keep_group => {
            let (groups, header) = pack.without_root()?;
            (groups, Some(header))
        }
        Some(pack) => (pack.groups(), None),
        None => (Vec::new(), None),
    };
    let leave_attributes = leave_attributes && group.is_none();

    // Read in stack order, not selection order, so the packed comp holds
    // the layers the way the timeline showed them. What is actually packed
    // is what was actually found: an id belonging to some other comp would
    // otherwise fail the batch on its way through `RemoveLayer` and lose
    // the whole precompose with it.
    let packed: Vec<Layer> = comp
        .layers
        .iter()
        .filter(|layer| {
            group.as_ref().map_or_else(
                || layer_ids.contains(&layer.id),
                |pack| pack.contains(&layer.id),
            )
        })
        .cloned()
        .collect();
    if packed.is_empty() {
        return Err(OpError::UnknownLayer);
    }
    // Leaving the attributes behind means there is one layer for them to
    // act on. Asked for a stack, the dialogue offers Move instead, and the
    // engine refuses rather than picking a layer for the user.
    if leave_attributes && packed.len() > 1 {
        return Err(OpError::UnknownLayer);
    }

    let mut nested = match group.is_none() && !comp.groups.is_empty() {
        true => Some(Nested::new(comp, &packed)?),
        false => None,
    };
    let adjust_duration =
        adjust_duration && group.is_none() && !nested.as_ref().is_some_and(Nested::keyed);

    // Every packed layer sits at or below this index, so the slot is still
    // a valid one once the batch's removals have run.
    let index = comp
        .layers
        .iter()
        .position(|l| packed.iter().any(|p| p.id == l.id))
        .unwrap_or(0);

    // The selection's own span, and the shift that brings it back to zero
    // inside the new comp. Without `adjust_duration` the shift is nothing
    // and the span is the whole comp, which is what leaves timing alone.
    let output = super::routing::boundary(comp, &packed, leave_attributes)?;
    let min_in = packed
        .iter()
        .map(|l| l.in_point)
        .min()
        .unwrap_or(CompTime::ZERO);
    let max_out = packed
        .iter()
        .map(|l| l.out_point)
        .max()
        .unwrap_or(CompTime(comp.duration.0));
    let span = max_out.delta(min_in).map_err(|_| OpError::InvalidSpan)?;
    let (duration, shift, precomp_in, precomp_out) =
        if adjust_duration && !span.0.is_zero() && !span.0.is_negative() {
            (span, min_in, min_in, max_out)
        } else {
            (
                comp.duration,
                CompTime::ZERO,
                CompTime::ZERO,
                CompTime(comp.duration.0),
            )
        };
    // Time moves as a whole: a layer's in point, out point and start
    // offset all step back by the same amount, so a packed layer plays the
    // same footage at the same moment of the Precomp layer as before.
    let back = |t: CompTime, by: CompTime| -> Result<CompTime, OpError> {
        t.sub_dur(lumit_core::time::Duration(by.0))
            .map_err(|_| OpError::InvalidSpan)
    };
    let shift_back = |t: CompTime| back(t, shift);

    let name = if name.trim().is_empty() {
        let existing = doc
            .items
            .iter()
            .filter(|i| matches!(i, ProjectItem::Composition(c) if c.name.starts_with("Pre-comp ")))
            .count();
        format!("Pre-comp {}", existing + 1)
    } else {
        name.trim().to_string()
    };

    // Attributes left behind are keyed on the layer's own clock, so the
    // Precomp layer has to keep that clock. The layer inside then starts at
    // nought and runs the whole of the new comp, which is made long enough to
    // hold all that shows. `lead` is what shows from before nought.
    let kept = packed.first().filter(|_| leave_attributes);
    let mut lead = Rational::ZERO;
    let mut duration = duration;
    if let Some(src) = kept {
        let needed = if src.retime.is_some() {
            source_length(src).unwrap_or(duration)
        } else {
            let from = local(src, src.in_point)?;
            if from.is_negative() {
                lead = Rational::ZERO
                    .checked_sub(from)
                    .map_err(|_| OpError::InvalidSpan)?;
            }
            let to = local(src, src.out_point)?.checked_add(lead);
            lumit_core::time::Duration(to.map_err(|_| OpError::InvalidSpan)?)
        };
        duration = duration.max(needed);
    }
    let own = (comp.width, comp.height);
    let (width, height) = kept.map_or(own, |src| match src.kind {
        LayerKind::Footage { .. } | LayerKind::Sequence { .. } => source_size(src).unwrap_or(own),
        LayerKind::Solid { .. } | LayerKind::Precomp { .. } => {
            let (w, h) = lumit_core::fx::builtins::picture_size(doc, comp, src);
            (w as u32, h as u32)
        }
        LayerKind::Shape { .. } | LayerKind::Text { .. } => {
            let (w, h) = art_reach(comp, src, duration, lead)
                .or_else(|| source_size(src))
                .unwrap_or(own);
            (w.min(16384).max(own.0), h.min(16384).max(own.1))
        }
        _ => own,
    });

    let mut inner_layers = Vec::with_capacity(packed.len());
    for src in &packed {
        let mut layer = src.clone();
        if leave_attributes {
            // An id of its own. The Precomp layer takes this one's, and
            // with it everything in the comp that points here: a child, a
            // matte, an effect's layer row.
            layer.id = Uuid::now_v7();
            // Stripped back to its source: the attributes are staying
            // behind on the Precomp layer, and a copy on both would apply
            // each of them twice.
            layer.transform = centred_transform(f64::from(width), f64::from(height), width, height);
            layer.effects.clear();
            layer.styles.clear();
            layer.grade_versions = None;
            layer.graph = Default::default();
            let path = match &layer.kind {
                LayerKind::Text { document } => document.path,
                _ => None,
            };
            layer.masks.retain(|mask| Some(mask.id) == path);
            for mask in &mut layer.masks {
                mask.mode = lumit_core::mask::MaskMode::None;
            }
            layer.paint.clear();
            layer.puppet = None;
            layer.volume_db = lumit_core::anim::Property::zero();
            layer.pan = lumit_core::anim::Property::zero();
            layer.automation = Default::default();
            layer.pitch_follows_speed = false;
            layer.retime = None;
            layer.blend = Default::default();
            layer.switches = Default::default();
            layer.parent = None;
            layer.tracking = Default::default();
            layer.matte = None;
            layer.adjustment = false;
            layer.audio_routes = Default::default();
            layer.duck = None;
        }
        if leave_attributes {
            layer.in_point = CompTime::ZERO;
            layer.out_point = CompTime(duration.0);
            layer.start_offset = CompTime(lead);
        } else {
            layer.in_point = shift_back(src.in_point)?;
            layer.out_point = shift_back(src.out_point)?;
            layer.start_offset = shift_back(src.start_offset)?;
        }
        super::routing::inside(&mut layer, &packed, leave_attributes);
        inner_layers.push(layer);
    }

    let ids: Vec<Uuid> = packed.iter().map(|l| l.id).collect();
    let stays = |id: Uuid| !ids.contains(&id);
    let routes = shared(&packed, |l| l.audio_routes.clone())
        .filter(|r| {
            r.output
                .into_iter()
                .chain(r.sends.iter().map(|s| s.bus))
                .all(stays)
        })
        .filter(|r| !leave_attributes && !r.is_master());
    let duck = shared(&packed, |l| l.duck)
        .flatten()
        .filter(|d| !leave_attributes && stays(d.behind));
    for layer in &mut inner_layers {
        if routes.is_some() {
            layer.audio_routes = Default::default();
        }
        if duck.is_some() {
            layer.duck = None;
        }
    }
    let (copies, copy_shift) = match kept {
        Some(src) => {
            let around = comp.layers.iter().filter(|l| l.id != src.id);
            let around: Vec<_> = around.chain(&inner_layers).cloned().collect();
            let moved: Vec<_> = inner_layers.iter().map(|l| l.id).collect();
            let shift = src.start_offset.0.checked_sub(lead);
            let shift = shift.map_err(|_| OpError::InvalidSpan)?;
            let mut copies = link_copies(&around, &moved);
            let inside = super::link_copies::clips(src).iter();
            copies.outside_ids.extend(inside.map(|c| (c.id, src.id)));
            (copies, CompTime(shift))
        }
        None => (link_copies(&comp.layers, &ids), shift),
    };
    if let Some(pack) = &group {
        pack.validate(comp, &copies)?;
    }
    for layer in &mut inner_layers {
        if let Some(copy) = layer.parent.and_then(|p| copies.inside_ids.get(&p)) {
            layer.parent = Some(*copy);
        }
        repoint_effects(layer, &copies.inside_ids);
    }
    for copy in &copies.inside {
        let mut copy = copy.clone();
        copy.in_point = back(copy.in_point, copy_shift)?;
        copy.out_point = back(copy.out_point, copy_shift)?;
        copy.start_offset = back(copy.start_offset, copy_shift)?;
        inner_layers.push(copy);
    }

    let inside = inner_layers.iter().map(|l| l.id).collect();
    for layer in &mut inner_layers {
        super::layers::link_only(layer, &inside);
    }

    let mut inner = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: if leave_attributes {
            Default::default()
        } else {
            comp.lighting
        },
        blending: if leave_attributes {
            Default::default()
        } else {
            comp.blending
        },
        sound_mix: false,
        groups: inner_groups,
        beat_grid: None,
        id: Uuid::now_v7(),
        name: name.clone(),
        width,
        height,
        frame_rate: comp.frame_rate,
        duration,
        background: comp.background,
        work_area: None,
        layers: inner_layers,
        // The comp's markers go in with the layers. They are part
        // of how the work is laid out, and a packed section that loses its
        // cues has lost the map to itself. Shifted with everything else
        // when `adjust_duration` moves time back to zero, and any that fall
        // outside the new comp's span are left behind rather than parked
        // where nothing can reach them.
        markers: comp
            .markers
            .iter()
            .filter_map(|m| {
                let time = shift_back(m.time).ok()?;
                (!time.0.is_negative() && time.0 <= duration.0).then(|| {
                    lumit_core::markers::Marker {
                        id: Uuid::now_v7(),
                        time,
                        ..m.clone()
                    }
                })
            })
            .collect(),
        motion_blur: if leave_attributes {
            MotionBlur::default()
        } else {
            comp.motion_blur
        },
        extra: serde_json::Map::new(),
    };
    if let Some(nested) = &nested {
        nested.fill(&mut inner, &copies.inside)?;
    }
    let inner_id = inner.id;

    // Comps auto-file into the Compositions folder, however they are made —
    // a precomp that landed at the project root would be the one comp the
    // habit missed.
    let (folder, mut ops) = ensure_auto_folder_ops(doc, AutoFolderKind::Compositions);
    let queued = ops
        .iter()
        .filter(|o| matches!(o, Op::AddItem { .. }))
        .count();
    ops.push(Op::AddItem {
        index: doc.items.len() + queued,
        item: Box::new(ProjectItem::Composition(inner.into())),
    });
    ops.push(file_into_folder_op(doc, folder, inner_id));

    if let Some(pack) = &mut group {
        pack.dissolve(comp.id, &mut ops)?;
    }
    if let Some(nested) = &mut nested {
        nested.dissolve(comp.id, &mut ops)?;
    }
    let gone = packed.iter().filter(|_| !leave_attributes);
    ops.extend(super::layers::let_go(comp, &gone.map(|l| l.id).collect()));
    for layer in &packed {
        ops.push(Op::RemoveLayer {
            comp: comp.id,
            layer: layer.id,
        });
    }

    let mut layer = base_layer(
        name,
        LayerKind::Precomp { comp: inner_id },
        precomp_out.0,
        if leave_attributes {
            packed[0].transform.clone()
        } else {
            centred_transform(
                f64::from(comp.width),
                f64::from(comp.height),
                comp.width,
                comp.height,
            )
        },
    );
    layer.in_point = precomp_in;
    layer.out_point = precomp_out;
    // Inner time zero is the moment the new comp starts in this one, so a
    // trimmed comp needs the offset to line the two up; an untrimmed one
    // starts at zero and needs none.
    layer.start_offset = shift;
    layer.audio_routes = output;
    if leave_attributes {
        let src = &packed[0];
        layer.effects = src.effects.clone();
        layer.styles = src.styles.clone();
        layer.grade_versions = src.grade_versions.clone();
        layer.markers = src.markers.clone();
        layer.graph = src.graph.clone();
        layer.audio_gain_db = src.audio_gain_db;
        layer.masks = src.masks.clone();
        layer.paint = src.paint.clone();
        layer.puppet = src.puppet.clone();
        layer.tracking = src.tracking.clone();
        let fps = comp.frame_rate.fps();
        let frames = comp.frame_rate.frame_at(CompTime(duration.0));
        let inner = (inner_id, fps, frames.max(1));
        layer.tracking.points = crate::tracking::nested(comp, src, inner, lead.to_f64());
        layer.volume_db = src.volume_db.clone();
        layer.pan = src.pan.clone();
        layer.automation = src.automation;
        layer.pitch_follows_speed = src.pitch_follows_speed;
        layer.retime = src.retime.clone();
        layer.interpolation = src.interpolation.clone();
        layer.parked_flow = src.parked_flow.clone();
        layer.blend = src.blend;
        layer.switches = src.switches;
        layer.id = src.id;
        layer.parent = src.parent;
        layer.matte = src.matte;
        layer.adjustment = src.is_adjustment();
        layer.audio_routes = src.audio_routes.clone();
        layer.duck = src.duck;
        layer.in_point = src.in_point;
        layer.out_point = src.out_point;
        layer.start_offset = src.start_offset;
        if !lead.is_zero() {
            let mut map =
                Layer::identity_retime(local(src, src.in_point)?, local(src, src.out_point)?);
            if let lumit_core::anim::Animation::Keyframed(keys) = &mut map.animation {
                keys.iter_mut().for_each(|key| key.value += lead.to_f64());
            }
            layer.retime = Some(map);
        }
        crate::sequence::transfer::Clock::keep_attribute_times(&mut layer, src.start_offset)
            .ok_or(OpError::InvalidSpan)?;
    }
    // Asked of the layers that are staying: the soloed ones being packed
    // away are about to leave, and a Precomp layer soloed on their account
    // would isolate itself against a comp that has no solo left.
    solo_on_arrival(
        &mut layer,
        comp.layers
            .iter()
            .filter(|l| !packed.iter().any(|p| p.id == l.id)),
    );
    if let Some(routes) = routes {
        layer.audio_routes = routes;
    }
    layer.duck = duck.or(layer.duck);
    if let Some(header) = root_header {
        layer.effects = header.effects;
        layer.styles = header.styles;
        if header.label != 0 {
            layer.label = header.label;
        }
    }
    let layer_id = layer.id;
    ops.push(Op::AddLayer {
        comp: comp.id,
        index,
        layer: Box::new(layer),
    });

    // The copies left behind go to the bottom of the stack, and what
    // pointed at a packed layer points at its copy.
    let bottom = comp.layers.len() - packed.len() + 1;
    let group_order = match (group, nested) {
        (Some(pack), _) => Some(pack.finish(comp.id, layer_id, &copies.outside)?),
        (None, Some(nested)) => Some(nested.finish(comp.id, layer_id, &copies.outside)?),
        (None, None) => None,
    };
    for (n, copy) in copies.outside.into_iter().enumerate() {
        ops.push(Op::AddLayer {
            comp: comp.id,
            index: bottom + n,
            layer: Box::new(copy),
        });
    }
    for layer in comp.layers.iter().filter(|l| !ids.contains(&l.id)) {
        let mut own = Vec::new();
        if let Some(copy) = layer.parent.and_then(|p| copies.outside_ids.get(&p)) {
            own.push(Op::SetLayerParent {
                comp: comp.id,
                layer: layer.id,
                parent: Some(*copy),
            });
        }
        if let Some(matte) = &layer.matte {
            if let Some(copy) = copies.outside_ids.get(&matte.layer) {
                own.push(Op::SetLayerMatte {
                    comp: comp.id,
                    layer: layer.id,
                    matte: Some(lumit_core::model::MatteRef {
                        layer: *copy,
                        ..*matte
                    }),
                });
            }
        }
        let mut kept = layer.clone();
        repoint_effects(&mut kept, &copies.outside_ids);
        if kept.effects != layer.effects {
            own.push(Op::SetLayerEffects {
                comp: comp.id,
                layer: layer.id,
                effects: kept.effects,
            });
        }
        if kept.graph != layer.graph {
            own.push(Op::SetLayerGraph {
                comp: comp.id,
                layer: layer.id,
                graph: Box::new(kept.graph),
            });
        }
        if kept.styles != layer.styles {
            own.push(Op::SetLayerStyles {
                comp: comp.id,
                layer: layer.id,
                styles: kept.styles,
            });
        }
        if kept.graph_inputs != layer.graph_inputs {
            own.push(Op::SetLayerGraphInputs {
                comp: comp.id,
                layer: layer.id,
                inputs: kept.graph_inputs.map(Box::new),
            });
        }
        if kept.grade_versions != layer.grade_versions {
            own.push(Op::SetLayerGradeVersions {
                comp: comp.id,
                layer: layer.id,
                versions: kept.grade_versions.map(Box::new),
            });
        }
        match (&layer.kind, kept.kind) {
            (LayerKind::Sequence { clips: was }, LayerKind::Sequence { clips })
                if *was != clips =>
            {
                own.push(Op::SetSequenceClips {
                    comp: comp.id,
                    layer: layer.id,
                    clips: clips.into_iter().collect(),
                });
            }
            (LayerKind::Light { light: was }, LayerKind::Light { light }) if *was != light => {
                own.push(Op::SetLightSettings {
                    comp: comp.id,
                    layer: layer.id,
                    settings: light.settings(),
                });
            }
            (
                LayerKind::Camera {
                    solve_link: was, ..
                },
                LayerKind::Camera { solve_link, .. },
            ) if *was != solve_link => {
                own.push(Op::SetCameraSolveLink {
                    comp: comp.id,
                    layer: layer.id,
                    solve_link,
                    base: None,
                });
            }
            (was @ LayerKind::Model { .. }, kind @ LayerKind::Model { .. }) if *was != kind => {
                own.push(Op::SetLayerKind {
                    comp: comp.id,
                    layer: layer.id,
                    kind: Box::new(kind),
                });
            }
            (LayerKind::Text { document: was }, LayerKind::Text { document })
                if *was != document =>
            {
                own.push(Op::SetTextDocument {
                    comp: comp.id,
                    layer: layer.id,
                    document,
                    graph: None,
                });
            }
            _ => {}
        }
        if let Some(duck) = layer.duck.filter(|d| ids.contains(&d.behind)) {
            own.push(Op::SetLayerDuck {
                comp: comp.id,
                layer: layer.id,
                duck: Some(lumit_core::mixer::Duck {
                    behind: layer_id,
                    ..duck
                }),
            });
        }
        own.extend(lumit_core::captions::repointed(
            comp.id, layer, &ids, layer_id,
        ));
        ops.extend(crate::edits::comp_settings::through_lock(
            comp.id, layer, own,
        ));
    }
    ops.extend(group_order);
    Ok((ops, layer_id))
}
