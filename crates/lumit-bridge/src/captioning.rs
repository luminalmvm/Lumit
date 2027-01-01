use std::sync::Arc;

use lumit_core::{
    captions::{
        cues::{self, Cue, CueWord, Limits, SpeakerLabels},
        show, srt, titles, vtt, Captions,
    },
    model::{Composition, Document, Layer, LayerKind, TextDocument},
    ops::Op,
    time::Rational,
};
use uuid::Uuid;

use crate::{
    api::{
        captions::{
            BridgeCaptionFormat, BridgeCaptionLimits, BridgeCaptionOptions, BridgeCaptions,
            BridgeCue, BridgeCueWord, BridgeSpeakerLabels,
        },
        composition::CompositionReference,
        layer::LayerReference,
        transcript::BridgeSpeaker,
        BridgeError,
    },
    speech::{bridge_time, time_of},
};

pub(crate) mod edit;
pub(crate) mod files;
pub(crate) mod grouping;
pub(crate) mod make;
pub(crate) mod placement;
pub(crate) mod timing;
pub(crate) mod titles_edit;

const TYPED_SECONDS: i64 = 2;

fn seconds_of_frames(comp: &Composition, frames: u32) -> Rational {
    let (num, den) = (comp.frame_rate.num(), comp.frame_rate.den());
    Rational::new(i64::from(frames) * i64::from(den), i64::from(num.max(1)))
        .unwrap_or(Rational::ZERO)
}

fn frames_of_seconds(comp: &Composition, seconds: Rational) -> u32 {
    let frames = seconds.to_f64() * comp.frame_rate.fps();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let frames = frames.round().max(0.0) as u32;
    frames
}

fn millis(seconds: Rational) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = (seconds.to_f64() * 1000.0).round().max(0.0) as u32;
    ms
}

fn of_millis(ms: u32) -> Rational {
    Rational::new(i64::from(ms), 1000).unwrap_or(Rational::ZERO)
}

pub(crate) fn limits_in(comp: &Composition, limits: &BridgeCaptionLimits) -> Limits {
    Limits {
        chars_per_line: limits.chars_per_line.clamp(1, 200),
        lines: limits.lines.clamp(1, 4),
        words: limits.words,
        min_duration: of_millis(limits.min_duration_ms.max(10)),
        max_duration: of_millis(limits.max_duration_ms.max(limits.min_duration_ms).max(10)),
        gap: seconds_of_frames(comp, limits.gap_frames),
        fill_gaps_up_to: of_millis(limits.fill_gaps_up_to_ms),
        reading_speed: limits.reading_speed,
        split_on_speaker: limits.split_on_speaker,
        split_punctuation: limits.split_punctuation,
        remove_punctuation: limits.remove_punctuation,
        pause: of_millis(limits.pause_ms),
        balance_lines: limits.balance_lines,
        speaker_labels: match limits.speaker_labels {
            BridgeSpeakerLabels::Off => SpeakerLabels::Off,
            BridgeSpeakerLabels::Names => SpeakerLabels::Names,
            BridgeSpeakerLabels::Dashes => SpeakerLabels::Dashes,
        },
    }
}

pub(crate) fn limits_out(comp: &Composition, limits: &Limits) -> BridgeCaptionLimits {
    BridgeCaptionLimits {
        chars_per_line: limits.chars_per_line,
        lines: limits.lines,
        words: limits.words,
        min_duration_ms: millis(limits.min_duration),
        max_duration_ms: millis(limits.max_duration),
        gap_frames: frames_of_seconds(comp, limits.gap),
        fill_gaps_up_to_ms: millis(limits.fill_gaps_up_to),
        reading_speed: limits.reading_speed,
        split_on_speaker: limits.split_on_speaker,
        split_punctuation: limits.split_punctuation,
        remove_punctuation: limits.remove_punctuation,
        pause_ms: millis(limits.pause),
        balance_lines: limits.balance_lines,
        speaker_labels: match limits.speaker_labels {
            SpeakerLabels::Off => BridgeSpeakerLabels::Off,
            SpeakerLabels::Names => BridgeSpeakerLabels::Names,
            SpeakerLabels::Dashes => BridgeSpeakerLabels::Dashes,
        },
    }
}

pub(crate) fn default_limits(comp: &Composition, language: &str) -> BridgeCaptionLimits {
    limits_out(comp, &Limits::for_language(language))
}

struct Held {
    doc: Arc<Document>,
    comp: Composition,
    layer: Layer,
    captions: Arc<Captions>,
}

pub(crate) fn ordered(doc: &Document, row: &Layer) -> Option<Arc<Captions>> {
    let mut list = titles::read(doc, row)?;
    if !list.cues.is_sorted_by_key(|cue| cue.start) {
        Arc::make_mut(&mut list).cues.sort_by_key(|cue| cue.start);
    }
    Some(list)
}

