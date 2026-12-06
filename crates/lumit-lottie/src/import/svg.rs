//! SVG import: an `.svg` as a comp of Shape layers, with a report of what
//! didn't come across as it was.
//!
//! # In plain terms
//!
//! The file is read by `usvg`, which turns everything an SVG can say into
//! three things: groups, paths and pictures. Rectangles, circles, arcs, `use`,
//! CSS and units are all paths and numbers by then, in the file's own pixels.
//!
//! - **Each top-level part is a layer.** What sits directly in the drawing
//!   (an Illustrator or Inkscape layer, a Figma frame's children, a lone path)
//!   becomes a Shape layer named after its label or id, the first part at the
//!   bottom. One group wrapped round everything is looked through, so a file
//!   saved with a single outer group still comes in as its parts.
//! - **Inside a layer, groups stay groups.** A path is a Shape item with its
//!   fill and outline; a path of several pieces (a letter with a hole) is a
//!   combine run, as a Lottie's is ([`super::paints`]). Transforms are worked
//!   into the points, so nothing moves and nothing is lost to a scale.
//! - **Gradients** are Lumit's own: linear and radial ramps with their stops,
//!   a radial ramp's off-centre focus as its highlight, an outline's ramp as a
//!   gradient outline.
//! - **A top-level part's opacity, blend mode and clip path** are its layer's
//!   opacity, blend mode and masks. A clip deeper in is an intersect combine
//!   on the fills under it, and a group's opacity deeper in is multiplied into
//!   its items.
//! - **Pictures** are written beside the file, in `<name> images`, and placed
//!   as Footage layers above the part they sat in.
//! - Text, filters, SVG masks and patterns are left out and named in the
//!   report; outline the text before saving to keep it.
//!
//! The file is a stranger's: its size and the number of things in it are held
//! to [`super::LIMITS`], and a picture it links to is read only from the
//! file's own folder.
//!
//! Runs on the caller's thread, a bridge worker or the command line's.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use lumit_core::anim::Property;
use lumit_core::edits::base_layer;
use lumit_core::mask::{BezierPath, Mask, MaskMode, Vertex};
use lumit_core::model::{
    BlendMode, Composition, Folder, FootageItem, Layer, LayerKind, LinearColour, MediaRef,
    MotionBlur, ProjectItem, TransformGroup,
};
use lumit_core::shape::geometry::{flatten_path, Affine};
use lumit_core::shape::gradient::StrokeGradient;
use lumit_core::shape::modifier::{ShapeEntry, ShapeGroup};
use lumit_core::shape::{colour, GradientStop, ShapeItem, MAX_GRADIENT_STOPS};
use lumit_core::time::{Duration, Rational};
use lumit_import::report::{ItemPath, Outcome, Reason, ReportRow};
use lumit_ingress::{Budget, IngressError};
use usvg::tiny_skia_path::PathSegment;
use uuid::Uuid;

use super::layers::{linear, shift};
use super::paints::winding;
use super::read::Clock;
use super::{Imported, LIMITS};
use crate::LottieError;

/// How long the comp is: a still has no length of its own, so the length a
/// new comp has.
const SECONDS: i64 = 10;
const FPS: f64 = 30.0;

/// What becomes a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SvgLayers {
    /// Each top-level part of the drawing, its groups kept inside.
    #[default]
    Parts,
    /// Each path, wherever it sits, named after it.
    Paths,
}

/// The SVG in `bytes` as items to add, the comp first, a layer for each
/// top-level part. `source` is the file it was read from: it names the comp
/// and the folder, linked pictures are read beside it, and the pictures are
/// written beside it, in `<stem> images`.
pub fn import(bytes: &[u8], source: &Path) -> Result<Imported, LottieError> {
    import_as(bytes, source, SvgLayers::Parts)
}

/// [`import`], with `layers` saying what becomes a layer.
pub fn import_as(bytes: &[u8], source: &Path, layers: SvgLayers) -> Result<Imported, LottieError> {
    let mut budget = Budget::new(LIMITS);
    budget.take_bytes(u64::try_from(bytes.len()).map_err(|_| IngressError::Overflow)?)?;

    let beside = source.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut options = usvg::Options {
        resources_dir: Some(beside.clone()),
        ..usvg::Options::default()
    };
    options.image_href_resolver.resolve_string = linked_pictures(beside.clone());
    let tree = usvg::Tree::from_data(bytes, &options).map_err(|_| LottieError::NotSvg)?;
    let source_text = String::from_utf8_lossy(bytes);
    let labels = Labels::of(&source_text);

    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| String::from("SVG"));
    let clock = Clock::of(FPS).ok_or(LottieError::NotSvg)?;
    let length = Rational::new(SECONDS, 1).map_err(|_| LottieError::NotSvg)?;
    let size = tree.size();
    let width = dimension(size.width());
    let height = dimension(size.height());

    let mut cx = Sx {
        budget,
        report: Vec::new(),
        once: BTreeSet::new(),
        made: Vec::new(),
        files: Vec::new(),
        folder: beside.join(format!("{stem} images")),
        labels,
        comp: ItemPath::item(&stem),
        length,
        layers: 0,
        pictures: 0,
        layers_per: layers,
        apart: None,
        part: String::new(),
    };

    for text in &cx.labels.texts.clone() {
        let place = cx.comp.layer(text);
        cx.row(
            place,
            Outcome::Skipped,
            Reason::ShapeOperatorNotCarried {
                name: String::from("Text"),
            },
        );
    }

    // The parts: one group round everything is looked through.
    let mut parts: &[usvg::Node] = tree.root().children();
    while let [usvg::Node::Group(only)] = parts {
        if !plain(only) {
            break;
        }
        parts = only.children();
    }

    // Built bottom first, as the file draws; the comp lists its top first.
    let mut built = Vec::new();
    for (n, node) in parts.iter().enumerate() {
        part(&mut cx, node, n, &mut built)?;
    }
    built.reverse();
    cx.layers = u32::try_from(built.len()).unwrap_or(u32::MAX);

    let comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: stem.clone(),
        width,
        height,
        frame_rate: clock.rate,
        duration: Duration(length),
        background: LinearColour::BLACK,
        work_area: None,
        layers: built,
        markers: Vec::new(),
        motion_blur: MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    let main = comp.id;
    let mut items = vec![ProjectItem::Composition(comp.into())];
    let children: Vec<Uuid> = cx.made.iter().map(ProjectItem::id).collect();
    items.append(&mut cx.made);
    if !children.is_empty() {
        items.push(ProjectItem::Folder(Folder {
            id: Uuid::now_v7(),
            name: stem,
            children,
            extra: serde_json::Map::new(),
        }));
    }
    Ok(Imported {
        items,
        main,
        files: cx.files,
        report: cx.report,
        layers: cx.layers,
    })
}

