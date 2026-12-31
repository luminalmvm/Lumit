use super::{Captions, CaptionsEdit, Cue};
use crate::{
    anim::Property,
    model::{
        Composition, Document, Layer, LayerKind, LinearColour, ProjectItem, TextDocument,
        TransformGroup,
    },
    ops::{Op, OpError},
    sequence::{ownership::ARTWORK, Clip, ClipSource},
    time::{CompTime, FrameRate, Rational},
};
use std::sync::Arc;
use uuid::Uuid;

const STYLE: &str = "caption_defaults";
const ORIGIN: &str = "caption_origin";
const ID: &str = "title_clip";
const TIMED: &str = "timed_title";

pub fn is_row(layer: &Layer) -> bool {
    matches!(layer.kind, LayerKind::Sequence { .. }) && layer.extra.contains_key(ORIGIN)
}

pub fn has_captions(layer: &Layer) -> bool {
    is_row(layer)
        || matches!(&layer.kind, LayerKind::Sequence { clips } if clips.iter().any(is_caption))
}

pub fn kept_layer(layer: &Layer) -> Option<&TextDocument> {
    let LayerKind::Text { document } = &layer.kind else {
        return None;
    };
    let captions = document.captions.as_ref()?;
    (!timed(captions)).then_some(document)
}

pub fn is_caption(clip: &Clip) -> bool {
    clip.extra.contains_key(TIMED)
}
pub fn mark(clip: &mut Clip) {
    clip.extra.insert(TIMED.into(), true.into());
}
pub(super) fn clear_defaults(row: &mut Layer) {
    row.extra.remove(STYLE);
}

pub fn template(doc: &Document, row: &Layer) -> Option<TextDocument> {
    if let Some(value) = defaults(row) {
        return Some(value);
    }
    let LayerKind::Sequence { clips } = &row.kind else {
        return None;
    };
    let clip = clips.iter().find(|c| is_caption(c))?;
    let (_, source) = source(doc.comp(clip.source.id())?)?;
    let mut text = source.clone();
    text.text.clear();
    let data = Arc::make_mut(text.captions.as_mut()?);
    data.cues.clear();
    data.extra.clear();
    Some(text)
}

pub fn defaults(layer: &Layer) -> Option<TextDocument> {
    if !is_row(layer) {
        return None;
    }
    serde_json::from_value(layer.extra.get(STYLE)?.clone()).ok()
}

pub(super) fn store_defaults(layer: &mut Layer, text: &TextDocument) -> Result<(), OpError> {
    let value = serde_json::to_value(text).map_err(|_| OpError::InvalidSpan)?;
    layer.extra.insert(STYLE.into(), value);
    Ok(())
}

pub fn clip_id(cue: &Cue) -> Option<Uuid> {
    cue.extra.get(ID)?.as_str()?.parse().ok()
}

pub fn timed(c: &Captions) -> bool {
    c.extra.contains_key(TIMED)
}

pub fn edit_text(old: &TextDocument, mut next: TextDocument) -> TextDocument {
    if next.captions.is_none() {
        next.captions = old.captions.clone();
        if old.text != next.text {
            if let Some(c) = next.captions.as_mut().filter(|c| timed(c)) {
                if let Some(cue) = Arc::make_mut(c).cues.first_mut() {
                    let mut line = next.text.as_str();
                    if let Some(label) = &cue.label {
                        if let Some(rest) = line.strip_prefix(label) {
                            line = rest.trim_start()
                        } else {
                            cue.label = None;
                        }
                    }
                    *cue = super::wording::retimed(cue, line);
                    next.text = cue.text();
                }
            }
        }
    }
    next
}

fn shift(cue: &mut Cue, delta: Rational) -> Result<(), OpError> {
    let plus = |t: Rational| t.checked_add(delta).map_err(|_| OpError::InvalidSpan);
    for w in &mut cue.words {
        w.start = plus(w.start)?;
        w.end = plus(w.end)?;
    }
    if let Some([a, b]) = cue
        .extra
        .get("original_span")
        .and_then(|v| serde_json::from_value::<[Rational; 2]>(v.clone()).ok())
    {
        cue.extra.insert(
            "original_span".into(),
            serde_json::json!([plus(a)?, plus(b)?]),
        );
    }
    Ok(())
}

pub fn source(comp: &Composition) -> Option<(&Layer, &TextDocument)> {
    let l = crate::sequence::ownership::artwork_layer(comp)?;
    let LayerKind::Text { document } = &l.kind else {
        return None;
    };
    Some((l, document))
}

