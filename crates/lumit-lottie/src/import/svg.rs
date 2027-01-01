use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lumit_core::anim::Property;
use lumit_core::edits::base_layer;
use lumit_core::mask::Mask;
use lumit_core::model::blending::CompBlending;
use lumit_core::model::{
    BlendMode, Composition, Layer, LayerKind, LinearColour, MotionBlur, ProjectItem, TransformGroup,
};
use lumit_core::shape::modifier::{ShapeEntry, ShapeGroup};
use lumit_core::text_file::text_of;
use lumit_core::time::Rational;
use lumit_import::report::{ItemPath, Outcome, Reason, ReportRow};
use lumit_ingress::{Budget, IngressError};
use uuid::Uuid;

use super::shapes::affine;
use super::{filed, Imported, LIMITS};
use crate::LottieError;
use clips::{clip_masks, inside_all, Clips};
use paths::{path_entries, path_shapes, shape_label};
use pictures::{picture_layer, pictures, Picture};

mod arcs;
mod clips;
mod links;
mod paint;
mod paths;
mod pictures;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvgLayers {
    Parts,
    Paths,
}

pub fn import_as(bytes: &[u8], source: &Path, layers: SvgLayers) -> Result<Imported, LottieError> {
    build(bytes, source, layers, None, &mut |_| true)
}

pub(super) struct Drawing {
    pub text: String,
    pub left_out: Vec<String>,
    pub approximated: Vec<String>,
}

pub(super) fn import_drawing(
    drawing: &Drawing,
    source: &Path,
    layers: SvgLayers,
    carry_on: &mut dyn FnMut(f64) -> bool,
) -> Result<Imported, LottieError> {
    build(
        drawing.text.as_bytes(),
        source,
        layers,
        Some(drawing),
        carry_on,
    )
}

fn build(
    bytes: &[u8],
    source: &Path,
    layers: SvgLayers,
    drawing: Option<&Drawing>,
    carry_on: &mut dyn FnMut(f64) -> bool,
) -> Result<Imported, LottieError> {
    let mut budget = Budget::new(LIMITS);
    budget.take_bytes(u64::try_from(bytes.len()).map_err(|_| IngressError::Overflow)?)?;

    let beside = source.parent().map(Path::to_path_buf).unwrap_or_default();
    let lost = Arc::new(AtomicBool::new(false));
    let options = usvg::Options {
        resources_dir: Some(beside.clone()),
        max_depth: LIMITS.depth,
        image_href_resolver: pictures(beside.clone(), Arc::clone(&lost)),
        ..usvg::Options::default()
    };
    let unpacked = unpacked(bytes, &mut budget)?;
    let text = text_of(&unpacked);
    let parse = |text| {
        let xml = roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit: u32::try_from(LIMITS.items).unwrap_or(u32::MAX),
            ..roxmltree::ParsingOptions::default()
        };
        roxmltree::Document::parse_with_options(text, xml).map_err(|_| LottieError::NotSvg)
    };
    let first = parse(&text)?;
    refuse_deep(&first)?;
    let (named, lengths) = path_lengths(&first);
    let doc = match &named {
        Some(named) => parse(named)?,
        None => first,
    };
    take_reuses(&doc, &mut budget)?;
    arcs::take_arcs(&doc, &mut budget)?;
    links::refuse_long_chains(&doc)?;
    let tree = usvg::Tree::from_xmltree(&doc, &options).map_err(|_| LottieError::NotSvg)?;
    let labels = Labels::of(&doc);

    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| String::from("SVG"));
    let settings = lumit_core::edits::CompSettings::default();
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
        lengths,
        comp: ItemPath::item(&stem),
        length: settings.duration.0,
        layers: 0,
        groups: 0,
        pictures: 0,
        layers_per: layers,
        apart: None,
        part: String::new(),
        done: 0.0,
        carry_on,
    };
    cx.go_on()?;

    if lost.load(Ordering::Relaxed) {
        let place = cx.comp.clone();
        cx.left_out(&place, "Picture");
    }

    if let Some(drawing) = drawing {
        let place = cx.comp.clone();
        for name in &drawing.left_out {
            cx.left_out(&place, name);
        }
        for name in &drawing.approximated {
            cx.approximated(&place, name);
        }
    }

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

    let mut parts: &[usvg::Node] = tree.root().children();
    while let [usvg::Node::Group(only)] = parts {
        if drawing.is_some() || !plain(only) {
            break;
        }
        parts = only.children();
    }

    let mut bottom_first = Vec::new();
    for (n, node) in parts.iter().enumerate() {
        cx.done = n as f64 / parts.len() as f64;
        part(&mut cx, node, n, &mut bottom_first)?;
    }
    let built: Vec<Layer> = bottom_first.into_iter().rev().collect();
    cx.layers = u32::try_from(built.len()).unwrap_or(u32::MAX);

    let comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: CompBlending::Display,
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: stem.clone(),
        width,
        height,
        frame_rate: settings.frame_rate,
        duration: settings.duration,
        background: LinearColour::BLACK,
        work_area: None,
        layers: built,
        markers: Vec::new(),
        motion_blur: MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    let main = comp.id;
    Ok(Imported {
        items: filed(comp, cx.made, stem),
        main,
        files: cx.files,
        report: cx.report,
        layers: cx.layers,
    })
}

