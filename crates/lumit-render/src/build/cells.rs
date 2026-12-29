use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::expression::OnLayer;
use lumit_core::fx::cells::{self, Cell};
use lumit_core::grade::groups;
use lumit_core::group::retime::{GroupClocks, Moment};
use lumit_core::model::{Composition, Document, EffectInstance, Layer, LayerKind};
use uuid::Uuid;

use super::moments::{index_of, picture_of, For, Seating};
use super::{comp_walk, strip_temporal_inputs, Probe, Walk};
use crate::cache::NestedKeyer;
use crate::decode::CompLayerPixels;
use crate::draw::{CompLayerDraw, DofInputDraw, LayerInputDraw};
use crate::plan::cells::named;

#[allow(clippy::too_many_arguments)]
pub(super) fn pictures(
    doc: &Arc<Document>,
    comp: &Composition,
    (t, frame_t): (f64, f64),
    frame_pixels: &HashMap<Uuid, &CompLayerPixels>,
    (visited, keys): (&[Uuid], Option<&dyn NestedKeyer>),
    by: For,
    (owner, e, wrapped, seat): (Uuid, &EffectInstance, bool, Seating<'_>),
) -> LayerInputDraw {
    let clocks = GroupClocks::new(comp);
    let (own, t) = cells::on_own_clock(comp, &clocks, owner, &Moment::plain(t));
    let Some(layer) = own.layers.iter().find(|l| l.id == owner) else {
        return LayerInputDraw::Absent;
    };
    let on = clocks.on(owner, by.on.map_or(frame_t, |on| on.frame));
    let picture = |cell: &Cell| -> Option<DofInputDraw> {
        let (at, name) = (cell.at, cell.name());
        let pixels = frame_pixels.iter();
        let pixels: HashMap<Uuid, &CompLayerPixels> =
            pixels.map(|(id, lp)| (named(*id, name), *lp)).collect();
        let walk = |comp: &Composition, probe: Option<&mut Probe<'_>>| -> Vec<CompLayerDraw> {
            let with = Walk {
                clone: by.clone,
                rebuild: by.rebuild,
                apart: by.rebuild,
                shifted: by.rebuild,
                sampled: by.sampled,
                magnified: by.magnified,
                host: by.host,
                strips: by.strips,
                ..Walk::PLAIN
            };
            let (mut visited, spliced) = (visited.to_vec(), probe.is_some());
            let mut draws = comp_walk(
                doc,
                comp,
                at,
                at,
                &pixels,
                &mut visited,
                keys,
                spliced,
                with,
                probe,
            );
            if by.rebuild {
                strip_temporal_inputs(&mut draws);
            }
            draws
        };
        let seen = cell.seen(doc, &own);
        if cell.adjusts || wrapped {
            let draws = walk(&seen, None);
            let (view, then) = clocks.seen_then(comp, &Moment { time: at, on }, frame_t);
            let camera = Some(crate::track::camera_pose(doc, &view, then));
            return (cell.adjusts || !draws.is_empty()).then(|| DofInputDraw {
                moment: true,
                ..picture_of(&view, draws, camera, then)
            });
        }
        let mut probe = Probe::Own {
            owner,
            upto: e.id,
            found: None,
        };
        walk(&seen, Some(&mut probe));
        let Probe::Own { found, .. } = probe else {
            return None;
        };
        let (mut d, place) = found?;
        if !by.rebuild && reads_others(doc, &seen, (owner, e.id), at) {
            let mut alone = cell.alone(seen);
            [alone.width, alone.height] = d.natural.map(|n| n.ceil().max(1.0) as u32);
            d = DofInputDraw {
                moment: true,
                ..picture_of(&alone, walk(&alone, None), None, at)
            };
        }
        if let Some(place) = place {
            seat(&mut d, place);
        }
        Some(d)
    };
    let cells = cells::of(doc, &own, layer, e.id, t);
    let pictures = cells.iter().map(picture);
    let pictures = pictures.map(|d| d.map_or(LayerInputDraw::Absent, LayerInputDraw::Layer));
    match cells.is_empty() {
        true => LayerInputDraw::Absent,
        false => LayerInputDraw::Several(pictures.collect()),
    }
}

fn reads_others(doc: &Document, comp: &Composition, (owner, strip): (Uuid, Uuid), t: f64) -> bool {
    let Some(stored) = comp.layers.iter().find(|l| l.id == owner) else {
        return false;
    };
    if !matches!(
        stored.kind,
        LayerKind::Footage { .. } | LayerKind::Precomp { .. } | LayerKind::Sequence { .. }
    ) {
        return false;
    }
    let lt = lumit_core::time::layer_time(t, stored.start_offset.0);
    let layer: &Layer = &groups::seen_at(doc, stored, lt);
    let _on = OnLayer::of(layer, lt);
    let above = &layer.effects[..index_of(strip, layer, stored)];
    let flows = match &layer.kind {
        LayerKind::Precomp { comp: id } => doc.comp(*id).is_some_and(|nested| {
            let fps = comp.drawn_rate().fps();
            lumit_core::precomp_flow::pair(layer, nested, lt, fps).is_some()
        }),
        _ => false,
    };
    let dt = comp.frame_seconds();
    flows
        || !crate::plan::moments::stack_offsets(above, true, lt, dt, |_| false).is_empty()
        || lumit_core::fx::temporal::stack_accumulation_mb(&layer.effects, true, lt).is_some()
}
