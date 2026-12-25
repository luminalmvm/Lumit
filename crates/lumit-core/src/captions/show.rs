//! What a caption layer shows at one moment, and where each word sits in time.
//!
//! # In plain terms
//!
//! Captions made from a layer keep their words in the source time of the
//! footage they were heard in. To show them, the moment on screen is turned
//! into "which footage, and how far in" through the source layer's clips,
//! trims and Retime, the caption being said there is found, and each of its
//! words is carried back the same way to the moment it is heard in the edit. A
//! word whose moment is not in the edit any more, because that stretch was cut
//! out, is left out of the caption.
//!
//! Captions on their own clock skip all of that: their times are the caption
//! layer's own.
//!
//! # Thread role and contract
//!
//! Pure reads of a document snapshot, on whichever thread renders or keys a
//! frame. No IO, no clocks. The same snapshot and moment always give the same
//! answer.

use std::{borrow::Cow, sync::Arc};

use uuid::Uuid;

use crate::{
    expression::ExpressionContext,
    group::{retime::GroupClocks, LayerGroup},
    model::{Composition, Document, Layer, LayerKind, TextDocument},
    sequence::{list::Clips, Clip, ClipSource},
    text::SpokenWord,
};

use super::{cues::Cue, Captions};

mod index;

#[cfg(test)]
use index::Cues;
use index::Index;

/// How far either side of the moment on screen a caption's other words are
/// always looked for, in seconds. Further at a slower speed, and anywhere in
/// the stretch the caption itself shows over.
const WINDOW: f64 = 12.0;

const EDGE: f64 = 1e-6;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    /// The caption's text, its lines on lines of their own. Empty between
    /// captions.
    pub text: String,
    /// Each word's characters in `text`, and when it is said in the caption
    /// layer's own seconds.
    pub words: Vec<SpokenWord>,
    /// Each of `words`' place in the cue's own words.
    pub places: Vec<usize>,
    pub cue: Option<usize>,
    /// How far the cue is moved from where the layer puts it, in the layer's
    /// own pixels.
    pub offset: [f64; 2],
}

/// What a Text layer says at the moment `context` names, when each word of
/// it is said, and how far its words are moved off their place: a caption
/// layer's caption, or any other layer's own text, whose words have no times.
/// Words an expression gives are moved so the side the lines line up on stays
/// where the typed words put it.
#[must_use]
pub fn spoken(
    document: &TextDocument,
    context: Arc<ExpressionContext>,
) -> (Cow<'_, str>, Vec<SpokenWord>, [f64; 2]) {
    match &document.captions {
        Some(captions) => {
            let mut shown = at(captions, &context);
            if shown
                .cue
                .and_then(|i| captions.cues.get(i))
                .is_some_and(|c| c.extra.contains_key("untimed"))
            {
                shown.words.clear();
            } else {
                shown.words.retain(|w| w.start < w.end);
            }
            (Cow::Owned(shown.text), shown.words, shown.offset)
        }
        None => {
            let line = document.resolved_text(context);
            let moved = typed_side(document, &line);
            (line, Vec::new(), moved)
        }
    }
}

/// Whether words an expression, a number or keys give are lined up on the
/// typed words' side: point text, straight, centred or on the right.
fn follows_typed_side(document: &TextDocument) -> bool {
    (document.expression.is_some() || document.number.is_some() || document.keys.is_some())
        && document.path.is_none()
        && document.paragraph.box_width <= 0.0
        && document.paragraph.align != crate::text::TextAlign::Left
}

/// How far `line` is moved so its centre or right edge sits where the typed
/// words' does. Retyping moves the anchor instead, which words that change
/// every frame cannot do.
#[must_use]
pub fn typed_side(document: &TextDocument, line: &str) -> [f64; 2] {
    if !follows_typed_side(document) || line == document.text {
        return [0.0; 2];
    }
    let side = |b: [f64; 4]| match document.paragraph.align {
        crate::text::TextAlign::Centre => (b[0] + b[2]) * 0.5,
        _ => b[2],
    };
    let typed = crate::text::words_box(document, &document.text);
    match typed.zip(crate::text::words_box(document, line)) {
        Some((typed, shown)) => [side(typed) - side(shown), 0.0],
        None => [0.0; 2],
    }
}

