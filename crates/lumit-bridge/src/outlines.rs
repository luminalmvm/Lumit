use lumit_core::group::order::GroupOrder;
use lumit_core::model::{Layer, LayerKind, TextDocument};
use lumit_core::shape::modifier::ShapeEntry;

use crate::api::assets::shift_property;
use crate::api::layer::LayerReference;
use crate::api::BridgeError;

/// Add `contents` as a shape layer directly above `source`, or one for each
/// part when `apart`, and switch `source` off, as After Effects does. One
/// `Batch`, so one undo step. Hands back the topmost new layer.
///
/// The art is in `source`'s own layer pixels, whose corner is `origin` at the
/// head of the layer.
pub(crate) fn add_above(
    source: &LayerReference,
    contents: Vec<ShapeEntry>,
    origin: (f64, f64),
    apart: bool,
) -> Result<LayerReference, BridgeError> {
    let comp = source.composition()?;
    let mut layer = source.item()?;
    let parts = if apart {
        let mut at = contents.as_slice();
        while let [ShapeEntry::Group(group)] = at {
            if group.hidden || !matches!(layer.kind, LayerKind::Shape { .. }) {
                break;
            }
            at = &group.entries;
        }
        parts(at)
    } else {
        vec![contents]
    };
    if let LayerKind::Shape { contents } = &mut layer.kind {
        contents.clear();
    }

    let mut made = Vec::new();
    for (n, part) in parts.into_iter().enumerate() {
        let mut copy = lumit_core::edits::layer_copy(&layer).ok_or(BridgeError::InvalidLayer)?;
        copy.name = match (apart, part.first()) {
            (false, _) => format!("{} outlines", layer.name),
            (true, Some(ShapeEntry::Group(group))) => group.name.clone(),
            (true, Some(ShapeEntry::Item(item))) if !item.name.trim().is_empty() => {
                item.name.clone()
            }
            (true, _) => format!("{} {}", layer.name, n + 1),
        };
        // Masks and paint are drawn from the layer's box corner, and a shape
        // layer's corner is its art's box, so they would land somewhere else.
        copy.masks.clear();
        copy.paint.clear();
        // The anchor moves by that corner too, so the art sits where it was.
        if let Some((x0, y0, _, _)) = lumit_core::shape::contents_bounds(&part, 0.0) {
            shift_property(&mut copy.transform.anchor_x, origin.0 - x0);
            shift_property(&mut copy.transform.anchor_y, origin.1 - y0);
        }
        copy.kind = LayerKind::Shape { contents: part };
        crate::edits::solo_on_arrival(&mut copy, comp.layers.iter());
        made.push(copy);
    }
    // Each part lands above the one before, so later art stays in front as it
    // was drawn.
    made.reverse();
    let Some(top) = made.first().map(|layer| layer.id) else {
        return Err(BridgeError::NothingToConvert);
    };
    let ops = vec![
        GroupOrder::add_beside(&comp, source.layer_id, made, 0).map_err(BridgeError::OpError)?,
        lumit_core::ops::Op::SetLayerVisible {
            comp: source.comp_id,
            layer: source.layer_id,
            visible: false,
        },
    ];
    source.commit(lumit_core::ops::Op::Batch { ops })?;
    Ok(LayerReference::new(source.project_id, source.comp_id, top))
}

/// `contents` cut into one list for each piece of art at the top, an item
/// with the items combined into it, each with the modifiers after it that act
/// on it.
fn parts(contents: &[ShapeEntry]) -> Vec<Vec<ShapeEntry>> {
    let mut runs: Vec<(Vec<ShapeEntry>, usize)> = Vec::new();
    for (i, entry) in contents.iter().enumerate() {
        let joins = matches!(entry, ShapeEntry::Item(item) if item.combine != 0)
            && i > 0
            && matches!(contents[i - 1], ShapeEntry::Item(_));
        match (entry, runs.last_mut()) {
            (ShapeEntry::Modifier(_), _) => {}
            (_, Some((run, last))) if joins => {
                run.push(entry.clone());
                *last = i;
            }
            _ => runs.push((vec![entry.clone()], i)),
        }
    }
    runs.into_iter()
        .map(|(mut run, last)| {
            run.extend(
                lumit_core::shape::modifier::acting_after(&contents[last + 1..])
                    .into_iter()
                    .map(|m| ShapeEntry::Modifier(m.clone())),
            );
            run
        })
        .collect()
}