fn comp_and_layer<'d>(
    doc: &'d Document,
    layer: &LayerReference,
) -> Result<(&'d Composition, &'d Layer), BridgeError> {
    let comp = doc.comp(layer.comp_id).ok_or(BridgeError::InvalidComp)?;
    let found = comp
        .layers
        .iter()
        .find(|l| l.id == layer.layer_id)
        .ok_or(BridgeError::InvalidLayer)?;
    Ok((comp, found))
}

fn held(layer: &LayerReference) -> Result<Held, BridgeError> {
    let doc = layer.document()?;
    let (comp, found) = comp_and_layer(&doc, layer)?;
    let captions = ordered(&doc, found).ok_or(BridgeError::NotCaptions)?;
    Ok(Held {
        comp: comp.clone(),
        layer: found.clone(),
        captions,
        doc,
    })
}

pub(crate) fn view(layer: &LayerReference) -> Result<Option<BridgeCaptions>, BridgeError> {
    let doc = layer.document()?;
    let (comp, found) = comp_and_layer(&doc, layer)?;
    let Some(captions) = ordered(&doc, found) else {
        return Ok(None);
    };
    let local = |v: Rational| v.checked_add(found.start_offset.0).ok().map(bridge_time);
    let cues: Vec<BridgeCue> = captions
        .cues
        .iter()
        .enumerate()
        .map(|(index, cue)| {
            let displayed = cue.displayed(&captions.limits);
            let original = matches!(displayed, std::borrow::Cow::Owned(_)).then(|| cue.text());
            let cue = displayed.as_ref();
            BridgeCue {
                original,
                clip: titles::clip_id(cue),
                can_group_next: captions
                    .cues
                    .get(index + 1)
                    .is_some_and(|right| grouping::compatible(cue, right)),
                protected: edit::protected(cue),
                index: u32::try_from(index).unwrap_or(u32::MAX),
                start: local(cue.start),
                end: local(cue.end),
                text: cue.lines().join("\n"),
                words: cue
                    .words
                    .iter()
                    .map(|w| BridgeCueWord {
                        needs_review: w.start >= w.end || cue.extra.contains_key("untimed"),
                        text: w.text.clone(),
                        start: local(w.start),
                        end: local(w.end),
                        emphasis: w.emphasis,
                    })
                    .collect(),
                breaks: cue
                    .breaks
                    .iter()
                    .map(|&b| u32::try_from(b).unwrap_or(u32::MAX))
                    .collect(),
                label: cue.label.clone(),
                speaker: cue
                    .words
                    .first()
                    .and_then(|w| w.speaker)
                    .map(|s| s.to_string()),
                #[allow(clippy::cast_possible_truncation)]
                reading_speed: cue.reading_speed() as f32,
                offset_x: cue.offset.map_or(0.0, |o| o[0]),
                offset_y: cue.offset.map_or(0.0, |o| o[1]),
            }
        })
        .collect();
    Ok(Some(BridgeCaptions {
        language: captions.language.clone(),
        limits: limits_out(comp, &captions.limits),
        speakers: captions
            .speakers
            .iter()
            .map(|s| BridgeSpeaker {
                id: s.id.to_string(),
                name: s.name.clone(),
            })
            .collect(),
        cues,
    }))
}

pub(crate) fn caption_layers(
    comp: &CompositionReference,
) -> Result<Vec<LayerReference>, BridgeError> {
    let found = comp.composition()?;
    Ok(found
        .layers
        .iter()
        .filter(|l| titles::is_row(l) || titles::kept_layer(l).is_some())
        .map(|l| LayerReference::new(comp.project, comp.id, l.id))
        .collect())
}

fn local_time(held: &Held, t: Rational) -> Result<Rational, BridgeError> {
    t.checked_sub(held.layer.start_offset.0)
        .map_err(|_| BridgeError::InvalidTime)
}

fn commit_cues(
    layer: &LayerReference,
    at: usize,
    remove: usize,
    cues: Vec<Cue>,
) -> Result<(), BridgeError> {
    let held = held(layer)?;
    let mut next = (*held.captions).clone();
    let end = at
        .checked_add(remove)
        .filter(|&v| v <= next.cues.len())
        .ok_or(BridgeError::InvalidItem)?;
    next.cues.splice(at..end, cues);
    titles_edit::commit(layer, &held, next)
}
fn commit_all(layer: &LayerReference, captions: Captions) -> Result<(), BridgeError> {
    titles_edit::commit(layer, &held(layer)?, captions)
}

fn cue(held: &Held, index: u32) -> Result<Cue, BridgeError> {
    held.captions
        .cues
        .get(index as usize)
        .cloned()
        .ok_or(BridgeError::InvalidItem)
}