pub fn read(doc: &Document, row: &Layer) -> Option<Arc<Captions>> {
    if let LayerKind::Text { document } = &row.kind {
        return document.captions.clone();
    }
    let LayerKind::Sequence { clips } = &row.kind else {
        return None;
    };
    let mut list = template(doc, row)?.captions?;
    let out = Arc::make_mut(&mut list);
    let sources: std::collections::HashMap<_, _> = doc
        .items
        .iter()
        .filter_map(|item| {
            let ProjectItem::Composition(c) = item else {
                return None;
            };
            Some((c.id, c.as_ref()))
        })
        .collect();
    for clip in clips.iter() {
        let ClipSource::Comp(id) = clip.source else {
            continue;
        };
        let Some((_, text)) = sources.get(&id).and_then(|s| source(s)) else {
            continue;
        };
        let Some(data) = text.captions.as_ref().filter(|c| timed(c)) else {
            continue;
        };
        let Some(mut cue) = data.cues.first().cloned() else {
            continue;
        };
        shift(&mut cue, clip.place_start.checked_sub(clip.source_in).ok()?).ok()?;
        cue.start = clip.place_start;
        cue.end = clip.place_end();
        cue.extra.insert(ID.into(), clip.id.to_string().into());
        out.cues.push(cue);
    }
    Some(list)
}

fn edge(rate: FrameRate, t: Rational) -> Result<Rational, OpError> {
    let n = rate.frame_at(CompTime(t));
    let frame = rate.time_of_frame(n).map_err(|_| OpError::InvalidSpan)?.0;
    if frame == t {
        return Ok(t);
    }
    rate.time_of_frame(n.saturating_add(1))
        .map(|v| v.0)
        .map_err(|_| OpError::InvalidSpan)
}

pub fn grid(rate: FrameRate, cue: &mut Cue) -> Result<(), OpError> {
    cue.start = edge(rate, cue.start)?;
    cue.end = edge(rate, cue.end)?;
    if cue.end <= cue.start {
        cue.end = cue
            .start
            .checked_add(rate.frame_duration().map_err(|_| OpError::InvalidSpan)?.0)
            .map_err(|_| OpError::InvalidSpan)?;
    }
    Ok(())
}

pub fn written(
    mut text: TextDocument,
    mut cue: Cue,
    origin: Rational,
    limits: &super::Limits,
) -> Result<TextDocument, OpError> {
    cue.item = None;
    for key in [
        ID,
        "placement",
        "stream",
        "speech_anchor",
        "speech_words",
        "word_timing",
        "override",
    ] {
        cue.extra.remove(key);
    }
    shift(
        &mut cue,
        origin.checked_neg().map_err(|_| OpError::InvalidSpan)?,
    )?;
    cue.end = cue
        .end
        .checked_sub(origin)
        .map_err(|_| OpError::InvalidSpan)?;
    cue.start = cue
        .start
        .checked_sub(origin)
        .map_err(|_| OpError::InvalidSpan)?;
    text.text = cue.displayed(limits).text();
    let mut data = Captions {
        source: None,
        cues: vec![cue],
        language: String::new(),
        limits: Default::default(),
        speakers: Vec::new(),
        extra: Default::default(),
    };
    data.limits.remove_punctuation = limits.remove_punctuation;
    data.extra.insert(TIMED.into(), true.into());
    text.captions = Some(Arc::new(data));
    Ok(text)
}

fn origin(row: &Layer) -> Option<[f64; 4]> {
    serde_json::from_value(row.extra.get(ORIGIN)?.clone()).ok()
}

pub fn art_corner(row: &Layer) -> Option<(f64, f64)> {
    origin(row).map(|[ax, ay, x, y]| (ax - x, ay - y))
}

pub fn title(
    comp: &Composition,
    row: &Layer,
    document: TextDocument,
    mut clip: Option<Clip>,
) -> Result<(ProjectItem, Clip), OpError> {
    let cue = document
        .captions
        .as_ref()
        .and_then(|d| d.cues.first())
        .ok_or(OpError::InvalidSpan)?;
    let len = cue
        .end
        .checked_sub(cue.start)
        .map_err(|_| OpError::InvalidSpan)?;
    let id = Uuid::now_v7();
    let name = document.text.replace('\n', " ");
    let mut placement = clip.take().unwrap_or_else(|| {
        Clip::new(
            ClipSource::Comp(id),
            Rational::ZERO,
            len,
            Rational::ZERO,
            len,
        )
    });
    placement.source = ClipSource::Comp(id);
    placement.audible = false;
    mark(&mut placement);
    let [ax, ay, x, y] = origin(row).unwrap_or([
        0.0,
        0.0,
        f64::from(comp.width) * 0.5,
        f64::from(comp.height) * 0.5,
    ]);
    let transform = TransformGroup {
        anchor_x: Property::fixed(ax),
        anchor_y: Property::fixed(ay),
        position_x: Property::fixed(x),
        position_y: Property::fixed(y),
        ..Default::default()
    };
    let duration = crate::time::Duration(comp.duration.0.max(cue.end).max(len));
    let mut content = crate::edits::base_layer(
        name.clone(),
        LayerKind::Text { document },
        duration.0,
        transform,
    );
    content.in_point = CompTime(placement.source_in);
    content.out_point = CompTime(placement.source_out);
    content.extra.insert(ARTWORK.into(), true.into());
    let mut artwork = Composition {
        id,
        name,
        width: comp.width,
        height: comp.height,
        frame_rate: comp.frame_rate,
        duration,
        background: LinearColour([0.0; 4]),
        layers: vec![content],
        work_area: None,
        markers: vec![],
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: vec![],
        beat_grid: None,
        motion_blur: comp.motion_blur,
        extra: Default::default(),
    };
    artwork.extra.insert(ARTWORK.into(), true.into());
    Ok((ProjectItem::Composition(Arc::new(artwork)), placement))
}

