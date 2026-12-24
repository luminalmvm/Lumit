use lumit_core::anim::Property;
use lumit_core::mask::{BezierPath, Mask, MaskMode};
use lumit_core::shape::geometry::Affine;
use lumit_import::report::ItemPath;
use uuid::Uuid;

use super::paths::{affine, clusters, contours};
use super::Sx;
use crate::import::paints::winding;
use crate::LottieError;

pub(super) fn clip_masks(
    cx: &mut Sx,
    place: &ItemPath,
    g: &usvg::Group,
) -> Result<Vec<Mask>, LottieError> {
    let Some(clip) = g.clip_path() else {
        return Ok(Vec::new());
    };
    if clip.clip_path().is_some() {
        cx.approximated(place, "Clip path");
    }
    let m = affine(clip.transform()).then(&affine(g.abs_transform()));
    let mut shapes = Vec::new();
    clip_shapes(cx, clip.root(), &m, &mut shapes)?;
    shapes.sort_by_key(|shape| shape.iter().all(|(_, mode)| *mode == MaskMode::Add));
    let holed = shapes
        .iter()
        .filter(|shape| shape.iter().any(|(_, mode)| *mode != MaskMode::Add));
    if holed.count() > 1 {
        cx.approximated(place, "Clip path");
    }
    Ok(shapes
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(n, (path, mode))| Mask {
            id: Uuid::now_v7(),
            name: format!("Clip path {}", n + 1),
            mode,
            path,
            path_keys: Vec::new(),
            inverted: false,
            opacity: Property::fixed(100.0),
            feather: Property::zero(),
            vertex_feather: Vec::new(),
            expansion: Property::zero(),
            colour: None,
            extra: serde_json::Map::new(),
        })
        .collect())
}

type ClipShape = Vec<(BezierPath, MaskMode)>;

fn clip_shapes(
    cx: &mut Sx,
    g: &usvg::Group,
    m: &Affine,
    out: &mut Vec<ClipShape>,
) -> Result<(), LottieError> {
    for node in g.children() {
        cx.budget.take_items(1)?;
        match node {
            usvg::Node::Group(sub) => {
                let inner = affine(sub.transform()).then(m);
                clip_shapes(cx, sub, &inner, out)?;
            }
            usvg::Node::Path(p) => {
                let even_odd = p
                    .fill()
                    .is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd);
                let pieces = contours(p.data(), m);
                let vertices: usize = pieces.iter().map(|p| p.vertices.len()).sum();
                let pairs = (pieces.len() as u64).saturating_mul(vertices as u64);
                let groups = match cx.budget.take_work(pairs) {
                    Ok(()) => clusters(&pieces, even_odd),
                    Err(_) => vec![(0..pieces.len()).collect()],
                };
                for group in groups {
                    let mut shape: Vec<&BezierPath> =
                        group.iter().filter_map(|&i| pieces.get(i)).collect();
                    shape.sort_by(|a, b| winding(b).abs().total_cmp(&winding(a).abs()));
                    let first = shape.first().map_or(0.0, |p| winding(p));
                    let mode = |n: usize, path: &BezierPath| match n {
                        0 => MaskMode::Add,
                        _ if even_odd => MaskMode::Difference,
                        _ if winding(path) * first >= 0.0 => MaskMode::Add,
                        _ => MaskMode::Subtract,
                    };
                    out.push(
                        shape
                            .into_iter()
                            .enumerate()
                            .map(|(n, path)| (path.clone(), mode(n, path)))
                            .collect(),
                    );
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Clone, Default)]
pub(super) struct Clips {
    pub(super) paths: Vec<BezierPath>,
    pub(super) masks: Vec<Vec<Mask>>,
}

impl Clips {
    pub(super) fn and(mut self, own: Vec<Mask>) -> Self {
        if let [only] = own.as_slice() {
            self.paths.push(only.path.clone());
        }
        self.masks.push(own);
        self
    }

    pub(super) fn points(&self) -> u64 {
        let masks = self.masks.iter().flatten();
        masks.map(|m| m.path.vertices.len() as u64).sum()
    }

    pub(super) fn told(&self, cx: &mut Sx, place: &ItemPath) {
        if self.paths.len() < self.masks.len() {
            cx.approximated(place, "Clip path");
        }
    }
}

pub(super) fn inside_all(mut clips: Vec<Vec<Mask>>) -> (Vec<Mask>, bool) {
    clips.sort_by_key(|clip| std::cmp::Reverse(clip.len()));
    let mut whole = true;
    let mut out: Vec<Mask> = Vec::new();
    for clip in clips {
        match (out.len(), clip.len()) {
            (0, 1..) => out = clip,
            (n, 1) => out.extend(clip.into_iter().map(|mask| Mask {
                name: format!("Clip path {}", n + 1),
                mode: MaskMode::Intersect,
                ..mask
            })),
            _ => whole = false,
        }
    }
    (out, whole)
}
