//! Shape layers: After Effects' contents tree as Lumit's flat list of items.
//!
//! In After Effects a shape layer holds groups, each with its own transform,
//! and inside them paths and the operators that act on the paths above them:
//! a fill or a stroke paints them, Trim Paths cuts them and a repeater copies
//! everything above it. Lumit keeps one item per painted path, each followed by
//! the modifiers that act on it. So the tree is walked once, every path is
//! carried to layer space through the transforms of the groups it sits in, and
//! each paint makes one item for each path above it. An item higher in After
//! Effects' list draws on top, so the list is turned round at the end.
//!
//! A path whose size, place or group transform moves is sampled a frame at a
//! time across the keys that move it, so it lands where After Effects draws it
//! on every frame. One whose points alone are keyed keeps its own keys.

use lumit_core::anim::{Animation, Keyframe, Property as LumProperty, SideInterp};
use lumit_core::mask::{BezierPath, PathKeyframe, Vertex};
use lumit_core::model::LinearColour;
use lumit_core::shape::colour;
use lumit_core::shape::ends::{StrokeEnds, MITRE_LIMIT};
use lumit_core::shape::geometry::Affine;
use lumit_core::shape::gradient::toward;
use lumit_core::shape::modifier::{
    ModifierKind, Offset, Repeater, ShapeEntry, ShapeGroup, ShapeModifier, Trim,
};
use lumit_core::shape::ShapeItem;
use lumit_core::time::Rational;

use crate::capture::Property;
use crate::report::{ItemPath, Outcome, Reason};

use super::fx_colour::affine;
use super::props::{child, display_name, from_node, match_name_of, starting_value};
use super::shape_paths::{ellipse, rect, star, Bake, Op};
use super::{linear_colour, Conv};

mod frames;
mod rectangle;

pub(super) fn contents(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
) -> Vec<ShapeEntry> {
    let root = child(props, "ADBE Root Vectors Group").map_or(&[][..], Property::children);
    let mut items = walk(conv, path, root, &[], &[]).items;
    if std::mem::take(&mut conv.report.shape_keys_apart) {
        conv.report.row(
            path.clone(),
            Outcome::Adjusted,
            Reason::ShapeOperatorApproximated {
                name: "Keyframes".into(),
            },
        );
    }
    items.reverse();
    entries(items)
}

struct Art {
    item: ShapeItem,
    mods: Vec<ModifierKind>,
}

/// The items as entries. A run combined into one shape takes its first item's
/// modifiers, after the run so they act on all of it. A run with modifiers
/// below other art goes in a group of its own, so they reach nothing else.
fn entries(items: Vec<Art>) -> Vec<ShapeEntry> {
    let mut runs: Vec<Vec<Art>> = Vec::new();
    for art in items {
        match runs.last_mut() {
            Some(run) if art.item.combine != 0 => run.push(art),
            _ => runs.push(vec![art]),
        }
    }
    let mut out = Vec::new();
    for mut run in runs {
        let mods = std::mem::take(&mut run[0].mods);
        let name = run[0].item.name.clone();
        let mut entries: Vec<ShapeEntry> = run
            .into_iter()
            .map(|art| ShapeEntry::Item(art.item))
            .collect();
        if mods.is_empty() {
            out.append(&mut entries);
            continue;
        }
        entries.extend(mods.into_iter().map(|kind| {
            ShapeEntry::Modifier(ShapeModifier {
                id: uuid::Uuid::now_v7(),
                name: kind.label().into(),
                kind,
                hidden: false,
                own: false,
            })
        }));
        if out.is_empty() {
            out.append(&mut entries);
        } else {
            out.push(ShapeEntry::Group(ShapeGroup::new(name, entries)));
        }
    }
    out
}

/// How far the layer's origin moves: After Effects measures a shape layer
/// from its own zero and Lumit from its art's top-left corner.
pub(super) fn origin(contents: &[ShapeEntry]) -> Option<(f64, f64)> {
    let (x, y, ..) = lumit_core::shape::contents_bounds(contents, 0.0)?;
    Some((-x, -y))
}

#[derive(Clone)]
struct Xf {
    anchor: [LumProperty; 2],
    position: [LumProperty; 2],
    scale: [LumProperty; 2],
    rotation: LumProperty,
    faded: bool,
}

