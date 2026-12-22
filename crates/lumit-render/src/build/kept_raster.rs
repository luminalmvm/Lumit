//! A Text or Shape layer's own picture, rasterised, and a solid's.
//!
//! Each is kept while what it is made from is the same, so a layer that does
//! not change is rasterised once rather than on every build. The name is made
//! from the evaluated inputs, never from the document and the time, so an
//! expression or a keyframe that changes the picture changes the name too.
//! The shelf is its own, made like the meshes': 256 MB at most, trimmed under
//! pressure, charged to the governor, and never locked while a raster is made.

use std::borrow::Cow;
use std::sync::Arc;

use lumit_cache::ByteSized;
use lumit_core::expression::ExpressionContext;
use lumit_core::mask::{BezierPath, Mask, MaskPolyline};
use lumit_core::model::{Composition, Document, Layer, LinearColour, TextDocument};
use lumit_core::paint::PaintStroke;
use lumit_core::shape::modifier::ShapeEntry;
use lumit_core::text::GlyphXform;
use lumit_gpu::composite::MbSample;

use crate::extrude::{name_of, Kept, Shelf};
use crate::placement::world_placement;

use super::raster_scale::Seen;
use super::SHAPE_RASTER_PIXELS;

pub(super) type LayerRaster = (crate::draw::Bytes, u32, u32, (f32, f32));

type Lifted = ((LayerRaster, Option<u128>), (f32, f32));

pub(crate) const RASTER_BYTES: usize = 256 << 20;

pub(crate) const PLANNED_BYTES: u64 = 1 << 30;

pub(crate) static RASTERS: Shelf<KeptRaster> = std::sync::Mutex::new(None);

/// One kept raster. A mask or a stroke copies it before writing, so the kept
/// bytes are never changed.
pub(crate) struct KeptRaster {
    rgba: Arc<Vec<u8>>,
    w: u32,
    h: u32,
    natural: (f32, f32),
    /// How far up and left of the layer's corner the raster starts, for
    /// animated letters thrown further than their room.
    origin: (f32, f32),
}

impl ByteSized for Kept<KeptRaster> {
    fn byte_size(&self) -> usize {
        self.0.rgba.len() + 24
    }
}

fn widest_zoom(w: f64, h: f64) -> f64 {
    f64::from(lumit_core::largest_picture::card()) / w.max(h).max(1.0)
}

type Index<T> = std::sync::Mutex<Option<std::collections::HashMap<u128, T>>>;

type Held = (std::sync::Weak<Vec<u8>>, u32, u32, (f32, f32), (f32, f32));

static HELD: Index<Held> = std::sync::Mutex::new(None);

static LATER: Index<std::sync::Weak<crate::draw::Later>> = std::sync::Mutex::new(None);

const HELD_NAMES: usize = 4096;

fn find<T, R>(index: &Index<T>, name: u128, read: impl FnOnce(&T) -> Option<R>) -> Option<R> {
    index.lock().ok()?.as_ref()?.get(&name).and_then(read)
}

fn file<T>(index: &Index<T>, name: u128, entry: T, alive: impl Fn(&T) -> bool) {
    let Ok(mut index) = index.lock() else {
        return;
    };
    let index = index.get_or_insert_with(Default::default);
    if index.len() >= HELD_NAMES {
        index.retain(|_, entry| alive(entry));
    }
    if index.len() >= HELD_NAMES {
        index.clear();
    }
    index.insert(name, entry);
}

fn kept(name: u128, make: impl FnOnce() -> KeptRaster) -> Arc<KeptRaster> {
    crate::extrude::kept(&RASTERS, RASTER_BYTES, name, || {
        still_held(name).unwrap_or_else(|| {
            let made = make();
            let rgba = Arc::downgrade(&made.rgba);
            let entry = (rgba, made.w, made.h, made.natural, made.origin);
            file(&HELD, name, entry, |held| held.0.strong_count() > 0);
            made
        })
    })
}

pub(super) fn later_held(name: u128) -> Option<crate::draw::Bytes> {
    find(&LATER, name, crate::draw::Bytes::upgrade)
}

pub(super) fn file_later(name: u128, later: crate::draw::Bytes) -> crate::draw::Bytes {
    let alive = |held: &std::sync::Weak<crate::draw::Later>| held.strong_count() > 0;
    file(&LATER, name, later.downgrade(), alive);
    later
}