fn unpacked<'a>(bytes: &'a [u8], budget: &mut Budget) -> Result<Cow<'a, [u8]>, LottieError> {
    if !bytes.starts_with(&[0x1F, 0x8B]) {
        return Ok(Cow::Borrowed(bytes));
    }
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(bytes)
        .take(LIMITS.bytes + 1)
        .read_to_end(&mut out)
        .map_err(|_| LottieError::NotSvg)?;
    budget.take_bytes(u64::try_from(out.len()).map_err(|_| IngressError::Overflow)?)?;
    Ok(Cow::Owned(out))
}

fn refuse_deep(doc: &roxmltree::Document<'_>) -> Result<(), IngressError> {
    let limit = LIMITS.depth;
    let mut open = Vec::new();
    for node in doc.descendants().filter(roxmltree::Node::is_element) {
        let last = node.descendants().next_back().unwrap_or(node).id().get();
        while open.pop_if(|end| *end < node.id().get()).is_some() {}
        open.push(last);
        if open.len() > limit as usize + 1 {
            return Err(IngressError::Depth { limit });
        }
    }
    Ok(())
}

type Ids<'a, 'i> = HashMap<&'a str, roxmltree::Node<'a, 'i>>;

fn last_of_each<'a, 'i: 'a>(nodes: impl Iterator<Item = roxmltree::Node<'a, 'i>>) -> Ids<'a, 'i> {
    nodes
        .filter_map(|n| Some((n.attribute("id")?, n)))
        .collect()
}

fn take_reuses(doc: &roxmltree::Document<'_>, budget: &mut Budget) -> Result<(), LottieError> {
    let ids = last_of_each(doc.descendants().rev());
    let mut weights = HashMap::new();
    for node in doc.descendants().filter(|n| n.tag_name().name() == "use") {
        if let Some(target) = used(node, &ids) {
            budget.take_work(weight(target, &ids, &mut weights, 0)?)?;
        }
    }
    Ok(())
}

const MEASURED: &str = "lumit-path-length-";

fn path_lengths(doc: &roxmltree::Document<'_>) -> (Option<String>, HashMap<String, f64>) {
    let text = doc.input_text();
    let (mut out, mut done, mut lengths) = (String::new(), 0, HashMap::new());
    for node in doc.descendants() {
        let length = node
            .attribute("pathLength")
            .and_then(|v| v.trim().parse().ok());
        let Some(length) = length.filter(|l: &f64| l.is_finite() && *l > 0.0) else {
            continue;
        };
        if let Some(id) = node.attribute("id").filter(|id| !id.is_empty()) {
            lengths.insert(id.to_owned(), length);
            continue;
        }
        let start = node.range().start;
        let tag = text.get(start..).unwrap_or_default();
        let Some(end) = tag.find(|c: char| c.is_whitespace() || c == '/' || c == '>') else {
            continue;
        };
        if node.attribute("id").is_some() || start < done {
            continue;
        }
        let id = format!("{MEASURED}{}", lengths.len());
        out.push_str(text.get(done..start + end).unwrap_or_default());
        out.push_str(&format!(" id=\"{id}\""));
        done = start + end;
        lengths.insert(id, length);
    }
    out.push_str(text.get(done..).unwrap_or_default());
    ((done > 0).then_some(out), lengths)
}

fn used<'a, 'i>(
    node: roxmltree::Node<'a, 'i>,
    ids: &Ids<'a, 'i>,
) -> Option<roxmltree::Node<'a, 'i>> {
    let hrefs = node.attributes().filter(|a| {
        a.name() == "href" && matches!(a.namespace(), None | Some("http://www.w3.org/1999/xlink"))
    });
    let href = hrefs.min_by_key(|a| a.namespace().is_some())?.value();
    ids.get(href.trim().strip_prefix('#')?).copied()
}

