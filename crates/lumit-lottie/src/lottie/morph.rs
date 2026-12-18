use std::collections::{HashMap, HashSet};

use lumit_core::anim::{Animation, Property};
use lumit_core::mask::{BezierPath, Vertex};
use lumit_core::shape::modifier::{ModifierKind, Morph, ShapeModifier};
use lumit_core::shape::morph::{self, Found};
use lumit_core::shape::{colour, ShapeItem};
use serde_json::{json, Map, Value};

use super::value::{bezier, padded, Class, Clock};
use crate::check::{arg, Place, Report};
use crate::fit::{self, tolerance};
use crate::keys::{Track, TrackKey};

pub(crate) struct Key {
    pub time: f64,
    pub before: Option<Vec<BezierPath>>,
    pub paths: Vec<BezierPath>,
}

pub(crate) fn of<'a>(found: &'a Found<'_>) -> Option<&'a Morph> {
    match &found.morph.kind {
        ModifierKind::Morph(m) if found.first && found.shapes.len() > 1 => Some(m),
        _ => None,
    }
}

pub(crate) fn driven(m: &Morph) -> bool {
    [&m.mix, &m.offset]
        .iter()
        .any(|p| matches!(p.animation, Animation::Expression(_)))
}

fn still(found: &Found<'_>, m: &Morph) -> bool {
    matches!(m.offset.animation, Animation::Static(_))
        && found
            .shapes
            .iter()
            .flatten()
            .all(|item| !item.path_is_animated())
}

pub(crate) fn keys(
    found: &Found<'_>,
    m: &Morph,
    frames: &[(f64, f64, f64)],
    offset: &dyn Fn(f64) -> f64,
) -> Vec<Key> {
    let count = found.shapes.len();
    let last = count.saturating_sub(1) as f64;
    let still = still(found, m);
    let samples: Vec<(f64, f64, f64)> = frames
        .iter()
        .map(|&(t, lt, mix)| {
            let mix = if mix.is_finite() {
                mix.clamp(0.0, last)
            } else {
                0.0
            };
            (t, lt, mix)
        })
        .collect();
    let samples = if still {
        let pairs: Vec<(f64, Vec<f64>)> = samples.iter().map(|s| (s.0, vec![s.2])).collect();
        fit::linear(&pairs, &[1e-3])
            .keys
            .into_iter()
            .map(|k| (k.seconds, 0.0, k.value.first().copied().unwrap_or(0.0)))
            .collect()
    } else {
        samples
    };
    let mut points: Vec<(f64, f64, f64)> = Vec::with_capacity(samples.len() * 2);
    for w in samples.windows(2) {
        let [(t0, l0, v0), (t1, l1, v1)] = [w[0], w[1]];
        points.push(w[0]);
        let (lo, hi) = (v0.min(v1), v0.max(v1));
        let mut whole: Vec<f64> = (lo.floor() as i64 + 1..=hi.ceil() as i64 - 1)
            .map(|k| k as f64)
            .filter(|k| *k > lo && *k < hi)
            .collect();
        if v1 < v0 {
            whole.reverse();
        }
        for k in whole {
            let f = (k - v0) / (v1 - v0);
            points.push((t0 + (t1 - t0) * f, l0 + (l1 - l0) * f, k));
        }
    }
    if let Some(end) = samples.last() {
        points.push(*end);
    }
    shaped(found, &points, offset, still)
}

pub(crate) fn eased(
    found: &Found<'_>,
    m: &Morph,
    track: &Track,
    frames: &[(f64, f64, f64)],
    offset: &dyn Fn(f64) -> f64,
) -> Option<Vec<Key>> {
    let count = found.shapes.len();
    if !still(found, m) || driven(m) || track.keys.len() < 2 {
        return None;
    }
    let span = |v: f64| (v.floor().max(0.0) as usize).min(count.saturating_sub(2)) as f64;
    let inside = |v: f64, s: f64| v >= s - 1e-9 && v <= s + 1.0 + 1e-9;
    for w in track.keys.windows(2) {
        let (a, b) = (w[0].value.first()?, w[1].value.first()?);
        let s = span((a + b) / 2.0);
        let within = frames
            .iter()
            .filter(|f| f.1 >= w[0].seconds && f.1 <= w[1].seconds)
            .all(|f| inside(f.2, s));
        if !(inside(*a, s) && inside(*b, s) && within) {
            return None;
        }
    }
    let points: Vec<(f64, f64, f64)> = track
        .keys
        .iter()
        .map(|k| (k.seconds, 0.0, k.value.first().copied().unwrap_or(0.0)))
        .collect();
    Some(shaped(found, &points, offset, true))
}