pub(super) fn kept_stamp(
    name: u128,
    (w, h, natural): (u32, u32, (f32, f32)),
    make: impl FnOnce() -> Arc<Vec<u8>>,
) -> Arc<Vec<u8>> {
    let made = kept(name, || KeptRaster {
        rgba: make(),
        w,
        h,
        natural,
        origin: (0.0, 0.0),
    });
    Arc::clone(&made.rgba)
}

fn still_held(name: u128) -> Option<KeptRaster> {
    find(&HELD, name, |(rgba, w, h, natural, origin)| {
        Some(KeptRaster {
            rgba: rgba.upgrade()?,
            w: *w,
            h: *h,
            natural: *natural,
            origin: *origin,
        })
    })
}

pub(super) fn solid(colour: LinearColour, w: u32, h: u32, plain: bool) -> LayerRaster {
    let size = |n: u32| match crate::plan::draft_scale() {
        Some(scale) => (n as f32 * scale).ceil().max(1.0) as u32,
        None => n,
    };
    let (tw, th) = if plain { (8, 8) } else { (size(w), size(h)) };
    let natural = (w as f32, h as f32);
    let mut h = blake3::Hasher::new();
    h.update(b"solid/1/");
    for ch in colour.0 {
        h.update(&ch.to_le_bytes());
    }
    h.update(&tw.to_le_bytes());
    h.update(&th.to_le_bytes());
    let raster = kept(name_of(&h), || KeptRaster {
        rgba: Arc::new(lumit_core::pixels::px_tile(
            &lumit_core::pixels::solid_rgba(colour),
            tw,
            th,
        )),
        w: tw,
        h: th,
        natural: (tw as f32, th as f32),
        origin: (0.0, 0.0),
    });
    (Arc::clone(&raster.rgba).into(), tw, th, natural)
}

/// The name of a Text layer's raster: what the block holds, what each letter
/// is asked to do, the path it runs along and how far along it, the zoom it
/// is drawn at, the box it is drawn into and how far it grows, and the fonts
/// in force.
fn text_name(
    block: &lumit_text::TextBlock<'_>,
    xforms: &[GlyphXform],
    spine: Option<&MaskPolyline>,
    offset: f32,
    (zoom, own, grow): (f32, (u32, u32), [u32; 4]),
) -> u128 {
    let mut h = blake3::Hasher::new();
    h.update(b"text/1/");
    h.update(&lumit_text::fonts::epoch().to_le_bytes());
    h.update(&zoom.to_le_bytes());
    h.update(&own.0.to_le_bytes());
    h.update(&own.1.to_le_bytes());
    // Only a grown box names it, so every other raster keeps its name.
    if grow != [0; 4] {
        h.update(b"grow/");
        for g in grow {
            h.update(&g.to_le_bytes());
        }
    }
    h.update(&block.key_bytes());
    h.update(&(xforms.len() as u64).to_le_bytes());
    for x in xforms {
        h.update(&x.key_bytes());
    }
    if let Some(path) = spine {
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
    name_of(&h)
}

/// The name of a Shape layer's raster: the art as it stands at this time, the
/// raster size and the box it fills, the time `at` for art that still moves,
/// and whether its gradients mix in display. `None` when the art will not
/// serialise, and then nothing is kept.
fn shape_name(
    contents: &[u8],
    (w, h): (u32, u32),
    bounds: [f64; 4],
    at: Option<f64>,
    (display, project): (bool, u32),
) -> u128 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"shape/1/");
    hasher.update(contents);
    if let Some(lt) = at {
        hasher.update(&lt.to_le_bytes());
    }
    if display {
        hasher.update(b"display/");
    }
    if project != lumit_core::oklab::RGB {
        hasher.update(&project.to_le_bytes());
    }
    hasher.update(&w.to_le_bytes());
    hasher.update(&h.to_le_bytes());
    for b in bounds {
        hasher.update(&b.to_le_bytes());
    }
    name_of(&hasher)
}