fn dimension(v: f32) -> u32 {
    f64::from(v).round().clamp(1.0, 16384.0) as u32
}

/// A group that only gathers: nothing it does would be lost by looking
/// through it.
fn plain(g: &usvg::Group) -> bool {
    g.opacity().get() >= 1.0
        && g.clip_path().is_none()
        && g.mask().is_none()
        && g.filters().is_empty()
        && g.blend_mode() == usvg::BlendMode::Normal
}

/// A linked picture, read only from the file's own folder or one inside it:
/// no root, no drive or share, no `..`.
fn linked_pictures(beside: PathBuf) -> usvg::ImageHrefStringResolverFn<'static> {
    Box::new(move |href: &str, _options: &usvg::Options| {
        let linked = Path::new(href);
        let inside = linked
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !inside {
            return None;
        }
        let data = lumit_ingress::read_capped(&beside.join(linked), LIMITS.bytes).ok()?;
        let data = Arc::new(data);
        match imagesize::image_type(&data).ok()? {
            imagesize::ImageType::Jpeg => Some(usvg::ImageKind::JPEG(data)),
            imagesize::ImageType::Png => Some(usvg::ImageKind::PNG(data)),
            imagesize::ImageType::Gif => Some(usvg::ImageKind::GIF(data)),
            imagesize::ImageType::Webp => Some(usvg::ImageKind::WEBP(data)),
            _ => None,
        }
    })
}

/// What the names in the file are, read beside `usvg`, which keeps ids but
/// not the labels drawing programs write.
#[derive(Default, Clone)]
struct Labels {
    /// An element's id, and the name a person gave it: Inkscape's label,
    /// Illustrator's `data-name`, Affinity's `serif:id`.
    by_id: std::collections::BTreeMap<String, String>,
    /// The text elements, by label or id, which `usvg` drops.
    texts: Vec<String>,
}

impl Labels {
    fn of(text: &str) -> Labels {
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit: u32::try_from(LIMITS.items).unwrap_or(u32::MAX),
            ..roxmltree::ParsingOptions::default()
        };
        let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else {
            return Labels::default();
        };
        let mut out = Labels::default();
        for node in doc.descendants().filter(roxmltree::Node::is_element) {
            let id = node.attribute("id").unwrap_or_default();
            let label = node
                .attributes()
                .find(|a| {
                    matches!(
                        (a.namespace(), a.name()),
                        (Some(INKSCAPE), "label") | (Some(SERIF), "id") | (None, "data-name")
                    )
                })
                .map(|a| a.value().to_owned());
            if !id.is_empty() {
                if let Some(label) = label.clone().filter(|l| !l.trim().is_empty()) {
                    out.by_id.insert(id.to_owned(), label);
                }
            }
            if node.tag_name().name() == "text" && !in_defs(node) {
                let name = label
                    .filter(|l| !l.trim().is_empty())
                    .or_else(|| (!id.is_empty()).then(|| id.to_owned()))
                    .unwrap_or_else(|| String::from("Text"));
                out.texts.push(name);
            }
        }
        out
    }
}

const INKSCAPE: &str = "http://www.inkscape.org/namespaces/inkscape";
const SERIF: &str = "http://www.serif.com/";

fn in_defs(node: roxmltree::Node<'_, '_>) -> bool {
    node.ancestors().any(|a| {
        matches!(
            a.tag_name().name(),
            "defs" | "clipPath" | "mask" | "pattern"
        )
    })
}

struct Sx {
    budget: Budget,
    report: Vec<ReportRow>,
    /// What has been said already, so a hundred paths with a square cap say
    /// it once.
    once: BTreeSet<(String, String)>,
    made: Vec<ProjectItem>,
    files: Vec<(PathBuf, Vec<u8>)>,
    folder: PathBuf,
    labels: Labels,
    comp: ItemPath,
    length: Rational,
    layers: u32,
    pictures: u32,
    layers_per: SvgLayers,
    /// While a part is read a path to a layer: each path's items and name.
    apart: Option<Vec<(String, Vec<ShapeEntry>)>>,
    /// The name of the part whose paths are being taken apart, for the paths
    /// that have none of their own.
    part: String,
}

impl Sx {
    fn row(&mut self, path: ItemPath, outcome: Outcome, reason: Reason) {
        self.report.push(ReportRow {
            path,
            outcome,
            reason,
        });
    }

    /// Something left out, said once for each place.
    fn left_out(&mut self, path: &ItemPath, name: &str) {
        if self.once.insert((path.to_string(), format!("-{name}"))) {
            self.row(
                path.clone(),
                Outcome::Skipped,
                Reason::ShapeOperatorNotCarried {
                    name: name.to_owned(),
                },
            );
        }
    }

    /// Something drawn as the nearest Lumit has, said once for each place.
    fn approximated(&mut self, path: &ItemPath, name: &str) {
        if self.once.insert((path.to_string(), format!("~{name}"))) {
            self.row(
                path.clone(),
                Outcome::Adjusted,
                Reason::ShapeOperatorApproximated {
                    name: name.to_owned(),
                },
            );
        }
    }

    /// The name a person gave `id`, or `id`, or `fallback`.
    fn name(&self, id: &str, fallback: String) -> String {
        if let Some(label) = self.labels.by_id.get(id) {
            return label.clone();
        }
        if id.is_empty() {
            fallback
        } else {
            id.to_owned()
        }
    }
}