/// A path as it was made, with the transforms of the groups it sits in, the
/// innermost first, and the trim that cuts it.
#[derive(Clone)]
struct Drawn {
    name: String,
    make: Make,
    reversed: bool,
    chain: Vec<Xf>,
    mods: Vec<ModifierKind>,
    /// Operators worked into the points, each after this many of the
    /// innermost group transforms, which is the space it was in.
    bakes: Vec<(usize, Bake)>,
    merges: Vec<Merge>,
    copies: Vec<(usize, usize, Repeater)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Merge {
    level: usize,
    of: usize,
    mode: u32,
}

#[derive(Clone)]
enum Reach {
    Trim([LumProperty; 3]),
    Path(Op),
}

impl Drawn {
    fn meet(&mut self, level: usize, reach: &Reach) {
        match reach {
            Reach::Trim([start, end, offset]) => self.mods.push(ModifierKind::Trim(
                Trim::either_way(start.clone(), end.clone(), offset.clone()),
            )),
            Reach::Path(Op::Bake(bake)) => {
                let depth = self.chain.len().saturating_sub(level);
                self.bakes.push((depth, bake.clone()));
            }
            Reach::Path(Op::Merge { of, mode }) => self.merges.push(Merge {
                level,
                of: *of,
                mode: *mode,
            }),
            Reach::Path(Op::Offset(amount, _)) => self.mods.push(ModifierKind::Offset(Offset {
                amount: amount.clone(),
                extra: serde_json::Map::new(),
            })),
            Reach::Path(Op::Wiggle(deform)) => self.mods.push(ModifierKind::Deform(deform.clone())),
        }
    }
}

fn reaching(conv: &mut Conv<'_>, path: &ItemPath, node: &Property) -> Option<Reach> {
    let name = display_name(node, match_name_of(node)).to_string();
    let here = path.property(&name);
    let props = node.children();
    match match_name_of(node) {
        "ADBE Vector Filter - Trim" => {
            chosen(conv, &here, props, "ADBE Vector Trim Type", "Individually");
            Some(Reach::Trim([
                one(conv, &here, props, "ADBE Vector Trim Start", 0.0),
                one(conv, &here, props, "ADBE Vector Trim End", 100.0),
                one(conv, &here, props, "ADBE Vector Trim Offset", 0.0),
            ]))
        }
        "ADBE Vector Group"
        | "ADBE Vector Shape - Rect"
        | "ADBE Vector Shape - Ellipse"
        | "ADBE Vector Shape - Star"
        | "ADBE Vector Shape - Group"
        | "ADBE Vector Graphic - Fill"
        | "ADBE Vector Graphic - Stroke"
        | "ADBE Vector Graphic - G-Fill"
        | "ADBE Vector Graphic - G-Stroke"
        | "ADBE Vector Filter - Repeater"
        | "ADBE Vector Blend Mode"
        | "ADBE Vector Materials Group"
        | "ADBE Vector Transform Group" => None,
        _ => {
            let Some(op) = super::shape_paths::read(conv, &here, node) else {
                not_carried(conv, &here, &kind_name(node, &name));
                return None;
            };
            if matches!(op, Op::Wiggle(_) | Op::Offset(_, false)) {
                conv.report.row(
                    here,
                    Outcome::Adjusted,
                    Reason::ShapeOperatorApproximated {
                        name: kind_name(node, &name),
                    },
                );
            }
            Some(Reach::Path(op))
        }
    }
}

#[derive(Clone)]
enum Make {
    Rect {
        size: [LumProperty; 2],
        at: [LumProperty; 2],
        round: LumProperty,
    },
    Ellipse {
        size: [LumProperty; 2],
        at: [LumProperty; 2],
    },
    Star(Box<Star>),
    Path {
        still: BezierPath,
        keys: Vec<PathKeyframe>,
    },
}

#[derive(Clone)]
pub(super) struct Star {
    pub(super) polygon: bool,
    pub(super) points: LumProperty,
    pub(super) at: [LumProperty; 2],
    pub(super) rotation: LumProperty,
    pub(super) inner: LumProperty,
    pub(super) outer: LumProperty,
    pub(super) inner_round: LumProperty,
    pub(super) outer_round: LumProperty,
}

/// What one group hands its parent: the paths it made, for a paint further
/// down the parent to draw too, and the items its own paints made, in After
/// Effects' order.
struct Walked {
    drawn: Vec<(usize, Drawn)>,
    items: Vec<Art>,
}

fn walk(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    nodes: &[Property],
    chain: &[Xf],
    later: &[(usize, Reach)],
) -> Walked {
    // Each entry's place in the list, which is what decides what an operator
    // reaches: everything above it.
    let mut drawn: Vec<(usize, Drawn)> = Vec::new();
    let mut items: Vec<(usize, Art)> = Vec::new();
    let mut paints: Vec<(usize, &Property)> = Vec::new();
    let mut repeaters: Vec<(usize, Repeater)> = Vec::new();
    let level = chain.len();
    let mut reaches: Vec<(usize, Reach)> = Vec::new();
    for (at, node) in nodes.iter().enumerate() {
        if node.enabled != Some(false) {
            reaches.extend(reaching(conv, path, node).map(|reach| (at, reach)));
        }
    }
    let below = |at: usize| -> Vec<(usize, Reach)> {
        let own = reaches.iter().filter(|(below, _)| *below > at);
        own.map(|(_, reach)| (level, reach.clone()))
            .chain(later.iter().cloned())
            .collect()
    };
    for (at, node) in nodes.iter().enumerate() {
        if node.enabled == Some(false) {
            continue;
        }
        let name = display_name(node, match_name_of(node)).to_string();
        let here = path.property(&name);
        let props = node.children();
        let make = match match_name_of(node) {
            "ADBE Vector Group" => {
                let mut inner = chain.to_vec();
                let transform =
                    child(props, "ADBE Vector Transform Group").map_or(&[][..], Property::children);
                inner.insert(0, xf(conv, &here, transform));
                let contents =
                    child(props, "ADBE Vectors Group").map_or(&[][..], Property::children);
                let mut walked = walk(conv, &here, contents, &inner, &below(at));
                let opacity = one(conv, &here, transform, "ADBE Vector Group Opacity", 100.0);
                for art in &mut walked.items {
                    let own = &art.item.opacity;
                    let both = match (&own.animation, &opacity.animation) {
                        (Animation::Static(own), _) => affine(opacity.clone(), own / 100.0, 0.0),
                        (_, Animation::Static(all)) => affine(own.clone(), all / 100.0, 0.0),
                        _ => {
                            kept_still(conv, &here);
                            continue;
                        }
                    };
                    art.item.opacity = both;
                }
                drawn.extend(walked.drawn.into_iter().map(|(_, d)| (at, d)));
                items.extend(walked.items.into_iter().map(|item| (at, item)));
                chosen(conv, &here, props, "ADBE Vector Blend Mode", "Blend Mode");
                if still_value(transform, "ADBE Vector Skew", 0.0) != 0.0 {
                    not_carried(conv, &here, "Skew");
                }
                None
            }
            "ADBE Vector Shape - Rect" => Some(Make::Rect {
                size: baked_pair(conv, &here, props, "ADBE Vector Rect Size", [100.0, 100.0]),
                at: baked_pair(conv, &here, props, "ADBE Vector Rect Position", [0.0, 0.0]),
                round: baked(conv, &here, props, "ADBE Vector Rect Roundness", 0.0),
            }),
            "ADBE Vector Shape - Ellipse" => Some(Make::Ellipse {
                size: baked_pair(
                    conv,
                    &here,
                    props,
                    "ADBE Vector Ellipse Size",
                    [100.0, 100.0],
                ),
                at: baked_pair(
                    conv,
                    &here,
                    props,
                    "ADBE Vector Ellipse Position",
                    [0.0, 0.0],
                ),
            }),
            "ADBE Vector Shape - Star" => Some(Make::Star(Box::new(Star {
                polygon: still_value(props, "ADBE Vector Star Type", 1.0) == 2.0,
                points: baked(conv, &here, props, "ADBE Vector Star Points", 5.0),
                at: baked_pair(conv, &here, props, "ADBE Vector Star Position", [0.0, 0.0]),
                rotation: baked(conv, &here, props, "ADBE Vector Star Rotation", 0.0),
                inner: baked(conv, &here, props, "ADBE Vector Star Inner Radius", 50.0),
                outer: baked(conv, &here, props, "ADBE Vector Star Outer Radius", 100.0),
                // After Effects spells these two without the second n.
                inner_round: baked(conv, &here, props, "ADBE Vector Star Inner Roundess", 0.0),
                outer_round: baked(conv, &here, props, "ADBE Vector Star Outer Roundess", 0.0),
            }))),
            "ADBE Vector Shape - Group" => child(props, "ADBE Vector Shape").map(|shape| {
                if super::props::expressed(shape) {
                    not_carried(
                        conv,
                        &here.property(display_name(shape, "Path")),
                        "The expression",
                    );
                }
                let ae_keys = shape.keyframes.as_deref().unwrap_or_default();
                let keys: Vec<PathKeyframe> = ae_keys
                    .iter()
                    .enumerate()
                    .filter_map(|(at, key)| {
                        let (interp_in, interp_out) = super::keys::path_sides(ae_keys, at);
                        let ae: crate::capture::Shape =
                            serde_json::from_value(key.v.clone()?).ok()?;
                        Some(PathKeyframe {
                            time: conv.layer_time(key.t?),
                            path: super::masks::bezier(&ae),
                            interp_in,
                            interp_out,
                        })
                    })
                    .collect();
                let still = shape
                    .shape()
                    .as_ref()
                    .map(super::masks::bezier)
                    .or_else(|| keys.first().map(|k| k.path.clone()))
                    .unwrap_or(BezierPath {
                        vertices: Vec::new(),
                        closed: true,
                    });
                Make::Path { still, keys }
            }),
            "ADBE Vector Graphic - Fill"
            | "ADBE Vector Graphic - Stroke"
            | "ADBE Vector Graphic - G-Fill"
            | "ADBE Vector Graphic - G-Stroke" => {
                paints.push((at, node));
                None
            }
            "ADBE Vector Filter - Repeater" => {
                let copies = repeat(conv, &here, props).carried(&chain_at(chain, 0.0));
                for (_, d) in &mut drawn {
                    d.copies.push((level, at, copies.clone()));
                }
                repeaters.push((at, copies));
                None
            }
            _ => None,
        };
        if let Some(make) = make {
            let mut made = Drawn {
                name,
                make,
                reversed: still_value(props, "ADBE Vector Shape Direction", 1.0) == 3.0,
                chain: chain.to_vec(),
                mods: Vec::new(),
                bakes: Vec::new(),
                merges: Vec::new(),
                copies: Vec::new(),
            };
            for (level, reach) in below(at) {
                made.meet(level, &reach);
            }
            drawn.push((at, made));
        }
    }

    for (at, node) in paints {
        let name = display_name(node, match_name_of(node)).to_string();
        let here = path.property(&name);
        let props = node.children();
        chosen(conv, &here, props, "ADBE Vector Blend Mode", "Blend Mode");
        chosen(
            conv,
            &here,
            props,
            "ADBE Vector Composite Order",
            "Composite",
        );
        if match_name_of(node) == "ADBE Vector Graphic - G-Stroke" {
            not_carried(conv, &here, "Gradient stroke");
        }
        // The script route cannot read a gradient's colours at all, so they
        // arrive in After Effects' own starting colours.
        if child(props, "ADBE Vector Grad Colors").is_some_and(|node| node.unreadable.is_some()) {
            conv.report.row(
                here.clone(),
                Outcome::Adjusted,
                Reason::ShapeGradientColoursDefault,
            );
        }
        let moving = [
            "ADBE Vector Fill Color",
            "ADBE Vector Fill Opacity",
            "ADBE Vector Stroke Color",
            "ADBE Vector Stroke Opacity",
            "ADBE Vector Stroke Width",
            "ADBE Vector Stroke Miter Limit",
            "ADBE Vector Grad Colors",
            "ADBE Vector Grad Start Pt",
            "ADBE Vector Grad End Pt",
        ];
        if moving.iter().any(|name| keyed(props, name)) {
            kept_still(conv, &here);
        }
        let (dashes, dash_offset) = dashes(conv, &here, props);
        let mut before: &[Merge] = &[];
        let mut painted: Vec<(Art, Option<u32>)> = drawn
            .iter()
            .filter(|(above, _)| *above < at)
            .filter_map(|(_, d)| {
                let mut art = paint(conv, node, d, chain)?;
                art.item.dashes = dashes
                    .iter()
                    .map(|dash| scaled(conv, dash.clone(), chain))
                    .collect();
                art.item.dash_offset = scaled(conv, dash_offset.clone(), chain);
                let between = d.copies.iter().filter(|(l, n, _)| *l > level || *n < at);
                art.mods
                    .extend(between.map(|(.., copies)| ModifierKind::Repeat(copies.clone())));
                let both = |m: &&Merge| m.level >= level && before.contains(m);
                let mode = d.merges.iter().find(both).map(|m| m.mode);
                before = &d.merges;
                Some((art, mode))
            })
            .collect();
        let filled = !match_name_of(node).ends_with("Stroke");
        let even_odd = filled && still_value(props, "ADBE Vector Fill Rule", 1.0) == 2.0;
        if painted.iter().all(|(_, mode)| mode.unwrap_or(0) == 0) {
            painted.iter_mut().for_each(|(_, mode)| *mode = None);
            if filled {
                holes(&mut painted, even_odd, chain.iter().any(|x| x.faded));
            }
        }
        // Pushed backwards, as the whole list is turned round at the end and a
        // run of combined items has to start with the topmost.
        let mut run: Vec<Art> = Vec::new();
        for (mut art, mode) in painted {
            match mode {
                Some(mode) if !run.is_empty() => {
                    let same = || area(&art) * area(&run[0]) >= 0.0;
                    art.item.combine = match mode {
                        0 if even_odd => 4,
                        0 if filled && !same() => 2,
                        0 => 1,
                        mode => mode,
                    };
                }
                _ => items.extend(run.drain(..).rev().map(|art| (at, art))),
            }
            run.push(art);
        }
        items.extend(run.into_iter().rev().map(|art| (at, art)));
    }
    for (at, copies) in repeaters {
        for (_, art) in items.iter_mut().filter(|(above, _)| *above < at) {
            art.mods.push(ModifierKind::Repeat(copies.clone()));
        }
    }
    // After Effects' order, top of the list first. A stable sort keeps a
    // group's own items in the order its paints made them.
    items.sort_by_key(|(at, _)| *at);
    Walked {
        drawn,
        items: items.into_iter().map(|(_, item)| item).collect(),
    }
}

fn dashes(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
) -> (Vec<LumProperty>, LumProperty) {
    let list = child(props, "ADBE Vector Stroke Dashes").map_or(&[][..], Property::children);
    let name = |kind: &str, n: u32| format!("ADBE Vector Stroke {kind} {n}");
    let ten = |name: String| {
        child(list, &name).is_some_and(|p| !keyed(list, &name) && starting_value(p).0 == Some(10.0))
    };
    let mut out = Vec::new();
    if !(1..=3).all(|n| ten(name("Dash", n)) && ten(name("Gap", n))) {
        for n in 1..=3 {
            if child(list, &name("Dash", n)).is_none() {
                break;
            }
            let dash = one(conv, path, list, &name("Dash", n), 10.0);
            let gap = child(list, &name("Gap", n))
                .map_or_else(|| dash.clone(), |node| from_node(conv, path, node, 0, 10.0));
            out.extend([dash, gap]);
        }
    }
    (out, one(conv, path, list, "ADBE Vector Stroke Offset", 0.0))
}

fn area(art: &Art) -> f64 {
    let v = &art.item.path.vertices;
    (0..v.len())
        .map(|i| {
            let (a, b) = (&v[i], &v[(i + 1) % v.len()]);
            let ring = [
                a.pos,
                (a.pos.0 + a.tan_out.0, a.pos.1 + a.tan_out.1),
                (b.pos.0 + b.tan_in.0, b.pos.1 + b.tan_in.1),
                b.pos,
            ];
            ring.windows(2)
                .map(|p| p[0].0 * p[1].1 - p[1].0 * p[0].1)
                .sum::<f64>()
        })
        .sum::<f64>()
}

fn holes(painted: &mut [(Art, Option<u32>)], even_odd: bool, faded: bool) {
    if painted.len() < 2 || painted.iter().any(|(_, merge)| merge.is_some()) {
        return;
    }
    let area = |(art, _): &(Art, Option<u32>)| area(art);
    let largest = painted
        .iter()
        .map(area)
        .fold(0.0, |a: f64, b| if b.abs() > a.abs() { b } else { a });
    if !even_odd && painted.iter().all(|p| area(p) * largest >= 0.0) {
        if painted.iter().all(|(art, _)| art.mods.is_empty())
            && (faded || see_through(&painted[0].0.item))
            && crossing(painted)
        {
            painted.iter_mut().for_each(|p| p.1 = Some(1));
        }
        return;
    }
    painted.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
    for p in painted {
        let same = area(p) * largest >= 0.0;
        p.1 = Some(if even_odd {
            4
        } else if same {
            1
        } else {
            2
        });
    }
}

fn see_through(item: &ShapeItem) -> bool {
    let whole = |p: &LumProperty| matches!(p.animation, Animation::Static(v) if v >= 100.0);
    let ends = [&item.gradient_start_opacity, &item.gradient_end_opacity];
    let stops = item.gradient_stops.iter().map(|s| &s.opacity);
    !whole(&item.opacity) || (item.gradient != 0 && !ends.into_iter().chain(stops).all(whole))
}

fn crossing(painted: &[(Art, Option<u32>)]) -> bool {
    let boxes: Vec<_> = painted
        .iter()
        .map(|(art, _)| {
            let mut frame = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            let item = &art.item;
            for path in item.path_keys.iter().map(|k| &k.path).chain([&item.path]) {
                for v in &path.vertices {
                    for (dx, dy) in [(0.0, 0.0), v.tan_in, v.tan_out] {
                        let (x, y) = (v.pos.0 + dx, v.pos.1 + dy);
                        frame = [
                            frame[0].min(x),
                            frame[1].min(y),
                            frame[2].max(x),
                            frame[3].max(y),
                        ];
                    }
                }
            }
            frame
        })
        .collect();
    boxes.iter().enumerate().any(|(i, a)| {
        boxes[i + 1..]
            .iter()
            .any(|b| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3])
    })
}