/// Whether art that `contents_at` handed back as it was still moves: a keyed
/// path, or a number keyed or driven by an expression, which it leaves when
/// the frozen art will not read back (an expression giving NaN).
fn still_moves(contents: &[ShapeEntry]) -> bool {
    use serde_json::Value;
    fn moves(v: &Value) -> bool {
        match v {
            Value::Object(map) => map.iter().any(|(k, v)| match k.as_str() {
                "animation" => v.as_object().is_some_and(|a| !a.contains_key("Static")),
                _ => moves(v),
            }),
            Value::Array(list) => list.iter().any(moves),
            _ => false,
        }
    }
    let items = lumit_core::shape::modifier::items(contents);
    items.iter().any(|item| item.path_is_animated())
        || serde_json::to_value(contents).map_or(true, |v| moves(&v))
}

pub(super) fn text(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    document: &TextDocument,
    (lt, t_comp): (f64, f64),
    context: &Arc<ExpressionContext>,
    seen: &Seen,
) -> ((LayerRaster, Option<u128>), (f32, f32)) {
    // The words at *this* layer time — a plain document hands back
    // what was typed; an expression-driven one is evaluated here,
    // which is what makes a caption able to print a live value.

    let (line, spoken, _) = lumit_core::captions::show::spoken(document, context.clone());
    // **Text on a path**. The named mask's own flattened
    // curve, read through the carriage every path-walking effect
    // reads — so the glyphs and a Stroke on the same mask
    // agree about where the curve is. A layer whose row names
    // nothing, or a mask since deleted, flattens to an empty
    // polyline and the line lays straight: refuse calmly, never
    // an empty layer (docs/14 §4).
    let spine = document
        .path
        .map(|id| lumit_core::mask::mask_path_at(&layer.masks, Some(id), false, lt))
        .filter(|p| !p.is_empty());
    let offset = document.path_offset.value_at(lt) as f32;
    // **Continuously rasterised**, as a shape layer is: the words
    // are drawn as large as the layer and its parents show them,
    // a collapsed precomp and the camera included, so a small text
    // scaled up never blurs. The placement keeps the layer's own
    // size, and a raster too big to hold is drawn at the most it
    // can be.
    let world = world_placement(comp, layer, t_comp, context.clone());
    let spine = spine.as_ref();
    let at = (doc, comp, layer, document, t_comp, spine, (seen, world));
    let mut offset_words = None;
    let words = laid(at, &line, &spoken, &mut offset_words);
    let Some((other, w)) = document.resolved_blend(context) else {
        let name = text_name(
            &words.block,
            &words.xforms,
            spine,
            offset,
            (words.zoom, words.own, words.grow),
        );
        let r = kept(name, || {
            let drawn = draw(&words, spine, offset, words.zoom, words.grow);
            kept_of(drawn, words.grow)
        });
        let raster = (Arc::clone(&r.rgba).into(), r.w, r.h, r.natural);
        return ((raster, Some(name)), r.origin);
    };
    // **A fade between keyed words**: each word laid out and drawn on its
    // own, at the same zoom, padded on the left to sit on its own side, then
    // mixed. The part pixel the padding misses rides on the fainter word.
    // Named by both and the weight, so no frame of the fade serves another.
    let mut offset_fade = None;
    let fade = laid(at, &other, &[], &mut offset_fade);
    let zoom = words.zoom.min(fade.zoom);
    let wider = (words.own.0.max(fade.own.0), words.own.1.max(fade.own.1));
    let most = std::array::from_fn(|i| words.grow[i].max(fade.grow[i]));
    let grow = lumit_text::animated::trimmed(most, wider, zoom);
    let side = |line: &str| lumit_core::captions::show::typed_side(document, line)[0];
    let apart = side(&other) - side(&line);
    let pad = |by: f64| {
        let mut g = grow;
        g[0] += by.round().max(0.0) as u32;
        g
    };
    let grows = [pad(-apart), pad(apart)];
    let mut h = blake3::Hasher::new();
    h.update(b"text/fade/2/");
    for (one, grow) in [&words, &fade].into_iter().zip(grows) {
        let name = text_name(
            &one.block,
            &one.xforms,
            spine,
            offset,
            (zoom, one.own, grow),
        );
        h.update(&name.to_le_bytes());
    }
    h.update(&w.to_le_bytes());
    let name = name_of(&h);
    let r = kept(name, || {
        let (a, a_natural) = draw(&words, spine, offset, zoom, grows[0]);
        let (b, b_natural) = draw(&fade, spine, offset, zoom, grows[1]);
        let mixed = lumit_text::blend::crossfade(&a, &b, w);
        let natural = (a_natural.0.max(b_natural.0), a_natural.1.max(b_natural.1));
        kept_of((mixed, natural), grows[0])
    });
    let raster = (Arc::clone(&r.rgba).into(), r.w, r.h, r.natural);
    let miss = (apart.round() - apart) as f32 * w;
    ((raster, Some(name)), (r.origin.0 + miss, r.origin.1))
}

