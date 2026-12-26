use super::*;

/// The words a layer plays, per footage item, in source time: each item's
/// transcript cut to the stretches of the file the layer plays.
fn heard_words(doc: &Document, source: &Layer) -> Result<Vec<(Uuid, Vec<CueWord>)>, BridgeError> {
    let mut spans: Vec<(Uuid, f64, f64)> = Vec::new();
    spans_of(doc, source, 0, &mut spans);
    if spans.is_empty() {
        return Err(BridgeError::NoAudio);
    }
    let keep = match &source.kind {
        LayerKind::Sequence { clips } => {
            Some(lumit_core::sequence::spoken::clip_references(doc, clips))
        }
        _ => None,
    };
    let mut out: Vec<(Uuid, Vec<CueWord>)> = Vec::new();
    for (item, _, _) in &spans {
        if out.iter().any(|(i, _)| i == item) {
            continue;
        }
        let transcript = doc.transcripts.get(item).ok_or(BridgeError::NoTranscript)?;
        let mine: Vec<(f64, f64)> = spans
            .iter()
            .filter(|(i, _, _)| i == item)
            .map(|(_, a, b)| (*a, *b))
            .collect();
        let words = transcript
            .words
            .iter()
            .enumerate()
            .filter(|(index, w)| {
                if let Some(keep) = &keep {
                    return keep.contains(&(*item, *index));
                }
                let (s, e) = (w.start.0.to_f64(), w.end.0.to_f64());
                mine.iter().any(|(a, b)| e > *a && s < *b)
            })
            .map(|(_, w)| CueWord {
                text: w.text.clone(),
                start: w.start.0,
                end: w.end.0,
                speaker: w.speaker,
                emphasis: false,
            })
            .collect();
        out.push((*item, words));
    }
    Ok(out)
}