fn shaped(
    found: &Found<'_>,
    points: &[(f64, f64, f64)],
    offset: &dyn Fn(f64) -> f64,
    still: bool,
) -> Vec<Key> {
    let count = found.shapes.len();
    let span = |v: f64| (v.floor().max(0.0) as usize).min(count.saturating_sub(2));
    let mut cache: HashMap<usize, Vec<(BezierPath, BezierPath)>> = HashMap::new();
    let mut shape = |s: usize, v: f64, lt: f64| -> Vec<BezierPath> {
        let make = || {
            let a = found.shapes.get(s).cloned().unwrap_or_default();
            let b = found.shapes.get(s + 1).cloned().unwrap_or_default();
            let turn = offset(lt) / 360.0;
            morph::contours(&a, &b, lt, if turn.is_finite() { turn } else { 0.0 })
        };
        let pairs = if still {
            cache.entry(s).or_insert_with(make).clone()
        } else {
            make()
        };
        pairs
            .iter()
            .map(|(a, b)| morph::lerped(a, b, v - s as f64))
            .collect()
    };
    let mut out: Vec<Key> = Vec::with_capacity(points.len());
    for (i, &(time, lt, v)) in points.iter().enumerate() {
        let next = points.get(i + 1).map(|p| span((v + p.2) / 2.0));
        let prev = i
            .checked_sub(1)
            .and_then(|j| points.get(j))
            .map(|p| span((p.2 + v) / 2.0));
        let s_out = next.or(prev).unwrap_or_else(|| span(v));
        let s_in = prev.unwrap_or(s_out);
        out.push(Key {
            time,
            before: (s_in != s_out).then(|| shape(s_in, v, lt)),
            paths: shape(s_out, v, lt),
        });
    }
    even_out(&mut out);
    out
}

fn even_out(keys: &mut [Key]) {
    let contours = keys
        .iter()
        .map(|k| k.paths.len().max(k.before.as_ref().map_or(0, Vec::len)))
        .max()
        .unwrap_or(0);
    let mut most = vec![0usize; contours];
    for k in keys.iter() {
        for list in k.before.iter().chain([&k.paths]) {
            for (m, p) in most.iter_mut().zip(list) {
                *m = (*m).max(p.vertices.len());
            }
        }
    }
    for k in keys.iter_mut() {
        for list in k.before.iter_mut().chain([&mut k.paths]) {
            let centre = list.first().map(point);
            while list.len() < contours {
                list.push(centre.clone().unwrap_or(BezierPath {
                    vertices: Vec::new(),
                    closed: true,
                }));
            }
            for (p, n) in list.iter_mut().zip(&most) {
                let path = std::mem::replace(
                    p,
                    BezierPath {
                        vertices: Vec::new(),
                        closed: false,
                    },
                );
                *p = padded(path, *n);
            }
        }
    }
}

