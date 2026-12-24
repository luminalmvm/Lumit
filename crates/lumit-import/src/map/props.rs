//! Properties and keyframes: the value copy.
//!
//! # In plain terms
//!
//! Lumit's keyframes are deliberately the same mathematics as After Effects'
//! (a cubic described by a *speed* and an *influence* on each side of every
//! key), so nothing here re-computes a curve — it copies one. What this module
//! actually does is unpick the four ways After Effects can present the same
//! animation:
//!
//! - a plain still value;
//! - a list of keyframes, where a two- or three-dimensional property packs all
//!   its axes into one key and Lumit keeps an axis per lane;
//! - a *separated* property, where the animation is not on the property at all
//!   but on one follower per axis — read the property itself and you import a
//!   moving layer as a frozen one;
//! - an expression, which drives the property instead of its keys.
//!
//! Two of AE's per-key flags are deliberately *not* carried, and both for the
//! same reason: the capture already contains the answer they describe.
//! `roving` keys have had their time worked out by AE and recorded at the time
//! they ended up at, and `auto_bezier`/`continuous` keys have had their ease
//! worked out and recorded in `in_ease`/`out_ease`. Copying the resolved
//! numbers reproduces the curve exactly; copying the flag would ask Lumit to
//! re-derive something it has no need to.

use std::borrow::Cow;

use lumit_core::anim::{Animation, Keyframe, Property as LumProperty, SideInterp};
use lumit_core::time::Rational;

use crate::aep::props::keys::{axes_of, path_length};
use crate::capture::{Ease, Keyframe as AeKey, Layer as AeLayer, Property};
use crate::report::{ItemPath, Outcome, Reason};

use super::Conv;

pub(crate) fn child<'a>(props: &'a [Property], match_name: &str) -> Option<&'a Property> {
    props
        .iter()
        .find(|p| p.match_name.as_deref() == Some(match_name))
}

/// The children of the direct child group with this match name (empty when
/// there is no such group, which is the ordinary case for a layer with no
/// masks or no effects).
pub(crate) fn group<'a>(props: &'a [Property], match_name: &str) -> &'a [Property] {
    child(props, match_name).map_or(&[], Property::children)
}

/// The nearest node with this match name: the direct child if there is one,
/// otherwise the first found anywhere below.
///
/// The fallback exists for the handful of properties After Effects keeps
/// inside an options group — a camera's Zoom, a light's Intensity — whose
/// group name has moved between versions while the property's own match name
/// has not. Direct first, so a name that appears twice (a mask's Opacity and
/// the layer's) always resolves to the one the caller was standing on.
pub(crate) fn find<'a>(props: &'a [Property], match_name: &str) -> Option<&'a Property> {
    if let Some(direct) = child(props, match_name) {
        return Some(direct);
    }
    props
        .iter()
        .find_map(|node| find(node.children(), match_name))
}

/// A leaf's static value, or one axis of it. `None` when the leaf is absent,
/// unreadable, or has fewer axes than asked for.
pub(crate) fn axis_of(value: &serde_json::Value, axis: usize) -> Option<f64> {
    match value {
        serde_json::Value::Array(items) => items.get(axis).and_then(serde_json::Value::as_f64),
        serde_json::Value::Bool(b) if axis == 0 => Some(f64::from(u8::from(*b))),
        other if axis == 0 => other.as_f64(),
        _ => None,
    }
}

pub(crate) const STARTS_ON: &str = "the value it starts on — Lumit's control is not animated";

/// The number behind a control Lumit does not animate, and whether it was
/// keyframed. A keyframed one reads its first key.
pub(crate) fn starting_value(leaf: &Property) -> (Option<f64>, bool) {
    (first_value(leaf).and_then(|v| axis_of(v, 0)), moves(leaf))
}

pub(crate) fn moves(leaf: &Property) -> bool {
    leaf.keyframes.as_deref().is_some_and(|k| !k.is_empty()) || expressed(leaf)
}

pub(crate) fn expressed(leaf: &Property) -> bool {
    leaf.expression_enabled == Some(true)
        && leaf
            .expression
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
}

pub(crate) fn first_value(leaf: &Property) -> Option<&serde_json::Value> {
    match leaf.keyframes.as_deref() {
        Some([first, ..]) => first.v.as_ref(),
        _ => leaf.value.as_ref(),
    }
}