fn paint(conv: &mut Conv<'_>, node: &Property, drawn: &Drawn, chain: &[Xf]) -> Option<Art> {
    let props = node.children();
    let kind = match_name_of(node);
    let stroke = kind.ends_with("Stroke");
    let gradient = kind.contains("G-");
    let (colour_name, opacity_name) = if stroke {
        ("ADBE Vector Stroke Color", "ADBE Vector Stroke Opacity")
    } else {
        ("ADBE Vector Fill Color", "ADBE Vector Fill Opacity")
    };
    // After Effects' own new fill is red and its new stroke white, and a file
    // stores only what is not at its default.
    let default = if stroke {
        [1.0, 1.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let colour = colour_of(props, colour_name).unwrap_or(default);

    let primitive = rectangle::rectangle(drawn);
    let (still, keys) = match &primitive {
        Some(p) => (p.path_at(0.0), Vec::new()),
        None => geometry(conv, drawn),
    };
    let mut item = ShapeItem::filled(drawn.name.clone(), still, linear_colour(Some(&colour)));
    item.name = drawn.name.clone();
    item.path_keys = keys;
    item.primitive = primitive;
    item.opacity = LumProperty::fixed(still_value(props, opacity_name, 100.0));
    if stroke {
        item.stroke = item.fill.take();
        // A group's scale thickens the outline in After Effects too.
        let width = LumProperty::fixed(still_value(props, "ADBE Vector Stroke Width", 2.0));
        item.stroke_width = scaled(conv, width, chain);
        let choice = |name: &str| still_value(props, name, 1.0) as u32;
        let limit = still_value(props, "ADBE Vector Stroke Miter Limit", MITRE_LIMIT);
        item.stroke_ends = StrokeEnds::from_lottie(
            choice("ADBE Vector Stroke Line Cap"),
            choice("ADBE Vector Stroke Line Join"),
            LumProperty::fixed(limit),
        )
        .map(Box::new);
    }
    // A file leaves out a gradient at After Effects' own white to black.
    let ramp = child(props, "ADBE Vector Grad Colors")
        .and_then(super::props::first_value)
        .and_then(Ramp::of)
        .unwrap_or_else(Ramp::white_to_black);
    if gradient && stroke {
        // Lumit's outlines are one colour, so a gradient one takes its first.
        item.stroke = Some(colour::still(ramp.colour_at(0.0)));
    }
    if gradient && !stroke {
        item.fill = Some(colour::still(ramp.colour_at(0.0)));
        item.gradient_colour = Some(colour::still(ramp.colour_at(1.0)));
        item.gradient_start_opacity = LumProperty::fixed(ramp.alpha_at(0.0) * 100.0);
        item.gradient_end_opacity = LumProperty::fixed(ramp.alpha_at(1.0) * 100.0);
        let inner = ramp.inner();
        let middle = |at: f64| {
            let next = inner.iter().copied().find(|n| *n > at).unwrap_or(1.0);
            ramp.middle(at, next) * 100.0
        };
        item.gradient_midpoints[0] = middle(0.0);
        item.gradient_stops = inner
            .iter()
            .map(|&at| lumit_core::shape::GradientStop {
                position: LumProperty::fixed(at * 100.0),
                colour: colour::still(ramp.colour_at(at)),
                opacity: LumProperty::fixed(ramp.alpha_at(at) * 100.0),
                midpoint: middle(at),
            })
            .collect();
        item.gradient = if still_value(props, "ADBE Vector Grad Type", 1.0) == 2.0 {
            2
        } else {
            1
        };
        let start = point_of(props, "ADBE Vector Grad Start Pt").unwrap_or([0.0, 0.0]);
        let end = point_of(props, "ADBE Vector Grad End Pt").unwrap_or([100.0, 0.0]);
        let span = widen(None, chain);
        let mut moved = |at: &dyn Fn(f64) -> f64| sampled(conv, span, at);
        item.gradient_start_x = moved(&|t| place(chain, start, t).0);
        item.gradient_start_y = moved(&|t| place(chain, start, t).1);
        item.gradient_end_x = moved(&|t| place(chain, end, t).0);
        item.gradient_end_y = moved(&|t| place(chain, end, t).1);
    }
    (!item.path.vertices.is_empty()).then(|| Art {
        item,
        mods: drawn.mods.clone(),
    })
}

fn repeat(conv: &mut Conv<'_>, path: &ItemPath, props: &[Property]) -> Repeater {
    let transform =
        child(props, "ADBE Vector Repeater Transform").map_or(&[][..], Property::children);
    chosen(conv, path, props, "ADBE Vector Repeater Order", "Composite");
    let grown = child(transform, "ADBE Vector Repeater Scale").and_then(super::props::first_value);
    let axis = |i| grown.and_then(|value| super::props::axis_of(value, i));
    if axis(1).is_some_and(|y| axis(0).is_some_and(|x| (x - y).abs() > 1e-9)) {
        not_carried(conv, path, "Uneven Scale");
    }
    let copies = one(conv, path, props, "ADBE Vector Repeater Copies", 1.0);
    let offset = one(conv, path, props, "ADBE Vector Repeater Offset", 0.0);
    let [ax, ay] = pair(
        conv,
        path,
        transform,
        "ADBE Vector Repeater Anchor",
        [0.0, 0.0],
    );
    let [px, py] = pair(
        conv,
        path,
        transform,
        "ADBE Vector Repeater Position",
        // The file's own default. The 100 After Effects' menu puts in is
        // written into the file, so it arrives anyway.
        [0.0, 0.0],
    );
    Repeater {
        copies,
        offset,
        anchor_x: ax,
        anchor_y: ay,
        position_x: px,
        position_y: py,
        rotation: one(conv, path, transform, "ADBE Vector Repeater Rotation", 0.0),
        scale: one(conv, path, transform, "ADBE Vector Repeater Scale", 100.0),
        start_opacity: one(
            conv,
            path,
            transform,
            "ADBE Vector Repeater Opacity 1",
            100.0,
        ),
        end_opacity: one(
            conv,
            path,
            transform,
            "ADBE Vector Repeater Opacity 2",
            100.0,
        ),
        extra: serde_json::Map::new(),
    }
}

fn geometry(conv: &mut Conv<'_>, drawn: &Drawn) -> (BezierPath, Vec<PathKeyframe>) {
    let at = |t: f64| shape_at(drawn, t);
    let Some((first, last)) = moving(drawn) else {
        return (at(0.0), Vec::new());
    };
    if let Some(keys) = own_keys(drawn) {
        return (at(first.to_f64()), keys);
    }
    let still = at(first.to_f64());
    let points = still.vertices.len().max(at(last.to_f64()).vertices.len()) + 1;
    let keys = frames::frames(conv, (first, last), points)
        .into_iter()
        .map(|time| PathKeyframe {
            time,
            path: at(time.to_f64()),
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        })
        .collect();
    (still, keys)
}

fn own_keys(drawn: &Drawn) -> Option<Vec<PathKeyframe>> {
    let Make::Path { keys, .. } = &drawn.make else {
        return None;
    };
    let fixed = |p: &LumProperty| matches!(p.animation, Animation::Static(_));
    let still = drawn.chain.iter().all(|x| {
        let mut rows = x.anchor.iter().chain(&x.position).chain(&x.scale);
        rows.all(fixed) && fixed(&x.rotation)
    });
    let points = |k: &PathKeyframe| k.path.vertices.len();
    let even = keys.windows(2).all(|w| points(&w[0]) == points(&w[1]));
    if keys.is_empty() || !still || !drawn.bakes.is_empty() || (drawn.reversed && !even) {
        return None;
    }
    Some(
        keys.iter()
            .map(|key| PathKeyframe {
                path: placed(drawn, key.path.clone(), key.time.to_f64()),
                ..key.clone()
            })
            .collect(),
    )
}

fn sampled(
    conv: &mut Conv<'_>,
    span: Option<(Rational, Rational)>,
    at: &dyn Fn(f64) -> f64,
) -> LumProperty {
    let Some(span) = span else {
        return LumProperty::fixed(at(0.0));
    };
    let keys = frames::frames(conv, span, 1)
        .into_iter()
        .map(|time| Keyframe {
            time,
            value: at(time.to_f64()),
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        })
        .collect();
    LumProperty {
        animation: Animation::Keyframed(keys),
        ..LumProperty::zero()
    }
}

fn scaled(conv: &mut Conv<'_>, p: LumProperty, chain: &[Xf]) -> LumProperty {
    let moves = chain
        .iter()
        .flat_map(|g| &g.scale)
        .fold(None, |span, scale| join(span, key_span(scale)));
    if moves.is_none() || matches!(p.animation, Animation::Expression(_)) {
        return affine(p, chain_scale(chain, 0.0), 0.0);
    }
    let span = join(moves, key_span(&p));
    sampled(conv, span, &|t| p.value_at(t) * chain_scale(chain, t))
}

/// The first and last key time of everything that shapes or places the path,
/// or `None` when none of it moves.
fn moving(drawn: &Drawn) -> Option<(Rational, Rational)> {
    let mut props: Vec<&LumProperty> = Vec::new();
    match &drawn.make {
        Make::Rect { size, at, round } => props.extend(size.iter().chain(at).chain([round])),
        Make::Ellipse { size, at } => props.extend(size.iter().chain(at)),
        Make::Star(star) => props.extend(star.at.iter().chain([
            &star.points,
            &star.rotation,
            &star.inner,
            &star.outer,
            &star.inner_round,
            &star.outer_round,
        ])),
        Make::Path { .. } => {}
    }
    let mut span = match &drawn.make {
        Make::Path { keys, .. } => keys.first().zip(keys.last()).map(|(a, b)| (a.time, b.time)),
        _ => None,
    };
    props.extend(drawn.bakes.iter().flat_map(|(_, bake)| bake.props()));
    for p in props {
        span = join(span, key_span(p));
    }
    widen(span, &drawn.chain)
}

fn widen(mut span: Option<(Rational, Rational)>, chain: &[Xf]) -> Option<(Rational, Rational)> {
    for x in chain {
        for p in x
            .anchor
            .iter()
            .chain(&x.position)
            .chain(&x.scale)
            .chain([&x.rotation])
        {
            span = join(span, key_span(p));
        }
    }
    span
}

fn join(
    a: Option<(Rational, Rational)>,
    b: Option<(Rational, Rational)>,
) -> Option<(Rational, Rational)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, None) => a,
        (None, b) => b,
    }
}

