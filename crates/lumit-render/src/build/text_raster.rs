use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::fx::laid::{measured_from_the_middle, Laid};
use lumit_core::mask::MaskPolyline;
use lumit_core::model::{Composition, Document, Layer, LinearColour, TextDocument};
use lumit_core::text::{GlyphXform, ParagraphStyle, TextStyle};
use lumit_text::window::Window;
use lumit_text::TextBlock;

use super::kept_raster::Lifted;
use super::raster_scale::Seen;
use super::region::{self, Region, Sight};
use crate::extrude::name_of;

struct Words {
    line: String,
    size: f32,
    fill: LinearColour,
    style: TextStyle,
    paragraph: ParagraphStyle,
    boxed: bool,
    xforms: Vec<GlyphXform>,
    grow: [u32; 4],
}

impl Words {
    fn block(&self) -> TextBlock<'_> {
        TextBlock {
            text: &self.line,
            size: self.size,
            fill: self.fill,
            style: &self.style,
            paragraph: &self.paragraph,
            boxed: self.boxed,
        }
    }

    fn needs_depth(&self) -> bool {
        let dim = |on: bool, c| on && lumit_core::shape::ink::needs_depth(c, 1.0);
        dim(self.style.fill_on, self.fill) || dim(self.style.stroke_on, self.style.stroke)
    }

    fn sum_up(&self, h: &mut blake3::Hasher) {
        h.update(&(self.xforms.len() as u64).to_le_bytes());
        h.update(&self.block().key_bytes());
        for x in &self.xforms {
            h.update(&x.key_bytes());
        }
        for g in self.grow {
            h.update(&g.to_le_bytes());
        }
    }

    fn box_of(&self, spine: Option<&Spine>) -> (u32, u32) {
        match spine {
            Some(spine) => lumit_text::path_box(&spine.path, self.size),
            None => own_box(&self.block(), !self.xforms.is_empty(), None).0,
        }
    }
}

struct Spine {
    path: MaskPolyline,
    offset: f32,
}

struct TextArt {
    words: Vec<Words>,
    fade: f32,
    spine: Option<Spine>,
    region: Region,
    natural: (f32, f32),
    origin: (f32, f32),
    deep: bool,
    laid: Laid,
}

impl TextArt {
    fn name(&self) -> u128 {
        let mut h = blake3::Hasher::new();
        h.update(b"text/3/");
        h.update(&lumit_text::fonts::epoch().to_le_bytes());
        for words in &self.words {
            words.sum_up(&mut h);
        }
        h.update(&self.fade.to_le_bytes());
        h.update(&[u8::from(self.deep)]);
        if let Some(spine) = &self.spine {
            hash_spine(&mut h, &spine.path, spine.offset);
        }
        let Region {
            part, size, scale, ..
        } = self.region;
        for v in part.into_iter().chain([scale]) {
            h.update(&v.to_le_bytes());
        }
        h.update(&size.0.to_le_bytes());
        h.update(&size.1.to_le_bytes());
        name_of(&h)
    }

    fn make(&self) -> Vec<u8> {
        let Region {
            part, size, scale, ..
        } = self.region;
        let window = Window {
            scale,
            corner: (part[0], part[1]),
            size,
        };
        let along = self.spine.as_ref().map(|s| (&s.path, s.offset));
        let mut drawn = self.words.iter().map(|words| {
            let (block, grow) = (words.block(), words.grow);
            lumit_text::window::rasterise(&block, &words.xforms, along, grow, &window, self.deep)
        });
        let first = drawn.next().unwrap_or_default();
        match drawn.next() {
            Some(other) => lumit_text::blend::crossfade(first, &other, self.fade, self.deep),
            None => first,
        }
    }

    fn later(self) -> Lifted {
        let name = self.name();
        let (w, h) = self.region.size;
        let (natural, origin) = (self.natural, self.origin);
        let laid = self.laid;
        let format = super::kept_raster::depth(self.deep);
        let make = move || crate::draw::pixels::Raster::Bytes(Arc::new(self.make()));
        let bytes = super::kept_raster::generated(name, make);
        (((bytes, w, h, natural), Some(name)), origin, format, laid)
    }
}