/// How far the words `layer` shows at the comp time `context` names are
/// moved from where the layer puts it, in the layer's own pixels: a caption's,
/// or words an expression gives ([`spoken`]), and nought for any other layer.
/// The same clock [`spoken`] reads, so the words and their place agree.
#[must_use]
pub fn moved(layer: &Layer, context: &ExpressionContext) -> (f64, f64) {
    let LayerKind::Text { document } = &layer.kind else {
        return (0.0, 0.0);
    };
    let Some(captions) = document.captions.as_deref() else {
        if !follows_typed_side(document) {
            return (0.0, 0.0);
        }
        let moment = ExpressionContext {
            layer: Some(layer.id),
            ..context.clone()
        };
        let [x, y] = spoken(document, Arc::new(moment)).2;
        return (x, y);
    };
    if captions.cues.iter().all(|c| c.offset.is_none()) {
        return (0.0, 0.0);
    }
    let moment = ExpressionContext {
        layer: Some(layer.id),
        ..context.clone()
    };
    let [x, y] = at(captions, &moment).offset;
    (x, y)
}

#[must_use]
pub fn at(captions: &Captions, context: &ExpressionContext) -> Shown {
    let t = context.comp_time;
    let comp = context.comp.and_then(|id| context.document.comp(id));
    let offset = comp
        .and_then(|c| c.layers.iter().find(|l| Some(l.id) == context.layer))
        .map_or(0.0, |l| l.start_offset.0.to_f64());
    let source = made_from(captions, comp);
    said_at(&context.document, captions, source, t, offset, None)
}

fn made_from<'c>(captions: &Captions, comp: Option<&'c Composition>) -> Option<&'c Layer> {
    let id = captions.source?;
    comp?.layers.iter().find(|l| l.id == id)
}

fn said_at(
    doc: &Document,
    captions: &Captions,
    source: Option<&Layer>,
    t: f64,
    offset: f64,
    index: Option<&Index>,
) -> Shown {
    match source {
        Some(layer) => linked(doc, captions, layer, t, offset, index),
        // Unlinked, or the layer they were made from has gone: the cues on
        // this layer's own clock show by it.
        None => own(captions, t - offset, index),
    }
}

pub(crate) fn interval(
    doc: &Document,
    comp: &Composition,
    captions: &Captions,
    t: f64,
    offset: f64,
) -> Option<(f64, f64)> {
    if let Some(layer) = captions
        .source
        .and_then(|id| comp.layers.iter().find(|l| l.id == id))
    {
        let (_, cue, heard) = active_link(doc, captions, layer, t, None)?;
        let edge = |s: f64| {
            place(doc, layer, heard.item, s, t, 0, Search::Playing)
                .map(|(at, _)| at)
                .or_else(|| {
                    (heard.speed.abs() > 1e-6).then(|| t + (s - heard.source) / heard.speed)
                })
        };
        let a = edge(cue.start.to_f64())?;
        let b = edge(cue.end.to_f64())?;
        return Some((
            a.min(b).max(layer.in_point.0.to_f64()),
            a.max(b).min(layer.out_point.0.to_f64()),
        ));
    }
    let local = t - offset;
    let i = captions.cues.partition_point(|c| c.start.to_f64() <= local);
    let cue = captions.cues.get(i.checked_sub(1)?)?;
    (local < cue.end.to_f64()).then(|| (cue.start.to_f64() + offset, cue.end.to_f64() + offset))
}

/// Captions on the caption layer's own clock, at its time `lt`. A cue kept in
/// a footage item's time whose layer has gone shows nothing.
fn own(captions: &Captions, lt: f64, ix: Option<&Index>) -> Shown {
    if super::titles::timed(captions) {
        return captions.cues.first().map_or_else(Shown::default, |c| {
            compose(0, &c.displayed(&captions.limits), |a, b| Some((a, b)))
        });
    }
    if let Some(ix) = ix {
        return ix.cues_at(None, lt).min().map_or_else(Shown::default, |i| {
            compose(i, &captions.cues[i].displayed(&captions.limits), |a, b| {
                Some((a, b))
            })
        });
    }
    let Some((index, cue)) = captions.cues.iter().enumerate().find(|(_, c)| {
        (captions.source.is_none() || c.item.is_none())
            && c.start.to_f64() <= lt
            && lt < c.end.to_f64()
    }) else {
        return Shown::default();
    };
    compose(index, &cue.displayed(&captions.limits), |start, end| {
        Some((start, end))
    })
}

fn active_link<'a>(
    doc: &Document,
    captions: &'a Captions,
    layer: &Layer,
    t: f64,
    ix: Option<&Index>,
) -> Option<(usize, &'a Cue, Heard)> {
    let covering = |item: Uuid, s: f64| {
        let s = s + EDGE;
        if let Some(ix) = ix {
            return ix
                .cues_at(Some(item), s)
                .min()
                .map(|i| (i, &captions.cues[i]));
        }
        captions
            .cues
            .iter()
            .enumerate()
            .find(|(_, c)| c.item == Some(item) && c.start.to_f64() <= s && s < c.end.to_f64())
    };
    let only = ix.and_then(|i| i.clips_at(t - layer.start_offset.0.to_f64()));
    let heard = heard_in(
        doc,
        layer,
        t,
        &|item, s| covering(item, s).is_some(),
        0,
        only.as_deref(),
    )?;
    let (index, cue) = covering(heard.item, heard.source)?;
    Some((index, cue, heard))
}