/// Every stretch of footage `layer` plays, as the item and its source times,
/// down through the Precomp layers inside it.
fn spans_of(doc: &Document, layer: &Layer, depth: u32, out: &mut Vec<(Uuid, f64, f64)>) {
    if depth > 8 {
        return;
    }
    match &layer.kind {
        LayerKind::Footage { item } => {
            let (low, high) = layer.source_reach();
            out.push((*item, low, high));
        }
        LayerKind::Sequence { clips } => {
            for clip in clips {
                match clip.source {
                    lumit_core::sequence::ClipSource::Footage(item) => {
                        let (a, b) = (clip.source_in.to_f64(), clip.source_out.to_f64());
                        out.push((item, a.min(b), a.max(b)));
                    }
                    lumit_core::sequence::ClipSource::Comp(_) => {
                        if let Some(nested) = lumit_core::multicam::nested_for(doc, clip) {
                            for item in lumit_core::sequence::spoken::sources(doc, &nested) {
                                out.push((item, 0., f64::MAX));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        LayerKind::Precomp { comp } => {
            if let Some(nested) = doc.comp(*comp) {
                for inner in nested.layers.iter().filter(|l| l.switches.audible) {
                    spans_of(doc, inner, depth + 1, out);
                }
            }
        }
        _ => {}
    }
}

/// The usual place for captions: a box most of the comp wide and as tall as
/// the lines, sitting near the bottom, the lines centred and growing upwards.
fn placed_look(comp: &Composition, mut document: TextDocument, lines: u32) -> TextDocument {
    let paragraph = &mut document.paragraph;
    if paragraph.box_width <= 0.0 {
        paragraph.box_width = f64::from(comp.width) * 0.84;
    }
    paragraph.align = lumit_core::text::TextAlign::Centre;
    let leading = document.style.leading.unwrap_or(document.size * 1.2);
    #[allow(clippy::cast_possible_truncation)]
    let height = (leading * f64::from(lines.max(1))) as f32;
    document.paragraph.box_height = height;
    document.paragraph.vertical = lumit_core::text::orientation::VerticalAlign::Bottom;
    document
}

fn caption_layer(
    comp_ref: &CompositionReference,
    comp: &Composition,
    name: String,
    look: crate::api::assets::BridgeTextDocument,
    captions: Captions,
) -> Result<LayerReference, BridgeError> {
    use lumit_core::anim::Property;
    use lumit_core::model::ProjectItem;
    use lumit_core::model::TransformGroup;
    let mut groups: Vec<(Option<Uuid>, Vec<Cue>)> = Vec::new();
    let mut captions = captions;
    let together = captions.limits.speaker_labels == SpeakerLabels::Dashes;
    for cue in std::mem::take(&mut captions.cues) {
        let speaker = (cue.words.first().and_then(|w| w.speaker)).filter(|_| !together);
        if let Some((_, group)) = groups.iter_mut().find(|(id, _)| *id == speaker) {
            group.push(cue);
        } else {
            groups.push((speaker, vec![cue]));
        }
    }
    let multi = groups.len() > 1;
    let mut ops = vec![];
    let mut first = None;
    let doc = comp_ref.document()?;
    let mut index = doc.items.len();
    let mut added = Vec::new();
    for (id, cues) in groups {
        let name = if multi {
            id.and_then(|id| captions.speakers.iter().find(|s| s.id == id))
                .map_or_else(|| name.clone(), |s| format!("{} · {}", name, s.name))
        } else {
            name.clone()
        };
        let mut captions = captions.clone();
        captions.cues = cues;
        captions.speakers.retain(|s| together || Some(s.id) == id);
        let lines = captions.limits.lines;
        let mut document = placed_look(
            comp,
            crate::api::assets::document::text_document_of(look.clone(), Rational::ZERO)?,
            lines,
        );
        document.text = String::new();
        document.expression = None;
        let (anchor_x, anchor_y, lift) = match lumit_text::restyle::caption_centre(&document) {
            Some((x, y)) => (x, y, f64::from(document.paragraph.box_height) * 0.5),
            None => {
                let block = lumit_text::layout(
                    &lumit_text::TextBlock::of(&document, "Ag"),
                    !document.animators.is_empty(),
                );
                let bottom = block
                    .lines
                    .last()
                    .map_or(block.height as f32, |l| l.baseline + block.descent);
                (
                    f64::from(block.left + block.right) * 0.5,
                    f64::from(bottom),
                    0.0,
                )
            }
        };
        let step = f64::from(document.paragraph.box_height) + document.size * 0.25;
        document.captions = Some(Arc::new(captions));
        let layer = crate::edits::base_layer(
            name,
            LayerKind::Text { document },
            comp.duration.0,
            TransformGroup {
                anchor_x: Property::fixed(anchor_x),
                anchor_y: Property::fixed(anchor_y),
                position_x: Property::fixed(f64::from(comp.width) * 0.5),
                position_y: Property::fixed(f64::from(comp.height) * 0.925 - lift),
                ..TransformGroup::default()
            },
        );
        let (mut row, items) = titles::convert(&doc, comp, layer).map_err(BridgeError::OpError)?;
        if let LayerKind::Sequence { clips } = &row.kind {
            if let Some((start, end)) = lumit_core::sequence::clips_span(clips) {
                row.in_point = lumit_core::time::CompTime(start);
                row.out_point = lumit_core::time::CompTime(end);
            }
        }
        crate::edits::solo_on_arrival(&mut row, comp.layers.iter());
        let id = row.id;
        first.get_or_insert(id);
        added.push((row, items, step));
    }
    let mut placements = vec![];
    for (i, (row, _, _)) in added.iter().enumerate() {
        if let LayerKind::Sequence { clips } = &row.kind {
            for (j, clip) in clips.iter().enumerate() {
                placements.push((clip.place_start, clip.place_end(), i, j));
            }
        }
    }
    placements.sort_by_key(|v| v.0);
    let mut ends = Vec::new();
    for (start, end, i, j) in placements {
        let slot = ends.iter().position(|t| *t <= start).unwrap_or(ends.len());
        if slot == ends.len() {
            ends.push(end);
        } else {
            ends[slot] = end;
        }
        if slot > 0 {
            let (_, items, step) = &mut added[i];
            if let Some(ProjectItem::Composition(artwork)) = items.get_mut(j) {
                if let Some(layer) = Arc::make_mut(artwork).layers.first_mut() {
                    let y = &mut layer.transform.position_y;
                    *y = Property::fixed(y.value_at(0.) - *step * slot as f64);
                }
            }
        }
    }
    for (row, items, _) in added {
        for item in items {
            ops.push(Op::AddItem {
                index,
                item: Box::new(item),
            });
            index += 1;
        }
        ops.push(Op::AddLayer {
            comp: comp.id,
            index: 0,
            layer: Box::new(row),
        });
    }
    let id = first.ok_or(BridgeError::NoSpeech)?;
    comp_ref.commit(Op::Batch { ops })?;
    Ok(LayerReference::new(comp_ref.project, comp.id, id))
}

pub(super) fn check_timing(cue: &mut Cue, source: &lumit_core::transcript::Transcript) {
    let uncertain = cue.words.iter().any(|w| {
        let first = source.words.partition_point(|s| s.start.0 < w.start);
        source.words[first..]
            .iter()
            .take_while(|s| s.start.0 == w.start)
            .any(|s| s.end.0 == w.end && s.text == w.text && s.extra.contains_key("review"))
    });
    if uncertain {
        cue.extra.insert("untimed".into(), true.into());
    } else if cue.words.iter().all(|w| w.start < w.end)
        && cue.words.windows(2).all(|p| p[0].end <= p[1].start)
    {
        cue.extra.remove("untimed");
    }
}

pub(crate) fn create(
    comp_ref: &CompositionReference,
    source: Uuid,
    options: BridgeCaptionOptions,
    look: crate::api::assets::BridgeTextDocument,
) -> Result<LayerReference, BridgeError> {
    let doc = comp_ref.document()?;
    let comp = doc.comp(comp_ref.id).ok_or(BridgeError::InvalidComp)?;
    let layer = comp
        .layers
        .iter()
        .find(|l| l.id == source)
        .ok_or(BridgeError::InvalidLayer)?;
    if layer.audio_only && matches!(layer.kind, LayerKind::Sequence { .. }) {
        return scoped(comp_ref, vec![source], Vec::new(), None, options, look);
    }
    let heard = heard_words(&doc, layer)?;
    let limits = limits_in(comp, &options.limits);
    let mut speakers: Vec<lumit_core::transcript::Speaker> = Vec::new();
    let mut language = String::new();
    for (item, _) in &heard {
        if let Some(t) = doc.transcripts.get(item) {
            if language.is_empty() {
                language = t.language.clone();
            }
            for s in &t.speakers {
                if !speakers.iter().any(|k| k.id == s.id) {
                    speakers.push(s.clone());
                }
            }
        }
    }
    let names = |id: Uuid| speakers.iter().find(|s| s.id == id).map(|s| s.name.clone());
    let mut cues_out = Vec::new();
    for (item, words) in &heard {
        let language = doc
            .transcripts
            .get(item)
            .map_or("", |t| t.language.as_str());
        let words: Vec<CueWord> = if options.fillers {
            words.clone()
        } else {
            words
                .iter()
                .filter(|w| {
                    !lumit_core::sequence::spoken::fillers::is_hesitation(language, &w.text)
                })
                .cloned()
                .collect()
        };
        let mut groups = std::collections::BTreeMap::new();
        for w in words {
            groups.entry(w.speaker).or_insert_with(Vec::new).push(w);
        }
        let mut groups: Vec<Vec<CueWord>> = groups.into_values().collect();
        if limits.speaker_labels == SpeakerLabels::Dashes {
            groups = vec![groups.concat()];
            groups[0].sort_by_key(|w| w.start);
        }
        for mut cue in groups
            .iter()
            .flat_map(|group| cues::build(group, &limits, &names))
        {
            cue.item = Some(*item);
            if let Some(t) = doc.transcripts.get(item) {
                cue.extra.insert("stream".into(), t.stream.into());
                check_timing(&mut cue, t);
            }
            cues_out.push(cue);
        }
    }
    cues_out.sort_by_key(|cue| cue.start);
    if cues_out.is_empty() {
        return Err(BridgeError::NoSpeech);
    }
    let captions = Captions {
        source: Some(source),
        cues: cues_out,
        language,
        limits,
        speakers,
        extra: serde_json::Map::new(),
    };
    caption_layer(comp_ref, comp, options.name, look, captions)
}

pub(crate) fn scoped(
    comp_ref: &CompositionReference,
    rows: Vec<Uuid>,
    clips: Vec<Uuid>,
    region: Option<(Rational, Rational)>,
    options: BridgeCaptionOptions,
    look: crate::api::assets::BridgeTextDocument,
) -> Result<LayerReference, BridgeError> {
    let doc = comp_ref.document()?;
    let comp = doc.comp(comp_ref.id).ok_or(BridgeError::InvalidComp)?;
    let whole = rows.is_empty() && clips.is_empty();
    let heard = lumit_core::sequence::spoken::heard(&doc, comp);
    let scope = if whole && region.is_some() {
        heard.iter().map(|h| h.row).collect()
    } else {
        rows.iter().copied().collect()
    };
    let mut speakers = Vec::new();
    let mut language = String::new();
    for h in heard {
        if !whole && !rows.contains(&h.row) && !h.clip.is_some_and(|id| clips.contains(&id)) {
            continue;
        }
        let Some(t) = doc.transcripts.get(&h.item) else {
            continue;
        };
        if language.is_empty() {
            language = t.language.clone();
        }
        for s in &t.speakers {
            if !speakers
                .iter()
                .any(|other: &lumit_core::transcript::Speaker| other.id == s.id)
            {
                speakers.push(s.clone());
            }
        }
    }
    let mut captions = Captions {
        source: None,
        cues: Vec::new(),
        limits: limits_in(comp, &options.limits),
        language,
        speakers,
        extra: Default::default(),
    };
    lumit_core::captions::generate::generate(
        &doc,
        comp,
        scope,
        clips.into_iter().collect(),
        region,
        options.fillers,
        &mut captions,
    );
    if captions.cues.is_empty() {
        return Err(BridgeError::NoSpeech);
    }
    caption_layer(comp_ref, comp, options.name, look, captions)
}

pub(crate) fn import(
    comp_ref: &CompositionReference,
    path: String,
    name: String,
    look: crate::api::assets::BridgeTextDocument,
) -> Result<LayerReference, BridgeError> {
    let bytes = lumit_ingress::files::read(std::path::Path::new(&path))
        .map_err(|_| BridgeError::CaptionsUnreadable(0))?;
    from_bytes(comp_ref, &path, &bytes, name, look)
}

pub(crate) fn from_bytes(
    comp_ref: &CompositionReference,
    path: &str,
    bytes: &[u8],
    name: String,
    look: crate::api::assets::BridgeTextDocument,
) -> Result<LayerReference, BridgeError> {
    let cues_in = lumit_core::captions::read_bytes(path, bytes).map_err(|e| match e {
        lumit_core::captions::CaptionsError::Unreadable { line } => {
            BridgeError::CaptionsUnreadable(u32::try_from(line).unwrap_or(u32::MAX))
        }
        lumit_core::captions::CaptionsError::Empty => BridgeError::CaptionsUnreadable(0),
    })?;
    let doc = comp_ref.document()?;
    let comp = doc.comp(comp_ref.id).ok_or(BridgeError::InvalidComp)?;
    let mut cues = lumit_core::captions::tidy(cues_in);
    let mut speakers: Vec<lumit_core::transcript::Speaker> = Vec::new();
    for cue in &mut cues {
        let Some(name) = cue.label.as_deref().and_then(|l| l.strip_suffix(':')) else {
            continue;
        };
        let id = speakers.iter().find(|s| s.name == name).map(|s| s.id);
        let id = id.unwrap_or_else(|| {
            let id = Uuid::now_v7();
            let name = name.to_owned();
            speakers.push(lumit_core::transcript::Speaker { id, name });
            id
        });
        for word in &mut cue.words {
            word.speaker = Some(id);
        }
    }
    let mut limits = Limits::default();
    if !speakers.is_empty() {
        limits.speaker_labels = lumit_core::captions::cues::SpeakerLabels::Names;
    }
    let captions = Captions {
        source: None,
        cues: cues
            .into_iter()
            .map(|mut c| {
                c.extra.insert("authored".into(), true.into());
                c
            })
            .collect(),
        language: String::new(),
        limits,
        speakers,
        extra: serde_json::Map::new(),
    };
    caption_layer(comp_ref, comp, name, look, captions)
}

pub(crate) fn heard_items(
    layer: &LayerReference,
) -> Result<Vec<crate::api::footage::FootageReference>, BridgeError> {
    let doc = layer.document()?;
    let comp = doc.comp(layer.comp_id).ok_or(BridgeError::InvalidComp)?;
    let found = comp
        .layers
        .iter()
        .find(|l| l.id == layer.layer_id)
        .ok_or(BridgeError::InvalidLayer)?;
    let mut spans = Vec::new();
    spans_of(&doc, found, 0, &mut spans);
    let mut items: Vec<Uuid> = Vec::new();
    for (item, _, _) in spans {
        if !items.contains(&item) {
            items.push(item);
        }
    }
    Ok(items
        .into_iter()
        .map(|item| crate::api::footage::FootageReference::new(layer.project_id, item))
        .collect())
}