pub(crate) fn still(props: &[Property], match_name: &str, axis: usize) -> Option<f64> {
    let node = find(props, match_name)?;
    match node.separated.as_deref().and_then(|f| f.get(axis)) {
        Some(follower) => first_value(follower).and_then(|v| axis_of(v, 0)),
        None => first_value(node).and_then(|v| axis_of(v, axis)),
    }
}

/// A mask path key's two sides. A path has no value graph, so the ease shapes how
/// fast the *shape* crosses to the next key: its speed is a multiple of an even
/// crossing, where Lumit's is crossings a second.
pub(crate) fn path_sides(keys: &[AeKey], at: usize) -> (SideInterp, SideInterp) {
    let one = |interp: Option<&str>, ease: Option<&[Ease]>, other: Option<usize>| match interp {
        Some("HOLD") => SideInterp::Hold,
        Some("BEZIER") => {
            let ease = ease.and_then(|e| e.first());
            let seconds = other
                .and_then(|n| Some((keys.get(n)?.t? - keys[at].t?).abs()))
                .filter(|s| *s > 0.0);
            lumit_core::anim::ae_ease(
                ease.and_then(|e| Some(e.speed? / seconds?)).or(Some(0.0)),
                ease.and_then(|e| e.influence),
            )
        }
        _ => SideInterp::Linear,
    };
    let Some(key) = keys.get(at) else {
        return (SideInterp::Linear, SideInterp::Linear);
    };
    (
        one(
            key.in_interp.as_deref(),
            key.in_ease.as_deref(),
            at.checked_sub(1),
        ),
        one(
            key.out_interp.as_deref(),
            key.out_ease.as_deref(),
            Some(at + 1),
        ),
    )
}

/// After Effects keeps ease speeds per second of the layer's own time.
pub(crate) fn on_comp_clock(ae: &AeLayer) -> Cow<'_, AeLayer> {
    let stretch = ae.stretch.unwrap_or(100.0) / 100.0;
    if !stretch.is_finite() || stretch == 0.0 || (stretch - 1.0).abs() < 1e-9 {
        return Cow::Borrowed(ae);
    }
    let mut layer = ae.clone();
    stretch_keys(&mut layer.properties, stretch);
    Cow::Owned(layer)
}

fn stretch_keys(properties: &mut [Property], stretch: f64) {
    for node in properties {
        let whole = match_name_of(node) == "ADBE Orientation";
        if let Some(keys) = node.keyframes.as_deref_mut() {
            for key in keys.iter_mut() {
                let axes = axes_of(key.v.as_ref()).len();
                for ease in [&mut key.in_ease, &mut key.out_ease].into_iter().flatten() {
                    let by = match (axes, ease.len()) {
                        (0, _) => continue,
                        _ if whole => continue,
                        (2.., 1) => stretch.abs(),
                        _ => stretch,
                    };
                    for speed in ease.iter_mut().filter_map(|e| e.speed.as_mut()) {
                        *speed /= by;
                    }
                }
            }
            if stretch < 0.0 {
                keys.sort_by(|a, b| a.t.unwrap_or(0.0).total_cmp(&b.t.unwrap_or(0.0)));
                for key in keys.iter_mut() {
                    std::mem::swap(&mut key.in_interp, &mut key.out_interp);
                    std::mem::swap(&mut key.in_ease, &mut key.out_ease);
                    std::mem::swap(&mut key.in_tangent, &mut key.out_tangent);
                }
                let held = |side: &Option<String>| side.as_deref() == Some("HOLD");
                for at in 1..keys.len() {
                    if held(&keys[at - 1].out_interp) && (at == 1 || held(&keys[at - 1].in_interp))
                    {
                        keys[at - 1].v = keys[at].v.clone();
                    }
                }
            }
        }
        for inner in [&mut node.group, &mut node.separated].into_iter().flatten() {
            stretch_keys(inner, stretch);
        }
    }
}

/// One axis of an After Effects property, as a Lumit [`LumProperty`].
///
/// `fallback` is what a property that is absent or unreadable imports as, so a
/// layer whose Opacity refused to be read still arrives opaque rather than
/// invisible.
pub(crate) fn scalar(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
    match_name: &str,
    axis: usize,
    fallback: f64,
) -> LumProperty {
    let Some(node) = find(props, match_name) else {
        return LumProperty::fixed(fallback);
    };
    from_node(conv, path, node, axis, fallback)
}