pub(crate) fn text_art(
    source: &LayerReference,
    layer: &Layer,
    document: &TextDocument,
    comp_time: f64,
    t: f64,
) -> Result<(Vec<ShapeEntry>, (f64, f64)), BridgeError> {
    // The words at this moment, through the one resolver the rasteriser and
    // the frame key read, so a converted caption says what it was saying.
    let doc = {
        let project = source.project()?;
        let project = project.read().map_err(|_| BridgeError::ReadFailed)?;
        project.store.snapshot()
    };
    let context = lumit_core::expression::ExpressionContext {
        document: doc,
        comp: Some(source.comp_id),
        layer: Some(source.layer_id),
        comp_time,
        current_depth: 0,
        inputs: None,
    };
    let (words, _, [dx, dy]) =
        lumit_core::captions::show::spoken(document, std::sync::Arc::new(context));
    // A line on a path converts curved, placed by the rasteriser's own walk.
    let spine = document
        .path
        .map(|id| lumit_core::mask::mask_path_at(&layer.masks, Some(id), false, t))
        .filter(|p| !p.is_empty());
    let block = lumit_text::TextBlock::of(document, &words);
    let mut items = lumit_text::shape_items(
        &block,
        spine.as_ref(),
        document.path_offset.value_at(t) as f32,
    );
    let mut room = [0.0; 2];
    if spine.is_none() {
        items.splice(0..0, lumit_text::plates::group(&block));
        if !document.animators.is_empty() {
            room = lumit_text::spacing::room(&block);
        }
    }
    // Words an expression gives sit where the typed words' side was, so the art's
    // corner is that far from the layer's own.
    Ok((items, (-dx - room[0], -dy - room[1])))
}

#[cfg(feature = "media")]
pub(crate) fn vector_source(
    source: &LayerReference,
    layer: &Layer,
) -> Option<(
    std::path::PathBuf,
    u32,
    Option<u32>,
    Option<lumit_core::file_layer::AiPart>,
)> {
    let LayerKind::Footage { item } = layer.kind else {
        return None;
    };
    let project = source.project().ok()?;
    let state = project.read().ok()?;
    let doc = state.store.snapshot();
    let lumit_core::model::ProjectItem::Footage(footage) = doc.item(item)? else {
        return None;
    };
    let path = crate::api::footage::FootageReference::resolve_path(&state, footage)?;
    let layer = footage.source_layer;
    let artboard = layer.map_or(0, |l| l.artboard);
    let (index, run) = (layer.map(|l| l.place), layer.and_then(|l| l.ai));
    lumit_media::ai::is_ai(&path).then_some((path, artboard, index, run))
}

#[cfg(feature = "media")]
fn nonzero(
    contours: Vec<lumit_media::ai::paths::AiContour>,
) -> Vec<(lumit_media::ai::paths::AiContour, bool)> {
    let flat: Vec<Vec<[f64; 2]>> = contours.iter().map(flatten).collect();
    let mut tried: Vec<(usize, bool, usize)> = flat
        .iter()
        .enumerate()
        .map(|(i, own)| {
            let at = just_inside(own);
            let paints = flat.iter().map(|p| winding(p, at)).sum::<i32>() != 0;
            let depth = (0..flat.len())
                .filter(|&j| j != i && winding(&flat[j], at) != 0)
                .count();
            (depth, paints, i)
        })
        .collect();
    tried.sort_by_key(|&(depth, paints, i)| (depth, !paints, i));
    let first = tried.iter().position(|t| t.1).unwrap_or(tried.len());
    let mut contours: Vec<_> = contours.into_iter().map(Some).collect();
    tried
        .into_iter()
        .skip(first)
        .filter_map(|(_, paints, i)| Some((contours[i].take()?, paints)))
        .collect()
}

#[cfg(feature = "media")]
fn flatten(c: &lumit_media::ai::paths::AiContour) -> Vec<[f64; 2]> {
    let p = &c.points;
    let mut out = Vec::with_capacity(p.len() * 8);
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        let (p0, p1) = ([a[0], a[1]], [a[0] + a[4], a[1] + a[5]]);
        let (p2, p3) = ([b[0] + b[2], b[1] + b[3]], [b[0], b[1]]);
        for k in 0..8u8 {
            let t = f64::from(k) / 8.0;
            let u = 1.0 - t;
            let at = |j: usize| {
                u * u * u * p0[j]
                    + 3.0 * u * u * t * p1[j]
                    + 3.0 * u * t * t * p2[j]
                    + t * t * t * p3[j]
            };
            out.push([at(0), at(1)]);
        }
    }
    out
}