fn linked(
    doc: &Document,
    captions: &Captions,
    layer: &Layer,
    t: f64,
    offset: f64,
    ix: Option<&Index>,
) -> Shown {
    let Some((index, cue, heard)) = active_link(doc, captions, layer, t, ix) else {
        return Shown::default();
    };
    let item = heard.item;
    let (start, end) = (cue.start.to_f64(), cue.end.to_f64());
    let reach = WINDOW.max((end - start) / heard.speed.abs().max(1e-6));
    let map = |s| place(doc, layer, item, s, t, 0, Search::Playing);
    let ends = map(start).zip(map(end));
    let shows = ends.map(|((a, _), (b, _))| (a.min(b), a.max(b)));
    compose(index, &cue.displayed(&captions.limits), |start, end| {
        let a = map(start);
        let b = map(end);
        if heard.speed.abs() > 1e-6
            && !cue.extra.contains_key("untimed")
            && map((start + end) * 0.5).is_none()
        {
            return None;
        }
        let (at, until) = match (a, b) {
            (Some((a, _)), Some((b, _))) => (a.min(b), a.max(b)),
            (Some((a, speed)), None) if speed.abs() > 1e-6 => {
                let b = a + (end - start) / speed;
                (a.min(b), a.max(b))
            }
            (None, Some((b, speed))) if speed.abs() > 1e-6 => {
                let a = b - (end - start) / speed;
                (a.min(b), a.max(b))
            }
            _ if heard.speed.abs() < 1e-6 && start <= heard.source && heard.source < end => {
                (t, t + reach)
            }
            _ => return None,
        };
        let inside = shows.is_some_and(|(a, b)| at >= a && at <= b);
        if !inside && (at - t).abs() > reach {
            return None;
        }
        Some((at - offset, until - offset))
    })
}

const DEPTH: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub item: Uuid,
    pub source: f64,
    pub speed: f64,
}

/// Which footage `layer` plays at comp time `t`, how far into it and how fast,
/// taking only what `wanted` accepts of an item and a moment in it. Where
/// several play at once, in a dissolve or inside a Precomp layer, the first
/// accepted wins: the later clip, or the top layer inside.
#[must_use]
pub fn heard_at(
    doc: &Document,
    layer: &Layer,
    t: f64,
    wanted: &dyn Fn(Uuid, f64) -> bool,
) -> Option<Heard> {
    heard_in(doc, layer, t, wanted, 0, None)
}

fn picked<'c>(
    clips: &'c [Clip],
    only: Option<&'c [usize]>,
) -> impl DoubleEndedIterator<Item = &'c Clip> {
    let every: &[Clip] = if only.is_none() { clips } else { &[] };
    let some = only.unwrap_or_default().iter();
    every
        .iter()
        .chain(some.filter_map(move |&at| clips.get(at)))
}