pub fn convert(
    doc: &Document,
    comp: &Composition,
    mut row: Layer,
) -> Result<(Layer, Vec<ProjectItem>), OpError> {
    let LayerKind::Text { document } = &row.kind else {
        return Err(OpError::KindNotConvertible);
    };
    let mut template = document.clone();
    let mut data = template
        .captions
        .take()
        .ok_or(OpError::KindNotConvertible)?;
    let data_mut = Arc::make_mut(&mut data);
    unlink(doc, comp, &row, data_mut);
    data_mut.source = None;
    data_mut.extra.clear();
    let cues = std::mem::take(&mut data_mut.cues);
    let limits = data_mut.limits.clone();
    template.captions = Some(data);
    let t = &mut row.transform;
    let pivots = turns(t);
    let ax = t.anchor_x.value_at(0.0);
    let ay = t.anchor_y.value_at(0.0);
    let x = t.position_x.value_at(0.0);
    let y = t.position_y.value_at(0.0);
    let (cx, cy) = if pivots {
        (x, y)
    } else {
        (f64::from(comp.width) * 0.5, f64::from(comp.height) * 0.5)
    };
    for (p, offset) in [
        (&mut t.anchor_x, cx - ax),
        (&mut t.anchor_y, cy - ay),
        (&mut t.position_x, cx - x),
        (&mut t.position_y, cy - y),
    ] {
        if let Some(next) = crate::anim::remapped(&p.animation, 1.0, offset) {
            p.animation = next;
        }
    }
    row.extra
        .insert(ORIGIN.into(), serde_json::json!([ax, ay, x, y]));
    let art = art_corner(&row).unwrap_or_default();
    if let Some(masks) = crate::shape::masks_on_art(&row.masks, art) {
        row.masks = masks;
    }
    if let Some(paint) = crate::shape::paint_on_art(&row.paint, art) {
        row.paint = paint;
    }
    if let Some(puppet) = crate::shape::puppet_on_art(row.puppet.as_ref(), art) {
        row.puppet = Some(puppet);
    }
    if let Some(effects) = crate::ops::reshape::effect_points_moved_back(&row.effects, art) {
        row.effects = effects;
    }
    store_defaults(&mut row, &template)?;
    let mut items = Vec::with_capacity(cues.len());
    let mut clips = Vec::with_capacity(cues.len());
    for (index, mut cue) in cues.into_iter().enumerate() {
        grid(comp.frame_rate, &mut cue)?;
        let at = cue.start;
        let text = written(template.clone(), cue, at, &limits)?;
        let (mut item, mut clip) = title(comp, &row, text, None)?;
        clip.place_start = at;
        if let ProjectItem::Composition(artwork) = &mut item {
            let artwork = Arc::make_mut(artwork);
            let id = |part: &str| {
                let name = format!("{}/{}/{index}/{part}", comp.id, row.id);
                Uuid::new_v5(&doc.id, name.as_bytes())
            };
            artwork.id = id("artwork");
            for layer in &mut artwork.layers {
                layer.id = id("text");
            }
            clip.id = id("clip");
            clip.source = ClipSource::Comp(artwork.id);
        }
        items.push(item);
        clips.push(clip);
    }
    row.kind = LayerKind::Sequence {
        clips: clips.into(),
    };
    Ok((row, items))
}

fn turns(t: &TransformGroup) -> bool {
    let still = |p: &Property, v: f64| !p.moves() && p.value_at(0.0) == v;
    let turned = [&t.rotation, &t.rotation_x, &t.rotation_y, &t.anchor_z]
        .into_iter()
        .chain(&t.orientation)
        .any(|p| !still(p, 0.0));
    let scaled = [&t.scale_x, &t.scale_y, &t.scale_z];
    let held = [&t.anchor_x, &t.anchor_y, &t.position_x, &t.position_y];
    turned
        || t.orient != crate::orient::Orient::Off
        || scaled.into_iter().any(|p| !still(p, 100.0))
        || held.into_iter().any(|p| p.moves())
}