fn key_span(p: &LumProperty) -> Option<(Rational, Rational)> {
    match &p.animation {
        Animation::Keyframed(keys) => Some((keys.first()?.time, keys.last()?.time)),
        _ => None,
    }
}

/// The path at layer time `t`, in layer space.
fn shape_at(drawn: &Drawn, t: f64) -> BezierPath {
    let v = |p: &LumProperty| p.value_at(t);
    let local = match &drawn.make {
        Make::Rect { size, at, round } => {
            rect(v(&size[0]), v(&size[1]), v(&at[0]), v(&at[1]), v(round))
        }
        Make::Ellipse { size, at } => ellipse(v(&size[0]), v(&size[1]), v(&at[0]), v(&at[1])),
        Make::Star(s) => star(s, t),
        Make::Path { still, keys } => lumit_core::mask::path_at(keys, still, t).into_owned(),
    };
    placed(drawn, local, t)
}

fn placed(drawn: &Drawn, mut path: BezierPath, t: f64) -> BezierPath {
    // Out through each group in turn, innermost first, with the operators
    // that sit in a group worked in before its transform carries the path on.
    for depth in 0..=drawn.chain.len() {
        for (at, bake) in &drawn.bakes {
            if *at == depth {
                path = bake.apply(path, t);
            }
        }
        if let Some(group) = drawn.chain.get(depth) {
            path = carry(std::slice::from_ref(group), &path, t);
        }
    }
    if drawn.reversed {
        path.vertices.reverse();
        if path.closed && !path.vertices.is_empty() {
            path.vertices.rotate_right(1);
        }
        for v in &mut path.vertices {
            std::mem::swap(&mut v.tan_in, &mut v.tan_out);
        }
    }
    path
}