fn heard_in(
    doc: &Document,
    layer: &Layer,
    t: f64,
    wanted: &dyn Fn(Uuid, f64) -> bool,
    depth: u32,
    only: Option<&[usize]>,
) -> Option<Heard> {
    use crate::retime::property_speed_at as speed;
    if depth > DEPTH || t < layer.in_point.0.to_f64() || t >= layer.out_point.0.to_f64() {
        return None;
    }
    let lt = crate::time::layer_time(t, layer.start_offset.0);
    let heard = |item: Uuid, source: f64, speed: f64| {
        wanted(item, source).then_some(Heard {
            item,
            source,
            speed,
        })
    };
    match &layer.kind {
        LayerKind::Footage { item } => heard(*item, layer.source_time_at(lt), layer.speed_at(lt)),
        // In a dissolve the later clip is the one coming in.
        LayerKind::Sequence { clips } => {
            clips.playing(lt).rev().find_map(|clip| match clip.source {
                ClipSource::Footage(item) => heard(
                    item,
                    clip.source_time(lt),
                    speed(clip.retime.as_ref(), lt - clip.place_start.to_f64()),
                ),
                ClipSource::Comp(_) => {
                    let nested = crate::multicam::nested_for(doc, clip)?;
                    let inner = clip.source_time(lt);
                    let found = crate::sequence::spoken::heard_layers(&nested)
                        .find_map(|(_, l)| heard_in(doc, l, inner, wanted, depth + 1, None));
                    found.map(|h| Heard {
                        speed: h.speed * clip.speed_at(lt),
                        ..h
                    })
                }
                ClipSource::Solid(_) | ClipSource::Adjustment => None,
            })
        }
        LayerKind::Precomp { comp } => {
            let nested = doc.comp(*comp)?;
            let inner = crate::model::nested_source_time(layer, nested, lt);
            let outer = layer.speed_at(lt);
            nested
                .layers
                .iter()
                .filter(|l| l.switches.audible)
                .find_map(|l| heard_in(doc, l, inner, wanted, depth + 1, None))
                .map(|h| Heard {
                    speed: h.speed * outer,
                    ..h
                })
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Search {
    Playing,
    Nearest,
}

fn neighbours<'a>(
    clips: &'a Clips,
    clip: &'a Clip,
    forward: bool,
) -> impl Iterator<Item = &'a Clip> {
    std::iter::successors(Some(clip), move |&current| {
        let edge = if forward {
            current.place_end()
        } else {
            current.place_start
        };
        let at = if forward {
            edge.to_f64()
        } else {
            edge.to_f64().next_down()
        };
        clips.playing(at).find(|other| {
            let (left, right) = if forward {
                (current, *other)
            } else {
                (*other, current)
            };
            left.place_end() == right.place_start
                && left.place_start < right.place_start
                && left.source == right.source
                && left.angle == right.angle
                && left.audio_streams == right.audio_streams
                && left.source_out <= right.source_in
        })
    })
    .skip(1)
}

/// The comp time nearest `t` at which `layer` plays moment `s` of `item`, and
/// how fast it plays there, or `None` when that moment is not in the edit.
fn place(
    doc: &Document,
    layer: &Layer,
    item: Uuid,
    s: f64,
    t: f64,
    depth: u32,
    search: Search,
) -> Option<(f64, f64)> {
    if depth > DEPTH {
        return None;
    }
    let offset = layer.start_offset.0.to_f64();
    let (from, to) = (layer.in_point.0.to_f64(), layer.out_point.0.to_f64());
    let near = |at: f64| at >= from && at < to;
    // A layer's own clock to the moment it shows, and back: through its
    // Retime when it has one.
    let outer = |inner: f64| -> Option<f64> {
        match &layer.retime {
            None => Some(inner),
            Some(map) => inverse(map, from - offset, to - offset, inner, t - offset),
        }
    };
    match &layer.kind {
        LayerKind::Footage { item: own } if *own == item => {
            let lt = outer(s)?;
            let speed = layer.speed_at(lt);
            let at = offset + lt;
            near(at).then_some((at, speed))
        }
        LayerKind::Sequence { clips } => {
            let locate = |clip: &Clip| {
                let (s, inner_speed) = match clip.source {
                    ClipSource::Footage(id) if id == item => (s, 1.),
                    ClipSource::Comp(_) if depth < DEPTH => {
                        let nested = crate::multicam::nested_for(doc, clip)?;
                        let local = (t - offset)
                            .max(clip.place_start.to_f64())
                            .min(clip.place_start.to_f64() + clip.place_duration.to_f64());
                        let layers = crate::sequence::spoken::heard_layers(&nested).map(|(_, l)| l);
                        nearest(doc, layers, item, s, clip.source_time(local), depth, search)?
                    }
                    _ => return None,
                };
                let place_start = clip.place_start.to_f64();
                let length = clip.place_duration.to_f64();
                let local = match &clip.retime {
                    None => {
                        let (a, b) = (clip.source_in.to_f64(), clip.source_out.to_f64());
                        (s >= a && s <= b).then_some(s - a)?
                    }
                    Some(map) => inverse(map, 0.0, length, s, t - offset - place_start)?,
                };
                let speed = crate::retime::property_speed_at(clip.retime.as_ref(), local);
                let at = offset + place_start + local;
                (near(at) && local >= 0. && local <= length).then_some((at, speed * inner_speed))
            };
            match search {
                Search::Nearest => clips
                    .iter()
                    .filter_map(locate)
                    .min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs())),
                Search::Playing => clips.playing(t - offset).rev().find_map(|clip| {
                    locate(clip).or_else(|| {
                        let forward = s >= clip.source_time(t - offset);
                        if matches!(clip.source, ClipSource::Comp(_)) {
                            return neighbours(clips, clip, !forward)
                                .chain(neighbours(clips, clip, forward))
                                .find_map(locate);
                        }
                        neighbours(clips, clip, forward)
                            .take_while(|c| {
                                if forward {
                                    c.source_in.to_f64() <= s
                                } else {
                                    c.source_out.to_f64() >= s
                                }
                            })
                            .find_map(locate)
                    })
                }),
            }
        }
        LayerKind::Precomp { comp } => {
            let nested = doc.comp(*comp)?;
            let inner_t = crate::model::nested_source_time(layer, nested, t - offset);
            let (inner, speed) = nested
                .layers
                .iter()
                .filter(|l| l.switches.audible)
                .filter_map(|l| place(doc, l, item, s, inner_t, depth + 1, search))
                .min_by(|a, b| (a.0 - inner_t).abs().total_cmp(&(b.0 - inner_t).abs()))?;
            let lt = outer(inner)?;
            let at = offset + lt;
            let outer_speed = layer.speed_at(lt);
            near(at).then_some((at, speed * outer_speed))
        }
        _ => None,
    }
}

