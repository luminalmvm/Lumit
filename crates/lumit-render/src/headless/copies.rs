use std::sync::Arc;

use lumit_core::fx::effects::template::ends;
use lumit_core::model::{Composition, Document, Layer};
use lumit_core::sequence::Clip;
use lumit_core::template::{placed, time};
use uuid::Uuid;

use crate::mix::jobs::Retimed;

#[allow(clippy::too_many_arguments)]
pub(super) fn of_layer(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    nested: Uuid,
    retime: Option<Retimed>,
    offset_s: f64,
    span: (f64, f64),
) -> (Option<Arc<Document>>, Option<Retimed>) {
    let first = layer.in_point.0.to_f64();
    let made = placed::for_layer(
        doc,
        comp,
        layer,
        lumit_core::time::layer_time(first, layer.start_offset.0),
        first,
        None,
    );
    let timing = made
        .as_ref()
        .unwrap_or(doc)
        .comp(nested)
        .and_then(Composition::template_timing);
    let retime = retime.or_else(|| {
        let ends = layer.graph_inputs.as_ref().map_or(time::Ends::BOTH, ends);
        let start = first - layer.start_offset.0.to_f64();
        let length = layer.out_point.0.to_f64() - first;
        Some(Retimed {
            map: time::copy_map(timing?, ends, start, length)?,
            origin_s: offset_s,
            comp_start_s: offset_s - layer.start_offset.0.to_f64(),
            held: None,
            pitch_follows_speed: layer.pitch_follows_speed,
        })
    });
    let made = made.map(|made| {
        let along = |c| {
            retime.as_ref().map_or(c, |r| {
                lumit_core::sequence::placement::mapped_time(&r.map, c)
            })
        };
        let span = (span.0 - offset_s, span.1 - offset_s);
        placed::heard(made, doc, comp, layer, None, span, along)
    });
    (made, retime)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn of_clip(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    clip: &Clip,
    nested: Uuid,
    retime: Option<Retimed>,
    start_s: f64,
    span: (f64, f64),
) -> (Option<Arc<Document>>, Option<Retimed>, f64) {
    let first = clip.place_start.to_f64();
    let made = placed::for_clip(
        doc,
        comp,
        layer,
        clip,
        first,
        first + layer.start_offset.0.to_f64(),
    );
    let timing = retime.is_none().then(|| {
        made.as_ref()
            .unwrap_or(doc)
            .comp(nested)
            .and_then(Composition::template_timing)
    });
    let timing = timing.flatten();
    let retime = retime.or_else(|| {
        let ends = clip.inputs.as_ref().map_or(time::Ends::BOTH, ends);
        let length = clip.place_duration.to_f64();
        Some(Retimed {
            map: time::copy_map(timing?, ends, 0.0, length)?,
            origin_s: start_s,
            comp_start_s: start_s - first - layer.start_offset.0.to_f64(),
            held: None,
            pitch_follows_speed: layer.pitch_follows_speed,
        })
    });
    let nested_s = match timing {
        Some(_) => start_s,
        None => start_s - clip.source_in.to_f64(),
    };
    let made = made.map(|made| {
        let along = |c| {
            let untimed = c + start_s - nested_s;
            retime.as_ref().map_or(untimed, |r| {
                lumit_core::sequence::placement::mapped_time(&r.map, c)
            })
        };
        let span = (span.0 - start_s, span.1 - start_s);
        placed::heard(made, doc, comp, layer, Some(clip), span, along)
    });
    (made, retime, nested_s)
}
