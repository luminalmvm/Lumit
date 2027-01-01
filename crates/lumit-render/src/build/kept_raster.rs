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
use lumit_core::fx::laid::Laid;
use lumit_core::mask::{BezierPath, Mask};
use lumit_core::model::{Composition, Document, Layer, LinearColour};
use lumit_core::paint::PaintStroke;
use lumit_core::shape::modifier::ShapeEntry;
use lumit_gpu::composite::MbSample;
use lumit_media::decode::PixelFormat;

use crate::draw::pixels::{Later, Raster, WeakRaster};
use crate::draw::PicturePixels;
use crate::extrude::{name_of, Kept, Shelf};

use super::raster_scale::Seen;

pub(super) type LayerRaster = (PicturePixels, u32, u32, (f32, f32));

pub(super) type Lifted = ((LayerRaster, Option<u128>), (f32, f32), PixelFormat, Laid);

pub(super) fn depth(deep: bool) -> PixelFormat {
    if deep {
        PixelFormat::Srgb16
    } else {
        PixelFormat::Srgb8
    }
}

pub(crate) const RASTER_BYTES: usize = 256 << 20;

pub(crate) const PLANNED_BYTES: u64 = 1 << 30;

pub(crate) static RASTERS: Shelf<KeptRaster> = std::sync::Mutex::new(None);

/// One kept raster. A mask or a stroke copies it before writing, so the kept
/// bytes are never changed.
pub(crate) struct KeptRaster(Raster);

impl ByteSized for Kept<KeptRaster> {
    fn byte_size(&self) -> usize {
        self.0 .0.size() + 24
    }
}

type Index<T> = std::sync::Mutex<Option<std::collections::HashMap<u128, T>>>;

static HELD: Index<WeakRaster> = std::sync::Mutex::new(None);

static LATER: Index<std::sync::Weak<Later>> = std::sync::Mutex::new(None);

const HELD_NAMES: usize = 4096;

static LARGE: std::sync::Mutex<Option<Raster>> = std::sync::Mutex::new(None);

pub(crate) fn let_go_of_large() {
    if let Ok(mut large) = LARGE.lock() {
        *large = None;
    }
}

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

pub(super) fn kept(name: u128, make: impl FnOnce() -> Raster) -> Raster {
    let raster = crate::extrude::kept(&RASTERS, RASTER_BYTES, name, || {
        KeptRaster(live(name).unwrap_or_else(|| made(name, make)))
    });
    raster.0.clone()
}

pub(super) fn lent(name: u128, make: impl FnOnce() -> Raster) -> Raster {
    held(name).unwrap_or_else(|| made(name, make))
}

fn made(name: u128, make: impl FnOnce() -> Raster) -> Raster {
    let made = make();
    remember(name, &made);
    if made.size() > RASTER_BYTES && made.size() as u64 <= PLANNED_BYTES {
        if let Ok(mut large) = LARGE.lock() {
            *large = Some(made.clone());
        }
    }
    made
}

pub(super) fn later_held(name: u128) -> Option<PicturePixels> {
    find(&LATER, name, PicturePixels::upgrade)
}

pub(super) fn file_later(name: u128, later: PicturePixels) -> PicturePixels {
    let alive = |held: &std::sync::Weak<Later>| held.strong_count() > 0;
    file(&LATER, name, later.downgrade(), alive);
    later
}

pub(super) fn generated(
    name: u128,
    make: impl Fn() -> Raster + Send + Sync + 'static,
) -> PicturePixels {
    if let Some(alive) = later_held(name) {
        return alive;
    }
    let make = move || held(name).unwrap_or_else(|| kept(name, &make));
    file_later(
        name,
        PicturePixels::generated(name, held(name), Box::new(make)),
    )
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
    let rgba = generated(name_of(&h), move || {
        let colour = lumit_core::pixels::solid_rgba(colour);
        Raster::Bytes(Arc::new(lumit_core::pixels::px_tile(&colour, tw, th)))
    });
    (rgba, tw, th, natural)
}

pub(crate) fn coverage(masks: &[Mask], (w, h): (u32, u32), lt: f64) -> (PicturePixels, u32, u32) {
    let (nw, nh) = (f64::from(w), f64::from(h));
    let name = lumit_core::mask::coverage_name(masks, w, h, nw, nh, lt);
    let make = || {
        let total = lumit_core::mask::combined_coverage(masks, w, h, nw, nh, lt);
        Raster::Bytes(Arc::new(crate::export::mask_rgba(&total)))
    };
    let raster = if lumit_core::mask::coverage_is_held(name) {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"coverage/1/");
        hasher.update(&name.to_le_bytes());
        kept(name_of(&hasher), make)
    } else {
        make()
    };
    (raster.bytes().into(), w, h)
}