fn carry(chain: &[Xf], path: &BezierPath, t: f64) -> BezierPath {
    BezierPath {
        vertices: path
            .vertices
            .iter()
            .map(|vertex| {
                let pos = place(chain, [vertex.pos.0, vertex.pos.1], t);
                let turn = |d: (f64, f64)| {
                    let to = place(chain, [vertex.pos.0 + d.0, vertex.pos.1 + d.1], t);
                    (to.0 - pos.0, to.1 - pos.1)
                };
                Vertex {
                    pos,
                    tan_in: turn(vertex.tan_in),
                    tan_out: turn(vertex.tan_out),
                }
            })
            .collect(),
        closed: path.closed,
    }
}

fn place(chain: &[Xf], p: [f64; 2], t: f64) -> (f64, f64) {
    let (mut x, mut y) = (p[0], p[1]);
    for g in chain {
        let (ax, ay) = (g.anchor[0].value_at(t), g.anchor[1].value_at(t));
        let (sx, sy) = (
            g.scale[0].value_at(t) / 100.0,
            g.scale[1].value_at(t) / 100.0,
        );
        let (sin, cos) = g.rotation.value_at(t).to_radians().sin_cos();
        let (dx, dy) = ((x - ax) * sx, (y - ay) * sy);
        x = g.position[0].value_at(t) + dx * cos - dy * sin;
        y = g.position[1].value_at(t) + dx * sin + dy * cos;
    }
    (x, y)
}