fn hash_spine(h: &mut blake3::Hasher, path: &MaskPolyline, offset: f32) {
    h.update(b"spine/");
    h.update(&offset.to_le_bytes());
    h.update(&[u8::from(path.closed)]);
    h.update(&(path.points.len() as u64).to_le_bytes());
    for p in &path.points {
        h.update(&p[0].to_le_bytes());
        h.update(&p[1].to_le_bytes());
    }
    for a in &path.arc {
        h.update(&a.to_le_bytes());
    }
}

const BOXES: usize = 4096;

type OwnBox = ((u32, u32), [u32; 4]);

fn own_box(block: &TextBlock<'_>, animated: bool, spine: Option<&Spine>) -> OwnBox {
    thread_local! {
        static SEEN: std::cell::RefCell<std::collections::HashMap<u128, OwnBox>> =
            std::cell::RefCell::default();
    }
    let mut h = blake3::Hasher::new();
    h.update(&lumit_text::fonts::epoch().to_le_bytes());
    h.update(&[u8::from(animated)]);
    h.update(&block.key_bytes());
    if let Some(spine) = spine {
        hash_spine(&mut h, &spine.path, spine.offset);
    }
    let name = name_of(&h);
    if let Some(seen) = SEEN.with_borrow(|seen| seen.get(&name).copied()) {
        return seen;
    }
    let own = match spine {
        Some(Spine { path, offset }) => (
            lumit_text::path_box(path, block.size),
            lumit_text::animated::along(block, &[], path, *offset),
        ),
        None => {
            let laid = lumit_text::layout(block, animated);
            let reach = match animated {
                true => [0; 4],
                false => lumit_text::animated::overhang(block, &[]),
            };
            ((laid.width, laid.height), reach)
        }
    };
    SEEN.with_borrow_mut(|seen| {
        if seen.len() >= BOXES {
            seen.clear();
        }
        seen.insert(name, own);
    });
    own
}

fn from_the_middle(effect: &lumit_core::model::EffectInstance) -> bool {
    effect.enabled && measured_from_the_middle(&effect.effect.match_name)
}

type LaidAt<'a> = (
    &'a Arc<Document>,
    &'a Composition,
    &'a Layer,
    &'a TextDocument,
    (f64, f64),
);

fn set(
    (doc, comp, layer, document, times): LaidAt<'_>,
    line: &str,
    spoken: &[lumit_core::text::SpokenWord],
    spine: Option<&Spine>,
) -> Words {
    let xforms = lumit_core::text::ports::layer_glyph_xforms(
        doc, comp, layer, document, line, times, spoken,
    );
    let line = lumit_core::text::offset_text(line, &xforms).unwrap_or_else(|| line.to_owned());
    let block = TextBlock::of(document, &line);
    let grow = match spine {
        _ if xforms.is_empty() => own_box(&block, false, spine).1,
        Some(Spine { path, offset }) => lumit_text::animated::along(&block, &xforms, path, *offset),
        None => lumit_text::animated::overhang(&block, &xforms),
    };
    let (size, fill, boxed) = (block.size, block.fill, block.boxed);
    Words {
        line,
        size,
        fill,
        style: (*document.style).clone(),
        paragraph: document.paragraph.clone(),
        boxed,
        xforms,
        grow,
    }
}