pub(super) fn clear(w: u32, h: u32) -> LayerRaster {
    solid(LinearColour([0.0; 4]), w, h, false)
}

/// The name of a Shape layer's raster: the art as it stands at this time, the
/// raster size and the box it fills, the time `at` for art that still moves,
/// and whether its gradients mix in display.
fn shape_name(
    mut hasher: blake3::Hasher,
    (w, h): (u32, u32),
    bounds: [f64; 4],
    at: Option<f64>,
    (display, project): (bool, u32),
) -> u128 {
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

fn live(name: u128) -> Option<Raster> {
    find(&HELD, name, WeakRaster::upgrade)
}

pub(crate) fn remember(name: u128, raster: &Raster) {
    file(&HELD, name, raster.downgrade(), WeakRaster::alive);
}

pub(crate) struct ShapeArt<'c> {
    contents: Cow<'c, [ShapeEntry]>,
    ready: Option<Raster>,
    bounds: (f64, f64, f64, f64),
    size: (u32, u32),
    natural: (f32, f32),
    origin: (f32, f32),
    corner: [u32; 2],
    lt: f64,
    mix: (bool, u32),
    deep: bool,
    name: u128,
}

impl ShapeArt<'_> {
    fn make(&self) -> Raster {
        if self.deep {
            return Raster::Bytes(Arc::new(lumit_core::shape::rasterise_contents_in(
                &self.contents,
                self.size.0,
                self.size.1,
                self.bounds,
                self.lt,
                self.mix,
                true,
            )));
        }
        lumit_core::shape::surface::rasterise(
            &self.contents,
            self.size,
            self.bounds,
            self.lt,
            self.mix,
        )
        .into()
    }

    fn kept(&self, name: u128) -> Raster {
        kept(name, || self.make())
    }

    pub(crate) fn owned(self) -> ShapeArt<'static> {
        let ready = held(self.name);
        let contents = match ready {
            Some(_) => Vec::new(),
            None => self.contents.into_owned(),
        };
        ShapeArt {
            contents: Cow::Owned(contents),
            ready,
            ..self
        }
    }

    pub(crate) fn name(&self) -> u128 {
        self.name
    }

    pub(crate) fn cost(&self) -> u64 {
        let made = self.ready.is_none();
        let bytes = depth(self.deep).bytes_per_px() as u64;
        u64::from(made) * u64::from(self.size.0) * u64::from(self.size.1) * bytes
    }

    pub(crate) fn keep(&self) -> (u128, Raster) {
        let raster = self.ready.clone();
        (self.name, raster.unwrap_or_else(|| self.kept(self.name)))
    }
}

impl ShapeArt<'static> {
    fn later(self, name: u128) -> PicturePixels {
        let ready = self.ready.clone();
        let later = PicturePixels::generated(
            name,
            ready,
            Box::new(move || held(name).unwrap_or_else(|| self.kept(name))),
        );
        file_later(name, later)
    }
}

pub(super) fn held(name: u128) -> Option<Raster> {
    if let Some(raster) = live(name) {
        return Some(raster);
    }
    let mut slot = RASTERS.lock().ok()?;
    let lru = slot.as_mut()?;
    lru.get(&name).map(|k| k.0 .0.clone())
}

pub(crate) fn planned_shape(
    doc: &Arc<Document>,
    (comp, layer): (&Composition, &Layer),
    contents: &[ShapeEntry],
    t: f64,
    (seen, readers): (&Seen, &super::region::Readers),
) -> Option<ShapeArt<'static>> {
    let own = lumit_core::group::retime::GroupClocks::new(comp).comp_time(layer.id, t);
    let context = Arc::new(ExpressionContext {
        document: Arc::clone(doc),
        layer: Some(layer.id),
        comp: Some(comp.id),
        comp_time: own,
        current_depth: 0,
        inputs: None,
    });
    let lt = lumit_core::time::layer_time(own, layer.start_offset.0);
    Some(
        shape_art(
            doc,
            comp,
            layer,
            contents,
            (lt, t),
            &context,
            (seen, readers),
        )?
        .owned(),
    )
}