fn chain_at(chain: &[Xf], t: f64) -> Affine {
    let o = place(chain, [0.0, 0.0], t);
    let x = place(chain, [1.0, 0.0], t);
    let y = place(chain, [0.0, 1.0], t);
    Affine([x.0 - o.0, x.1 - o.1, y.0 - o.0, y.1 - o.1, o.0, o.1])
}

/// How much the groups scale an outline, as the mean of their two axes.
fn chain_scale(chain: &[Xf], t: f64) -> f64 {
    chain
        .iter()
        .map(|g| (g.scale[0].value_at(t).abs() + g.scale[1].value_at(t).abs()) / 200.0)
        .product()
}

fn xf(conv: &mut Conv<'_>, path: &ItemPath, props: &[Property]) -> Xf {
    Xf {
        anchor: baked_pair(conv, path, props, "ADBE Vector Anchor", [0.0, 0.0]),
        position: baked_pair(conv, path, props, "ADBE Vector Position", [0.0, 0.0]),
        scale: baked_pair(conv, path, props, "ADBE Vector Scale", [100.0, 100.0]),
        rotation: baked(conv, path, props, "ADBE Vector Rotation", 0.0),
        faded: keyed(props, "ADBE Vector Group Opacity")
            || still_value(props, "ADBE Vector Group Opacity", 100.0) < 100.0,
    }
}

