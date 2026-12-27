use std::sync::Arc;

use lumit_core::group::retime::GroupClocks;
use lumit_core::model::{
    collapse_state, nested_source_time, CollapseState, Composition, Document, Layer, LayerKind,
};
use uuid::Uuid;

use super::{feed_depth, feed_f64, feed_parents, SourceStamper};

pub(super) fn feed(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t: f64,
    clocks: &GroupClocks<'_>,
    stamper: &dyn SourceStamper,
) {
    if !layer.switches.motion_blur {
        return;
    }
    let offsets = comp.motion_blur.sample_offsets();
    if offsets.is_empty() {
        return;
    }
    h.update(b"mblur-layer/");
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let lt = clocks.local_time(layer, t);
    let collapsed = collapse_state(doc, comp, layer, lt) == CollapseState::Active;
    let mut local = Vec::new();
    let held = collapsed.then(|| comp.active_camera(t)).flatten();
    for off in offsets {
        let st = t + off * dt;
        placement(h, doc, comp, layer, st, clocks, stamper);
        if collapsed {
            local.push(clocks.local_time(layer, st));
        }
        if layer.switches.three_d || collapsed {
            let pose = match (held, stamper.solves()) {
                (Some(cam), Some(store)) => {
                    lumit_core::track::camera_pose_of(doc, comp, cam, st, store).map(|p| p.pose)
                }
                _ => stamper.camera(doc, comp, st),
            };
            if let Some(pose) = pose {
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
    if collapsed {
        let placed = lumit_core::template::placed::for_layer(doc, comp, layer, lt, t, None);
        inside(
            h,
            placed.as_ref().unwrap_or(doc),
            layer,
            lt,
            &local,
            stamper,
            &mut vec![comp.id],
        );
    }
}

fn placement(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t: f64,
    clocks: &GroupClocks<'_>,
    stamper: &dyn SourceStamper,
) {
    let lt = clocks.local_time(layer, t);
    let tr = &layer.transform;
    let context = Arc::new(lumit_core::expression::ExpressionContext {
        document: doc.clone(),
        comp: Some(comp.id),
        layer: Some(layer.id),
        comp_time: clocks.comp_time(layer.id, t),
        current_depth: 0,
        inputs: None,
    });
    let read = |p: &lumit_core::anim::Property| p.value_at_with_context(lt, context.clone());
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
    ] {
        feed_f64(h, read(p));
    }
    feed_depth(h, tr, lt, &read);
    if layer.parent.is_some() {
        feed_parents(h, doc, comp, layer, t, stamper);
    }
}

fn inside(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    layer: &Layer,
    at: f64,
    local: &[f64],
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) {
    let LayerKind::Precomp { comp: id } = layer.kind else {
        return;
    };
    let Some(comp) = doc.comp(id).filter(|_| !visited.contains(&id)) else {
        return;
    };
    visited.push(id);
    let frame = nested_source_time(layer, comp, at);
    let solo = lumit_core::model::any_picture_solo(comp);
    let times: Vec<_> = local
        .iter()
        .map(|&lt| nested_source_time(layer, comp, lt))
        .collect();
    let clocks = GroupClocks::new(comp);
    h.update(b"collapsed-blur/");
    for child in &comp.layers {
        if !child.switches.visible
            || child.audio_only
            || child.graph.out_unwired
            || !clocks.in_span(child, frame)
            || (solo && !child.switches.solo)
        {
            continue;
        }
        h.update(&[u8::from(child.switches.motion_blur)]);
        let own =
            child.switches.motion_blur && comp.motion_blur.enabled && comp.motion_blur.samples >= 2;
        if own {
            for &time in &times {
                placement(
                    h,
                    doc,
                    comp,
                    child,
                    time,
                    clocks.local_time(child, time),
                    stamper,
                );
            }
        }
        let lt = clocks.local_time(child, frame);
        if collapse_state(doc, comp, child, lt) == CollapseState::Active {
            let local = times
                .iter()
                .map(|&time| clocks.local_time(child, time))
                .collect::<Vec<_>>();
            let placed = lumit_core::template::placed::for_layer(doc, comp, child, lt, frame, None);
            inside(
                h,
                placed.as_ref().unwrap_or(doc),
                child,
                lt,
                &local,
                stamper,
                visited,
            );
        }
    }
    h.update(b"/collapsed-blur");
    visited.pop();
}