/// One top-level part as its layers, bottom first, onto `out`.
fn part(cx: &mut Sx, node: &usvg::Node, n: usize, out: &mut Vec<Layer>) -> Result<(), LottieError> {
    cx.budget.take_items(1)?;
    match node {
        usvg::Node::Group(g) => {
            let name = cx.name(g.id(), format!("Group {}", n + 1));
            let place = cx.comp.layer(&name);
            if !g.filters().is_empty() {
                cx.left_out(&place, "Filter");
            }
            if g.mask().is_some() {
                cx.left_out(&place, "Mask");
            }
            let mut pictures = Vec::new();
            let mut contents = Vec::new();
            if cx.layers_per == SvgLayers::Paths {
                cx.apart = Some(Vec::new());
                cx.part.clone_from(&name);
            }
            walk(cx, &place, g, 1.0, None, &mut contents, &mut pictures)?;
            let apart = cx.apart.take();
            let masks = clip_masks(cx, &place, g)?;
            // A layer for the part, or one for each of its paths, each with
            // the part's opacity, blend mode and clip.
            let mut pieces = match apart {
                Some(paths) => paths,
                None => vec![(name, contents)],
            };
            pieces.retain(|(_, c)| !c.is_empty());
            if pieces.is_empty() && !masks.is_empty() && pictures.is_empty() {
                cx.left_out(&place, "Clip path");
            }
            for (name, contents) in pieces {
                let mut layer = shape_layer(cx, name, contents, masks.clone());
                layer.transform.opacity = Property::fixed(f64::from(g.opacity().get()) * 100.0);
                layer.blend = blend(g.blend_mode());
                out.push(layer);
            }
            for (picture, fade) in pictures {
                if let Some(layer) =
                    picture_layer(cx, &picture, fade * f64::from(g.opacity().get()))?
                {
                    out.push(layer);
                }
            }
        }
        usvg::Node::Path(p) => {
            let name = cx.name(p.id(), format!("Path {}", n + 1));
            let place = cx.comp.layer(&name);
            if cx.layers_per == SvgLayers::Paths {
                let shapes = path_shapes(cx, &place, p, 1.0, None)?;
                let count = shapes.len();
                for (k, shape) in shapes.into_iter().enumerate() {
                    let label = shape_label(&name, k, count);
                    out.push(shape_layer(cx, label, shape, Vec::new()));
                }
                return Ok(());
            }
            let mut contents = Vec::new();
            path_entries(cx, &place, p, 1.0, None, &mut contents)?;
            if !contents.is_empty() {
                out.push(shape_layer(cx, name, contents, Vec::new()));
            }
        }
        usvg::Node::Image(image) => {
            if let Some(layer) = picture_layer(cx, image, 1.0)? {
                out.push(layer);
            }
        }
        usvg::Node::Text(_) => {}
    }
    Ok(())
}

/// A Shape layer of `contents`, which are in the comp's pixels: its anchor
/// moves to where the comp's zero sits in its own space, so nothing moves.
fn shape_layer(cx: &Sx, name: String, contents: Vec<ShapeEntry>, mut masks: Vec<Mask>) -> Layer {
    let origin = lumit_core::shape::contents_bounds(&contents, 0.0).map(|(x, y, ..)| (-x, -y));
    let mut transform = TransformGroup::default();
    if let Some((x, y)) = origin {
        shift(&mut transform.anchor_x, x);
        shift(&mut transform.anchor_y, y);
        for vertex in masks.iter_mut().flat_map(|m| &mut m.path.vertices) {
            vertex.pos.0 += x;
            vertex.pos.1 += y;
        }
    }
    let mut layer = base_layer(name, LayerKind::Shape { contents }, cx.length, transform);
    layer.masks = masks;
    layer
}

/// The art under `g`, its own groups kept, onto `out`. `fade` is what the
/// groups between the layer and here multiply opacity by, and `clip` the
/// outline a clip path deeper in than the layer cuts the fills to.
fn walk(
    cx: &mut Sx,
    place: &ItemPath,
    g: &usvg::Group,
    fade: f64,
    clip: Option<&BezierPath>,
    out: &mut Vec<ShapeEntry>,
    pictures: &mut Vec<(usvg::Image, f64)>,
) -> Result<(), LottieError> {
    for (n, node) in g.children().iter().enumerate() {
        cx.budget.take_items(1)?;
        match node {
            usvg::Node::Group(sub) => {
                if !sub.filters().is_empty() {
                    cx.left_out(place, "Filter");
                }
                if sub.mask().is_some() {
                    cx.left_out(place, "Mask");
                }
                if sub.blend_mode() != usvg::BlendMode::Normal {
                    cx.approximated(place, "Blend mode");
                }
                let opacity = f64::from(sub.opacity().get());
                let own_clip = match sub.clip_path() {
                    None => None,
                    Some(_) => match inner_clip(cx, place, sub)? {
                        Some(path) => Some(path),
                        None => {
                            cx.approximated(place, "Clip path");
                            None
                        }
                    },
                };
                // Two clips, one inside the other: the inner one is kept.
                let clip = own_clip.as_ref().or(clip);
                let mut inner = Vec::new();
                walk(cx, place, sub, fade * opacity, clip, &mut inner, pictures)?;
                if inner.is_empty() {
                    continue;
                }
                if opacity < 1.0 && inner.len() > 1 {
                    cx.approximated(place, "Group opacity");
                }
                let name = cx.name(sub.id(), format!("Group {}", n + 1));
                out.push(ShapeEntry::Group(ShapeGroup::new(name, inner)));
            }
            usvg::Node::Path(p) if cx.apart.is_some() => {
                // A layer of its own for each shape it makes, under its name.
                let shapes = path_shapes(cx, place, p, fade, clip)?;
                let made = cx.apart.as_ref().map_or(0, Vec::len);
                let name = cx.name(p.id(), format!("{} {}", cx.part, made + 1));
                let count = shapes.len();
                for (k, shape) in shapes.into_iter().enumerate() {
                    let label = shape_label(&name, k, count);
                    if let Some(apart) = cx.apart.as_mut() {
                        apart.push((label, shape));
                    }
                }
            }
            usvg::Node::Path(p) => path_entries(cx, place, p, fade, clip, out)?,
            usvg::Node::Image(image) => {
                pictures.push(((**image).clone(), fade));
                if n + 1 < g.children().len() {
                    cx.approximated(place, "Picture order");
                }
            }
            usvg::Node::Text(_) => {}
        }
    }
    Ok(())
}