#[cfg(feature = "media")]
fn just_inside(poly: &[[f64; 2]]) -> [f64; 2] {
    let side = |i: usize| (poly[i], poly[(i + 1) % poly.len()]);
    let length = |(a, b): ([f64; 2], [f64; 2])| (b[0] - a[0]).hypot(b[1] - a[1]);
    let Some(longest) =
        (0..poly.len()).max_by(|&i, &j| length(side(i)).total_cmp(&length(side(j))))
    else {
        return [0.0; 2];
    };
    let (a, b) = side(longest);
    let l = length((a, b)).max(1e-9);
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let normal = [-(b[1] - a[1]) / l * 0.01, (b[0] - a[0]) / l * 0.01];
    let left = [middle[0] + normal[0], middle[1] + normal[1]];
    if winding(poly, left) != 0 {
        left
    } else {
        [middle[0] - normal[0], middle[1] - normal[1]]
    }
}

#[cfg(feature = "media")]
fn winding(poly: &[[f64; 2]], q: [f64; 2]) -> i32 {
    let mut w = 0;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let side = (b[0] - a[0]) * (q[1] - a[1]) - (q[0] - a[0]) * (b[1] - a[1]);
        if a[1] <= q[1] && b[1] > q[1] && side > 0.0 {
            w += 1;
        } else if a[1] > q[1] && b[1] <= q[1] && side < 0.0 {
            w -= 1;
        }
    }
    w
}

/// An Illustrator layer's paths as shape art, a group for each path, in
/// the artboard's pixels.
#[cfg(feature = "media")]
pub(crate) fn vector_art(paths: Vec<lumit_media::ai::paths::AiPath>) -> Vec<ShapeEntry> {
    use lumit_core::anim::Property;
    use lumit_core::mask::{BezierPath, Vertex};
    use lumit_core::pixels::srgb_decode;
    use lumit_core::shape::{colour, ends, gradient, GradientStop, ShapeItem};
    use lumit_media::ai::paths::{AiCap, AiJoin};
    let linear = |c: [u8; 4]| {
        lumit_core::model::LinearColour([
            srgb_decode(c[0]),
            srgb_decode(c[1]),
            srgb_decode(c[2]),
            f32::from(c[3]) / 255.0,
        ])
    };
    let mut groups = Vec::new();
    for path in paths {
        let mut items = Vec::new();
        let contours = if path.fill.is_some() && !path.even_odd {
            nonzero(path.contours)
        } else {
            path.contours.into_iter().map(|c| (c, true)).collect()
        };
        for (i, (contour, paints)) in contours.into_iter().enumerate() {
            let combine = match (path.fill, i, path.even_odd, paints) {
                (None, ..) | (_, 0, ..) => 0,
                (_, _, true, _) => 4,
                (.., true) => 1,
                _ => 2,
            };
            let vertices = contour.points.iter().map(|p| Vertex {
                pos: (p[0], p[1]),
                tan_in: (p[2], p[3]),
                tan_out: (p[4], p[5]),
            });
            let shape = BezierPath {
                vertices: vertices.collect(),
                closed: contour.closed,
            };
            let mut item = ShapeItem::filled(format!("Path {}", i + 1), shape, linear([0; 4]));
            item.fill = path.fill.map(|c| colour::still(linear(c)));
            if let (Some(_), Some(ramp)) = (path.fill, &path.gradient) {
                let ends = (ramp.stops.first(), ramp.stops.last());
                if let (Some(first), Some(last)) = ends {
                    item.gradient = if ramp.radial {
                        gradient::RADIAL
                    } else {
                        gradient::LINEAR
                    };
                    item.fill = Some(colour::still(linear(first.1)));
                    item.gradient_colour = Some(colour::still(linear(last.1)));
                    item.gradient_start_x = Property::fixed(ramp.start[0]);
                    item.gradient_start_y = Property::fixed(ramp.start[1]);
                    item.gradient_end_x = Property::fixed(ramp.end[0]);
                    item.gradient_end_y = Property::fixed(ramp.end[1]);
                    item.gradient_highlight = Property::fixed(ramp.highlight * 100.0);
                    let between = &ramp.stops[1..ramp.stops.len().saturating_sub(1).max(1)];
                    item.gradient_stops = between
                        .iter()
                        .map(|&(at, c)| GradientStop {
                            position: Property::fixed(at * 100.0),
                            colour: colour::still(linear(c)),
                            opacity: Property::fixed(100.0),
                            midpoint: gradient::middle(),
                        })
                        .collect();
                }
            }
            if let Some(c) = path.stroke {
                item.stroke = Some(colour::still(linear(c)));
                item.stroke_width = Property::fixed(path.line.width);
                item.dashes = path
                    .line
                    .dashes
                    .iter()
                    .map(|d| Property::fixed(*d))
                    .collect();
                item.dash_offset = Property::fixed(path.line.dash_offset);
                let cap = match path.line.cap {
                    AiCap::Butt => ends::BUTT,
                    AiCap::Round => ends::ROUND,
                    AiCap::Square => ends::SQUARE,
                };
                let join = match path.line.join {
                    AiJoin::Mitre => ends::MITRE,
                    AiJoin::Round => ends::ROUND,
                    AiJoin::Bevel => ends::BEVEL,
                };
                let mut chosen = ends::StrokeEnds::new(cap, join);
                if join == ends::MITRE {
                    chosen.mitre_limit = Property::fixed(path.line.mitre_limit);
                }
                item.stroke_ends = (!chosen.is_round()).then(|| Box::new(chosen));
            }
            item.combine = combine;
            items.push(ShapeEntry::Item(item));
        }
        if !items.is_empty() {
            let name = format!("Group {}", groups.len() + 1);
            groups.push(ShapeEntry::Group(
                lumit_core::shape::modifier::ShapeGroup::new(name, items),
            ));
        }
    }
    groups
}