/// One number, at After Effects' own default where the file leaves it out.
fn one(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
    name: &str,
    default: f64,
) -> LumProperty {
    child(props, name).map_or(LumProperty::fixed(default), |node| {
        from_node(conv, path, node, 0, default)
    })
}

fn pair(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
    name: &str,
    default: [f64; 2],
) -> [LumProperty; 2] {
    [0, 1].map(|axis| {
        child(props, name).map_or(LumProperty::fixed(default[axis]), |node| {
            from_node(conv, path, node, axis, default[axis])
        })
    })
}

fn baked(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
    name: &str,
    default: f64,
) -> LumProperty {
    baked_axis(conv, path, props, name, 0, default)
}

fn baked_pair(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
    name: &str,
    default: [f64; 2],
) -> [LumProperty; 2] {
    [0, 1].map(|axis| baked_axis(conv, path, props, name, axis, default[axis]))
}

fn baked_axis(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
    name: &str,
    axis: usize,
    default: f64,
) -> LumProperty {
    let Some(node) = child(props, name) else {
        return LumProperty::fixed(default);
    };
    let own = node.separated.as_deref().and_then(|f| f.get(axis));
    let node = own.unwrap_or(node);
    if !super::props::expressed(node) {
        return from_node(conv, path, node, axis, default);
    }
    if axis == 0 || own.is_some() {
        not_carried(
            conv,
            &path.property(display_name(node, name)),
            "The expression",
        );
    }
    let still = Property {
        expression: None,
        ..node.clone()
    };
    from_node(conv, path, &still, axis, default)
}

fn still_value(props: &[Property], name: &str, default: f64) -> f64 {
    child(props, name)
        .and_then(|node| starting_value(node).0)
        .unwrap_or(default)
}

fn keyed(props: &[Property], name: &str) -> bool {
    child(props, name).is_some_and(super::props::moves)
}

fn colour_of(props: &[Property], name: &str) -> Option<[f64; 3]> {
    let value = super::props::first_value(child(props, name)?)?;
    let c: Vec<f64> = (0..3)
        .filter_map(|i| super::props::axis_of(value, i))
        .collect();
    (c.len() == 3).then(|| [c[0], c[1], c[2]])
}

fn point_of(props: &[Property], name: &str) -> Option<[f64; 2]> {
    let value = super::props::first_value(child(props, name)?)?;
    Some([
        super::props::axis_of(value, 0)?,
        super::props::axis_of(value, 1)?,
    ])
}

/// What After Effects calls an operator, whatever this one was renamed, so
/// the rows about one kind read alike.
fn kind_name(node: &Property, fallback: &str) -> String {
    match match_name_of(node) {
        "ADBE Vector Filter - Twist" => "Twist",
        "ADBE Vector Filter - Wiggler" => "Wiggle Transform",
        "ADBE Vector Filter - Roughen" => "Wiggle Paths",
        "ADBE Vector Filter - Offset" => "Offset Paths",
        _ => fallback,
    }
    .to_string()
}

fn not_carried(conv: &mut Conv<'_>, path: &ItemPath, name: &str) {
    conv.report.row(
        path.clone(),
        Outcome::Adjusted,
        Reason::ShapeOperatorNotCarried {
            name: name.to_string(),
        },
    );
}

fn chosen(conv: &mut Conv<'_>, path: &ItemPath, props: &[Property], choice: &str, name: &str) {
    if still_value(props, choice, 1.0) != 1.0 {
        not_carried(conv, path, name);
    }
}

fn kept_still(conv: &mut Conv<'_>, path: &ItemPath) {
    conv.report
        .row(path.clone(), Outcome::Adjusted, Reason::ShapePaintKeptStill);
}

/// A gradient as the reader hands it over: its colour stops and its opacity
/// stops, each at positions of their own from 0 to 1.
struct Ramp {
    colours: Track,
    alphas: Track,
}

#[derive(Default)]
struct Track {
    stops: Vec<(f64, Vec<f64>)>,
    middles: Vec<(f64, Vec<f64>)>,
}