/// `usvg`'s transform as Lumit's.
fn affine(t: usvg::Transform) -> Affine {
    Affine([
        f64::from(t.sx),
        f64::from(t.ky),
        f64::from(t.kx),
        f64::from(t.sy),
        f64::from(t.tx),
        f64::from(t.ty),
    ])
}

/// A path's pieces, one Bezier path each, moved by `m`.
fn contours(data: &usvg::tiny_skia_path::Path, m: &Affine) -> Vec<BezierPath> {
    let at = |p: usvg::tiny_skia_path::Point| m.apply((f64::from(p.x), f64::from(p.y)));
    let mut out = Vec::new();
    let mut current: Vec<Vertex> = Vec::new();
    let finish = |current: &mut Vec<Vertex>, closed: bool, out: &mut Vec<BezierPath>| {
        let mut vertices = std::mem::take(current);
        if closed && vertices.len() > 1 {
            // The closing point is the first one again: its handle in is
            // the first point's.
            if let (Some(first), Some(last)) = (vertices.first(), vertices.last()) {
                if (first.pos.0 - last.pos.0).abs() < 1e-6
                    && (first.pos.1 - last.pos.1).abs() < 1e-6
                {
                    let tan_in = last.tan_in;
                    vertices.pop();
                    if let Some(first) = vertices.first_mut() {
                        first.tan_in = tan_in;
                    }
                }
            }
        }
        if vertices.len() > 1 {
            out.push(BezierPath { vertices, closed });
        }
    };
    let corner = |pos: (f64, f64)| Vertex {
        pos,
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    for segment in data.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                finish(&mut current, false, &mut out);
                current.push(corner(at(p)));
            }
            PathSegment::LineTo(p) => current.push(corner(at(p))),
            PathSegment::QuadTo(c, p) => {
                let from = current.last().map_or((0.0, 0.0), |v| v.pos);
                let (c, to) = (at(c), at(p));
                let c1 = (
                    from.0 + (c.0 - from.0) * 2.0 / 3.0,
                    from.1 + (c.1 - from.1) * 2.0 / 3.0,
                );
                let c2 = (
                    to.0 + (c.0 - to.0) * 2.0 / 3.0,
                    to.1 + (c.1 - to.1) * 2.0 / 3.0,
                );
                cubic(&mut current, c1, c2, to);
            }
            PathSegment::CubicTo(c1, c2, p) => cubic(&mut current, at(c1), at(c2), at(p)),
            PathSegment::Close => finish(&mut current, true, &mut out),
        }
    }
    finish(&mut current, false, &mut out);
    out
}

fn cubic(current: &mut Vec<Vertex>, c1: (f64, f64), c2: (f64, f64), to: (f64, f64)) {
    if let Some(last) = current.last_mut() {
        last.tan_out = (c1.0 - last.pos.0, c1.1 - last.pos.1);
    }
    current.push(Vertex {
        pos: to,
        tan_in: (c2.0 - to.0, c2.1 - to.1),
        tan_out: (0.0, 0.0),
    });
}

/// A path as Shape items, onto `out`. A path of pieces apart from each other
/// (three waves, two eyes) is one shape for each, and pieces inside each
/// other (a letter and its hole) stay one shape: see [`path_shapes`].
fn path_entries(
    cx: &mut Sx,
    place: &ItemPath,
    p: &usvg::Path,
    fade: f64,
    clip: Option<&BezierPath>,
    out: &mut Vec<ShapeEntry>,
) -> Result<(), LottieError> {
    let name = cx.name(p.id(), String::from("Path"));
    let mut shapes = path_shapes(cx, place, p, fade, clip)?;
    match shapes.as_mut_slice() {
        [] => {}
        [one] if one.len() == 1 => out.append(one),
        [one] => out.push(ShapeEntry::Group(ShapeGroup::new(
            name,
            std::mem::take(one),
        ))),
        _ => {
            let count = shapes.len();
            let inner = shapes
                .into_iter()
                .enumerate()
                .flat_map(|(n, shape)| {
                    if shape.len() == 1 {
                        shape
                    } else {
                        let label = shape_label(&name, n, count);
                        vec![ShapeEntry::Group(ShapeGroup::new(label, shape))]
                    }
                })
                .collect();
            out.push(ShapeEntry::Group(ShapeGroup::new(name, inner)));
        }
    }
    Ok(())
}

/// The name of the `n`th of `count` shapes a path makes.
fn shape_label(name: &str, n: usize, count: usize) -> String {
    if count > 1 {
        format!("{name} {}", n + 1)
    } else {
        name.to_owned()
    }
}