/// What one set of words is laid out from: the document and layer, the comp
/// time, the path, and where the layer is seen and placed.
type LaidAt<'a> = (
    &'a Arc<Document>,
    &'a Composition,
    &'a Layer,
    &'a TextDocument,
    f64,
    Option<&'a MaskPolyline>,
    (&'a Seen, [[f32; 4]; 4]),
);

/// One set of words laid out: the block, what each letter is asked to do, the
/// zoom it can be drawn at, the box it is drawn into and how far it grows.
struct Laid<'a> {
    block: lumit_text::TextBlock<'a>,
    xforms: Vec<GlyphXform>,
    zoom: f32,
    own: (u32, u32),
    grow: [u32; 4],
}

/// `line` laid out as the layer's words.
fn laid<'a>(
    (doc, comp, layer, document, t_comp, spine, (seen, world)): LaidAt<'a>,
    line: &'a str,
    spoken: &[lumit_core::text::SpokenWord],
    offset_line: &'a mut Option<String>,
) -> Laid<'a> {
    // **The letters move separately**. What each one is
    // asked to do is worked out here, from the animators' own
    // keyframed numbers at this layer time; a layer with none hands
    // back an empty list and the rasteriser takes the path it
    // always took, byte for byte.
    let xforms = lumit_core::text::ports::layer_glyph_xforms(
        doc, comp, layer, document, line, t_comp, spoken,
    );
    // Character offset sets a reached letter as another character.
    let line: &'a str = match lumit_core::text::offset_text(line, &xforms) {
        Some(other) => offset_line.insert(other).as_str(),
        None => line,
    };
    let block = lumit_text::TextBlock::of(document, line);
    let three_d = layer.switches.three_d;
    let flat = seen.flat(world);
    let room = |w: u32, h: u32| {
        (SHAPE_RASTER_PIXELS / (f64::from(w.max(1)) * f64::from(h.max(1))))
            .sqrt()
            .max(1.0)
    };
    // Animated letters thrown further than the room round the words grow the
    // box that far, so they are not clipped.
    let reach = match spine {
        Some(_) => [0; 4],
        None => lumit_text::animated::overhang(&block, &xforms),
    };
    // The zoom it is drawn at, the box it is drawn into and how far it grows.
    // Shown at its own size or smaller and not grown, the layer is drawn as it
    // always was, without laying it out twice, and the box is the raster's own.
    // What the camera magnifies depends on the box, so a layer it sees is
    // always laid out.
    let boxed = |(w, h): (u32, u32)| {
        let shown = seen.scale(world, three_d, (f64::from(w), f64::from(h)));
        shown * crate::plan::draft_scale().unwrap_or(1.0)
    };
    let (zoom, own, grow) = match spine {
        Some(path) => {
            let (w, h) = lumit_text::path_box(path, document.size as f32);
            let zoom = f64::from(boxed((w, h)))
                .clamp(1.0, room(w, h))
                .min(widest_zoom(f64::from(w), f64::from(h))) as f32;
            (zoom, (w, h), reach)
        }
        None if flat <= 1.0 && reach == [0; 4] && !seen.camera_sees(three_d) => {
            (1.0, (0, 0), reach)
        }
        None => {
            let laid = lumit_text::layout(&block, !xforms.is_empty());
            let own = (laid.width, laid.height);
            let [l, t, r, b] = reach;
            let (w, h) = (own.0.saturating_add(l + r), own.1.saturating_add(t + b));
            let zoom = f64::from(boxed(own))
                .clamp(1.0, room(w, h))
                .min(widest_zoom(f64::from(w), f64::from(h))) as f32;
            (zoom, own, lumit_text::animated::trimmed(reach, own, zoom))
        }
    };
    Laid {
        block,
        xforms,
        zoom,
        own,
        grow,
    }
}