fn weight(
    node: roxmltree::Node<'_, '_>,
    ids: &Ids<'_, '_>,
    weights: &mut HashMap<roxmltree::NodeId, u64>,
    depth: u32,
) -> Result<u64, IngressError> {
    if let Some(&w) = weights.get(&node.id()) {
        return Ok(w);
    }
    if depth > LIMITS.depth {
        return Err(IngressError::Depth {
            limit: LIMITS.depth,
        });
    }
    weights.insert(node.id(), 0);
    let mut w = 0u64;
    for n in node.descendants().filter(roxmltree::Node::is_element) {
        let attributes: usize = n.attributes().map(|a| a.value().len() + 1).sum();
        w = w.saturating_add(attributes as u64 + 1);
        if let Some(target) = used(n, ids).filter(|_| n.tag_name().name() == "use") {
            w = w.saturating_add(weight(target, ids, weights, depth + 1)?);
        }
        if w > LIMITS.work {
            return Err(IngressError::Work { limit: LIMITS.work });
        }
    }
    weights.insert(node.id(), w);
    Ok(w)
}

fn dimension(v: f32) -> u32 {
    f64::from(v).round().clamp(1.0, 16384.0) as u32
}

fn plain(g: &usvg::Group) -> bool {
    g.opacity().get() >= 1.0
        && g.clip_path().is_none()
        && g.mask().is_none()
        && g.filters().is_empty()
        && g.blend_mode() == usvg::BlendMode::Normal
}

#[derive(Default, Clone)]
struct Labels {
    by_id: std::collections::BTreeMap<String, String>,
    texts: Vec<String>,
}

impl Labels {
    fn of(doc: &roxmltree::Document<'_>) -> Labels {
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

struct Sx<'a> {
    budget: Budget,
    report: Vec<ReportRow>,
    once: BTreeSet<(String, String)>,
    made: Vec<ProjectItem>,
    files: Vec<(PathBuf, Vec<u8>)>,
    folder: PathBuf,
    labels: Labels,
    lengths: HashMap<String, f64>,
    comp: ItemPath,
    length: Rational,
    layers: u32,
    groups: usize,
    pictures: u32,
    layers_per: SvgLayers,
    apart: Option<Vec<(String, Vec<ShapeEntry>)>>,
    part: String,
    done: f64,
    carry_on: &'a mut dyn FnMut(f64) -> bool,
}

impl Sx<'_> {
    fn go_on(&mut self) -> Result<(), LottieError> {
        if (self.carry_on)(self.done) {
            Ok(())
        } else {
            Err(LottieError::Cancelled)
        }
    }

    fn row(&mut self, path: ItemPath, outcome: Outcome, reason: Reason) {
        self.report.push(ReportRow {
            path,
            outcome,
            reason,
        });
    }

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

    fn name(&self, id: &str, fallback: String) -> String {
        if let Some(label) = self.labels.by_id.get(id) {
            return label.clone();
        }
        if id.is_empty() || id.starts_with(MEASURED) {
            fallback
        } else {
            id.to_owned()
        }
    }
}

fn id_of(group: &usvg::Group) -> &str {
    match (group.id(), group.children()) {
        ("", [only]) => only.id(),
        (id, _) => id,
    }
}

