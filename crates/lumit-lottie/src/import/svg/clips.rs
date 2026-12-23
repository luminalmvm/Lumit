use lumit_core::anim::Property;
use lumit_core::mask::{BezierPath, Mask, MaskMode};
use lumit_core::shape::geometry::Affine;
use lumit_import::report::ItemPath;
use uuid::Uuid;

use super::paths::{affine, contours};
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
            colour: None,
            extra: serde_json::Map::new(),
        })
        .collect())
}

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
