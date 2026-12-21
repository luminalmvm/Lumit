use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::mask::MaskPolyline;
use lumit_core::model::{Composition, Document, Layer, LinearColour, TextDocument};
use lumit_core::text::{GlyphXform, ParagraphStyle, TextStyle};
use lumit_text::window::Window;
use lumit_text::TextBlock;

use super::kept_raster::{held, kept, KeptRaster, LayerRaster, Lifted};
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
            None => own_box(&self.block(), !self.xforms.is_empty()),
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
}

impl TextArt {
    fn name(&self) -> u128 {
        let mut h = blake3::Hasher::new();
        h.update(b"text/window/1/");
        h.update(&lumit_text::fonts::epoch().to_le_bytes());
        for words in &self.words {
            words.sum_up(&mut h);
        }
        h.update(&self.fade.to_le_bytes());
        if let Some(spine) = &self.spine {
            hash_spine(&mut h, &spine.path, spine.offset);
        }
        let Region { part, size, scale } = self.region;
        for v in part.into_iter().chain([scale]) {
            h.update(&v.to_le_bytes());
        }
        h.update(&size.0.to_le_bytes());
        h.update(&size.1.to_le_bytes());
        name_of(&h)
    }

    fn make(&self) -> Vec<u8> {
        let Region { part, size, scale } = self.region;
        let window = Window {
            scale,
            corner: (part[0], part[1]),
            size,
        };
        let along = self.spine.as_ref().map(|s| (&s.path, s.offset));
        let mut drawn = self.words.iter().map(|words| {
            let (block, grow) = (words.block(), words.grow);
            lumit_text::window::rasterise(&block, &words.xforms, along, grow, &window)
        });
        let first = drawn.next().unwrap_or_default();
        match drawn.next() {
            Some(other) => lumit_text::blend::crossfade_bytes(first, &other, self.fade),
            None => first,
        }
    }