fn part(cx: &mut Sx, node: &usvg::Node, n: usize, out: &mut Vec<Layer>) -> Result<(), LottieError> {
    cx.go_on()?;
    cx.budget.take_items(1)?;
    match node {
        usvg::Node::Group(g) => {
            let name = cx.name(id_of(g), format!("Group {}", n + 1));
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
            let clips = Clips::default();
            walk(cx, &place, g, 1.0, &clips, &mut contents, &mut pictures)?;
            let apart = cx.apart.take();
            let masks = clip_masks(cx, &place, g)?;
            let mut pieces = match apart {
                Some(paths) => paths,
                None => vec![(name, contents)],
            };
            pieces.retain(|(_, c)| !c.is_empty());
            let mask_points: usize = masks.iter().map(|m| m.path.vertices.len()).sum();
            cx.budget
                .take_work((mask_points as u64).saturating_mul(pieces.len() as u64))?;
            if pieces.is_empty() && !masks.is_empty() && pictures.is_empty() {
                cx.left_out(&place, "Clip path");
            }
            for (name, contents) in pieces {
                let mut layer = shape_layer(cx, name, contents, masks.clone());
                layer.transform.opacity = Property::fixed(f64::from(g.opacity().get()) * 100.0);
                layer.blend = blend(g.blend_mode());
                out.push(layer);
            }
            for mut picture in pictures {
                picture.fade *= f64::from(g.opacity().get());
                if g.clip_path().is_some() {
                    cx.budget.take_work(mask_points as u64)?;
                    picture.clips.push(masks.clone());
                }
                let (masks, whole) = inside_all(picture.clips);
                if let Some(mut layer) = picture_layer(cx, &picture.image, picture.fade, masks)? {
                    if !whole {
                        cx.approximated(&place, "Clip path");
                    }
                    layer.blend = blend(g.blend_mode());
                    out.push(layer);
                }
            }
        }
        usvg::Node::Path(p) => {
            let name = cx.name(p.id(), format!("Path {}", n + 1));
            let place = cx.comp.layer(&name);
            if cx.layers_per == SvgLayers::Paths {
                let shapes = path_shapes(cx, &place, p, 1.0, &[])?;
                let count = shapes.len();
                for (k, shape) in shapes.into_iter().enumerate() {
                    let label = shape_label(&name, k, count);
                    out.push(shape_layer(cx, label, shape, Vec::new()));
                }
                return Ok(());
            }
            let mut contents = Vec::new();
            path_entries(cx, &place, p, 1.0, &[], &mut contents)?;
            if !contents.is_empty() {
                out.push(shape_layer(cx, name, contents, Vec::new()));
            }
        }
        usvg::Node::Image(image) => {
            if let Some(layer) = picture_layer(cx, image, 1.0, Vec::new())? {
                out.push(layer);
            }
        }
        usvg::Node::Text(_) => {}
    }
    Ok(())
}

fn shape_layer(cx: &Sx, name: String, contents: Vec<ShapeEntry>, mut masks: Vec<Mask>) -> Layer {
    let origin = lumit_core::shape::contents_bounds(&contents, 0.0).map(|(x, y, ..)| (-x, -y));
    let mut transform = TransformGroup::default();
    if let Some((x, y)) = origin {
        affine(&mut transform.anchor_x, 1.0, x);
        affine(&mut transform.anchor_y, 1.0, y);
        for vertex in masks.iter_mut().flat_map(|m| &mut m.path.vertices) {
            vertex.pos.0 += x;
            vertex.pos.1 += y;
        }
    }
    let mut layer = base_layer(name, LayerKind::Shape { contents }, cx.length, transform);
    layer.masks = masks;
    layer
}

const MOST_GROUPS: usize = 40;

fn walk(
    cx: &mut Sx,
    place: &ItemPath,
    g: &usvg::Group,
    fade: f64,
    clips: &Clips,
    out: &mut Vec<ShapeEntry>,
    pictures: &mut Vec<Picture>,
) -> Result<(), LottieError> {
    for (n, node) in g.children().iter().enumerate() {
        cx.go_on()?;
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
                let clips = match sub.clip_path() {
                    None => Cow::Borrowed(clips),
                    Some(_) => {
                        let own = clip_masks(cx, place, sub)?;
                        cx.budget.take_work(clips.points())?;
                        Cow::Owned(clips.clone().and(own))
                    }
                };
                let mut inner = Vec::new();
                cx.groups += 1;
                walk(cx, place, sub, fade * opacity, &clips, &mut inner, pictures)?;
                cx.groups -= 1;
                if inner.is_empty() {
                    continue;
                }
                if opacity < 1.0 && inner.len() > 1 {
                    cx.approximated(place, "Group opacity");
                }
                if cx.groups >= MOST_GROUPS {
                    out.append(&mut inner);
                    continue;
                }
                let name = cx.name(id_of(sub), format!("Group {}", n + 1));
                out.push(ShapeEntry::Group(ShapeGroup::new(name, inner)));
            }
            usvg::Node::Path(p) if cx.apart.is_some() => {
                clips.told(cx, place);
                let shapes = path_shapes(cx, place, p, fade, &clips.paths)?;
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
            usvg::Node::Path(p) => {
                clips.told(cx, place);
                path_entries(cx, place, p, fade, &clips.paths, out)?;
            }
            usvg::Node::Image(image) => {
                cx.budget.take_work(clips.points())?;
                pictures.push(Picture {
                    image: (**image).clone(),
                    fade,
                    clips: clips.masks.clone(),
                });
                if n + 1 < g.children().len() {
                    cx.approximated(place, "Picture order");
                }
            }
            usvg::Node::Text(_) => {}
        }
    }
    Ok(())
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