impl LayerReference {
    pub(crate) fn at_head(
        &self,
        layer: &lumit_core::model::Layer,
    ) -> Option<lumit_core::expression::OnLayer> {
        let doc = self.document().ok()?;
        Some(lumit_core::expression::OnLayer::head(
            doc,
            self.comp_id,
            layer,
        ))
    }
}

#[cfg(all(test, feature = "media"))]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_media::ai::paths::{AiContour, AiPath};

    fn square(x: f64, y: f64, size: f64, clockwise: bool) -> AiContour {
        let mut corners = [[x, y], [x + size, y], [x + size, y + size], [x, y + size]];
        if !clockwise {
            corners.reverse();
        }
        AiContour {
            closed: true,
            points: corners
                .iter()
                .map(|c| [c[0], c[1], 0.0, 0.0, 0.0, 0.0])
                .collect(),
        }
    }

    fn combines(contours: Vec<AiContour>) -> Vec<(f64, u32)> {
        let path = AiPath {
            contours,
            fill: Some([255; 4]),
            stroke: None,
            line: Default::default(),
            even_odd: false,
            gradient: None,
            owner: None,
            blend: String::new(),
        };
        let [ShapeEntry::Group(group)] = &vector_art(vec![path])[..] else {
            panic!("one group");
        };
        group
            .entries
            .iter()
            .map(|e| match e {
                ShapeEntry::Item(item) => (item.path.vertices[0].pos.0, item.combine),
                _ => panic!("an item"),
            })
            .collect()
    }

    #[test]
    fn an_outline_listed_after_its_hole_still_fills() {
        let runs = vec![
            square(40.0, 40.0, 20.0, false),
            square(0.0, 0.0, 100.0, true),
        ];
        assert_eq!(combines(runs), vec![(0.0, 0), (40.0, 2)]);
    }

    #[test]
    fn runs_wound_the_same_way_add_up() {
        let runs = vec![
            square(40.0, 40.0, 20.0, true),
            square(0.0, 0.0, 100.0, true),
        ];
        assert_eq!(combines(runs), vec![(0.0, 0), (40.0, 1)]);
    }

    #[test]
    fn an_island_in_a_hole_comes_after_the_hole() {
        let runs = vec![
            square(45.0, 45.0, 10.0, true),
            square(0.0, 0.0, 100.0, true),
            square(30.0, 30.0, 40.0, false),
        ];
        assert_eq!(combines(runs), vec![(0.0, 0), (30.0, 2), (45.0, 1)]);
    }
}