pub(crate) fn shape_art<'c>(
    doc: &lumit_core::model::Document,
    comp: &Composition,
    layer: &Layer,
    contents: &'c [ShapeEntry],
    (lt, t_comp): (f64, f64),
    context: &Arc<ExpressionContext>,
    (seen, readers): (&Seen, &super::region::Readers),
) -> Option<ShapeArt<'c>> {
    let json = lumit_core::shape::static_json(contents, context);
    let (contents, stored) = match &json {
        Some(_) => (Cow::Borrowed(contents), None),
        None => lumit_core::shape::pen::contents_drawn(contents, (lt, t_comp), context),
    };
    let (x0, y0, x1, y1) = lumit_core::shape::contents_bounds(&contents, lt)?;
    let (left, top) = (x0, y0);
    let shift = stored.map_or((0.0, 0.0), |(x, y)| ((x - x0) as f32, (y - y0) as f32));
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
    let size = (natural_w, natural_h);
    let sight = super::region::seen_part((comp, layer), t_comp, context, seen, (size, shift));
    let reach = super::region::reach((comp, layer), lt, context, (seen, readers));
    let region = (reach.as_ref()).and_then(|reach| super::region::frame(&sight, size, reach));
    let k = super::region::whole_scale(sight.shown, size).min(
        reach
            .as_ref()
            .map_or(f64::INFINITY, |reach| reach.sharpest_scale()),
    );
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
    let part = reach.as_ref().and_then(|reach| {
        let drawn = lumit_core::shape::drawn_bounds(&contents, lt);
        let drawn = drawn.map(|(x0, y0, x1, y1)| [x0, y0, x1, y1]);
        let seen = sight.seen(reach);
        let seen = seen.map(|[u0, v0, u1, v1]| [left + u0, top + v0, left + u1, top + v1]);
        super::region::drawn_part([x0, y0, x1, y1], (w, h), drawn, seen, reach)
    });
    let corner = region.map_or([0, 0], |r| r.corner);
    let ((x0, y0, x1, y1), (w, h), natural, origin, corner) = match part {
        Some([left, top, right, bottom]) => {
            let (kx, ky) = ((x1 - x0) / f64::from(w), (y1 - y0) / f64::from(h));
            let (dx, dy) = (f64::from(left) * kx, f64::from(top) * ky);
            let (nw, nh) = (f64::from(right - left) * kx, f64::from(bottom - top) * ky);
            (
                (x0 + dx, y0 + dy, x0 + dx + nw, y0 + dy + nh),
                (right - left, bottom - top),
                (nw as f32, nh as f32),
                (origin.0 - dx as f32, origin.1 - dy as f32),
                [
                    corner[0].saturating_add(left),
                    corner[1].saturating_add(top),
                ],
            )
        }
        None => ((x0, y0, x1, y1), (w, h), natural, origin, corner),
    };
    let display = comp.blending == lumit_core::model::blending::CompBlending::Display;
    let mix = (display, doc.colour_mixing);
    // Art that came back unfrozen draws differently at each time, so its
    // name carries the time.
    let at = (json.is_none() && matches!(contents, Cow::Borrowed(_)) && still_moves(&contents))
        .then_some(lt);
    let mut hasher = blake3::Hasher::new();
    match json.as_deref() {
        Some(data) => {
            hasher.update(b"shape/1/");
            hasher.update(data);
        }
        None => {
            hasher.update(b"shape/2/");
            lumit_core::naming::feed(&mut hasher, &contents);
        }
    }
    let deep = lumit_core::shape::needs_depth(&contents, lt);
    let name = shape_name(hasher, (w, h), [x0, y0, x1, y1], at, mix);
    Some(ShapeArt {
        contents,
        ready: None,
        bounds: (x0, y0, x1, y1),
        size: (w, h),
        natural,
        origin: (origin.0 + shift.0, origin.1 + shift.1),
        corner,
        lt,
        mix,
        deep,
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
    seen: (&Seen, &super::region::Readers),
) -> Option<Lifted> {
    let art = shape_art(doc, comp, layer, contents, times, context, seen)?;
    let (size, name, natural, origin) = (art.size, art.name, art.natural, art.origin);
    let corner = Laid::at(art.corner);
    let format = depth(art.deep);
    let rgba = match later_held(name) {
        Some(alive) => alive,
        None => art.owned().later(name),
    };
    let raster = ((rgba, size.0, size.1, natural), Some(name));
    Some((raster, origin, format, corner))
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

pub(super) fn prepare(
    (mut rgba, w, h, natural): LayerRaster,
    format: PixelFormat,
    layer: &Layer,
    lt: f64,
    origin: Option<(f32, f32)>,
) -> super::LayerPixels {
    if super::outlines_only() {
        if let Some(outline) = super::outline_like(&rgba, w, h) {
            rgba = Arc::new(outline).into();
        }
    }
    let gated = match format {
        PixelFormat::Srgb8 | PixelFormat::Srgb16 => {
            layer.masks.iter().any(|m| m.does_something_at(lt))
        }
        PixelFormat::LinearF32 => !layer.masks.is_empty(),
    };
    if !layer.paint.is_empty() || gated {
        rgba = super::art::stamped(layer, lt, origin, rgba, (w, h, natural), format);
    }
    (rgba, w, h, natural, format)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::model::{LayerKind, ProjectItem, TextDocument};
    use lumit_core::text::keys::TextKeys;
    use lumit_core::time::{Duration, FrameRate, Rational};

    type Drawn = (Vec<u8>, u32, u32, u128);

    /// `document` on a layer drawn at layer time 1.
    fn drawn(document: &TextDocument) -> Drawn {
        let layer = crate::build::render_below_at_tests::text_layer(0.0);
        let (((rgba, w, h, _), name), ..) = lifted_on(layer, document);
        (rgba.to_vec(), w, h, name.unwrap())
    }

    fn lifted_on(mut layer: Layer, document: &TextDocument) -> Lifted {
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
        super::super::text_raster::text(
            &doc,
            &comp,
            &layer,
            document,
            (1.0, 1.0),
            &context,
            (&seen, &Default::default()),
        )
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
    fn a_lens_effect_gets_an_even_picture_round_letters_pushed_out_one_side() {
        let laid = |effect: &str| {
            let mut layer = crate::build::render_below_at_tests::text_layer(0.0);
            let LayerKind::Text { document } = &layer.kind else {
                panic!("a text layer");
            };
            let mut document = document.clone();
            let mut animator = lumit_core::text::TextAnimator::new("Push");
            animator.position_x = Property::fixed(-90.0);
            animator.position_y = Property::fixed(90.0);
            document.animators = vec![animator];
            let effect = lumit_core::fx::builtins::instantiate(effect).unwrap();
            layer.effects = vec![effect];
            lifted_on(layer, &document).3
        };
        let (plain, lens) = (laid("vignette"), laid("lens_dirt"));
        assert!(plain.inset[0] > plain.past[0] && plain.past[1] > plain.inset[1]);
        assert_eq!(lens.inset, [plain.inset[0], plain.past[1]]);
        assert_eq!(lens.past, lens.inset);
    }

    #[test]
    fn letters_pushed_left_of_a_magnified_layer_are_in_the_part_drawn() {
        let mut layer = crate::build::render_below_at_tests::text_layer(600.0);
        layer.transform.position_y = Property::fixed(-3600.0);
        layer.transform.scale_x = Property::fixed(6000.0);
        layer.transform.scale_y = Property::fixed(6000.0);
        let LayerKind::Text { document } = &layer.kind else {
            panic!("a text layer");
        };
        let mut document = document.clone();
        let mut push = lumit_core::text::TextAnimator::new("Push");
        push.position_x = Property::fixed(-100.0);
        document.animators.push(push);
        let (((_, _, _, natural), _), origin, _, laid) = lifted_on(layer.clone(), &document);
        assert_eq!((laid.inset, laid.past), ([0; 2], [0; 2]), "only part drawn");
        let (left, right) = (-origin.0, natural.0 - origin.0);
        assert!(left <= -10.0 && right >= 22.0, "{left} to {right}");

        layer.transform = Default::default();
        let (.., origin, _, laid) = lifted_on(layer, &document);
        assert!(origin.0 > 40.0, "{origin:?}");
        let inset = laid.inset.map(|n| n as f32);
        assert_eq!((inset[0], inset[1]), origin);
    }

    #[test]
    fn a_picture_too_large_for_the_shelf_is_drawn_once_a_frame() {
        let makes = std::cell::Cell::new(0);
        let ask = |name| {
            kept(name, || {
                makes.set(makes.get() + 1);
                Raster::Bytes(Arc::new(vec![0; RASTER_BYTES + 1]))
            });
        };
        let once = (0..20).any(|turn| {
            makes.set(0);
            ask(u128::MAX - turn);
            ask(u128::MAX - turn);
            makes.get() == 1
        });
        assert!(
            once,
            "another test's frame may end between two asks, not every time"
        );
        let_go_of_large();
        makes.set(0);
        ask(u128::MAX);
        assert_eq!(makes.get(), 1, "let go of when the frame ends");
        let_go_of_large();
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
