use super::*;
use lumit_core::captions::CaptionsEdit;
use lumit_core::model::ProjectItem;
use lumit_core::sequence::{Clip, ClipSource};
use std::collections::{HashMap, HashSet};

fn copied_title(
    doc: &Document,
    mut clip: Clip,
    document: TextDocument,
) -> Result<(ProjectItem, Clip), BridgeError> {
    let source = doc.comp(clip.source.id()).ok_or(BridgeError::NotText)?;
    let (content, _) = titles::source(source).ok_or(BridgeError::NotText)?;
    let mut copy = source.clone();
    copy.id = Uuid::now_v7();
    let target = copy
        .layers
        .iter_mut()
        .find(|l| l.id == content.id)
        .ok_or(BridgeError::NotText)?;
    target.kind = LayerKind::Text { document };
    lumit_render::passes::fresh_ids_keeping_parts(doc, std::slice::from_mut(&mut copy))
        .ok_or(BridgeError::InvalidComp)?;
    clip.source = ClipSource::Comp(copy.id);
    if let Some(inputs) = &mut clip.inputs {
        lumit_core::fx::effects::template::rebind(inputs, copy.id);
    }
    if titles::is_caption(&clip)
        || titles::source(&copy).is_some_and(|(_, text)| text.captions.is_some())
    {
        titles::mark(&mut clip);
    }
    Ok((ProjectItem::Composition(Arc::new(copy)), clip))
}

fn write_style(
    ops: &mut Vec<Op>,
    source_comp: &Composition,
    content: &Layer,
    previous: &TextDocument,
    written: TextDocument,
) {
    let source = source_comp.id;
    let shift = lumit_text::restyle::shift(previous, &written);
    for (id, prop, p) in lumit_text::restyle::moves(source_comp, content.id, shift) {
        ops.push(Op::SetTransformProperty {
            comp: source,
            layer: id,
            prop,
            animation: p.animation,
        });
    }
    ops.push(Op::SetTextDocument {
        comp: source,
        layer: content.id,
        document: written,
        graph: None,
    });
}

pub(crate) fn inherit(text: &mut TextDocument, old: &TextDocument, next: &TextDocument) {
    macro_rules! fields {
        ($current:expr, $before:expr, $after:expr; $($key:ident),+) => {
            $(if $current.$key == $before.$key && $before.$key != $after.$key {
                $current.$key = $after.$key.clone();
            })+
        }
    }
    fields!(text, old, next; size, fill, animators);
    fields!(text.style, old.style, next.style; family, face, emoji_family, axes, axis_spacing,
        leading, kerning, tracking, scale_x, scale_y, baseline_shift, caps, script, faux_bold,
        faux_italic, ligatures, features, fill_on, stroke_on, stroke, stroke_width, stroke_over,
        strokes_together, plate_on, plate, plate_padding, plate_radius, plate_lines);
    fields!(text.paragraph, old.paragraph, next.paragraph; align, box_width, justify, shrink,
        indent_left, indent_right, indent_first, space_before, space_after, box_height,
        vertical, orientation);
}

fn editable(row: &Layer) -> Result<(), BridgeError> {
    if row.switches.locked {
        return Err(BridgeError::OpError(lumit_core::ops::OpError::LayerLocked));
    }
    Ok(())
}

pub(crate) fn preview(
    doc: &mut Document,
    layer: &LayerReference,
    frame: i64,
    request: &mut Option<crate::api::assets::BridgeTextDocument>,
) -> Result<(), BridgeError> {
    use lumit_core::sequence::{shown_at, Shown};
    let comp = doc.comp(layer.comp_id).ok_or(BridgeError::InvalidComp)?;
    let row = comp
        .layers
        .iter()
        .find(|l| l.id == layer.layer_id)
        .ok_or(BridgeError::InvalidLayer)?;
    let LayerKind::Sequence { clips } = &row.kind else {
        return Ok(());
    };
    let Some(default) = titles::template(doc, row) else {
        return Ok(());
    };
    let Some(text) = request.take() else {
        return Ok(());
    };
    editable(row)?;
    let next = crate::api::assets::document::text_document_of(text, row.start_offset.0)?;
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let time = lumit_core::group::retime::moment_shown(comp, &clocks, row.id, frame)
        .ok_or(BridgeError::InvalidTime)?;
    let local = lumit_core::time::layer_time(time.0.to_f64(), row.start_offset.0);
    let ids = match shown_at(clips, local) {
        Shown::Nothing => return Ok(()),
        Shown::One { clip, .. } => [Some(clip.source.id()), None],
        Shown::Two {
            outgoing, incoming, ..
        } => [Some(outgoing.source.id()), Some(incoming.source.id())],
    };
    for id in ids.into_iter().flatten() {
        let Some(source) = doc.comp_mut(id) else {
            continue;
        };
        let Some((content, _)) = titles::source(source) else {
            continue;
        };
        let key = content.id;
        let Some(layer) = source.layers.iter_mut().find(|l| l.id == key) else {
            continue;
        };
        let LayerKind::Text { document } = &mut layer.kind else {
            continue;
        };
        let mut written = document.clone();
        inherit(&mut written, &default, &next);
        let shift = lumit_text::restyle::shift(document, &written);
        *document = written;
        let moves = lumit_text::restyle::moves(source, key, shift);
        lumit_text::restyle::apply(source, moves);
    }
    Ok(())
}

