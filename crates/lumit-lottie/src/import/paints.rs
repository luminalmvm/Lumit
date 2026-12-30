//! A Lottie's fills, strokes and gradients as Lumit's shape items.
//!
//! # In plain terms
//!
//! A paint in a Lottie paints every path before it in its group. Here each
//! path it reaches becomes an item with that paint. A fill over several paths
//! is one shape with holes, so its items are a combine run (see
//! [`super::shapes`]). Colours arrive in display sRGB and are kept in Lumit's
//! linear light.
//!
//! A gradient's stops become Lumit's ramp: the colour at its start, the colour
//! at its end, and a stop wherever a colour or an opacity stop sits between,
//! each keyed where the file keys it. Players mix a keyed colour in display
//! numbers, so its keys say to.
//!
//! Runs on the import's thread.

use lumit_core::anim::Property;
use lumit_core::model::LinearColour;
use lumit_core::oklab;
use lumit_core::shape::ends::{StrokeEnds, MITRE_LIMIT};
use lumit_core::shape::geometry::Affine;
use lumit_core::shape::gradient::{StrokeGradient, LINEAR, RADIAL};
use lumit_core::shape::{GradientStop, ShapeItem, MAX_GRADIENT_STOPS};
use lumit_import::report::ItemPath;
use serde_json::Value;

use super::read::{self, num, Read};
use super::shapes::{affine, Art, Drawn};
use super::{keys, Cx};
use crate::colour::srgb_decode;
use crate::keys::{Track, TrackKey};
use crate::LottieError;

/// The items one paint makes from the paths before it, bottom first.
pub(super) fn paint(
    cx: &mut Cx<'_>,
    here: &ItemPath,
    name: &str,
    node: &Value,
    ty: &str,
    drawn: &[Drawn],
    chain: &Affine,
) -> Result<Vec<Art>, LottieError> {
    let Some(first) = drawn.first() else {
        return Ok(Vec::new());
    };
    cx.budget.take_items(drawn.len() as u64)?;
    let stroke = matches!(ty, "st" | "gs");
    let clock = cx.clock;
    let mut base = ShapeItem::filled(name, first.path.clone(), LinearColour::BLACK);
    base.opacity = cx.one(here, "Opacity", node.get("o"), 100.0)?;

    if ty == "fl" || ty == "st" {
        let old = cx.version.before([4, 1, 9]);
        let decode = move |v: f64| srgb_decode(if old { v / 255.0 } else { v });
        let colour = cx.read_mapped(here, "Colour", node.get("c"), &decode)?;
        let track = colour.map_or_else(|| Track::still(vec![1.0; 3]), |r| r.track);
        base.fill = Some(channels(&track, 0, &clock));
    } else {
        gradient(cx, here, node, chain, stroke, &mut base)?;
    }
    if stroke {
        base.stroke = base.fill.take();
        let scale = chain.scale();
        base.stroke_width = cx.one(here, "Stroke width", node.get("w"), 2.0)?;
        affine(&mut base.stroke_width, scale, 0.0);
        let code = |key: &str| num(node.get(key)).map_or(2, |v| v as u32);
        let limit = match node.get("ml2") {
            Some(keyed) => cx.one(here, "Mitre limit", Some(keyed), MITRE_LIMIT)?,
            None => Property::fixed(num(node.get("ml")).unwrap_or(MITRE_LIMIT)),
        };
        base.stroke_ends = StrokeEnds::from_lottie(code("lc"), code("lj"), limit).map(Box::new);
        for dash in read::list(node, "d") {
            let mut length = cx.one(here, "Dashes", dash.get("v"), 0.0)?;
            affine(&mut length, scale, 0.0);
            match read::text(dash, "n") {
                Some("o") => base.dash_offset = length,
                _ => base.dashes.push(length),
            }
        }
    }

    let make = |d: &Drawn| {
        let mut item = base.clone();
        item.id = uuid::Uuid::now_v7();
        item.name = d.name.clone();
        item.path = d.path.clone();
        item.path_keys = d.keys.clone();
        item.primitive = d.primitive.clone();
        Art {
            item,
            mods: d.mods.clone(),
        }
    };
    if stroke {
        // Each path is outlined on its own; the first listed draws on top.
        return Ok(drawn.iter().rev().map(make).collect());
    }
    // One shape with holes: a combine run. Unless a merge paths set the
    // order, the largest path goes first, so a hole listed before its outline
    // is cut from it rather than the other way round.
    let even_odd = num(node.get("r")) == Some(2.0);
    let mut order: Vec<&Drawn> = drawn.iter().collect();
    if drawn.iter().all(|d| d.merge.is_none()) {
        order.sort_by(|a, b| winding(&b.path).abs().total_cmp(&winding(&a.path).abs()));
    }
    let first = order.first().map_or(0.0, |d| winding(&d.path));
    Ok(order
        .into_iter()
        .enumerate()
        .map(|(n, d)| {
            let mut art = make(d);
            art.item.combine = match (n, d.merge) {
                (0, _) => 0,
                (_, Some(code)) => code,
                _ if even_odd => 4,
                _ if winding(&d.path) * first >= 0.0 => 1,
                _ => 2,
            };
            art
        })
        .collect())
}