/// Laid-out words drawn at `zoom`, grown by `grow`, and the layer's own size.
fn draw(
    words: &Laid<'_>,
    spine: Option<&MaskPolyline>,
    offset: f32,
    zoom: f32,
    grow: [u32; 4],
) -> (lumit_text::RasterText, (u32, u32)) {
    let (block, xforms) = (&words.block, &words.xforms);
    match spine {
        Some(path) => {
            let (w, h) = words.own;
            let r = lumit_text::rasterise_along_at(block, path, offset, w, h, xforms, zoom);
            (r, (w.max(1), h.max(1)))
        }
        None => lumit_text::rasterise_at(block, xforms, zoom, grow),
    }
}

fn kept_of((r, natural): (lumit_text::RasterText, (u32, u32)), grow: [u32; 4]) -> KeptRaster {
    KeptRaster {
        rgba: Arc::new(r.rgba),
        w: r.width,
        h: r.height,
        natural: (natural.0 as f32, natural.1 as f32),
        origin: (grow[0] as f32, grow[1] as f32),
    }
}

thread_local! {
    static LIVE: std::cell::RefCell<std::collections::HashMap<u128, std::sync::Weak<Vec<u8>>>> =
        std::cell::RefCell::default();
}

fn live(name: u128) -> Option<Arc<Vec<u8>>> {
    LIVE.with_borrow(|live| live.get(&name).and_then(std::sync::Weak::upgrade))
}

fn live_shape(name: u128, make: impl FnOnce() -> Vec<u8>) -> Arc<Vec<u8>> {
    if let Some(rgba) = live(name) {
        return rgba;
    }
    let rgba = Arc::new(make());
    remember(name, &rgba);
    rgba
}

pub(crate) fn remember(name: u128, rgba: &Arc<Vec<u8>>) {
    LIVE.with_borrow_mut(|live| {
        if live.len() >= 4096 {
            live.retain(|_, rgba| rgba.strong_count() != 0);
        }
        if live.len() >= 4096 {
            live.clear();
        }
        live.insert(name, Arc::downgrade(rgba));
    });
}

pub(crate) struct ShapeArt<'c> {
    contents: Cow<'c, [ShapeEntry]>,
    ready: Option<Arc<Vec<u8>>>,
    bounds: (f64, f64, f64, f64),
    size: (u32, u32),
    natural: (f32, f32),
    origin: (f32, f32),
    lt: f64,
    mix: (bool, u32),
    name: Option<u128>,
}

impl ShapeArt<'_> {
    fn make(&self) -> Vec<u8> {
        lumit_core::shape::rasterise_contents_in(
            &self.contents,
            self.size.0,
            self.size.1,
            self.bounds,
            self.lt,
            self.mix,
        )
    }

    fn kept(&self, name: u128) -> Arc<KeptRaster> {
        kept(name, || KeptRaster {
            rgba: live_shape(name, || self.make()),
            w: self.size.0,
            h: self.size.1,
            natural: self.natural,
            origin: self.origin,
        })
    }

    pub(crate) fn owned(self) -> Option<ShapeArt<'static>> {
        let name = self.name?;
        let ready = held(name);
        let contents = match ready {
            Some(_) => Vec::new(),
            None => self.contents.into_owned(),
        };
        Some(ShapeArt {
            contents: Cow::Owned(contents),
            ready,
            ..self
        })
    }

    pub(crate) fn name(&self) -> Option<u128> {
        self.name
    }

    pub(crate) fn cost(&self) -> u64 {
        let made = self.ready.is_none();
        u64::from(made) * u64::from(self.size.0) * u64::from(self.size.1) * 4
    }

    pub(crate) fn keep(&self) -> Option<(u128, Arc<Vec<u8>>)> {
        let name = self.name?;
        let rgba = match &self.ready {
            Some(rgba) => Arc::clone(rgba),
            None => Arc::clone(&self.kept(name).rgba),
        };
        Some((name, rgba))
    }
}