struct Sources<'a> {
    counts: HashMap<Uuid, usize>,
    sources: HashMap<Uuid, &'a Composition>,
}

fn sources(doc: &Document) -> Sources<'_> {
    let mut counts = HashMap::<Uuid, usize>::new();
    let mut sources = HashMap::new();
    for item in &doc.items {
        let ProjectItem::Composition(c) = item else {
            continue;
        };
        sources.insert(c.id, c.as_ref());
        for l in &c.layers {
            if let LayerKind::Sequence { clips } = &l.kind {
                for clip in clips.iter() {
                    if let ClipSource::Comp(id) = clip.source {
                        *counts.entry(id).or_default() += 1;
                    }
                }
            }
        }
    }
    Sources { counts, sources }
}

#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Defaults,
    All,
    Clip(Uuid),
}

pub(crate) fn apply(text: &mut TextDocument, style: &TextDocument) {
    text.size = style.size;
    text.fill = style.fill;
    text.style.clone_from(&style.style);
    text.paragraph.clone_from(&style.paragraph);
    text.animators.clone_from(&style.animators);
}

pub(crate) fn style(
    layer: &LayerReference,
    text: Option<TextDocument>,
    scope: Scope,
) -> Result<(), BridgeError> {
    style_with(layer, text, scope, Vec::new())
}

pub(crate) fn style_with(
    layer: &LayerReference,
    text: Option<TextDocument>,
    scope: Scope,
    mut ops: Vec<Op>,
) -> Result<(), BridgeError> {
    let snapshot = layer.document()?;
    let doc = snapshot.as_ref();
    let comp = doc.comp(layer.comp_id).ok_or(BridgeError::InvalidComp)?;
    let row = comp
        .layers
        .iter()
        .find(|l| l.id == layer.layer_id)
        .ok_or(BridgeError::InvalidLayer)?;
    editable(row)?;
    if let Some(document) = titles::kept_layer(row) {
        let mut next = document.clone();
        if let Some(text) = text {
            apply(&mut next, &text);
        }
        if next == *document {
            return Ok(());
        }
        return layer.commit(Op::SetTextDocument {
            comp: comp.id,
            layer: row.id,
            document: next,
            graph: None,
        });
    }
    let LayerKind::Sequence { clips } = &row.kind else {
        return Err(BridgeError::NotCaptions);
    };
    if let Scope::Clip(id) = scope {
        if !clips.iter().any(|clip| clip.id == id) {
            return Err(BridgeError::InvalidItem);
        }
    }
    let default = titles::template(doc, row).ok_or(BridgeError::NotCaptions)?;
    let mut template = default.clone();
    if let Some(next) = text {
        apply(&mut template, &next);
    }
    if titles::is_row(row) && template != default {
        ops.push(titles::defaults_op(comp.id, row.id, template.clone()));
    }
    let mut items = 0;
    let Sources { counts, sources } = sources(doc);
    let mut changed = None;
    for (index, clip) in clips.iter().enumerate() {
        if matches!(scope, Scope::Clip(only) if only != clip.id) {
            continue;
        }
        let ClipSource::Comp(id) = clip.source else {
            continue;
        };
        let Some(source) = sources.get(&id) else {
            continue;
        };
        let Some((content, previous)) = titles::source(source) else {
            continue;
        };
        let mut written = previous.clone();
        match scope {
            Scope::Defaults => inherit(&mut written, &default, &template),
            Scope::All | Scope::Clip(_) => apply(&mut written, &template),
        }
        if previous == &written {
            continue;
        }
        if counts.get(&id) == Some(&1) {
            write_style(&mut ops, source, content, previous, written);
        } else {
            let (item, copy) = copied_title(doc, clip.clone(), written)?;
            ops.push(Op::AddItem {
                index: doc.items.len() + items,
                item: Box::new(item),
            });
            items += 1;
            changed.get_or_insert_with(|| clips.to_vec())[index] = copy;
        }
    }
    if let Some(result) = changed {
        ops.extend(
            lumit_core::sequence::edit::row_ops(comp, row, result, row.start_offset)
                .map_err(|_| BridgeError::InvalidTime)?,
        );
    }
    if ops.is_empty() {
        Ok(())
    } else {
        layer.commit(Op::Batch { ops })
    }
}