pub(super) fn channels(track: &Track, at: usize, clock: &read::Clock) -> [Property; 4] {
    let one = |n: usize| keys::property(track, at + n, clock, 1.0);
    let mut out = [one(0), one(1), one(2), Property::fixed(1.0)];
    if out.iter().any(Property::is_animated) {
        oklab::set_keyed_mixing(&mut out, Some("display"));
    }
    out
}

/// The area a path's points and handles enclose, signed by which way it
/// winds.
pub(super) fn winding(path: &lumit_core::mask::BezierPath) -> f64 {
    let n = path.vertices.len();
    let mut points = Vec::with_capacity(n * 3);
    for (i, v) in path.vertices.iter().enumerate() {
        points.push(v.pos);
        if let Some(next) = path.vertices.get((i + 1) % n.max(1)) {
            points.push((v.pos.0 + v.tan_out.0, v.pos.1 + v.tan_out.1));
            points.push((next.pos.0 + next.tan_in.0, next.pos.1 + next.tan_in.1));
        }
    }
    let m = points.len();
    (0..m)
        .filter_map(|i| {
            let (a, b) = (points.get(i)?, points.get((i + 1) % m)?);
            Some(a.0 * b.1 - b.0 * a.1)
        })
        .sum()
}

fn gradient(
    cx: &mut Cx<'_>,
    here: &ItemPath,
    node: &Value,
    chain: &Affine,
    stroke: bool,
    item: &mut ShapeItem,
) -> Result<(), LottieError> {
    let g = node.get("g");
    let count = num(g.and_then(|g| g.get("p"))).unwrap_or(0.0).max(0.0) as usize;
    let read = cx.read(here, "Colours", g.and_then(|g| g.get("k")))?;
    let (track, inside, whole) = Ramp::track(read.map(|r| r.track), count);
    if !whole {
        cx.approximated(here.clone(), "Gradient stops");
    }
    let clock = cx.clock;
    let number = |n: usize| keys::property(&track, n, &clock, 0.0);
    let start = cx.read(here, "Start point", node.get("s"))?;
    let end = cx.read(here, "End point", node.get("e"))?;
    let radial = num(node.get("t")) == Some(2.0);
    let [highlight, highlight_angle] = if radial {
        [
            cx.one(here, "Highlight length", node.get("h"), 0.0)?,
            cx.one(here, "Highlight angle", node.get("a"), 0.0)?,
        ]
    } else {
        [Property::zero(), Property::zero()]
    };
    let [start_x, start_y] = point(start.as_ref(), chain, &clock);
    let [end_x, end_y] = point(end.as_ref(), chain, &clock);
    let ramp = StrokeGradient {
        kind: if radial { RADIAL } else { LINEAR },
        colour: Some(channels(&track, ROW + 1, &clock)),
        start_x,
        start_y,
        end_x,
        end_y,
        start_opacity: number(4),
        end_opacity: number(ROW + 4),
        start_position: Property::zero(),
        end_position: Property::fixed(100.0),
        midpoints: lumit_core::shape::gradient::middles(),
        highlight,
        highlight_angle,
        stops: (0..inside)
            .map(|n| (n + 2) * ROW)
            .map(|at| GradientStop {
                position: number(at),
                colour: channels(&track, at + 1, &clock),
                opacity: number(at + 4),
                midpoint: lumit_core::shape::gradient::middle(),
            })
            .collect(),
        mixing: oklab::CHOSEN_RGB,
        extra: serde_json::Map::new(),
    };
    item.fill = Some(channels(&track, 1, &clock));
    if stroke {
        item.stroke_gradient = Some(ramp);
        return Ok(());
    }
    item.gradient = ramp.kind;
    item.gradient_colour = ramp.colour;
    item.gradient_start_opacity = ramp.start_opacity;
    item.gradient_end_opacity = ramp.end_opacity;
    item.gradient_highlight = ramp.highlight;
    item.gradient_highlight_angle = ramp.highlight_angle;
    item.gradient_stops = ramp.stops;
    [item.gradient_start_x, item.gradient_start_y] = [ramp.start_x, ramp.start_y];
    [item.gradient_end_x, item.gradient_end_y] = [ramp.end_x, ramp.end_y];
    Ok(())
}

/// A point property carried through a still transform. Each key is carried
/// whole, so the easing stays exact wherever both numbers ease alike.
fn point(read: Option<&Read>, chain: &Affine, clock: &read::Clock) -> [Property; 2] {
    let Some(read) = read else {
        return [Property::zero(), Property::zero()];
    };
    let mut track = if read.spatial.is_empty() {
        read.track.clone()
    } else {
        keys::along_path(read, clock)
    };
    for key in &mut track.keys {
        let p = (
            key.value.first().copied().unwrap_or(0.0),
            key.value.get(1).copied().unwrap_or(0.0),
        );
        let (x, y) = chain.apply(p);
        key.value = vec![x, y];
    }
    [
        keys::property(&track, 0, clock, 0.0),
        keys::property(&track, 1, clock, 0.0),
    ]
}