pub(super) fn text(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    document: &TextDocument,
    (lt, t_comp): (f64, f64),
    context: &Arc<ExpressionContext>,
    (seen, readers): (&Seen, &region::Readers),
) -> Lifted {
    let (line, spoken, moved) = lumit_core::captions::show::spoken(document, context.clone());
    let spine = document
        .path
        .map(|id| lumit_core::mask::mask_path_at(&layer.masks, Some(id), false, lt))
        .filter(|p| !p.is_empty())
        .map(|path| Spine {
            path,
            offset: document.path_offset.value_at(lt) as f32,
        });
    let at = (doc, comp, layer, document, (context.comp_time, t_comp));
    let mut words = vec![set(at, &line, &spoken, spine.as_ref())];
    let (mut fade, mut miss) = (0.0, 0.0);
    if let Some((other, weight)) = document.resolved_blend(context) {
        let mut under = set(at, &other, &[], spine.as_ref());
        let most = std::array::from_fn(|i| words[0].grow[i].max(under.grow[i]));
        let side = |line: &str| lumit_core::captions::show::typed_side(document, line)[0];
        let apart = side(&other) - side(&line);
        let pad = |by: f64| {
            let mut grow: [u32; 4] = most;
            grow[0] += by.round().max(0.0) as u32;
            grow
        };
        (words[0].grow, under.grow) = (pad(-apart), pad(apart));
        words.push(under);
        (fade, miss) = (weight, (apart.round() - apart) as f32 * weight);
    }
    let fill = layer.shaded(document.fill, &|p| {
        p.value_at_with_context(lt, context.clone())
    });
    for one in &mut words {
        one.fill = fill;
    }
    if layer.effects.iter().any(from_the_middle) {
        let [left, top, right, bottom] = words[0].grow;
        let more = [(left, right), (top, bottom), (right, left), (bottom, top)];
        for (side, (grown, other)) in more.into_iter().enumerate() {
            for one in &mut words {
                one.grow[side] += other.saturating_sub(grown);
            }
        }
    }
    let whole = box_around(&words, spine.as_ref());
    let natural = (f64::from(whole.0), f64::from(whole.1));
    let [left, top, ..] = words[0].grow;
    let [aside, down] = moved.map(|by| by as f32);
    let shift = (left as f32 + miss - aside, top as f32 - down);
    let sight = region::seen_part((comp, layer), t_comp, context, seen, (natural, shift));
    let framed = region::reach((comp, layer), lt, context, (seen, readers))
        .and_then(|reach| region::frame(&sight, natural, &reach));
    let region = framed.unwrap_or_else(|| whole_region(&mut words, spine.as_ref(), whole, &sight));
    let [x0, y0, x1, y1] = region.part;
    let [left, top, right, bottom] = words[0].grow;
    let whole = box_around(&words, spine.as_ref());
    let laid = laid_in(&region, [left, top], [right, bottom], whole);
    let art = TextArt {
        deep: words.iter().any(Words::needs_depth),
        words,
        fade,
        spine,
        natural: ((x1 - x0) as f32, (y1 - y0) as f32),
        origin: (left as f32 - x0 as f32 + miss, top as f32 - y0 as f32),
        region,
        laid,
    };
    art.later()
}

fn laid_in(region: &Region, before: [u32; 2], after: [u32; 2], whole: (u32, u32)) -> Laid {
    let [x0, y0, x1, y1] = region.part;
    let all =
        x0 < 1.0 && y0 < 1.0 && x1 > f64::from(whole.0) - 1.0 && y1 > f64::from(whole.1) - 1.0;
    let texels = |grown: [u32; 2]| match all {
        true => grown.map(|n| (f64::from(n) * region.scale).round() as u32),
        false => [0; 2],
    };
    Laid {
        corner: region.corner,
        inset: texels(before),
        past: texels(after),
    }
}

fn box_around(words: &[Words], spine: Option<&Spine>) -> (u32, u32) {
    words.iter().fold((1u32, 1u32), |size, words| {
        let (w, h) = words.box_of(spine);
        let [left, top, right, bottom] = words.grow;
        (size.0.max(w + left + right), size.1.max(h + top + bottom))
    })
}

fn whole_region(
    words: &mut [Words],
    spine: Option<&Spine>,
    whole: (u32, u32),
    sight: &Sight,
) -> Region {
    let natural = (f64::from(whole.0), f64::from(whole.1));
    let shown = f64::from(sight.shown) * f64::from(crate::plan::draft_scale().unwrap_or(1.0));
    let scale = shown.clamp(1.0, region::whole_scale(f32::MAX, natural).max(1.0));
    for one in words.iter_mut() {
        one.grow = lumit_text::animated::trimmed(one.grow, one.box_of(spine), scale as f32);
    }
    let (w, h) = box_around(words, spine);
    let across = |n: u32| (f64::from(n) * scale).round().max(1.0);
    let size = (across(w), across(h));
    Region {
        part: [0.0, 0.0, size.0 / scale, size.1 / scale],
        size: (size.0 as u32, size.1 as u32),
        scale,
        corner: [0, 0],
    }
}