impl Track {
    fn of(value: &serde_json::Value, stops: &str, middles: &str) -> Self {
        let list = |key: &str| -> Vec<(f64, Vec<f64>)> {
            value
                .get(key)
                .and_then(serde_json::Value::as_array)
                .map(|stops| {
                    stops
                        .iter()
                        .filter_map(|stop| {
                            let numbers: Vec<f64> = stop
                                .as_array()?
                                .iter()
                                .filter_map(serde_json::Value::as_f64)
                                .collect();
                            let (at, rest) = numbers.split_first()?;
                            Some((*at, rest.to_vec()))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut track = Track {
            stops: list(stops),
            middles: list(middles),
        };
        track.stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        track
    }

    fn middle_after(&self, at: f64) -> f64 {
        self.middles
            .iter()
            .find(|(from, _)| (from - at).abs() < 1e-6)
            .and_then(|(_, middle)| middle.first().copied())
            .unwrap_or(0.5)
    }

    fn value_at(&self, at: f64, none: &[f64]) -> Vec<f64> {
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else {
            return none.to_vec();
        };
        if at <= first.0 {
            return first.1.clone();
        }
        for pair in self.stops.windows(2) {
            let [(a, from), (b, to)] = pair else { continue };
            if at <= *b {
                let u = if b > a { (at - a) / (b - a) } else { 1.0 };
                let u = toward(u, self.middle_after(*a));
                return from.iter().zip(to).map(|(x, y)| x + (y - x) * u).collect();
            }
        }
        last.1.clone()
    }

    fn middle(&self, from: f64, to: f64) -> Option<f64> {
        let pair = self
            .stops
            .windows(2)
            .find(|pair| pair[0].0 <= from + 1e-6 && pair[1].0 >= to - 1e-6)?;
        let (a, b) = (pair[0].0, pair[1].0);
        if pair[0].1 == pair[1].1 || to <= from {
            return None;
        }
        let mid = self.middle_after(a);
        if mid == 0.5 {
            return Some(mid);
        }
        let (u, w) = ((from - a) / (b - a), (to - a) / (b - a));
        let half = f64::midpoint(toward(u, mid), toward(w, mid));
        Some(((toward(half, 1.0 - mid) - u) / (w - u)).clamp(0.0, 1.0))
    }
}

impl Ramp {
    fn of(value: &serde_json::Value) -> Option<Self> {
        let ramp = Ramp {
            colours: Track::of(value, "colours", "middles"),
            alphas: Track::of(value, "alphas", "alpha_middles"),
        };
        (!ramp.colours.stops.is_empty()).then_some(ramp)
    }

    fn white_to_black() -> Self {
        Ramp {
            colours: Track {
                stops: vec![(0.0, vec![1.0, 1.0, 1.0]), (1.0, vec![0.0, 0.0, 0.0])],
                middles: Vec::new(),
            },
            alphas: Track::default(),
        }
    }

    fn middle(&self, from: f64, to: f64) -> f64 {
        self.colours
            .middle(from, to)
            .or_else(|| self.alphas.middle(from, to))
            .unwrap_or(0.5)
    }

    fn colour_at(&self, at: f64) -> LinearColour {
        linear_colour(Some(&self.colours.value_at(at, &[1.0, 1.0, 1.0])))
    }

    fn alpha_at(&self, at: f64) -> f64 {
        self.alphas
            .value_at(at, &[1.0])
            .first()
            .copied()
            .unwrap_or(1.0)
    }

    /// Every place strictly between the two ends where either list has a
    /// stop, as many as Lumit's gradient holds.
    fn inner(&self) -> Vec<f64> {
        const MOST: usize = lumit_core::shape::MAX_GRADIENT_STOPS;
        let mut at: Vec<f64> = self
            .colours
            .stops
            .iter()
            .chain(&self.alphas.stops)
            .map(|(at, _)| *at)
            .filter(|at| *at > 0.0 && *at < 1.0)
            .collect();
        at.sort_by(f64::total_cmp);
        at.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        at.truncate(MOST);
        let edges: Vec<f64> = [0.0].into_iter().chain(at.clone()).chain([1.0]).collect();
        for span in edges.windows(2) {
            let (from, to) = (span[0], span[1]);
            let apart = self
                .colours
                .middle(from, to)
                .zip(self.alphas.middle(from, to))
                .is_some_and(|(a, b)| (a - b).abs() > 1e-3);
            if apart && at.len() + 3 <= MOST {
                at.extend([0.25, 0.5, 0.75].map(|u| from + (to - from) * u));
            }
        }
        at.sort_by(f64::total_cmp);
        at
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{toward, Ramp};

    #[test]
    fn colours_and_opacities_each_keep_their_midpoints() {
        for (middles, alpha_middles) in [(0.25, 0.5), (0.5, 0.8), (0.3, 0.7)] {
            let ramp = Ramp::of(&serde_json::json!({
                "colours": [[0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0]],
                "middles": [[0.0, middles]],
                "alphas": [[0.0, 1.0], [0.4, 1.0], [0.6, 0.0], [1.0, 1.0]],
                "alpha_middles": [[0.6, alpha_middles]],
            }))
            .unwrap();
            let places: Vec<f64> = [0.0].into_iter().chain(ramp.inner()).chain([1.0]).collect();
            for k in 0..=50 {
                let at = f64::from(k) / 50.0;
                let i = places
                    .partition_point(|p| *p <= at)
                    .clamp(1, places.len() - 1);
                let (from, to) = (places[i - 1], places[i]);
                let u = toward((at - from) / (to - from), ramp.middle(from, to));
                let mix = |a: f64, b: f64| a + (b - a) * u;
                let colour = |at| ramp.colours.value_at(at, &[])[0];
                assert!((mix(colour(from), colour(to)) - colour(at)).abs() < 1e-9);
                let faded = mix(ramp.alpha_at(from), ramp.alpha_at(to));
                assert!((faded - ramp.alpha_at(at)).abs() < 0.1, "{at} {faded}");
            }
        }
    }
}