/// A Lottie gradient's stops: colours (offset, red, green, blue) and
/// opacities (offset, alpha), in display numbers.
struct Ramp {
    colours: Vec<(f64, [f64; 3])>,
    alphas: Vec<(f64, f64)>,
}

const ROW: usize = 5;
const NEAR: f64 = 1e-6;

type Offset = (f64, bool);

impl Ramp {
    fn track(read: Option<Track>, count: usize) -> (Track, usize, bool) {
        let read = read
            .filter(|t| !t.keys.is_empty())
            .unwrap_or_else(|| Track::still(Vec::new()));
        let ramps: Vec<Ramp> = read
            .keys
            .iter()
            .map(|k| Ramp::of(&k.value, count))
            .collect();
        let mut between: Vec<Vec<Offset>> = ramps.iter().map(Ramp::offsets).collect();
        let most = between.iter().map(Vec::len).max().unwrap_or(0);
        if between.iter().any(|b| b.len() != most) {
            let every = tidy(between.concat());
            between = vec![every; ramps.len()];
        }
        let found = between.first().map_or(0, Vec::len);
        let inside = found.min(MAX_GRADIENT_STOPS);
        let keys = read
            .keys
            .into_iter()
            .zip(ramps.iter().zip(&between))
            .map(|(key, (ramp, between))| {
                let stops = [(0.0, true), (1.0, false)];
                let stops = stops.iter().chain(between.iter().take(inside));
                TrackKey {
                    value: stops.flat_map(|at| ramp.row(*at)).collect(),
                    out: key.out.into_iter().take(1).collect(),
                    inn: key.inn.into_iter().take(1).collect(),
                    ..key
                }
            })
            .collect();
        (Track { keys }, inside, inside == found)
    }

    fn row(&self, at: Offset) -> [f64; ROW] {
        let [r, g, b] = self.colour_at(at).map(srgb_decode);
        let faded = along(&self.alphas, at, 1.0);
        [at.0 * 100.0, r, g, b, faded * 100.0]
    }

    fn of(flat: &[f64], count: usize) -> Ramp {
        let split = count.saturating_mul(4).min(flat.len());
        let (c, a) = flat.split_at(split);
        let mut colours: Vec<(f64, [f64; 3])> = c
            .chunks_exact(4)
            .filter_map(|s| match s {
                [o, r, g, b] => Some((*o, [*r, *g, *b])),
                _ => None,
            })
            .collect();
        let mut alphas: Vec<(f64, f64)> = a
            .chunks_exact(2)
            .filter_map(|s| match s {
                [o, v] => Some((*o, *v)),
                _ => None,
            })
            .collect();
        colours.sort_by(|x, y| x.0.total_cmp(&y.0));
        alphas.sort_by(|x, y| x.0.total_cmp(&y.0));
        if colours.is_empty() {
            colours = vec![(0.0, [1.0; 3]), (1.0, [0.0; 3])];
        }
        Ramp { colours, alphas }
    }

    fn colour_at(&self, at: Offset) -> [f64; 3] {
        let mut out = [0.0; 3];
        for (c, slot) in out.iter_mut().enumerate() {
            let stops: Vec<(f64, f64)> = self.colours.iter().map(|(o, rgb)| (*o, rgb[c])).collect();
            *slot = along(&stops, at, 1.0);
        }
        out
    }

    /// Every offset strictly inside the ramp where a stop sits.
    fn offsets(&self) -> Vec<Offset> {
        let colours: Vec<f64> = self.colours.iter().map(|s| s.0).collect();
        let alphas: Vec<f64> = self.alphas.iter().map(|s| s.0).collect();
        let mut all = Vec::new();
        for list in [colours, alphas] {
            for (n, at) in list.iter().enumerate() {
                let met = n > 0 && list.get(n - 1).is_some_and(|was| at - was < NEAR);
                all.push((*at, met));
            }
        }
        all.retain(|(at, _)| *at > NEAR && *at < 1.0 - NEAR);
        tidy(all)
    }
}

fn tidy(mut offsets: Vec<Offset>) -> Vec<Offset> {
    offsets.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    offsets.dedup_by(|a, b| a.1 == b.1 && (a.0 - b.0).abs() < NEAR);
    offsets
}

/// The value at `at` along stops sorted by offset, held past either end.
fn along(stops: &[(f64, f64)], (at, after): Offset, none: f64) -> f64 {
    let n = stops.partition_point(|s| {
        if after {
            s.0 <= at + NEAR
        } else {
            s.0 < at - NEAR
        }
    });
    match (n.checked_sub(1).and_then(|n| stops.get(n)), stops.get(n)) {
        (Some(a), Some(b)) => {
            let f = (at - a.0) / (b.0 - a.0).max(NEAR);
            a.1 + (b.1 - a.1) * f.clamp(0.0, 1.0)
        }
        (Some(s), None) | (None, Some(s)) => s.1,
        (None, None) => none,
    }
}