pub(super) fn commit(
    layer: &LayerReference,
    held: &Held,
    mut data: Captions,
) -> Result<(), BridgeError> {
    let row = &held.layer;
    editable(row)?;
    if titles::kept_layer(row).is_some() {
        data.cues.retain(|cue| !cue.words.is_empty());
        return layer.commit(Op::EditCaptions {
            comp: held.comp.id,
            layer: row.id,
            edit: Box::new(CaptionsEdit::Set(Some(Arc::new(data)))),
        });
    }
    let LayerKind::Sequence { clips } = &row.kind else {
        return Err(BridgeError::NotCaptions);
    };
    let default = titles::template(&held.doc, row).ok_or(BridgeError::NotCaptions)?;
    let mut template = default.clone();
    let next = std::mem::take(&mut data.cues);
    let limits = data.limits.clone();
    template.text.clear();
    template.captions = Some(Arc::new(data));
    let mut ops = Vec::new();
    if titles::is_row(row) && template != default {
        ops.push(titles::defaults_op(held.comp.id, row.id, template.clone()));
    }
    let mut items = 0;
    let mut used = HashSet::new();
    let Sources { counts, sources } = sources(&held.doc);
    let old: HashMap<_, _> = held
        .captions
        .cues
        .iter()
        .filter_map(|c| Some((titles::clip_id(c)?, c)))
        .collect();
    let original: HashMap<_, _> = clips.iter().map(|clip| (clip.id, clip)).collect();
    let mut result: Vec<Clip> = clips
        .iter()
        .filter(|clip| !old.contains_key(&clip.id))
        .cloned()
        .collect();
    for mut cue in next {
        if cue.words.is_empty() {
            continue;
        }
        let id = titles::clip_id(&cue);
        let base = id.and_then(|id| original.get(&id).copied());
        let retain = id.is_some_and(|id| used.insert(id));
        if let Some(clip) = base.filter(|clip| {
            retain
                && old.get(&clip.id).is_some_and(|prior| **prior == cue)
                && held.captions.limits.remove_punctuation == limits.remove_punctuation
        }) {
            result.push(clip.clone());
            continue;
        }
        titles::grid(held.comp.frame_rate, &mut cue).map_err(BridgeError::OpError)?;
        let at = cue.start;
        let len = cue
            .end
            .checked_sub(at)
            .map_err(|_| BridgeError::InvalidTime)?;
        let prior = base.and_then(|clip| {
            let ClipSource::Comp(id) = clip.source else {
                return None;
            };
            let (content, text) = titles::source(sources.get(&id)?)?;
            Some((id, content, text))
        });
        let text = prior.map_or_else(|| template.clone(), |(_, _, t)| t.clone());
        let source_in = base.map_or(Rational::ZERO, |clip| clip.source_in);
        let origin = at
            .checked_sub(source_in)
            .map_err(|_| BridgeError::InvalidTime)?;
        let written = titles::written(text, cue, origin, &limits).map_err(BridgeError::OpError)?;
        let mut clip = if let Some((source, content, previous)) =
            prior.filter(|(source, _, _)| retain && counts.get(source) == Some(&1))
        {
            if previous != &written {
                let source_comp = sources.get(&source).ok_or(BridgeError::InvalidComp)?;
                write_style(&mut ops, source_comp, content, previous, written);
            }
            base.cloned().ok_or(BridgeError::InvalidItem)?
        } else {
            let (item, mut c) = if let Some(original) = base {
                copied_title(&held.doc, original.clone(), written)?
            } else {
                titles::title(&held.comp, row, written, None).map_err(BridgeError::OpError)?
            };
            if !retain {
                c.id = Uuid::now_v7();
            }
            ops.push(Op::AddItem {
                index: held.doc.items.len() + items,
                item: Box::new(item),
            });
            items += 1;
            c
        };
        clip.place_start = at;
        if clip.place_duration != len {
            if clip.retime.is_some() {
                return Err(BridgeError::InvalidTime);
            }
            clip.place_duration = len;
            clip.source_out = source_in
                .checked_add(len)
                .map_err(|_| BridgeError::InvalidTime)?;
        }
        result.push(clip);
    }
    result.sort_by_key(|clip| clip.place_start);
    ops.extend(
        lumit_core::sequence::edit::row_ops(&held.comp, row, result, row.start_offset)
            .map_err(|_| BridgeError::InvalidTime)?,
    );
    if ops.is_empty() {
        return Ok(());
    }
    layer.commit(Op::Batch { ops })
}