/// A path as shapes, each the entries that draw it: one item when it is one
/// piece with a fill under its outline, otherwise the fill as a combine run
/// and the outline's pieces after it. Pieces whose boxes overlap are one
/// shape, as a hole sits inside what it is cut from.
fn path_shapes(
    cx: &mut Sx,
    place: &ItemPath,
    p: &usvg::Path,
    fade: f64,
    clip: Option<&BezierPath>,
) -> Result<Vec<Vec<ShapeEntry>>, LottieError> {
    if !p.is_visible() {
        return Ok(Vec::new());
    }
    let m = affine(p.abs_transform());
    let pieces = contours(p.data(), &m);
    cx.budget.take_items(pieces.len() as u64)?;
    if pieces.is_empty() {
        return Ok(Vec::new());
    }
    let name = cx.name(p.id(), String::from("Path"));
    let blank = ShapeItem {
        fill: None,
        ..ShapeItem::filled(
            name.clone(),
            BezierPath {
                vertices: Vec::new(),
                closed: true,
            },
            LinearColour::BLACK,
        )
    };

    let fill = match p.fill() {
        Some(f) => {
            let mut item = blank.clone();
            if paint_fill(cx, place, f.paint(), &m, &mut item) {
                item.opacity = Property::fixed(f64::from(f.opacity().get()) * fade * 100.0);
                Some((item, f.rule() == usvg::FillRule::EvenOdd))
            } else {
                None
            }
        }
        None => None,
    };
    let stroke = match p.stroke() {
        Some(s) => {
            let mut item = blank.clone();
            if paint_stroke(cx, place, s, &m, &mut item) {
                item.opacity = Property::fixed(f64::from(s.opacity().get()) * fade * 100.0);
                Some(item)
            } else {
                None
            }
        }
        None => None,
    };
    // A cap shows only at the ends of an open piece.
    if stroke.is_some()
        && p.stroke()
            .is_some_and(|s| s.linecap() != usvg::LineCap::Round)
        && pieces.iter().any(|piece| !piece.closed)
    {
        cx.approximated(place, "Line cap");
    }
    if stroke.is_some() && clip.is_some() {
        cx.approximated(place, "Clip path");
    }
    let stroke_first = p.paint_order() == usvg::PaintOrder::StrokeAndFill;

    let groups = clusters(&pieces, fill.as_ref().is_some_and(|(_, eo)| *eo));
    let count = groups.len();
    let mut shapes = Vec::with_capacity(count);
    for (n, group) in groups.into_iter().enumerate() {
        let label = shape_label(&name, n, count);
        let pieces: Vec<&BezierPath> = group.iter().filter_map(|&i| pieces.get(i)).collect();
        shapes.push(shape(&fill, &stroke, &pieces, clip, stroke_first, &label));
    }
    Ok(shapes)
}

/// One shape of a path: its pieces filled as a combine run and outlined.
fn shape(
    fill: &Option<(ShapeItem, bool)>,
    stroke: &Option<ShapeItem>,
    pieces: &[&BezierPath],
    clip: Option<&BezierPath>,
    stroke_first: bool,
    name: &str,
) -> Vec<ShapeEntry> {
    let named = |item: &ShapeItem, path: &BezierPath| {
        let mut item = item.clone();
        item.id = Uuid::now_v7();
        item.name = name.to_owned();
        item.path = path.clone();
        item
    };
    // One piece, filled and outlined alike: one item, as a person draws it.
    if let (Some((f, _)), Some(s), [piece], None, false) =
        (fill, stroke, pieces, clip, stroke_first)
    {
        if f.opacity == s.opacity {
            let mut item = named(f, piece);
            item.stroke = s.stroke.clone();
            item.stroke_width = s.stroke_width.clone();
            item.dashes = s.dashes.clone();
            item.dash_offset = s.dash_offset.clone();
            item.stroke_gradient = s.stroke_gradient.clone();
            return vec![ShapeEntry::Item(item)];
        }
    }

    let mut fills = Vec::new();
    if let Some((f, even_odd)) = fill {
        let mut order: Vec<&BezierPath> = pieces.to_vec();
        order.sort_by(|a, b| winding(b).abs().total_cmp(&winding(a).abs()));
        let first = order.first().map_or(0.0, |p| winding(p));
        for (n, piece) in order.into_iter().enumerate() {
            let mut item = named(f, piece);
            item.combine = match n {
                0 => 0,
                _ if *even_odd => 4,
                _ if winding(piece) * first >= 0.0 => 1,
                _ => 2,
            };
            fills.push(ShapeEntry::Item(item));
        }
        if let Some(clip) = clip {
            let mut cut = named(f, clip);
            cut.name = String::from("Clip path");
            cut.combine = 3;
            fills.push(ShapeEntry::Item(cut));
        }
    }
    let mut strokes: Vec<ShapeEntry> = match stroke {
        Some(s) => pieces
            .iter()
            .map(|piece| ShapeEntry::Item(named(s, piece)))
            .collect(),
        None => Vec::new(),
    };
    if stroke_first {
        strokes.append(&mut fills);
        strokes
    } else {
        fills.append(&mut strokes);
        fills
    }
}

/// The pieces in groups that draw together: a piece inside another (a hole,
/// an island in it) joins it, and under the even-odd rule so does a piece
/// that only crosses another, as the two cut each other. Each group is in the
/// order the file gives its pieces, the groups in the order of their first.
fn clusters(pieces: &[BezierPath], even_odd: bool) -> Vec<Vec<usize>> {
    let boxes: Vec<[f64; 4]> = pieces.iter().map(control_box).collect();
    let outlines: Vec<Vec<(f64, f64)>> = pieces.iter().map(flatten_path).collect();
    // Whether piece `a` sits inside piece `b`.
    let inside = |a: usize, b: usize| -> bool {
        let (Some(p), Some(q), Some(ring)) = (boxes.get(a), boxes.get(b), outlines.get(b)) else {
            return false;
        };
        let boxed = q[0] <= p[0] && p[2] <= q[2] && q[1] <= p[1] && p[3] <= q[3];
        boxed
            && pieces
                .get(a)
                .and_then(|p| p.vertices.first())
                .is_some_and(|v| within(v.pos, ring))
    };
    let mut root: Vec<usize> = (0..pieces.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while let Some(&up) = root.get(i) {
            if up == i {
                break;
            }
            i = up;
        }
        i
    }
    for a in 0..boxes.len() {
        for b in a + 1..boxes.len() {
            let (Some(p), Some(q)) = (boxes.get(a), boxes.get(b)) else {
                continue;
            };
            let crossing = p[0] <= q[2] && q[0] <= p[2] && p[1] <= q[3] && q[1] <= p[3];
            if (even_odd && crossing) || inside(a, b) || inside(b, a) {
                let (ra, rb) = (find(&mut root, a), find(&mut root, b));
                if let Some(r) = root.get_mut(ra.max(rb)) {
                    *r = ra.min(rb);
                }
            }
        }
    }
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    for i in 0..pieces.len() {
        let r = find(&mut root, i);
        match out.iter_mut().find(|(at, _)| *at == r) {
            Some((_, group)) => group.push(i),
            None => out.push((r, vec![i])),
        }
    }
    out.into_iter().map(|(_, group)| group).collect()
}