fn nearest<'a>(
    doc: &Document,
    layers: impl Iterator<Item = &'a Layer>,
    item: Uuid,
    s: f64,
    t: f64,
    depth: u32,
    search: Search,
) -> Option<(f64, f64)> {
    layers
        .filter_map(|l| place(doc, l, item, s, t, depth + 1, search))
        .min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()))
}

/// Where a cue's start and end fall by `place`, in order. An end the edit
/// leaves out is put where the other's speed would carry it.
fn stretch(cue: &Interval, place: impl Fn(f64) -> Option<(f64, f64)>) -> Option<(f64, f64)> {
    let (start, end) = (cue.start.to_f64(), cue.end.to_f64());
    let on = |(at, speed): (f64, f64), by: f64| (speed.abs() > 1e-6).then_some(at + by / speed);
    let (a, b) = match (place(start), place(end)) {
        (Some(a), Some(b)) => (a.0, b.0),
        (Some(a), None) => (a.0, on(a, end - start)?),
        (None, Some(b)) => (on(b, start - end)?, b.0),
        (None, None) => return None,
    };
    Some((a.min(b), a.max(b)))
}

/// The input of `map` between `lo` and `hi` nearest `near` at which it gives
/// `target`, for a Retime map that may slow, stop or run backwards. Found by
/// stepping from key to key for a change of side and halving in on it.
fn inverse(map: &crate::anim::Property, lo: f64, hi: f64, target: f64, near: f64) -> Option<f64> {
    use crate::anim::{Animation, SideInterp};
    if !lo.is_finite() || !hi.is_finite() || hi <= lo {
        return None;
    }
    let mut best: Option<f64> = None;
    let Animation::Keyframed(keys) = &map.animation else {
        scan(map, (lo, hi), 64, target, near, &mut best);
        return best;
    };
    // A straight stretch between two keys runs one way, so one step finds
    // its root; a curved one, or either side of the keys, takes a few.
    let mut from = lo;
    for (i, key) in keys.iter().enumerate() {
        let to = key.time.to_f64().min(hi);
        if to <= from {
            continue;
        }
        let straight = i.checked_sub(1).and_then(|k| keys.get(k)).is_some_and(|b| {
            matches!(b.interp_out, SideInterp::Linear)
                && matches!(key.interp_in, SideInterp::Linear)
        });
        let steps = if straight { 1 } else { 8 };
        scan(map, (from, to), steps, target, near, &mut best);
        from = to;
    }
    if from < hi {
        scan(map, (from, hi), 8, target, near, &mut best);
    }
    best
}

fn scan(
    map: &crate::anim::Property,
    (lo, hi): (f64, f64),
    steps: u32,
    target: f64,
    near: f64,
    best: &mut Option<f64>,
) {
    let map = |x: f64| map.value_at(x);
    let step = (hi - lo) / f64::from(steps);
    let mut a = lo;
    let mut fa = map(a) - target;
    for i in 1..=steps {
        let b = if i == steps {
            hi
        } else {
            lo + step * f64::from(i)
        };
        let fb = map(b) - target;
        let root = if fa == 0.0 {
            Some(a)
        } else if fa.signum() != fb.signum() && fb.is_finite() && fa.is_finite() {
            let (mut x0, mut x1, mut f0) = (a, b, fa);
            for _ in 0..40 {
                let mid = 0.5 * (x0 + x1);
                let fm = map(mid) - target;
                if fm == 0.0 {
                    (x0, x1) = (mid, mid);
                    break;
                }
                if fm.signum() == f0.signum() {
                    x0 = mid;
                    f0 = fm;
                } else {
                    x1 = mid;
                }
            }
            Some(0.5 * (x0 + x1))
        } else {
            None
        };
        let root = root.or_else(|| (i == steps && fb == 0.0).then_some(b));
        if let Some(root) = root {
            if best.is_none_or(|b| (root - near).abs() < (b - near).abs()) {
                *best = Some(root);
            }
        }
        a = b;
        fa = fb;
    }
}