    fn later(self) -> Lifted {
        let name = self.name();
        let (w, h) = self.region.size;
        let (natural, origin) = (self.natural, self.origin);
        let raster = move || KeptRaster {
            rgba: Arc::new(self.make()),
            w,
            h,
            natural,
            origin,
        };
        let make = move || held(name).unwrap_or_else(|| Arc::clone(&kept(name, &raster).rgba));
        let bytes = crate::draw::Bytes::raster(name, held(name), Box::new(make));
        (((bytes, w, h, natural), Some(name)), origin)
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

fn own_box(block: &TextBlock<'_>, animated: bool) -> (u32, u32) {
    thread_local! {
        static SEEN: std::cell::RefCell<std::collections::HashMap<u128, (u32, u32)>> =
            std::cell::RefCell::default();
    }
    let mut h = blake3::Hasher::new();
    h.update(&lumit_text::fonts::epoch().to_le_bytes());
    h.update(&[u8::from(animated)]);
    h.update(&block.key_bytes());
    let name = name_of(&h);
    if let Some(size) = SEEN.with_borrow(|seen| seen.get(&name).copied()) {
        return size;
    }
    let laid = lumit_text::layout(block, animated);
    SEEN.with_borrow_mut(|seen| {
        if seen.len() >= BOXES {
            seen.clear();
        }
        seen.insert(name, (laid.width, laid.height));
    });
    (laid.width, laid.height)
}

type LaidAt<'a> = (
    &'a Arc<Document>,
    &'a Composition,
    &'a Layer,
    &'a TextDocument,
    f64,
);

fn set(
    (doc, comp, layer, document, t_comp): LaidAt<'_>,
    line: &str,
    spoken: &[lumit_core::text::SpokenWord],
    spine: Option<&Spine>,
) -> Words {
    let xforms = lumit_core::text::ports::layer_glyph_xforms(
        doc, comp, layer, document, line, t_comp, spoken,
    );
    let line = lumit_core::text::offset_text(line, &xforms).unwrap_or_else(|| line.to_owned());
    let block = TextBlock::of(document, &line);
    let grow = match spine {
        Some(_) => [0; 4],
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
    seen: &Seen,
) -> Lifted {
    let (line, spoken, _) = lumit_core::captions::show::spoken(document, context.clone());
    let spine = document
        .path
        .map(|id| lumit_core::mask::mask_path_at(&layer.masks, Some(id), false, lt))
        .filter(|p| !p.is_empty())
        .map(|path| Spine {
            path,
            offset: document.path_offset.value_at(lt) as f32,
        });
    let at = (doc, comp, layer, document, t_comp);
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
    let whole = words.iter().fold((1u32, 1u32), |size, words| {
        let (w, h) = words.box_of(spine.as_ref());
        let [left, top, right, bottom] = words.grow;
        (size.0.max(w + left + right), size.1.max(h + top + bottom))
    });
    let natural = (f64::from(whole.0), f64::from(whole.1));
    let sight = region::seen_part((comp, layer), t_comp, context, seen, natural);
    let framed = region::reach((comp, layer), lt, context)
        .and_then(|reach| region::frame(&sight, natural, reach));
    let Some(region) = framed else {
        return drawn_whole(words, spine, (fade, miss), whole, &sight);
    };
    let [x0, y0, x1, y1] = region.part;
    let [left, top, ..] = words[0].grow;
    let art = TextArt {
        words,
        fade,
        spine,
        natural: ((x1 - x0) as f32, (y1 - y0) as f32),
        origin: (left as f32 - x0 as f32 + miss, top as f32 - y0 as f32),
        region,
    };
    art.later()
}

fn drawn_whole(
    mut words: Vec<Words>,
    spine: Option<Spine>,
    (fade, miss): (f32, f32),
    whole: (u32, u32),
    sight: &Sight,
) -> Lifted {
    let natural = (f64::from(whole.0), f64::from(whole.1));
    let shown = f64::from(sight.shown) * f64::from(crate::plan::draft_scale().unwrap_or(1.0));
    let zoom = shown
        .clamp(1.0, region::whole_scale(f32::MAX, natural).max(1.0))
        .max(1.0) as f32;
    if spine.is_none() {
        for one in &mut words {
            one.grow = lumit_text::animated::trimmed(one.grow, one.box_of(None), zoom);
        }
    }
    let mut h = blake3::Hasher::new();
    h.update(b"text/2/");
    h.update(&lumit_text::fonts::epoch().to_le_bytes());
    h.update(&zoom.to_le_bytes());
    h.update(&fade.to_le_bytes());
    for one in &words {
        one.sum_up(&mut h);
    }
    if let Some(spine) = &spine {
        hash_spine(&mut h, &spine.path, spine.offset);
    }
    let name = name_of(&h);
    let r = kept(name, || {
        let draw = |one: &Words| match &spine {
            Some(Spine { path, offset }) => {
                let (w, h) = one.box_of(spine.as_ref());
                let (block, x) = (one.block(), &one.xforms);
                let r = lumit_text::rasterise_along_at(&block, path, *offset, w, h, x, zoom);
                (r, (w.max(1), h.max(1)))
            }
            None => lumit_text::rasterise_at(&one.block(), &one.xforms, zoom, one.grow),
        };
        let grow = words.first().map_or([0; 4], |w| w.grow);
        let mut drawn = words.iter().map(draw);
        let (mut r, mut natural) = drawn
            .next()
            .unwrap_or_else(|| (lumit_text::RasterText::clear(), (1, 1)));
        if let Some((other, size)) = drawn.next() {
            r = lumit_text::blend::crossfade(&r, &other, fade);
            natural = (natural.0.max(size.0), natural.1.max(size.1));
        }
        KeptRaster {
            rgba: Arc::new(r.rgba),
            w: r.width,
            h: r.height,
            natural: (natural.0 as f32, natural.1 as f32),
            origin: (grow[0] as f32, grow[1] as f32),
        }
    });
    let raster: LayerRaster = (Arc::clone(&r.rgba).into(), r.w, r.h, r.natural);
    ((raster, Some(name)), (r.origin.0 + miss, r.origin.1))
}