fn point(path: &BezierPath) -> BezierPath {
    let n = path.vertices.len().max(1) as f64;
    let (x, y) = path
        .vertices
        .iter()
        .fold((0.0, 0.0), |(x, y), v| (x + v.pos.0 / n, y + v.pos.1 / n));
    let still = Vertex {
        pos: (x, y),
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    BezierPath {
        vertices: vec![still; 2],
        closed: path.closed,
    }
}

pub(crate) fn paint_at(found: &Found<'_>, mix: f64, lt: f64) -> Option<ShapeItem> {
    let (k, u) = morph::stage(mix, found.shapes.len());
    let a = found.shapes.get(k)?.first()?;
    let b = found.shapes.get(k + 1).and_then(|s| s.first()).unwrap_or(a);
    Some(morph::painted(a, b, u, lt))
}

pub(crate) fn holes(found: &Found<'_>) -> bool {
    found
        .shapes
        .iter()
        .flat_map(|s| s.iter().skip(1))
        .any(|item| item.combine == 2 || item.combine == 4)
}

pub(crate) fn rgba(found: &Found<'_>, item: &ShapeItem, stroke: bool, lt: f64) -> [f64; 4] {
    let shown = |i: &ShapeItem| {
        if stroke {
            i.stroke_shown().cloned()
        } else {
            i.fill_shown().cloned()
        }
    };
    let own = |c: &[Property; 4]| colour::at(c, lt).0.map(f64::from);
    match shown(item) {
        Some(c) => own(&c),
        None => {
            let other = found
                .shapes
                .iter()
                .filter_map(|s| s.first())
                .find_map(|i| shown(i));
            let [r, g, b, _] = other.map_or([0.0; 4], |c| own(&c));
            [r, g, b, 0.0]
        }
    }
}

pub(crate) fn left_out(found: &Found<'_>, report: &mut Report, at: &Place) {
    let items: Vec<&ShapeItem> = found.shapes.iter().flatten().copied().collect();
    let mut say = |label: &'static str| {
        report.left_out(
            at,
            "modifier_animated",
            format!("{label} is left out"),
            vec![arg("label", label)],
        );
    };
    if items
        .iter()
        .any(|i| i.gradient != 0 || i.stroke_gradient.is_some())
    {
        say("Gradient");
    }
    if items
        .iter()
        .any(|i| !i.dashes.is_empty() && i.stroke_shown().is_some())
    {
        say("Dashes");
    }
    if items
        .iter()
        .any(|i| i.taper.is_some() && i.stroke_shown().is_some())
    {
        say("Stroke taper");
    }
    if items.iter().any(|i| {
        i.stroke_shown().is_some() && i.stroke_ends.as_deref().is_some_and(|e| e.rounds_corners())
    }) {
        say("Cap roundness");
    }
    if items.iter().skip(1).any(|i| i.combine == 3) {
        say("Intersect");
    }
}

fn path(c: &Clock, keys: &[Key], i: usize, eased: Option<&Track>) -> Value {
    let at = |k: &Key| {
        k.paths.get(i).cloned().unwrap_or(BezierPath {
            vertices: Vec::new(),
            closed: true,
        })
    };
    let moves = keys
        .windows(2)
        .any(|w| w[0].paths.get(i) != w[1].paths.get(i) || w[1].before.is_some());
    if !moves {
        let still = keys.first().map(at).unwrap_or(BezierPath {
            vertices: Vec::new(),
            closed: true,
        });
        return json!({"a": 0, "k": bezier(c.fmt, &still, (0.0, 0.0))});
    }
    let linear = Track {
        keys: keys
            .iter()
            .map(|k| TrackKey {
                seconds: k.time,
                value: vec![0.0],
                hold: false,
                out: Vec::new(),
                inn: Vec::new(),
            })
            .collect(),
    };
    let track = eased.unwrap_or(&linear);
    let find = |s: f64| keys.iter().find(|k| k.time == s);
    c.path_keys(
        track,
        |s, _| {
            find(s).map(at).unwrap_or(BezierPath {
                vertices: Vec::new(),
                closed: true,
            })
        },
        |s| {
            find(s)
                .and_then(|k| k.before.as_ref())
                .and_then(|b| b.get(i).cloned())
        },
        (0.0, 0.0),
    )
}

