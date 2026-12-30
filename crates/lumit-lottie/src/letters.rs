use std::sync::Arc;

use lumit_core::anim::{Animation, Property};
use lumit_core::expression::ExpressionContext;
use lumit_core::mask::{mask_path_at, MaskPolyline};
use lumit_core::model::{Layer, TextDocument};
use lumit_core::text::selector::{SelectorKind, SelectorMode, SelectorShape};
use lumit_core::text::{GlyphXform, TextAnimator};
use lumit_text::{vertical, BlockLayout, TextBlock};

#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub text: String,
    pub moved: [f64; 2],
}

#[must_use]
pub fn said(document: &TextDocument, context: Arc<ExpressionContext>) -> Said {
    let (text, _, moved) = lumit_core::captions::show::spoken(document, context);
    Said {
        text: text.into_owned(),
        moved,
    }
}

#[must_use]
pub fn change(document: &TextDocument) -> bool {
    document.captions.is_some()
        || document.expression.is_some()
        || document.keys.is_some()
        || document.number.is_some()
}

#[must_use]
pub fn spine(document: &TextDocument, layer: &Layer, lt: f64) -> Option<MaskPolyline> {
    document
        .path
        .map(|id| mask_path_at(&layer.masks, Some(id), false, lt))
        .filter(|p| !p.is_empty())
}

#[must_use]
pub fn moved(
    context: &Arc<ExpressionContext>,
    document: &TextDocument,
    words: &str,
    lt: f64,
) -> Vec<GlyphXform> {
    let comp = context.comp.and_then(|id| context.document.comp(id));
    let layer = comp.and_then(|c| c.layers.iter().find(|l| Some(l.id) == context.layer));
    let spoken = match &document.captions {
        Some(captions) => lumit_core::captions::show::at(captions, context).words,
        None => Vec::new(),
    };
    match comp.zip(layer) {
        Some((comp, layer)) => lumit_core::text::ports::layer_glyph_xforms(
            &context.document,
            comp,
            layer,
            document,
            words,
            (context.comp_time, context.comp_time),
            &spoken,
        ),
        None => lumit_core::text::glyph_xforms(&document.animators, words, lt, &spoken),
    }
}

#[must_use]
pub fn pivots(block: &TextBlock<'_>, laid: &BlockLayout) -> Vec<Option<(f64, f64)>> {
    let mut out = vec![None; block.text.chars().count()];
    for line in &laid.lines {
        for (j, pair) in line.carets.windows(2).enumerate() {
            if let (Some(slot), [a, b]) = (out.get_mut(line.start + j), pair) {
                let along = (a + b) * 0.5;
                let [x, y] = vertical::point(block.paragraph, line.baseline, along, 0.0);
                *slot = Some((f64::from(x), f64::from(y)));
            }
        }
    }
    out
}

#[must_use]
pub fn push(x: &GlyphXform, down: bool) -> [f64; 2] {
    let [along, across] = x.position.map(f64::from);
    if down {
        [-across, along]
    } else {
        [along, across]
    }
}

#[must_use]
pub fn size(x: &GlyphXform, down: bool) -> [f64; 2] {
    let [along, across] = x.scale.map(f64::from);
    if down {
        [across, along]
    } else {
        [along, across]
    }
}

#[must_use]
pub fn beyond_outlines(letters: &[GlyphXform]) -> bool {
    let plain = GlyphXform::default();
    letters.iter().any(|x| {
        x.depth != plain.depth
            || x.turn != plain.turn
            || x.plate != plain.plate
            || x.axes != plain.axes
            || x.skew != plain.skew
            || x.tracking != plain.tracking
            || x.blur != plain.blur
            || x.char_offset != plain.char_offset
    })
}

fn still(p: &Property, v: f64) -> bool {
    matches!(p.animation, Animation::Static(s) if s == v)
}

#[must_use]
pub fn beyond_a_text_layer(a: &TextAnimator) -> bool {
    let s = &a.selector;
    let zero = [
        &a.position_z,
        &a.rotation_x,
        &a.rotation_y,
        &a.box_opacity,
        &a.skew,
        &a.tracking,
        &a.blur,
        &a.character_offset,
    ];
    let shape = matches!(
        s.shape,
        SelectorShape::Smooth | SelectorShape::Bounce | SelectorShape::Custom
    );
    !a.selectors.is_empty()
        || a.follow.is_some()
        || !a.axes.is_empty()
        || s.kind != SelectorKind::Range
        || s.mode != SelectorMode::Range
        || s.invert
        || s.randomize
        || shape
        || zero.iter().any(|p| !still(p, 0.0))
}