impl ShapeArt<'static> {
    fn later(self, name: u128) -> crate::draw::Bytes {
        let ready = self.ready.clone();
        let later = crate::draw::Bytes::raster(
            name,
            ready,
            Box::new(move || held(name).unwrap_or_else(|| Arc::clone(&self.kept(name).rgba))),
        );
        file_later(name, later)
    }
}

fn held(name: u128) -> Option<Arc<Vec<u8>>> {
    if let Some(rgba) = live(name) {
        return Some(rgba);
    }
    let mut slot = RASTERS.lock().ok()?;
    let lru = slot.as_mut()?;
    lru.get(&name).map(|k| Arc::clone(&k.0.rgba))
}

pub(crate) fn planned_shape(
    doc: &Arc<Document>,
    (comp, layer): (&Composition, &Layer),
    contents: &[ShapeEntry],
    t: f64,
    seen: &Seen,
) -> Option<ShapeArt<'static>> {
    let context = Arc::new(ExpressionContext {
        document: Arc::clone(doc),
        layer: Some(layer.id),
        comp: Some(comp.id),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    });
    let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
    shape_art(doc, comp, layer, contents, (lt, t), &context, seen)?.owned()
}

pub(crate) fn shape_art<'c>(
    doc: &lumit_core::model::Document,
    comp: &Composition,
    layer: &Layer,
    contents: &'c [ShapeEntry],
    (lt, t_comp): (f64, f64),
    context: &Arc<ExpressionContext>,
    seen: &Seen,
) -> Option<ShapeArt<'c>> {
    let json = lumit_core::shape::static_json(contents, context);
    let contents = match &json {
        Some(_) => Cow::Borrowed(contents),
        None => lumit_core::shape::contents_at(contents, lt, context),
    };
    let (x0, y0, x1, y1) = lumit_core::shape::contents_bounds(&contents, lt)?;
    let natural_w = (x1 - x0).max(1.0);
    let natural_h = (y1 - y0).max(1.0);
    // The same reduced-resolution rule the other rasterised
    // kinds follow: draw at the working scale, and let the
    // placement matrix carry the natural size.
    //
    // **Continuously rasterised**, as After Effects draws a
    // shape layer: the art is drawn as large as the layer and
    // its parents show it, a collapsed precomp and the camera
    // included, so scaling it up never blurs it. The effects read
    // the raster factor off the texture, so they keep their size.
    let (shown, part) =
        super::region::seen_part((comp, layer), t_comp, context, seen, (natural_w, natural_h));
    let most = (SHAPE_RASTER_PIXELS / (natural_w * natural_h))
        .sqrt()
        .max(1.0);
    let scale = f64::from(crate::plan::draft_scale().unwrap_or_else(crate::plan::output_scale));
    let want = f64::from(shown) * scale;
    let k = want
        .clamp(scale, most)
        .min(widest_zoom(natural_w, natural_h));
    let region = part
        .filter(|_| want > k * (1.0 + 1e-6) && !super::region::whole_only(comp, layer))
        .and_then(|part| super::region::pick(want, part, (natural_w, natural_h)));
    let ((x0, y0, x1, y1), (w, h), natural, origin) = match region {
        Some(r) => {
            let [u0, v0, u1, v1] = r.part;
            (
                (x0 + u0, y0 + v0, x0 + u1, y0 + v1),
                r.size,
                ((u1 - u0) as f32, (v1 - v0) as f32),
                (-u0 as f32, -v0 as f32),
            )
        }
        None => (
            (x0, y0, x1, y1),
            (
                (natural_w * k).round().max(1.0) as u32,
                (natural_h * k).round().max(1.0) as u32,
            ),
            (natural_w as f32, natural_h as f32),
            (0.0, 0.0),
        ),
    };
    let display = comp.blending == lumit_core::model::blending::CompBlending::Display;
    let mix = (display, doc.colour_mixing);
    // Art that came back unfrozen draws differently at each time, so its
    // name carries the time.
    let at = (json.is_none() && matches!(contents, Cow::Borrowed(_)) && still_moves(&contents))
        .then_some(lt);
    let bytes = json
        .as_deref()
        .map(Cow::Borrowed)
        .or_else(|| serde_json::to_vec(&contents).ok().map(Cow::Owned));
    let name = bytes.map(|data| shape_name(&data, (w, h), [x0, y0, x1, y1], at, mix));
    Some(ShapeArt {
        contents,
        ready: None,
        bounds: (x0, y0, x1, y1),
        size: (w, h),
        natural,
        origin,
        lt,
        mix,
        name,
    })
}