pub(crate) fn from_node(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    node: &Property,
    axis: usize,
    fallback: f64,
) -> LumProperty {
    // A dimension-separated property keeps its animation on the followers, and
    // the leader still reports a still value — so reading the leader is not an
    // error that shows up, it is a moving layer that silently stopped moving.
    if let Some(follower) = node.separated.as_deref().and_then(|f| f.get(axis)) {
        return from_node(conv, path, follower, 0, fallback);
    }

    let name = display_name(node, match_name_of(node));
    // A property After Effects itself could not read (a CUSTOM_VALUE blob).
    // There is nothing to import, and saying so is the whole point of the
    // walker recording it rather than omitting it.
    if node.unreadable.is_some() {
        conv.report.row(
            path.property(name),
            Outcome::Skipped,
            Reason::PropertyUnreadable {
                match_name: match_name_of(node).to_string(),
            },
        );
        return LumProperty::fixed(fallback);
    }

    // An enabled expression drives the property in After Effects too, so it
    // drives it here; the keys underneath are the bundle's to keep.
    if let Some(source) = node.expression.as_deref().filter(|s| !s.trim().is_empty()) {
        let keyed = node.keyframes.as_deref().is_some_and(|k| !k.is_empty());
        let javascript = lumit_core::expression::is_javascript(source);
        let reason = if node.expression_enabled != Some(true) {
            Reason::ExpressionDisabledCarried
        } else if keyed && javascript {
            // After Effects keeps the keys under the expression for it to
            // read, and a property here holds one or the other. A tracked
            // camera is written exactly this way, and its keys are the shot.
            Reason::ExpressionOverKeys {
                source: source.to_string(),
            }
        } else if javascript || lumit_core::expression::is_runnable(source) {
            conv.report.row(
                path.property(name),
                Outcome::Adjusted,
                Reason::ExpressionCarried,
            );
            let mut extra = ae_extra("expression", serde_json::json!(source));
            if javascript {
                slot_of(path, node, axis).write(&mut extra);
            }
            return LumProperty {
                animation: Animation::Expression(source.to_string()),
                extra,
            };
        } else {
            // Something neither language here can run. Installing it would
            // answer -1 on every frame and throw away the keys underneath;
            // switching it off keeps the motion and leaves the text to
            // re-author.
            Reason::ExpressionNotRunnable {
                source: source.to_string(),
            }
        };
        conv.report
            .row(path.property(name), Outcome::Adjusted, reason);
    }

    let expression_extra = node
        .expression
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map_or_else(serde_json::Map::new, |s| {
            ae_extra("expression", serde_json::json!(s))
        });

    if let Some(keys) = node.keyframes.as_deref().filter(|k| !k.is_empty()) {
        if keys.iter().any(has_spatial_tangent) {
            conv.report.row(
                path.property(name),
                Outcome::Adjusted,
                Reason::SpatialTangentsFlattened,
            );
        }
        let along_path = match_name_of(node) != "ADBE Orientation";
        let mut out: Vec<Keyframe> = keys
            .iter()
            .enumerate()
            .filter_map(|(at, key)| {
                let near = |n: Option<usize>| n.and_then(|n| keys.get(n)).filter(|_| along_path);
                keyframe(conv, near(at.checked_sub(1)), key, near(Some(at + 1)), axis)
            })
            .collect();
        out.sort_by_key(|k| k.time);
        out.dedup_by(|a, b| a.time == b.time);
        if !out.is_empty() {
            conv.report.imported();
            return LumProperty {
                animation: Animation::Keyframed(out),
                extra: expression_extra,
            };
        }
    }

    let value = node
        .value
        .as_ref()
        .and_then(|v| axis_of(v, axis))
        .unwrap_or(fallback);
    LumProperty {
        animation: Animation::Static(value),
        extra: expression_extra,
    }
}

/// What an After Effects expression is told about the property it is on: the
/// value underneath it, which of that value's numbers this axis is, and a seed
/// of its own.
///
/// `value` in an expression is the property before the expression, and
/// `wiggle` wanders around it, so the number has to come across with the text.
/// A point is one property there and two here, so both halves get the whole
/// pair and their own place in it. The seed is made from where the property
/// sits, which keeps two properties with the same text from wandering in step
/// and keeps an import the same every time it is run.
fn slot_of(path: &ItemPath, node: &Property, axis: usize) -> lumit_core::expression::script::Slot {
    use lumit_core::expression::script::Slot;
    let numbers = |value: &serde_json::Value| -> Vec<f64> {
        match value {
            serde_json::Value::Array(items) => {
                items.iter().filter_map(serde_json::Value::as_f64).collect()
            }
            one => one.as_f64().into_iter().collect(),
        }
    };
    let value = node.value.as_ref().map(numbers).unwrap_or_default();
    let seed = Slot::seed_for(&format!("{path:?}{}", match_name_of(node)));
    Slot::new(&value, axis, seed).in_language(lumit_core::expression::script::Language::JavaScript)
}