/// The box round a piece's points and handles, which holds its curve.
fn control_box(path: &BezierPath) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for v in &path.vertices {
        for (x, y) in [
            v.pos,
            (v.pos.0 + v.tan_in.0, v.pos.1 + v.tan_in.1),
            (v.pos.0 + v.tan_out.0, v.pos.1 + v.tan_out.1),
        ] {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    b
}

/// The ramp a gradient's stops make, in display colour, 0 to 1.
struct Ramp {
    stops: Vec<(f64, [f64; 3], f64)>,
}

impl Ramp {
    fn of(stops: &[usvg::Stop]) -> Ramp {
        let mut last = 0.0f64;
        let stops = stops
            .iter()
            .map(|s| {
                // An offset before the one ahead of it sits on it, as SVG says.
                last = last.max(f64::from(s.offset().get()));
                let c = s.color();
                (
                    last,
                    [c.red, c.green, c.blue].map(|v| f64::from(v) / 255.0),
                    f64::from(s.opacity().get()),
                )
            })
            .collect();
        Ramp { stops }
    }

    fn at(&self, t: f64) -> ([f64; 3], f64) {
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else {
            return ([0.0; 3], 0.0);
        };
        if t <= first.0 {
            return (first.1, first.2);
        }
        for pair in self.stops.windows(2) {
            if let [a, b] = pair {
                if t <= b.0 {
                    let span = b.0 - a.0;
                    let k = if span > 1e-9 { (t - a.0) / span } else { 1.0 };
                    let mix = |x: f64, y: f64| x + (y - x) * k;
                    return (
                        [
                            mix(a.1[0], b.1[0]),
                            mix(a.1[1], b.1[1]),
                            mix(a.1[2], b.1[2]),
                        ],
                        mix(a.2, b.2),
                    );
                }
            }
        }
        (last.1, last.2)
    }

    /// The stops between the two ends, as Lumit's.
    fn inside(&self, cx: &mut Sx, place: &ItemPath) -> Vec<GradientStop> {
        let mut inside: Vec<GradientStop> = self
            .stops
            .iter()
            .filter(|s| s.0 > 0.0 && s.0 < 1.0)
            .map(|s| GradientStop {
                position: Property::fixed(s.0 * 100.0),
                colour: colour::still(linear(s.1)),
                opacity: Property::fixed(s.2 * 100.0),
            })
            .collect();
        if inside.len() > MAX_GRADIENT_STOPS {
            cx.approximated(place, "Gradient stops");
            inside.truncate(MAX_GRADIENT_STOPS);
        }
        inside
    }
}

/// Where a gradient sits, in the comp's pixels.
struct Aim {
    kind: u32,
    start: (f64, f64),
    end: (f64, f64),
    highlight: f64,
    highlight_angle: f64,
    ramp: Ramp,
}

/// `paint` aimed in the comp's pixels, or `None` for a pattern.
fn aim(
    cx: &mut Sx,
    place: &ItemPath,
    paint: &usvg::Paint,
    m: &Affine,
) -> Option<Result<[f64; 3], Aim>> {
    let spread = |cx: &mut Sx, base: &usvg::BaseGradient| {
        if base.spread_method() != usvg::SpreadMethod::Pad {
            cx.approximated(place, "Gradient spread");
        }
    };
    match paint {
        usvg::Paint::Color(c) => Some(Ok([c.red, c.green, c.blue].map(|v| f64::from(v) / 255.0))),
        usvg::Paint::LinearGradient(g) => {
            spread(cx, g);
            let gm = affine(g.transform()).then(m);
            let s = (f64::from(g.x1()), f64::from(g.y1()));
            let e = (f64::from(g.x2()), f64::from(g.y2()));
            // The ramp is t = (p - s)·d / |d|² in the gradient's own space.
            // Carried into the comp's it is still a straight ramp, along
            // the inverse's transpose of d: so the two ends are found again
            // there, and a squashed or slanted gradient stays exact.
            let d = (e.0 - s.0, e.1 - s.1);
            let len2 = d.0 * d.0 + d.1 * d.1;
            let start = gm.apply(s);
            let end = if len2 < 1e-12 {
                start
            } else {
                let inv = gm.inverse().0;
                let g = (
                    (inv[0] * d.0 + inv[1] * d.1) / len2,
                    (inv[2] * d.0 + inv[3] * d.1) / len2,
                );
                let g2 = g.0 * g.0 + g.1 * g.1;
                if g2 < 1e-18 {
                    gm.apply(e)
                } else {
                    (start.0 + g.0 / g2, start.1 + g.1 / g2)
                }
            };
            Some(Err(Aim {
                kind: 1,
                start,
                end,
                highlight: 0.0,
                highlight_angle: 0.0,
                ramp: Ramp::of(g.stops()),
            }))
        }
        usvg::Paint::RadialGradient(g) => {
            spread(cx, g);
            let gm = affine(g.transform()).then(m);
            let [a, b, c, d, ..] = gm.0;
            // A circle stays a circle only under a turn and an even scale.
            if (a - d).abs() > 1e-4 * (a.abs() + d.abs())
                || (b + c).abs() > 1e-4 * (b.abs() + c.abs()).max(1.0)
            {
                cx.approximated(place, "Radial gradient");
            }
            if g.fr().get() > 0.0 {
                cx.approximated(place, "Focal radius");
            }
            let centre = (f64::from(g.cx()), f64::from(g.cy()));
            let r = f64::from(g.r().get());
            let start = gm.apply(centre);
            let radius = r * gm.scale().abs();
            let focus = gm.apply((f64::from(g.fx()), f64::from(g.fy())));
            let off = (focus.0 - start.0, focus.1 - start.1);
            let off_len = (off.0 * off.0 + off.1 * off.1).sqrt();
            Some(Err(Aim {
                kind: 2,
                start,
                end: (start.0 + radius, start.1),
                highlight: if radius > 1e-9 {
                    (off_len / radius * 100.0).min(100.0)
                } else {
                    0.0
                },
                highlight_angle: off.1.atan2(off.0).to_degrees(),
                ramp: Ramp::of(g.stops()),
            }))
        }
        usvg::Paint::Pattern(_) => {
            cx.left_out(place, "Pattern");
            None
        }
    }
}

/// `paint` as `item`'s fill. False when there is nothing to draw it with.
fn paint_fill(
    cx: &mut Sx,
    place: &ItemPath,
    paint: &usvg::Paint,
    m: &Affine,
    item: &mut ShapeItem,
) -> bool {
    match aim(cx, place, paint, m) {
        None => false,
        Some(Ok(c)) => {
            item.fill = Some(colour::still(linear(c)));
            true
        }
        Some(Err(aim)) => {
            let (c0, a0) = aim.ramp.at(0.0);
            let (c1, a1) = aim.ramp.at(1.0);
            item.fill = Some(colour::still(linear(c0)));
            item.gradient = aim.kind;
            item.gradient_colour = Some(colour::still(linear(c1)));
            item.gradient_start_opacity = Property::fixed(a0 * 100.0);
            item.gradient_end_opacity = Property::fixed(a1 * 100.0);
            item.gradient_start_x = Property::fixed(aim.start.0);
            item.gradient_start_y = Property::fixed(aim.start.1);
            item.gradient_end_x = Property::fixed(aim.end.0);
            item.gradient_end_y = Property::fixed(aim.end.1);
            item.gradient_highlight = Property::fixed(aim.highlight);
            item.gradient_highlight_angle = Property::fixed(aim.highlight_angle);
            item.gradient_stops = aim.ramp.inside(cx, place);
            true
        }
    }
}

/// `s` as `item`'s outline. False when there is nothing to draw it with.
fn paint_stroke(
    cx: &mut Sx,
    place: &ItemPath,
    s: &usvg::Stroke,
    m: &Affine,
    item: &mut ShapeItem,
) -> bool {
    let scale = m.scale().abs();
    match aim(cx, place, s.paint(), m) {
        None => return false,
        Some(Ok(c)) => item.stroke = Some(colour::still(linear(c))),
        Some(Err(aim)) => {
            let (c0, a0) = aim.ramp.at(0.0);
            let (c1, a1) = aim.ramp.at(1.0);
            item.stroke = Some(colour::still(linear(c0)));
            item.stroke_gradient = Some(StrokeGradient {
                kind: aim.kind,
                colour: Some(colour::still(linear(c1))),
                start_x: Property::fixed(aim.start.0),
                start_y: Property::fixed(aim.start.1),
                end_x: Property::fixed(aim.end.0),
                end_y: Property::fixed(aim.end.1),
                start_opacity: Property::fixed(a0 * 100.0),
                end_opacity: Property::fixed(a1 * 100.0),
                highlight: Property::fixed(aim.highlight),
                highlight_angle: Property::fixed(aim.highlight_angle),
                stops: aim.ramp.inside(cx, place),
                mixing: lumit_core::oklab::CHOSEN_RGB,
                extra: serde_json::Map::new(),
            });
        }
    }
    item.stroke_width = Property::fixed(f64::from(s.width().get()) * scale);
    if let Some(dashes) = s.dasharray() {
        item.dashes = dashes
            .iter()
            .map(|d| Property::fixed(f64::from(*d) * scale))
            .collect();
        item.dash_offset = Property::fixed(f64::from(s.dashoffset()) * scale);
    }
    if s.linejoin() != usvg::LineJoin::Round {
        cx.approximated(place, "Line join");
    }
    true
}

/// A top-level part's clip path as its layer's masks, in the comp's pixels.
fn clip_masks(cx: &mut Sx, place: &ItemPath, g: &usvg::Group) -> Result<Vec<Mask>, LottieError> {
    let Some(clip) = g.clip_path() else {
        return Ok(Vec::new());
    };
    if clip.clip_path().is_some() {
        cx.approximated(place, "Clip path");
    }
    let m = affine(clip.transform()).then(&affine(g.abs_transform()));
    let mut pieces = Vec::new();
    clip_pieces(cx, clip.root(), &m, &mut pieces)?;
    pieces.sort_by(|a, b| winding(&b.0).abs().total_cmp(&winding(&a.0).abs()));
    let first = pieces.first().map_or(0.0, |p| winding(&p.0));
    Ok(pieces
        .into_iter()
        .enumerate()
        .map(|(n, (path, even_odd))| Mask {
            id: Uuid::now_v7(),
            name: format!("Clip path {}", n + 1),
            mode: match n {
                0 => MaskMode::Add,
                _ if even_odd => MaskMode::Difference,
                _ if winding(&path) * first >= 0.0 => MaskMode::Add,
                _ => MaskMode::Subtract,
            },
            path,
            path_keys: Vec::new(),
            inverted: false,
            opacity: Property::fixed(100.0),
            feather: Property::zero(),
            vertex_feather: Vec::new(),
            expansion: Property::zero(),
            extra: serde_json::Map::new(),
        })
        .collect())
}

/// The outlines of a clip path's art, moved by `m`, and whether each is
/// filled even-odd.
fn clip_pieces(
    cx: &mut Sx,
    g: &usvg::Group,
    m: &Affine,
    out: &mut Vec<(BezierPath, bool)>,
) -> Result<(), LottieError> {
    for node in g.children() {
        cx.budget.take_items(1)?;
        match node {
            usvg::Node::Group(sub) => {
                let inner = affine(sub.transform()).then(m);
                clip_pieces(cx, sub, &inner, out)?;
            }
            usvg::Node::Path(p) => {
                let even_odd = p
                    .fill()
                    .is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd);
                out.extend(contours(p.data(), m).into_iter().map(|c| (c, even_odd)));
            }
            _ => {}
        }
    }
    Ok(())
}