pub(super) fn shape(
    doc: &lumit_core::model::Document,
    comp: &Composition,
    layer: &Layer,
    contents: &[ShapeEntry],
    times: (f64, f64),
    context: &Arc<ExpressionContext>,
    seen: &Seen,
) -> Option<Lifted> {
    let art = shape_art(doc, comp, layer, contents, times, context, seen)?;
    let (size, named, natural, origin) = (art.size, art.name, art.natural, art.origin);
    let rgba = match named {
        Some(name) => match later_held(name) {
            Some(alive) => alive,
            None => art.owned()?.later(name),
        },
        None => Arc::new(art.make()).into(),
    };
    Some((((rgba, size.0, size.1, natural), named), origin))
}

/// A layer's masks and paint, moved into a raster that starts `at` up and left
/// of the layer's corner. As they are for every other raster.
pub(super) fn moved_art(
    layer: &Layer,
    at: Option<(f32, f32)>,
) -> (Cow<'_, [Mask]>, Cow<'_, [PaintStroke]>) {
    let Some((dx, dy)) = at.filter(|&a| a != (0.0, 0.0)) else {
        return (Cow::Borrowed(&layer.masks), Cow::Borrowed(&layer.paint));
    };
    let (dx, dy) = (f64::from(dx), f64::from(dy));
    let moved = |path: &mut BezierPath| {
        for v in &mut path.vertices {
            v.pos = (v.pos.0 + dx, v.pos.1 + dy);
        }
    };
    let mut masks = layer.masks.clone();
    for mask in &mut masks {
        moved(&mut mask.path);
        for key in &mut mask.path_keys {
            moved(&mut key.path);
        }
    }
    let mut paint = layer.paint.clone();
    for stroke in &mut paint {
        for p in &mut stroke.points {
            *p = (p.0 + dx, p.1 + dy);
        }
    }
    (Cow::Owned(masks), Cow::Owned(paint))
}

