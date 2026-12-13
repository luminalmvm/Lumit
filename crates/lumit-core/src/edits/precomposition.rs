use super::*;

pub(super) fn build(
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
        source_length,
    } = asked;

    let carried = match group {
        Some(id) => Some(
            comp.groups
                .iter()
                .find(|g| g.id == id)
                .cloned()
                .ok_or(OpError::UnknownGroup)?,
        ),
        None => None,
    };

    let packed: Vec<Layer> = comp
        .layers
        .iter()
        .filter(|l| layer_ids.contains(&l.id))
        .cloned()
        .collect();
    if packed.is_empty() {
        return Err(OpError::UnknownLayer);
    }

    if leave_attributes && packed.len() > 1 {
        return Err(OpError::UnknownLayer);
    }

    let index = comp
        .layers
        .iter()
        .position(|l| packed.iter().any(|p| p.id == l.id))
        .unwrap_or(0);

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

    let shift_back = |t: CompTime| -> Result<CompTime, OpError> {
        t.sub_dur(lumit_core::time::Duration(shift.0))
            .map_err(|_| OpError::InvalidSpan)
    };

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

    let retimed = leave_attributes && packed.iter().any(|l| l.retime.is_some());
    let duration = if retimed {
        let source = packed.first().and_then(source_length);
        duration.max(source.unwrap_or(duration))
    } else {
        duration
    };

    let output = routing::boundary(comp, &packed, leave_attributes)?;
    let mut inner_layers = Vec::with_capacity(packed.len());
    for src in &packed {
        let mut layer = src.clone();
        if leave_attributes {
            layer.id = Uuid::now_v7();

            layer.transform = centred_transform(
                f64::from(comp.width),
                f64::from(comp.height),
                comp.width,
                comp.height,
            );
            layer.effects.clear();
            layer.styles.clear();
            layer.grade_versions = None;
            layer.markers.clear();
            layer.masks.clear();
            layer.retime = None;
            layer.blend = Default::default();
            layer.switches = Default::default();
            layer.parent = None;
            layer.matte = None;
        }
        if retimed {
            layer.in_point = CompTime::ZERO;
            layer.out_point = CompTime(duration.0);
            layer.start_offset = CompTime::ZERO;
        } else {
            layer.in_point = shift_back(src.in_point)?;
            layer.out_point = shift_back(src.out_point)?;
            layer.start_offset = shift_back(src.start_offset)?;
        }
        routing::inside(&mut layer, &packed, leave_attributes);
        inner_layers.push(layer);
    }

    let ids: Vec<Uuid> = packed.iter().map(|l| l.id).collect();
    let copies = if leave_attributes {
        LinkCopies::default()
    } else {
        link_copies(&comp.layers, &ids)
    };
    for layer in &mut inner_layers {
        if let Some(copy) = layer.parent.and_then(|p| copies.inside_ids.get(&p)) {
            layer.parent = Some(*copy);
        }
        if let Some(matte) = &mut layer.matte {
            if let Some(copy) = copies.inside_ids.get(&matte.layer) {
                matte.layer = *copy;
            }
        }
    }
    for copy in &copies.inside {
        let mut copy = copy.clone();
        copy.in_point = shift_back(copy.in_point)?;
        copy.out_point = shift_back(copy.out_point)?;
        copy.start_offset = shift_back(copy.start_offset)?;
        inner_layers.push(copy);
    }

    let inner = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: name.clone(),
        width: comp.width,
        height: comp.height,
        frame_rate: comp.frame_rate,
        duration,
        background: comp.background,
        work_area: None,
        layers: inner_layers,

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
        motion_blur: MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    let inner_id = inner.id;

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

    if let Some(g) = &carried {
        ops.push(Op::UngroupLayers {
            comp: comp.id,
            group: g.id,
        });
    }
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

    layer.start_offset = shift;
    layer.audio_routes = output;
    if leave_attributes {
        let src = &packed[0];
        layer.effects = src.effects.clone();
        layer.styles = src.styles.clone();
        layer.grade_versions = src.grade_versions.clone();
        layer.markers = src.markers.clone();
        layer.graph = src.graph.clone();
        layer.volume_db = src.volume_db.clone();
        layer.pan = src.pan.clone();
        layer.audio_gain_db = src.audio_gain_db;
        layer.pitch_follows_speed = src.pitch_follows_speed;
        layer.masks = src.masks.clone();
        layer.retime = src.retime.clone();
        layer.blend = src.blend;
        layer.switches = src.switches;
        layer.id = src.id;
        layer.parent = src.parent;
        layer.matte = src.matte;
        if retimed {
            layer.in_point = src.in_point;
            layer.out_point = src.out_point;
            layer.start_offset = src.start_offset;
        }
        crate::sequence::transfer::Clock::keep_attribute_times(&mut layer, src.start_offset)
            .ok_or(OpError::InvalidSpan)?;
    }
    if let Some(g) = &carried {
        layer.effects.extend(g.effects.iter().cloned());
    }

    solo_on_arrival(
        &mut layer,
        comp.layers
            .iter()
            .filter(|l| !packed.iter().any(|p| p.id == l.id)),
    );
    let layer_id = layer.id;
    ops.push(Op::AddLayer {
        comp: comp.id,
        index,
        layer: Box::new(layer),
    });

    let bottom = comp.layers.len() - packed.len() + 1;
    for (n, copy) in copies.outside.into_iter().enumerate() {
        ops.push(Op::AddLayer {
            comp: comp.id,
            index: bottom + n,
            layer: Box::new(copy),
        });
    }
    for layer in comp.layers.iter().filter(|l| !ids.contains(&l.id)) {
        if let Some(copy) = layer.parent.and_then(|p| copies.outside_ids.get(&p)) {
            ops.push(Op::SetLayerParent {
                comp: comp.id,
                layer: layer.id,
                parent: Some(*copy),
            });
        }
        if let Some(matte) = &layer.matte {
            if let Some(copy) = copies.outside_ids.get(&matte.layer) {
                ops.push(Op::SetLayerMatte {
                    comp: comp.id,
                    layer: layer.id,
                    matte: Some(lumit_core::model::MatteRef {
                        layer: *copy,
                        ..*matte
                    }),
                });
            }
        }

        ops.extend(lumit_core::captions::repointed(
            comp.id, layer, &ids, layer_id,
        ));
    }
    Ok((ops, layer_id))
}