/// A clip path deeper in than the layer as one outline to cut fills to, or
/// `None` when it is more than one piece.
fn inner_clip(
    cx: &mut Sx,
    _place: &ItemPath,
    g: &usvg::Group,
) -> Result<Option<BezierPath>, LottieError> {
    let Some(clip) = g.clip_path() else {
        return Ok(None);
    };
    if clip.clip_path().is_some() {
        return Ok(None);
    }
    let m = affine(clip.transform()).then(&affine(g.abs_transform()));
    let mut pieces = Vec::new();
    clip_pieces(cx, clip.root(), &m, &mut pieces)?;
    Ok(match pieces.as_slice() {
        [(only, _)] => Some(only.clone()),
        _ => None,
    })
}

/// A picture as a Footage layer, its file written beside the SVG.
fn picture_layer(
    cx: &mut Sx,
    image: &usvg::Image,
    fade: f64,
) -> Result<Option<Layer>, LottieError> {
    cx.pictures += 1;
    let fallback = format!("Image {}", cx.pictures);
    let name = cx.name(image.id(), fallback);
    let place = cx.comp.layer(&name);
    if !image.is_visible() {
        return Ok(None);
    }
    let (data, ext) = match image.kind() {
        usvg::ImageKind::PNG(d) => (d, "png"),
        usvg::ImageKind::JPEG(d) => (d, "jpg"),
        usvg::ImageKind::GIF(d) => (d, "gif"),
        usvg::ImageKind::WEBP(d) => (d, "webp"),
        usvg::ImageKind::SVG(_) => {
            cx.left_out(&place, "SVG picture");
            return Ok(None);
        }
    };
    cx.budget.take_bytes(data.len() as u64)?;
    let Ok(pixels) = imagesize::blob_size(data) else {
        cx.left_out(&place, "Picture");
        return Ok(None);
    };
    let (pw, ph) = (pixels.width as f64, pixels.height as f64);
    let size = image.size();
    if pw < 1.0 || ph < 1.0 {
        return Ok(None);
    }

    let file = unique(cx, &safe_name(&name, ext));
    cx.files.push((file.clone(), data.to_vec()));
    let path = file.to_string_lossy().into_owned();
    let item = Uuid::now_v7();
    cx.made.push(ProjectItem::Footage(FootageItem {
        id: item,
        name: name.clone(),
        media: MediaRef {
            relative_path: path.clone(),
            absolute_path: path,
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        colour_space: None,
        sequence: None,
        source_layer: None,
        interpretation: lumit_core::interpretation::Interpretation::default(),
        extra: serde_json::Map::new(),
    }));

    // The picture's pixels to the comp's: its own size, then the file's
    // transform, taken apart into a move, a turn and a scale.
    let fit = Affine([
        f64::from(size.width()) / pw,
        0.0,
        0.0,
        f64::from(size.height()) / ph,
        0.0,
        0.0,
    ]);
    let [a, b, c, d, e, f] = fit.then(&affine(image.abs_transform())).0;
    let sx = (a * a + b * b).sqrt();
    let det = a * d - b * c;
    let sy = if sx > 1e-12 { det / sx } else { 0.0 };
    let skew = if sx > 1e-12 {
        (a * c + b * d) / sx
    } else {
        0.0
    };
    if skew.abs() > 1e-6 * sy.abs().max(1.0) {
        cx.approximated(&place, "Skew");
    }
    let transform = TransformGroup {
        position_x: Property::fixed(e),
        position_y: Property::fixed(f),
        scale_x: Property::fixed(sx * 100.0),
        scale_y: Property::fixed(sy * 100.0),
        rotation: Property::fixed(b.atan2(a).to_degrees()),
        opacity: Property::fixed(fade * 100.0),
        ..TransformGroup::default()
    };
    Ok(Some(base_layer(
        name,
        LayerKind::Footage { item },
        cx.length,
        transform,
    )))
}

/// A file name made safe to write: letters, digits, dots, dashes and
/// underscores, with an extension.
fn safe_name(name: &str, ext: &str) -> String {
    let mut safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe.trim_matches('_').is_empty() {
        safe = String::from("image");
    }
    format!("{safe}.{ext}")
}

fn unique(cx: &Sx, file: &str) -> PathBuf {
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    let mut n = 1;
    loop {
        let name = if n == 1 {
            file.to_owned()
        } else {
            format!("{stem}_{n}.{ext}")
        };
        let path = cx.folder.join(name);
        if !cx.files.iter().any(|(taken, _)| *taken == path) {
            return path;
        }
        n += 1;
    }
}

fn blend(mode: usvg::BlendMode) -> BlendMode {
    match mode {
        usvg::BlendMode::Normal => BlendMode::Normal,
        usvg::BlendMode::Multiply => BlendMode::Multiply,
        usvg::BlendMode::Screen => BlendMode::Screen,
        usvg::BlendMode::Overlay => BlendMode::Overlay,
        usvg::BlendMode::Darken => BlendMode::Darken,
        usvg::BlendMode::Lighten => BlendMode::Lighten,
        usvg::BlendMode::ColorDodge => BlendMode::ColourDodge,
        usvg::BlendMode::ColorBurn => BlendMode::ColourBurn,
        usvg::BlendMode::HardLight => BlendMode::HardLight,
        usvg::BlendMode::SoftLight => BlendMode::SoftLight,
        usvg::BlendMode::Difference => BlendMode::Difference,
        usvg::BlendMode::Exclusion => BlendMode::Exclusion,
        usvg::BlendMode::Hue => BlendMode::Hue,
        usvg::BlendMode::Saturation => BlendMode::Saturation,
        usvg::BlendMode::Color => BlendMode::Colour,
        usvg::BlendMode::Luminosity => BlendMode::Luminosity,
        usvg::BlendMode::PlusLighter => BlendMode::Add,
    }
}

#[cfg(test)]
mod tests;

/// Whether `point` is inside the closed outline `ring`, by the even-odd rule.
fn within(point: (f64, f64), ring: &[(f64, f64)]) -> bool {
    let (x, y) = point;
    let mut inside = false;
    let mut last = match ring.last() {
        Some(&p) => p,
        None => return false,
    };
    for &(px, py) in ring {
        let (qx, qy) = last;
        if (py > y) != (qy > y) && x < (qx - px) * (y - py) / (qy - py) + px {
            inside = !inside;
        }
        last = (px, py);
    }
    inside
}