pub(crate) struct SplitWriter<'a> {
    doc: &'a Document,
    sources: Sources<'a>,
    index: usize,
}

impl<'a> SplitWriter<'a> {
    pub(crate) fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            sources: sources(doc),
            index: doc.items.len(),
        }
    }

    pub(crate) fn divide(
        &mut self,
        left: &mut Clip,
        right: &mut Clip,
        word: usize,
        ops: &mut Vec<Op>,
    ) -> Result<(), BridgeError> {
        use lumit_core::captions::visibility::Visibility;
        let id = left.source.id();
        let source = self.sources.sources.get(&id).ok_or(BridgeError::NotText)?;
        let (content, text) = titles::source(source).ok_or(BridgeError::NotText)?;
        let data = text.captions.as_ref().ok_or(BridgeError::NotCaptions)?;
        let mut a = data
            .cues
            .first()
            .cloned()
            .ok_or(BridgeError::NothingToSplit)?;
        if word == 0 || word >= a.words.len() {
            return Err(BridgeError::NothingToSplit);
        }
        let prior = Visibility::read(&a);
        a.extra.remove("original_span");
        a.start = left.source_in;
        a.end = left.source_out;
        let mut b = Cue {
            start: right.source_in,
            end: right.source_out,
            words: Vec::new(),
            breaks: Vec::new(),
            label: None,
            ..a.clone()
        };
        super::grouping::divide(&mut a, &mut b, word, data.limits.speaker_labels);
        Visibility {
            start: prior.start,
            end: None,
        }
        .store(&mut a);
        Visibility {
            start: None,
            end: prior.end,
        }
        .store(&mut b);
        for (part, cue, reuse) in [
            (left, a, self.sources.counts.get(&id) == Some(&1)),
            (right, b, false),
        ] {
            let written = titles::written(text.clone(), cue, Rational::ZERO, &data.limits)
                .map_err(BridgeError::OpError)?;
            if reuse {
                ops.push(Op::SetTextDocument {
                    comp: id,
                    layer: content.id,
                    document: written,
                    graph: None,
                });
            } else {
                let (item, placement) = copied_title(self.doc, part.clone(), written)?;
                *part = placement;
                ops.push(Op::AddItem {
                    index: self.index,
                    item: Box::new(item),
                });
                self.index += 1;
            }
        }
        Ok(())
    }
}

pub(crate) fn enable(layer: &LayerReference, id: Uuid) -> Result<(), BridgeError> {
    let doc = layer.document()?;
    let comp = doc.comp(layer.comp_id).ok_or(BridgeError::InvalidComp)?;
    let row = comp
        .layers
        .iter()
        .find(|l| l.id == layer.layer_id)
        .ok_or(BridgeError::InvalidLayer)?;
    let LayerKind::Sequence { clips } = &row.kind else {
        return Err(BridgeError::NotText);
    };
    let index = clips
        .iter()
        .position(|c| c.id == id)
        .ok_or(BridgeError::InvalidItem)?;
    let mut next = clips.to_vec();
    let clip = &mut next[index];
    if titles::is_caption(clip) {
        return Ok(());
    }
    let source = doc.comp(clip.source.id()).ok_or(BridgeError::NotText)?;
    let (_, text) = titles::source(source).ok_or(BridgeError::NotText)?;
    if text.text.trim().is_empty()
        || text.keys.is_some()
        || text.expression.is_some()
        || text.number.is_some()
    {
        return Err(BridgeError::NotText);
    }
    let cue = Cue {
        start: clip.source_in,
        end: clip.source_out,
        words: Vec::new(),
        breaks: Vec::new(),
        label: None,
        dashes: false,
        item: None,
        offset: None,
        extra: Default::default(),
    };
    let c = lumit_core::captions::wording::retimed(&cue, &text.text);
    let document = titles::written(text.clone(), c, Rational::ZERO, &Limits::default())
        .map_err(BridgeError::OpError)?;
    let (item, placement) = copied_title(&doc, clip.clone(), document)?;
    *clip = placement;
    let mut ops = vec![Op::AddItem {
        index: doc.items.len(),
        item: Box::new(item),
    }];
    ops.extend(
        lumit_core::sequence::edit::row_ops(comp, row, next, row.start_offset)
            .map_err(|_| BridgeError::InvalidTime)?,
    );
    layer.commit(Op::Batch { ops })
}