fn compose(index: usize, cue: &Cue, when: impl Fn(f64, f64) -> Option<(f64, f64)>) -> Shown {
    let kept: Vec<(usize, f64, f64)> = cue
        .words
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            if w.text.is_empty() {
                return None;
            }
            when(w.start.to_f64(), w.end.to_f64()).map(|(start, end)| (i, start, end))
        })
        .collect();
    if kept.is_empty() {
        return Shown::default();
    }
    let mut text = String::new();
    let mut count = 0usize;
    let mut push = |text: &mut String, piece: &str| {
        text.push_str(piece);
        count += piece.chars().count();
        count
    };
    if let Some(label) = cue.label.as_deref().filter(|l| !l.is_empty()) {
        push(&mut text, label);
        push(&mut text, " ");
    }
    let mut words = Vec::with_capacity(kept.len());
    let mut previous: Option<usize> = None;
    for &(i, start, end) in &kept {
        let new_line = previous.is_some_and(|p| cue.breaks.iter().any(|&b| b > p && b <= i));
        match previous {
            None => {
                if cue.dashes {
                    push(&mut text, "- ");
                }
            }
            Some(p) => {
                if new_line {
                    push(&mut text, "\n");
                    if cue.dashes {
                        push(&mut text, "- ");
                    }
                } else if cue.words[p].text.ends_with(' ')
                    || super::cues::spaced(&cue.words[p].text, &cue.words[i].text)
                {
                    push(&mut text, " ");
                }
            }
        }
        let from = push(&mut text, "");
        let to = push(&mut text, cue.words[i].text.trim_end());
        words.push(SpokenWord {
            chars: from..to,
            start,
            end: end.max(start),
            emphasis: cue.words[i].emphasis,
        });
        previous = Some(i);
    }
    Shown {
        text,
        words,
        places: kept.iter().map(|&(i, _, _)| i).collect(),
        cue: Some(index),
        offset: cue.offset.unwrap_or_default(),
    }
}

/// Every caption a caption layer shows across `times`, in comp time, as cues
/// for a subtitle file: one for each run of moments showing the same caption
/// the same way, from its first moment to the moment after its last.
///
/// `times` are the moments to look at, in order, such as every frame of an
/// export; the moment after the last is `end`. `context` names the document,
/// the comp and the caption layer, and its own comp time is ignored. `stop`
/// is asked now and then whether to give up, a long export being hours of
/// moments; given up, nothing comes back.
#[must_use]
pub fn spans(
    captions: &Captions,
    context: &ExpressionContext,
    times: &[f64],
    end: f64,
    stop: &dyn Fn() -> bool,
) -> Vec<Cue> {
    let comp = context.comp.and_then(|id| context.document.comp(id));
    let layer = comp.and_then(|c| c.layers.iter().find(|l| Some(l.id) == context.layer));
    let clocks = comp.map(GroupClocks::new).unwrap_or_default();
    let groups = layer.map_or(&[][..], |l| clocks.groups(l.id));
    let (from, to, offset) = layer.map_or((f64::MIN, f64::MAX, 0.0), |l| {
        (
            l.in_point.0.to_f64(),
            l.out_point.0.to_f64(),
            l.start_offset.0.to_f64(),
        )
    });
    if groups.is_empty()
        && captions.source.is_none()
        && times.windows(2).all(|pair| pair[0] <= pair[1])
    {
        let own = captions.cues.iter().enumerate();
        let mut output = Vec::new();
        for (index, cue) in own {
            if index % 256 == 0 && stop() {
                return Vec::new();
            }
            let a = times.partition_point(|&t| t < from || t - offset < cue.start.to_f64());
            let b = times.partition_point(|&t| t < to && t - offset < cue.end.to_f64());
            if let Some(&start) = times.get(a).filter(|_| a < b) {
                let shown = compose(index, &cue.displayed(&captions.limits), |start, end| {
                    Some((start, end))
                });
                if let Some(cue) = cue_in_comp_time(
                    captions,
                    &shown,
                    start,
                    times.get(b).copied().unwrap_or(end),
                    offset,
                ) {
                    output.push(cue);
                }
            }
        }
        output.sort_by_key(|cue| cue.start);
        return output;
    }
    let source = made_from(captions, comp);
    let index = Index::new(&context.document, captions, source);
    let mut out: Vec<(Shown, f64, f64)> = Vec::new();
    for (i, &t) in times.iter().enumerate() {
        if i % 256 == 0 && stop() {
            return Vec::new();
        }
        let next = times.get(i + 1).copied().unwrap_or(end);
        let own = layer.map_or(t, |l| clocks.comp_time(l.id, t));
        let shown = if own >= from && own < to {
            let doc = &context.document;
            said_at(doc, captions, source, own, offset, Some(&index))
        } else {
            Shown::default()
        };
        if shown.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some((last, _, until))
                if *until == t
                    && last.cue == shown.cue
                    && last.text == shown.text
                    && !last
                        .words
                        .first()
                        .zip(shown.words.first())
                        .is_some_and(|(a, b)| a.start < b.start && a.end <= b.start + 1e-8) =>
            {
                *until = next;
            }
            _ => out.push((shown, t, next)),
        }
    }
    out.into_iter()
        .filter_map(|(mut shown, start, end)| {
            for word in shown.words.iter_mut().filter(|_| !groups.is_empty()) {
                let said = |own: f64| outside(groups, (start, end), own + offset) - offset;
                let (a, b) = (said(word.start), said(word.end));
                (word.start, word.end) = (a.min(b), a.max(b));
            }
            cue_in_comp_time(captions, &shown, start, end, offset)
        })
        .collect()
}