/// One capture key, one axis, in the layer's own timebase.
fn keyframe(
    conv: &Conv<'_>,
    before: Option<&AeKey>,
    key: &AeKey,
    after: Option<&AeKey>,
    axis: usize,
) -> Option<Keyframe> {
    let value = key.v.as_ref().and_then(|v| axis_of(v, axis))?;
    let time = conv.layer_time(key.t?);
    Some(Keyframe {
        time,
        value,
        interp_in: side(
            key.in_interp.as_deref(),
            key.in_ease.as_deref(),
            axis,
            before.map(|before| (before, key)),
        ),
        interp_out: side(
            key.out_interp.as_deref(),
            key.out_ease.as_deref(),
            axis,
            after.map(|after| (key, after)),
        ),
    })
}

fn share_of_path((from, to): (&AeKey, &AeKey), axis: usize) -> f64 {
    let (a, b) = (axes_of(from.v.as_ref()), axes_of(to.v.as_ref()));
    if a.len() < 2 {
        return 1.0;
    }
    let handle = |tangent: &Option<Vec<f64>>| tangent.clone().unwrap_or_default();
    let length = path_length(&a, &handle(&from.out_tangent), &b, &handle(&to.in_tangent));
    match (a.get(axis), b.get(axis)) {
        (Some(a), Some(b)) if length > 0.0 => (b - a) / length,
        _ => 0.0,
    }
}

/// One side of one key. After Effects' influence is a percentage in 0.1–100
/// and Lumit's is a fraction in (0, 1]; the speed is value-units per second on
/// both sides and carries unchanged.
fn side(
    interp: Option<&str>,
    ease: Option<&[Ease]>,
    axis: usize,
    span: Option<(&AeKey, &AeKey)>,
) -> SideInterp {
    match interp {
        Some("HOLD") => SideInterp::Hold,
        Some("BEZIER") => {
            // The DOM returns one ease per dimension — except on a spatial
            // property, which returns exactly one for all of them.
            let share = match (ease, span) {
                (Some([_]), Some(span)) => share_of_path(span, axis),
                _ => 1.0,
            };
            let ease = ease.and_then(|e| e.get(axis).or_else(|| e.first()));
            lumit_core::anim::ae_ease(
                ease.and_then(|e| e.speed).map(|speed| speed * share),
                ease.and_then(|e| e.influence),
            )
        }
        // LINEAR, and any interpolation name a later After Effects invents:
        // a straight line is the honest reading of "I do not know this".
        _ => SideInterp::Linear,
    }
}

fn has_spatial_tangent(key: &AeKey) -> bool {
    let live = |t: &Option<Vec<f64>>| {
        t.as_deref()
            .is_some_and(|t| t.iter().any(|c| c.abs() > 1e-9))
    };
    live(&key.in_tangent) || live(&key.out_tangent)
}

pub(crate) fn match_name_of(node: &Property) -> &str {
    node.match_name.as_deref().unwrap_or("")
}

pub(crate) fn display_name<'a>(node: &'a Property, fallback: &'a str) -> &'a str {
    node.name.as_deref().unwrap_or(fallback)
}

pub(crate) fn ae_extra(
    key: &str,
    value: serde_json::Value,
) -> serde_json::Map<String, serde_json::Value> {
    ae_map(vec![(key, value)])
}

pub(crate) fn ae_map(
    pairs: Vec<(&str, serde_json::Value)>,
) -> serde_json::Map<String, serde_json::Value> {
    let inner: serde_json::Map<String, serde_json::Value> = pairs
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .filter(|(_, v)| !v.is_null())
        .collect();
    let mut outer = serde_json::Map::new();
    if !inner.is_empty() {
        outer.insert("ae".to_string(), serde_json::Value::Object(inner));
    }
    outer
}

pub(crate) fn ramp(from: Rational, from_v: f64, to: Rational, to_v: f64) -> LumProperty {
    let key = |time: Rational, value: f64| Keyframe {
        time,
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    LumProperty {
        animation: Animation::Keyframed(vec![key(from, from_v), key(to, to_v)]),
        extra: serde_json::Map::new(),
    }
}