pub(super) fn group(
    c: &Clock,
    found: &Found<'_>,
    m: &Morph,
    mods: &[&ShapeModifier],
    report: &mut Report,
    at: &Place,
) -> Option<Value> {
    let here = at.part(&found.morph.name);
    if driven(m) {
        c.baked.set(true);
    }
    let frames: Vec<(f64, f64, f64)> = c
        .times()
        .into_iter()
        .map(|lt| (lt, lt, c.value(&m.mix, lt)))
        .collect();
    let offset = |lt: f64| c.value(&m.offset, lt);
    let track = c.track(&[&m.mix], &[1e-3]);
    let (keys, exact) = match eased(found, m, &track, &frames, &offset) {
        Some(k) => (k, Some(&track)),
        None => (keys(found, m, &frames, &offset), None),
    };
    let contours = keys.first().map_or(0, |k| k.paths.len());
    let closed = keys
        .first()
        .and_then(|k| k.paths.first())
        .is_some_and(|p| p.closed);
    let mut shapes: Vec<Value> = (0..contours)
        .map(|i| json!({"ty": "sh", "ks": path(c, &keys, i, exact)}))
        .collect();
    left_out(found, report, &here);
    let (mut kept, bends): (Vec<&ShapeModifier>, Vec<&ShapeModifier>) = mods
        .iter()
        .copied()
        .filter(|m| !matches!(m.kind, ModifierKind::Morph(_)))
        .partition(|m| {
            matches!(
                m.kind,
                ModifierKind::Trim(_) | ModifierKind::Offset(_) | ModifierKind::Repeat(_)
            )
        });
    for b in bends {
        let label = b.kind.label();
        report.left_out(
            &here,
            "modifier_animated",
            format!("{label} is left out"),
            vec![arg("label", label)],
        );
    }
    let cuts =
        |m: &&ShapeModifier| matches!(m.kind, ModifierKind::Trim(_) | ModifierKind::Offset(_));
    if contours > 1 && kept.iter().any(cuts) {
        report.changed(
            &here,
            "combined_trim",
            "Trims each path, not the combined shape".into(),
            Vec::new(),
        );
    }
    let (cuts, repeaters) = super::shapes::written(c, &mut kept, closed, report, &here);
    shapes.extend(cuts);
    let mix = |lt: f64| c.value(&m.mix, lt);
    let paint = |lt: f64| paint_at(found, mix(lt), lt);
    let items: Vec<&ShapeItem> = found.shapes.iter().flatten().copied().collect();
    let colour = |stroke: bool| {
        let track = c.sampled(
            |lt| {
                paint(lt).map_or(vec![0.0; 3], |item| {
                    let [r, g, b, _] = rgba(found, &item, stroke, lt);
                    c.host.display([r, g, b]).to_vec()
                })
            },
            &[tolerance::CHANNEL; 3],
        );
        c.write(&track, Class::Unit, true, &[])
    };
    let alpha = |stroke: bool| {
        let track = c.sampled(
            |lt| vec![paint(lt).map_or(0.0, |item| rgba(found, &item, stroke, lt)[3] * 100.0)],
            &[tolerance::PERCENT],
        );
        c.write(&track, Class::Px, false, &[])
    };
    if items.iter().any(|i| i.stroke_shown().is_some()) {
        let width = c.sampled(
            |lt| vec![paint(lt).map_or(0.0, |i| i.stroke_width.value_at(lt))],
            &[tolerance::PIXELS],
        );
        let mut st = Map::new();
        st.insert("ty".into(), Value::from("st"));
        st.insert("c".into(), colour(true));
        st.insert("o".into(), alpha(true));
        st.insert("w".into(), c.write(&width, Class::Px, false, &[]));
        // A morph draws with the first item's ends and corners.
        let (cap, join) = items
            .first()
            .and_then(|i| i.stroke_ends.as_deref())
            .map_or((2, 2), |e| e.lottie());
        st.insert("lc".into(), Value::from(cap));
        st.insert("lj".into(), Value::from(join));
        st.insert("ml".into(), Value::from(4));
        shapes.push(Value::Object(st));
    }
    if items.iter().any(|i| i.fill_shown().is_some()) {
        shapes.push(json!({
            "ty": "fl",
            "c": colour(false),
            "o": alpha(false),
            "r": if holes(found) { 2 } else { 1 },
        }));
    }
    shapes.extend(repeaters);
    let opacity = c.sampled(
        |lt| vec![paint(lt).map_or(100.0, |i| i.opacity.value_at(lt))],
        &[tolerance::PERCENT],
    );
    shapes.push(json!({
        "ty": "tr",
        "a": {"a": 0, "k": [0, 0]},
        "p": {"a": 0, "k": [0, 0]},
        "s": {"a": 0, "k": [100, 100]},
        "r": {"a": 0, "k": 0},
        "o": c.write(&opacity, Class::Px, false, &[]),
    }));
    let mut g = Map::new();
    g.insert("ty".into(), Value::from("gr"));
    c.fmt.name(&mut g, &found.morph.name);
    g.insert("it".into(), Value::Array(shapes));
    Some(Value::Object(g))
}

pub(crate) fn roles(
    found: &[Found<'_>],
    report: &mut Report,
    at: &Place,
) -> (HashMap<uuid::Uuid, usize>, HashSet<uuid::Uuid>) {
    let mut lead = HashMap::new();
    let mut taken = HashSet::new();
    for (n, f) in found.iter().enumerate() {
        if of(f).is_none() {
            if !f.first {
                report.left_out(
                    &at.part(&f.morph.name),
                    "modifier_animated",
                    "Morph is left out".into(),
                    vec![arg("label", "Morph")],
                );
            }
            continue;
        }
        for (i, shape) in f.shapes.iter().enumerate() {
            for (j, item) in shape.iter().enumerate() {
                if i == 0 && j == 0 {
                    lead.insert(item.id, n);
                } else {
                    taken.insert(item.id);
                }
            }
        }
    }
    (lead, taken)
}