fn unlink(doc: &Document, comp: &Composition, row: &Layer, data: &mut Captions) {
    if data.source.is_none() {
        return;
    }
    match super::show::unlinked(doc, data, comp, row) {
        Some(cues) => data.cues = cues,
        None => data.cues.retain(|cue| cue.item.is_none()),
    }
    data.source = None;
}

fn keeps_layer(comp: &Composition, row: &Layer, document: &TextDocument) -> bool {
    use crate::graph::{InputRef, NodeRef};
    let fixed = |p: &Property| crate::anim::remapped(&p.animation, 1.0, 0.0).is_none();
    let t = &row.transform;
    let children = comp.layers.iter().filter(|l| l.parent == Some(row.id));
    let wired = row.graph.edges.iter().any(|edge| {
        matches!(&edge.to, InputRef::Param { node: NodeRef::Source, port }
            if crate::text::ports::parse_animator_port(port).is_some())
    });
    let text = TextDocument {
        captions: None,
        ..document.clone()
    };
    wired
        || document.expression.is_some()
        || document.keys.is_some()
        || document.number.is_some()
        || document.path.is_some()
        || fixed(&t.anchor_x)
        || fixed(&t.anchor_y)
        || children
            .into_iter()
            .any(|l| fixed(&l.transform.position_x) || fixed(&l.transform.position_y))
        || serde_json::to_value(&text).is_ok_and(|v| moves(&v))
}

fn moves(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Array(list) => list.iter().any(moves),
        serde_json::Value::Object(fields) => {
            ["Keyframed", "Expression", "Layered"]
                .iter()
                .any(|kind| fields.contains_key(*kind))
                || fields.values().any(moves)
        }
        _ => false,
    }
}

pub fn upgrade(doc: &mut Document) {
    super::generate::restore(doc);
    for item in &mut doc.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        for idx in 0..comp.layers.len() {
            let layer = &comp.layers[idx];
            if layer.extra.contains_key(STYLE) && !is_row(layer) {
                clear_defaults(&mut Arc::make_mut(comp).layers[idx]);
            }
            if !matches!(&comp.layers[idx].kind,LayerKind::Text{document} if document.captions.is_some() && document.text.contains(crate::text::emoji::candidate))
            {
                continue;
            }
            if let LayerKind::Text { document } = &mut Arc::make_mut(comp).layers[idx].kind {
                if let Some(data) = &mut document.captions {
                    for cue in &mut Arc::make_mut(data).cues {
                        super::wording::split_legacy(cue);
                    }
                }
            }
        }
    }
    let mut changes = Vec::new();
    for item in &doc.items {
        let ProjectItem::Composition(c) = item else {
            continue;
        };
        for (i, l) in c.layers.iter().enumerate() {
            let LayerKind::Text { document } = &l.kind else {
                continue;
            };
            let Some(captions) = document.captions.as_ref().filter(|c| !timed(c)) else {
                continue;
            };
            let mut row = l.clone();
            let linked = captions.source.is_some();
            if linked {
                let Some(cues) = super::show::detach(doc, captions, c, l, true) else {
                    continue;
                };
                if let LayerKind::Text { document } = &mut row.kind {
                    if let Some(data) = &mut document.captions {
                        let data = Arc::make_mut(data);
                        data.cues = cues;
                        data.source = None;
                    }
                }
            }
            if !keeps_layer(c, l, document) {
                if let Ok((row, items)) = convert(doc, c, row) {
                    changes.push((c.id, i, row, items));
                }
            } else if linked {
                changes.push((c.id, i, row, Vec::new()));
            }
        }
    }
    let mut moved = Vec::new();
    for (id, i, row, items) in changes {
        if let Some(layer) = doc.comp_mut(id).and_then(|c| c.layers.get_mut(i)) {
            moved.extend(art_corner(&row).map(|corner| (id, row.id, corner)));
            *layer = row;
            doc.items.extend(items);
        }
    }
    for (id, row, corner) in moved {
        let Some(comp) = doc.comp(id) else { continue };
        for op in crate::ops::reshape::children_moved_back(comp, row, corner) {
            let _ = crate::ops::apply(doc, &op);
        }
    }
}

pub fn baseline(row: &Layer) -> Option<f64> {
    origin(row).map(|[_, _, _, y]| y)
}

pub fn defaults_op(comp: Uuid, layer: Uuid, text: TextDocument) -> Op {
    Op::EditCaptions {
        comp,
        layer,
        edit: Box::new(CaptionsEdit::Defaults(Some(Box::new(text)))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests;