fn outside(groups: &[&LayerGroup], (lo, hi): (f64, f64), own: f64) -> f64 {
    let Some((group, inner)) = groups.split_first() else {
        return own;
    };
    let Some(curve) = &group.retime else {
        return outside(inner, (lo, hi), own);
    };
    let (a, b) = (curve.value_at(lo), curve.value_at(hi));
    let at = outside(inner, (a.min(b), a.max(b)), own);
    let end = if (at - a).abs() <= (at - b).abs() {
        lo
    } else {
        hi
    };
    inverse(curve, lo, hi, at, lo).unwrap_or(end)
}

fn cue_in_comp_time(
    captions: &Captions,
    shown: &Shown,
    start: f64,
    end: f64,
    offset: f64,
) -> Option<Cue> {
    let original = captions.cues.get(shown.cue?)?;
    let on_grid = |t: f64| crate::time::Rational::from_f64_on_grid(t.max(0.0), 1000).ok();
    let (start, end) = (on_grid(start)?, on_grid(end)?);
    let mut words = Vec::with_capacity(shown.words.len());
    let mut breaks = Vec::new();
    let chars: Vec<char> = shown.text.chars().collect();
    for (i, word) in shown.words.iter().enumerate() {
        if i > 0 {
            let before = shown.words[i - 1].chars.end;
            if chars
                .get(before..word.chars.start)
                .is_some_and(|gap| gap.contains(&'\n'))
            {
                breaks.push(i);
            }
        }
        let text: String = chars
            .get(word.chars.clone())
            .map(|c| c.iter().collect())
            .unwrap_or_default();
        let speaker = (shown.places.get(i))
            .and_then(|&k| original.words.get(k))
            .and_then(|w| w.speaker);
        if let Some(last) = words.last_mut().filter(|_| breaks.last() != Some(&i)) {
            let last: &mut super::cues::CueWord = last;
            let apart = chars.get(word.chars.start.wrapping_sub(1)) == Some(&' ');
            if apart && !super::cues::spaced(&last.text, &text) {
                last.text.push(' ');
            }
        }
        let at = on_grid(word.start + offset)?.clamp(start, end);
        let until = on_grid(word.end + offset)?.clamp(at, end);
        words.push(super::cues::CueWord {
            text,
            start: at,
            end: until,
            speaker,
            emphasis: word.emphasis,
        });
    }
    Some(Cue {
        start,
        end,
        words,
        breaks,
        label: original.label.clone(),
        dashes: original.dashes,
        item: None,
        offset: None,
        extra: original.extra.clone(),
    })
}

/// Where each cue first shows, in comp time, from its start to its end; `None`
/// for a cue whose stretch is not in the edit at all. For listing and timing
/// captions in a panel, so it walks the source layer's clips once rather than
/// looking frame by frame.
#[must_use]
pub fn first_shown(
    doc: &Document,
    captions: &Captions,
    comp: &Composition,
    layer: &Layer,
) -> Vec<Option<(f64, f64)>> {
    first_intervals(
        doc,
        captions,
        comp,
        layer,
        &captions
            .cues
            .iter()
            .map(|cue| Interval {
                item: cue.item,
                start: cue.start,
                end: cue.end,
            })
            .collect::<Vec<_>>(),
    )
}

struct Interval {
    item: Option<Uuid>,
    start: crate::time::Rational,
    end: crate::time::Rational,
}

pub fn word_times(
    doc: &Document,
    captions: &Captions,
    comp: &Composition,
    layer: &Layer,
) -> Vec<Option<(f64, f64)>> {
    let words = captions
        .cues
        .iter()
        .flat_map(|cue| {
            cue.words.iter().map(|w| Interval {
                item: cue.item,
                start: w.start,
                end: w.end,
            })
        })
        .collect::<Vec<_>>();
    first_intervals(doc, captions, comp, layer, &words)
}