/// A placement for a raster that starts `at` up and left of the layer's
/// corner: the anchor is read that much further in, so the layer's own
/// pixels land where they always did.
pub(super) fn lifted(mut placed: MbSample, at: Option<(f32, f32)>) -> MbSample {
    if let Some((dx, dy)) = at {
        placed.anchor = (placed.anchor.0 + dx, placed.anchor.1 + dy);
    }
    placed
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::model::{LayerKind, ProjectItem};
    use lumit_core::text::keys::TextKeys;
    use lumit_core::time::{Duration, FrameRate, Rational};

    type Drawn = (Vec<u8>, u32, u32, u128);

    /// `document` on a layer drawn at layer time 1.
    fn drawn(document: &TextDocument) -> Drawn {
        let mut layer = crate::build::render_below_at_tests::text_layer(0.0);
        layer.kind = LayerKind::Text {
            document: document.clone(),
        };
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
            id: uuid::Uuid::now_v7(),
            name: "c".into(),
            width: 1920,
            height: 1080,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(10, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![layer.clone()],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        let mut doc = Document::new();
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        let doc = Arc::new(doc);
        let context = Arc::new(ExpressionContext {
            document: doc.clone(),
            comp: Some(comp.id),
            layer: Some(layer.id),
            comp_time: 1.0,
            current_depth: 0,
            inputs: None,
        });
        let seen = Seen::own(crate::track::camera_pose(&doc, &comp, 1.0), &comp);
        let (((rgba, w, h, _), name), _) =
            text(&doc, &comp, &layer, document, (1.0, 1.0), &context, &seen);
        (rgba.to_vec(), w, h, name.unwrap())
    }

    /// "hello" keyed at 0 and "goodbye" at 2, the first key leaving `out`.
    fn keyed(plain: &TextDocument, out: SideInterp) -> TextDocument {
        let key = |t: i64, value: f64, interp_out: SideInterp| Keyframe {
            time: Rational::new(t, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out,
        };
        let mut document = plain.clone();
        document.keys = Some(Box::new(TextKeys {
            words: vec!["hello".into(), "goodbye".into()],
            index: Property {
                animation: Animation::Keyframed(vec![
                    key(0, 0.0, out),
                    key(2, 1.0, SideInterp::Hold),
                ]),
                extra: serde_json::Map::new(),
            },
        }));
        document
    }

    /// A held span draws the plain raster of its word, under the same name. A
    /// fade halfway draws both words mixed half and half, from the top left.
    #[test]
    fn a_fade_between_keyed_words_draws_both_mixed_and_a_hold_draws_one() {
        let layer = crate::build::render_below_at_tests::text_layer(0.0);
        let LayerKind::Text { document: plain } = layer.kind else {
            panic!("a text layer");
        };
        let words = |text: &str| {
            let mut document = plain.clone();
            document.text = text.into();
            drawn(&document)
        };
        let (hello, goodbye) = (words("hello"), words("goodbye"));
        assert_eq!(drawn(&keyed(&plain, SideInterp::Hold)), hello);

        let mixed = drawn(&keyed(&plain, SideInterp::Linear));
        let (w, h) = (hello.1.max(goodbye.1), hello.2.max(goodbye.2));
        assert_eq!((mixed.1, mixed.2), (w, h), "the union of the two sizes");
        assert_ne!(mixed.3, hello.3, "a fade frame has a name of its own");
        let px = |r: &Drawn, x: u32, y: u32| -> [u8; 4] {
            if x >= r.1 || y >= r.2 {
                return [0; 4];
            }
            let i = ((y * r.1 + x) * 4) as usize;
            [r.0[i], r.0[i + 1], r.0[i + 2], r.0[i + 3]]
        };
        let mut alone = 0;
        for y in 0..h {
            for x in 0..w {
                let (a, b, m) = (px(&hello, x, y), px(&goodbye, x, y), px(&mixed, x, y));
                if a[3] == 255 && b[3] == 0 {
                    assert_eq!(m, [a[0], a[1], a[2], 128], "half of one word at {x},{y}");
                    alone += 1;
                }
                if a[3] == 0 && b[3] == 0 {
                    assert_eq!(m, [0; 4], "nothing where neither word is, at {x},{y}");
                }
            }
        }
        assert!(alone > 0, "some pixel is covered by one word only");
    }

    #[test]
    fn a_raster_whose_picture_went_after_planning_draws_the_same() {
        use lumit_core::mask::{BezierPath, Vertex};
        let (Ok(mut kept), Ok(mut fresh)) = (
            crate::headless::HeadlessRenderer::new(),
            crate::headless::HeadlessRenderer::new(),
        ) else {
            return;
        };
        let mut doc = Document::new();
        let settings = lumit_core::edits::CompSettings::default();
        let (comp, ops) = lumit_core::edits::new_comp_ops(&doc, settings, None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let corner = |x: f64, y: f64| Vertex {
            pos: (x, y),
            tan_in: (0.0, 0.0),
            tan_out: (0.0, 0.0),
        };
        let vertices = vec![corner(0.0, 0.0), corner(300.0, 40.0), corner(120.0, 200.0)];
        let path = BezierPath {
            vertices,
            closed: true,
        };
        let contents = vec![ShapeEntry::Item(lumit_core::shape::ShapeItem::filled(
            "Corner",
            path,
            LinearColour([0.8, 0.3, 0.1, 1.0]),
        ))];
        let duration = doc.comp(comp).unwrap().duration.0;
        let kind = LayerKind::Shape { contents };
        let layer = lumit_core::edits::base_layer("Art".into(), kind, duration, Default::default());
        let layer = Box::new(layer);
        let add = lumit_core::ops::Op::AddLayer {
            comp,
            index: 0,
            layer,
        };
        lumit_core::ops::apply(&mut doc, &add).unwrap();
        kept.render_rgba(&Arc::new(doc.clone()), comp, 0, 1.0)
            .unwrap();
        *RASTERS.lock().unwrap() = None;
        doc.colour_depth = lumit_core::model::ColourDepth::ThirtyTwo;
        let doc = Arc::new(doc);
        let again = kept.render_rgba(&doc, comp, 0, 1.0).unwrap();
        assert!(RASTERS.lock().unwrap().is_some(), "made again when drawn");
        assert_eq!(again, fresh.render_rgba(&doc, comp, 0, 1.0).unwrap());
    }
}