fn first_intervals(
    doc: &Document,
    captions: &Captions,
    comp: &Composition,
    layer: &Layer,
    intervals: &[Interval],
) -> Vec<Option<(f64, f64)>> {
    let offset = layer.start_offset.0.to_f64();
    let source = captions
        .source
        .and_then(|id| comp.layers.iter().find(|l| l.id == id));
    let own = |c: &Interval| {
        (captions.source.is_none() || c.item.is_none())
            .then(|| (c.start.to_f64() + offset, c.end.to_f64() + offset))
    };
    let Some(source) = source else {
        return intervals.iter().map(own).collect();
    };
    let so = source.start_offset.0.to_f64();
    let (from, to) = (source.in_point.0.to_f64(), source.out_point.0.to_f64());
    let mut out: Vec<Option<(f64, f64)>> = vec![None; intervals.len()];
    let mut keep = |index: usize, start: f64, end: f64| {
        let (start, end) = (start.max(from), end.min(to));
        if end > start {
            out[index] = match out[index] {
                Some((s, e)) if start < e + 1e-8 && s < end + 1e-8 => {
                    Some((s.min(start), e.max(end)))
                }
                Some(old) if old.0 <= start => Some(old),
                _ => Some((start, end)),
            };
        }
    };
    match &source.kind {
        LayerKind::Footage { item } => {
            let (low, high) = source.source_reach();
            for (index, cue) in intervals.iter().enumerate() {
                let (s0, s1) = (cue.start.to_f64().max(low), cue.end.to_f64().min(high));
                if cue.item != Some(*item) || s0 >= s1 {
                    continue;
                }
                let map = |s: f64| match &source.retime {
                    None => Some(so + s),
                    Some(retime) => {
                        inverse(retime, from - so, to - so, s, from - so).map(|lt| so + lt)
                    }
                };
                if let (Some(start), Some(end)) = (map(s0), map(s1)) {
                    keep(index, start.min(end), start.max(end));
                }
            }
        }
        LayerKind::Sequence { clips } => {
            // Each item's cues in order of source time, so a clip finds the
            // ones it plays without looking at every cue.
            let mut by_item: std::collections::BTreeMap<Uuid, Vec<usize>> =
                std::collections::BTreeMap::new();
            for (index, cue) in intervals.iter().enumerate() {
                if let Some(item) = cue.item {
                    by_item.entry(item).or_default().push(index);
                }
            }
            for list in by_item.values_mut() {
                list.sort_by_key(|&i| intervals[i].start);
            }
            let mut placed_nested = false;
            for clip in clips {
                let ClipSource::Footage(item) = clip.source else {
                    if !placed_nested && matches!(clip.source, ClipSource::Comp(_)) {
                        placed_nested = true;
                        let near = so + clip.place_start.to_f64();
                        for (index, cue) in intervals.iter().enumerate() {
                            let Some(item) = cue.item else { continue };
                            let map =
                                |s: f64| place(doc, source, item, s, near, 0, Search::Nearest);
                            if let Some((a, b)) = stretch(cue, map) {
                                keep(index, a.min(b), a.max(b));
                            }
                        }
                    }
                    continue;
                };
                let Some(list) = by_item.get(&item) else {
                    continue;
                };
                let place_start = clip.place_start.to_f64();
                let length = clip.place_duration.to_f64();
                let (a, b) = (clip.source_in.to_f64(), clip.source_out.to_f64());
                let (low, high) = (a.min(b), a.max(b));
                let map = |s: f64| match &clip.retime {
                    None => Some(so + place_start + (s - a)),
                    Some(retime) => {
                        inverse(retime, 0.0, length, s, 0.0).map(|local| so + place_start + local)
                    }
                };
                let first = list.partition_point(|&i| intervals[i].end.to_f64() <= low);
                for &index in &list[first..] {
                    let cue = &intervals[index];
                    if cue.start.to_f64() >= high {
                        break;
                    }
                    let (s0, s1) = (cue.start.to_f64().max(low), cue.end.to_f64().min(high));
                    if let (Some(start), Some(end)) = (map(s0), map(s1)) {
                        keep(index, start.min(end), start.max(end));
                    }
                }
            }
        }
        LayerKind::Precomp { .. } => {
            // Inside a nested comp the edit can be anything, so each cue is
            // placed through the same walk the frames take, nearest the
            // layer's start.
            for (index, cue) in intervals.iter().enumerate() {
                let Some(item) = cue.item else {
                    continue;
                };
                let place = |s: f64| place(doc, source, item, s, from, 0, Search::Nearest);
                if let Some((start, end)) = stretch(cue, place) {
                    keep(index, start.min(end), start.max(end));
                }
            }
        }
        _ => return intervals.iter().map(own).collect(),
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
