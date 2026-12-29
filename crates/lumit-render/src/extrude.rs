//! A Text or Shape layer with Geometry options on the way to the mesh pass:
//! its outline now, the solid each part makes, and the scene they come to.
//!
//! A letter or a run of art is meshed once for each outline it ever has, and
//! the scenes built from those are kept too, so a playing type-on meshes only
//! its new letter and a moving layer meshes nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use glam::{Mat3, Mat4, Vec3};
use lumit_budget::Tier;
use lumit_cache::{ByteLru, ByteSized};
use lumit_core::expression::ExpressionContext;
use lumit_core::extrude::mesh::{self, Mesh};
use lumit_core::extrude::Profile;
use lumit_core::mesh_shape::MeshShape;
use lumit_core::model::{EffectInstance, Layer, LayerKind};
use lumit_core::shape::ends::{self, StrokeEnds};
use lumit_core::shape::modifier::ShapeEntry;
use lumit_core::text::GlyphXform;
use lumit_scene::{AlphaMode, Bounds, Material, ModelScene, Node, Primitive};
use lumit_text::spacing::Letter;
use uuid::Uuid;

use crate::model_material::Look;

/// The most bytes kept meshes and kept scenes hold, in memory. A scene is
/// cheap to make again from its meshes, and its GPU model goes with it.
const MESH_BYTES: usize = 256 << 20;
pub(crate) const SCENE_BYTES: usize = 128 << 20;

pub(crate) struct Kept<T>(pub(crate) Arc<T>);

impl ByteSized for Kept<Mesh> {
    fn byte_size(&self) -> usize {
        self.0.byte_size()
    }
}

impl ByteSized for Kept<ModelScene> {
    fn byte_size(&self) -> usize {
        self.0.byte_size()
    }
}

pub(crate) type Shelf<T> = Mutex<Option<ByteLru<u128, Kept<T>>>>;

static MESHES: Shelf<Mesh> = Mutex::new(None);
pub(crate) static SCENES: Shelf<ModelScene> = Mutex::new(None);
/// Each layer's scene as last drawn, while it lives, which picking and its
/// box read.
static LAST: Mutex<Option<HashMap<Uuid, Weak<ModelScene>>>> = Mutex::new(None);

/// What's on `shelf` under `key`, made and put there if it isn't. The lock is
/// never held while it's made.
pub(crate) fn kept<T>(shelf: &Shelf<T>, bytes: usize, key: u128, make: impl FnOnce() -> T) -> Arc<T>
where
    Kept<T>: ByteSized,
{
    match try_kept(shelf, bytes, key, || {
        Ok::<T, std::convert::Infallible>(make())
    }) {
        Ok(made) => made,
        Err(never) => match never {},
    }
}

pub(crate) fn try_kept<T, E>(
    shelf: &Shelf<T>,
    bytes: usize,
    key: u128,
    make: impl FnOnce() -> Result<T, E>,
) -> Result<Arc<T>, E>
where
    Kept<T>: ByteSized,
{
    let found = shelf.lock().ok().and_then(|mut slot| {
        let lru = slot.get_or_insert_with(|| empty(bytes));
        lru.get(&key).map(|k| Arc::clone(&k.0))
    });
    if let Some(found) = found {
        return Ok(found);
    }
    let made = Arc::new(make()?);
    let gone = shelf.lock().ok().map(|mut slot| {
        let lru = slot.get_or_insert_with(|| empty(bytes));
        if lru
            .pressure()
            .is_some_and(lumit_budget::Pressure::should_trim)
        {
            lru.evict_cold_half();
        }
        lru.insert(key, Kept(Arc::clone(&made)));
        lru.take_evicted()
    });
    drop(gone);
    Ok(made)
}

fn empty<T>(bytes: usize) -> ByteLru<u128, Kept<T>>
where
    Kept<T>: ByteSized,
{
    let mut lru = ByteLru::new(bytes);
    lru.collect_evictions();
    lru
}

pub(crate) fn account_against(ledger: &Arc<lumit_budget::Ledger>) {
    fn set<T>(shelf: &Shelf<T>, bytes: usize, ledger: &Arc<lumit_budget::Ledger>)
    where
        Kept<T>: ByteSized,
    {
        if let Ok(mut slot) = shelf.lock() {
            let mut lru = empty(bytes);
            lru.account_against(Arc::clone(ledger), Tier::Ram);
            *slot = Some(lru);
        }
    }
    set(&MESHES, MESH_BYTES, ledger);
    set(&SCENES, SCENE_BYTES, ledger);
    use crate::build::kept_raster::{RASTERS, RASTER_BYTES};
    set(&RASTERS, RASTER_BYTES, ledger);
    use crate::gpufx::type_fill::{WORDS, WORD_BYTES};
    set(&WORDS, WORD_BYTES, ledger);
    use crate::gpufx::{SAMPLED, SAMPLED_BYTES};
    set(&SAMPLED, SAMPLED_BYTES, ledger);
}

/// One letter, or one run of a shape's art at one of its copies.
struct Piece {
    contours: Vec<Vec<[f64; 2]>>,
    /// Linear, the front's and the back's.
    fill: [f32; 4],
    /// Linear, the bevel's and the side's.
    edge: [f32; 4],
    xform: GlyphXform,
    /// How far towards the eye it sits, so art overlapping in one layer stacks
    /// as it paints when the layer turns.
    lift: f32,
    /// Where a letter on a straight line turns and scales: the middle of its
    /// advance on the baseline, as a flat one does. Else the middle of its box.
    pivot: Option<[f32; 2]>,
    along: [f32; 2],
}

fn carry(contours: &mut [Vec<[f64; 2]>], was: &Letter, now: &Letter) {
    let [a, b] = [was.along, now.along].map(|v| v.map(f64::from));
    let (cos, sin) = (a[0] * b[0] + a[1] * b[1], a[0] * b[1] - a[1] * b[0]);
    let [from, to] = [was.pen, now.pen].map(|v| v.map(f64::from));
    for p in contours.iter_mut().flatten() {
        let [x, y] = [p[0] - from[0], p[1] - from[1]];
        *p = [to[0] + x * cos - y * sin, to[1] + x * sin + y * cos];
    }
}

/// `layer`'s letters or art at layer time `lt`, in the pixels of the picture
/// it would draw flat, so its front lands where that picture would.
fn pieces(layer: &Layer, lt: f64, context: &Arc<ExpressionContext>) -> Vec<Piece> {
    match &layer.kind {
        LayerKind::Text { document } => {
            let (line, spoken, moved) =
                lumit_core::captions::show::spoken(document, context.clone());
            let spine = document
                .path
                .map(|id| lumit_core::mask::mask_path_at(&layer.masks, Some(id), false, lt))
                .filter(|p| !p.is_empty());
            let offset = document.path_offset.value_at(lt) as f32;
            let xforms = match context.comp.and_then(|c| context.document.comp(c)) {
                Some(comp) => lumit_core::text::ports::layer_glyph_xforms(
                    &context.document,
                    comp,
                    layer,
                    document,
                    &line,
                    (context.comp_time, context.comp_time),
                    &spoken,
                ),
                None => lumit_core::text::glyph_xforms(&document.animators, &line, lt, &spoken),
            };
            let line =
                lumit_core::text::offset_text(&line, &xforms).map_or(line, std::borrow::Cow::Owned);
            let block = lumit_text::TextBlock::of(document, &line);
            let set = lumit_text::spacing::on_axes(&xforms);
            let entries = lumit_text::shape_items_set(&block, spine.as_ref(), offset, &set);
            // A straight line with animators is drawn flat with room round it,
            // which moves its letters in, so it keeps its place here too.
            let path = spine.as_ref().map(|path| (path, offset));
            let letters = |xforms: &[GlyphXform], room: bool| match xforms {
                [] => Vec::new(),
                _ => lumit_text::spacing::letters(&block, path, xforms, room),
            };
            let (set, shown) = (letters(&set, false), letters(&xforms, true));
            let chars: Vec<char> = line.chars().collect();
            let [fill, edge] = text_colours(layer, document);
            let style = &document.style;
            let ends = if style.stroke_on {
                StrokeEnds::new(ends::BUTT, ends::MITRE)
            } else {
                StrokeEnds::new(ends::ROUND, ends::ROUND)
            };
            let mut cursor = 0;
            let mut out = Vec::with_capacity(entries.len());
            for entry in &entries {
                let ShapeEntry::Group(group) = entry else {
                    continue;
                };
                let ch = group.name.chars().next();
                let at = (chars.iter().skip(cursor)).position(|c| Some(*c) == ch);
                let at = at.map(|k| k + cursor);
                cursor = at.map_or(cursor, |k| k + 1);
                let xform = at.and_then(|k| xforms.get(k)).copied().unwrap_or_default();
                if xform.opacity <= 0.0 {
                    continue;
                }
                let items = lumit_core::shape::modifier::items(&group.entries);
                let filled = items.iter().filter(|i| i.fill.is_some());
                let filled: Vec<_> = filled.collect();
                // The outline's width as the letters were set, which Shrink to
                // fit narrows along with them.
                let widths = items.iter().filter(|i| i.stroke.is_some());
                let widths = widths.map(|i| i.stroke_width.value_at(lt));
                let stroke = widths.reduce(f64::max).unwrap_or(style.stroke_width);
                let mut contours: Vec<Vec<[f64; 2]>> = if filled.is_empty() {
                    let width = stroke;
                    (items.iter())
                        .flat_map(|i| {
                            lumit_core::shape::solid::outline_of(
                                &lumit_core::extrude::flattened(&i.path),
                                width,
                                Some(&ends),
                                lt,
                            )
                        })
                        .collect()
                } else {
                    let flat = filled
                        .iter()
                        .map(|i| lumit_core::extrude::flattened(&i.path));
                    let outline = if style.stroke_on || style.faux_bold {
                        stroke
                    } else {
                        0.0
                    };
                    let flat = flat.collect::<Vec<_>>();
                    lumit_core::shape::solid::with_stroke(&flat, outline, Some(&ends), lt)
                };
                // A caption moved off its place takes its solid letters along.
                let letter = |of: &[Option<Letter>]| of.get(at?).copied().flatten();
                let (was, now) = (letter(&set), letter(&shown));
                if was.is_some() && now.is_none() {
                    continue;
                }
                if let Some((was, now)) = was.zip(now) {
                    carry(&mut contours, &was, &now);
                }
                for p in contours.iter_mut().flatten() {
                    p[0] += moved[0];
                    p[1] += moved[1];
                }
                let [x, y] = moved.map(|m| m as f32);
                let added = |c: [f32; 4]| {
                    [
                        c[0] + xform.fill[0],
                        c[1] + xform.fill[1],
                        c[2] + xform.fill[2],
                        c[3] * xform.opacity,
                    ]
                };
                out.push(Piece {
                    contours,
                    fill: added(fill),
                    edge: added(edge),
                    xform,
                    lift: 0.0,
                    pivot: now.map(|l| {
                        let [px, py] = l.middle();
                        [px + x, py + y]
                    }),
                    along: now
                        .filter(|_| spine.is_none())
                        .map_or([1.0, 0.0], |l| l.along),
                });
            }
            out
        }
        LayerKind::Shape { contents } => {
            let contents = lumit_core::shape::contents_at(contents, lt, context);
            let solids = lumit_core::shape::solid::solids(&contents, lt);
            let step = (8.0 / solids.len().max(1) as f32).min(0.25);
            solids
                .into_iter()
                .enumerate()
                .map(|(k, s)| Piece {
                    lift: k as f32 * step,
                    pivot: None,
                    along: [1.0, 0.0],
                    edge: s
                        .outline
                        .map_or(s.fill, |[r, g, b, _]| [r, g, b, s.fill[3]]),
                    fill: s.fill,
                    contours: s.contours,
                    xform: GlyphXform::default(),
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

fn text_colours(layer: &Layer, document: &lumit_core::model::TextDocument) -> [[f32; 4]; 2] {
    let style = &document.style;
    let stroked = style.stroke_on && style.stroke_width > 0.0;
    let fill = if style.fill_on || !stroked {
        layer.shaded(document.fill, &|p| p.value_at(0.0)).0
    } else {
        style.stroke.0
    };
    [fill, if stroked { style.stroke.0 } else { fill }]
}

/// `layer`'s faces, Front, Bevel, Side and Back, each its default material:
/// the first colours it paints with at its start, so turning up the depth
/// shows the user's own colour, lit, as a matte plastic. A 3D shape has one,
/// its Surface, a light grey.
#[must_use]
pub(crate) fn faces(layer: &Layer) -> Vec<Material> {
    if let LayerKind::Mesh { shape } = layer.kind {
        return vec![Material {
            name: "Surface".to_owned(),
            base_colour: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            double_sided: shape == MeshShape::Plane,
            soft_turns: true,
            ..Material::default()
        }];
    }
    let [fill, edge] = match &layer.kind {
        LayerKind::Text { document } => text_colours(layer, document),
        LayerKind::Shape { contents } => shape_colours(contents),
        _ => [[1.0; 4]; 2],
    };
    let tinted = [fill, edge, edge, fill];
    (0..4)
        .map(|k| Material {
            name: lumit_core::extrude::FACES[k].to_owned(),
            base_colour: [tinted[k][0], tinted[k][1], tinted[k][2], 1.0],
            metallic: 0.0,
            roughness: 0.5,
            soft_turns: true,
            ..Material::default()
        })
        .collect()
}

fn shape_colours(contents: &[ShapeEntry]) -> [[f32; 4]; 2] {
    use lumit_core::shape::colour;
    let items = lumit_core::shape::modifier::items(contents);
    let Some(item) = items.first() else {
        return [[1.0; 4]; 2];
    };
    let fill = item.fill.as_ref().map(|c| colour::at(c, 0.0).0);
    let outline = item.stroke.as_ref().map(|c| colour::at(c, 0.0).0);
    let fill = fill.or(outline).unwrap_or([1.0; 4]);
    [fill, outline.unwrap_or(fill)]
}

/// The name of an outline made solid by `profile`. Nearby numbers name the
/// same outline, which keeps a mesh from depending on what rounding left
/// behind in the last few bits of a number.
fn mesh_key(contours: &[Vec<[f64; 2]>], profile: &Profile) -> u128 {
    let mut h = blake3::Hasher::new();
    h.update(b"extrude/");
    for v in [profile.depth, profile.bevel, profile.hole] {
        h.update(&v.to_le_bytes());
    }
    h.update(&[profile.style as u8]);
    h.update(&profile.segments.to_le_bytes());
    for contour in contours {
        h.update(&(contour.len() as u32).to_le_bytes());
        for p in contour {
            for v in p {
                h.update(&quantised(*v).to_le_bytes());
            }
        }
    }
    name_of(&h)
}

pub(crate) fn name_of(h: &blake3::Hasher) -> u128 {
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(k)
}

fn quantised(v: f64) -> i64 {
    (v * 256.0).round() as i64
}

/// A piece moved to sit by its own corner, so the same letter anywhere on a
/// whole pixel is the same mesh, and the corner it moved from.
fn at_own_corner(contours: &[Vec<[f64; 2]>]) -> (Vec<Vec<[f64; 2]>>, [f64; 2]) {
    let finite = contours
        .iter()
        .flatten()
        .filter(|p| p[0].is_finite() && p[1].is_finite());
    let (mut x, mut y) = (f64::MAX, f64::MAX);
    for p in finite {
        (x, y) = (x.min(p[0]), y.min(p[1]));
    }
    if x == f64::MAX {
        return (contours.to_vec(), [0.0; 2]);
    }
    let corner = [x.floor(), y.floor()];
    let moved = contours
        .iter()
        .map(|c| {
            c.iter()
                .map(|p| {
                    [
                        quantised(p[0] - corner[0]) as f64 / 256.0,
                        quantised(p[1] - corner[1]) as f64 / 256.0,
                    ]
                })
                .collect()
        })
        .collect();
    (moved, corner)
}

/// Where a piece's mesh goes: back to its corner, then as its animators ask,
/// turning and scaling about its pivot at half its depth, and how its
/// directions go with it.
fn placed(piece: &Piece, corner: [f64; 2], total: f32) -> (Mat4, Mat3, Mat3) {
    let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in piece.contours.iter().flatten() {
        (min[0], min[1]) = (min[0].min(p[0] as f32), min[1].min(p[1] as f32));
        (max[0], max[1]) = (max[0].max(p[0] as f32), max[1].max(p[1] as f32));
    }
    let x = piece.xform;
    let [px, py] = piece
        .pivot
        .unwrap_or([(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0]);
    let middle = (px, py, total / 2.0);
    let at = (
        middle.0 + x.position[0],
        middle.1 + x.position[1],
        middle.2 + x.depth - piece.lift,
    );
    let [ax, ay] = piece.along;
    let frame = Mat4::from_translation(Vec3::new(px, py, 0.0))
        * Mat4::from_cols_array_2d(&[
            [ax, ay, 0.0, 0.0],
            [-ay, ax, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
        * Mat4::from_translation(Vec3::new(-px, -py, 0.0));
    let scale = |v: f32| if v.abs() < 1e-4 { 1e-2 } else { v * 100.0 };
    let own = Mat4::from_cols_array_2d(&lumit_gpu::composite::place_matrix_3d(
        at,
        middle,
        (scale(x.scale[0]), scale(x.scale[1]), 100.0),
        (x.turn[0], x.turn[1], x.rotation),
    ));
    let m = frame
        * own
        * frame.inverse()
        * Mat4::from_translation(Vec3::new(corner[0] as f32, corner[1] as f32, 0.0));
    let along = Mat3::from_mat4(m);
    (m, along, along.inverse().transpose())
}

fn turned(by: &Mat3, d: [f32; 3]) -> [f32; 3] {
    (*by * Vec3::from(d)).normalize_or_zero().to_array()
}

/// `pieces` made solid by `profile` and put together as one scene: one mesh
/// with a primitive for each face, whose colours are its vertices' where
/// `tinted` says so and white where a face's own rows give it its colour.
fn scene_of(pieces: &[Piece], profile: &Profile, tinted: [bool; 4]) -> Arc<ModelScene> {
    let made: Vec<(Arc<Mesh>, [f64; 2], u128)> = pieces
        .iter()
        .map(|p| {
            let (contours, corner) = at_own_corner(&p.contours);
            let key = mesh_key(&contours, profile);
            let mesh = kept(&MESHES, MESH_BYTES, key, || mesh::solid(&contours, profile));
            (mesh, corner, key)
        })
        .collect();
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in pieces.iter().flat_map(|p| &p.contours).flatten() {
        (lo[0], lo[1]) = (lo[0].min(p[0] as f32), lo[1].min(p[1] as f32));
        (hi[0], hi[1]) = (hi[0].max(p[0] as f32), hi[1].max(p[1] as f32));
    }
    let total = (profile.depth + profile.bevel * 2.0).max(1.0) as f32;
    let mut h = blake3::Hasher::new();
    h.update(b"extrude-scene/");
    h.update(&tinted.map(u8::from));
    h.update(&total.to_le_bytes());
    for (piece, (_, corner, key)) in pieces.iter().zip(&made) {
        h.update(&key.to_le_bytes());
        h.update(&corner[0].to_le_bytes());
        h.update(&corner[1].to_le_bytes());
        for v in piece.fill.iter().chain(&piece.edge) {
            h.update(&v.to_le_bytes());
        }
        let x = piece.xform;
        for v in [
            x.position[0],
            x.position[1],
            x.rotation,
            x.scale[0],
            x.scale[1],
            x.depth,
            x.turn[0],
            x.turn[1],
            piece.lift,
            piece.pivot.map_or(f32::MIN, |p| p[0]),
            piece.pivot.map_or(f32::MIN, |p| p[1]),
            piece.along[0],
            piece.along[1],
        ] {
            h.update(&v.to_le_bytes());
        }
    }
    kept(&SCENES, SCENE_BYTES, name_of(&h), || {
        let size = [(hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0)];
        let mut primitives: Vec<Primitive> = (0..4)
            .map(|k| Primitive {
                material: Some(k),
                ..Primitive::default()
            })
            .collect();
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for (piece, (m, corner, _)) in pieces.iter().zip(&made) {
            let (place, along, across) = placed(piece, *corner, total);
            let shift = [corner[0] as f32, corner[1] as f32];
            for (k, (face, into)) in m.faces.iter().zip(&mut primitives).enumerate() {
                let Ok(base) = u32::try_from(into.positions.len()) else {
                    continue;
                };
                let cap = k == mesh::FRONT || k == mesh::BACK;
                let colour = match (tinted[k], cap) {
                    (true, true) => piece.fill,
                    (true, false) => piece.edge,
                    (false, _) => [1.0, 1.0, 1.0, piece.fill[3]],
                };
                into.positions.extend(face.positions.iter().map(|p| {
                    let p = place.transform_point3(Vec3::from(*p)).to_array();
                    for a in 0..3 {
                        low[a] = low[a].min(p[a]);
                        high[a] = high[a].max(p[a]);
                    }
                    p
                }));
                into.normals
                    .extend(face.normals.iter().map(|n| turned(&across, *n)));
                into.tangents.extend(face.tangents.iter().map(|t| {
                    let [x, y, z] = turned(&along, [t[0], t[1], t[2]]);
                    [x, y, z, t[3]]
                }));
                into.uv0.extend(face.uv0.iter().map(|uv| {
                    if cap {
                        [
                            (uv[0] + shift[0] - lo[0]) / size[0],
                            (uv[1] + shift[1] - lo[1]) / size[1],
                        ]
                    } else {
                        [uv[0] / size[0], uv[1] / total]
                    }
                }));
                into.colours
                    .extend(std::iter::repeat_n(colour, face.positions.len()));
                into.indices.extend(face.indices.iter().map(|i| base + i));
            }
        }
        if low[0] > high[0] {
            (low, high) = ([0.0; 3], [0.0; 3]);
        }
        let bounds = Bounds {
            min: low,
            max: high,
        };
        ModelScene {
            nodes: vec![Node {
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
                mesh: Some(0),
                ..Node::default()
            }],
            roots: vec![0],
            meshes: vec![lumit_scene::Mesh {
                name: String::new(),
                primitives,
                bounds,
            }],
            // White, as a vertex or a look gives each face its colour.
            materials: std::array::from_fn::<_, 4, _>(|k| Material {
                name: lumit_core::extrude::FACES[k].to_owned(),
                metallic: 0.0,
                roughness: 0.5,
                soft_turns: true,
                ..Material::default()
            })
            .to_vec(),
            bounds,
            ..ModelScene::default()
        }
    })
}

/// Whether `layer`'s outline can differ across a shutter, which is worth
/// asking at each sample only when it can: its letters move or its art or
/// rows are keyed or driven.
pub(crate) fn may_change(layer: &Layer, lt: f64, context: &Arc<ExpressionContext>) -> bool {
    let keyed = lumit_core::extrude::kept(layer)
        .first()
        .and_then(Option::as_ref);
    let keyed = keyed.is_some_and(|rows| {
        rows.params
            .iter()
            .any(|p| matches!(&p.value, lumit_core::model::EffectValue::Float(v) if !matches!(v.animation, lumit_core::anim::Animation::Static(_))))
    });
    keyed
        || match &layer.kind {
            LayerKind::Text { document } => {
                let spine = layer.masks.iter().find(|m| Some(m.id) == document.path);
                spine.is_some_and(|m| document.path_offset.moves() || !m.path_keys.is_empty())
                    || !document.animators.is_empty()
                    || document.expression.is_some()
                    || document.keys.is_some()
                    || document.number.is_some()
                    || document.captions.is_some()
            }
            LayerKind::Shape { contents } => matches!(
                lumit_core::shape::contents_at(contents, lt, context),
                std::borrow::Cow::Owned(_)
            ),
            _ => false,
        }
}

pub(crate) fn scene_at(
    layer: &Layer,
    lt: f64,
    context: &Arc<ExpressionContext>,
    tinted: [bool; 4],
) -> Option<Arc<ModelScene>> {
    if let LayerKind::Mesh { shape } = layer.kind {
        return Some(shape_scene(layer, shape, lt, context));
    }
    let options = lumit_core::extrude::kept(layer).first()?.as_ref()?;
    let read = |p: &lumit_core::anim::Property| p.value_at_with_context(lt, Arc::clone(context));
    let profile = Profile::of(options, &read);
    Some(scene_of(&pieces(layer, lt, context), &profile, tinted))
}

pub(crate) struct Made {
    pub scene: Arc<ModelScene>,
    pub looks: Vec<Look>,
    /// Which faces' colours its vertices carry.
    pub tinted: [bool; 4],
}

/// Layer `layer` made solid at layer time `lt`, `None` when it has no Geometry
/// options to go by. `picture` resolves a row naming a layer.
pub(crate) fn made(
    layer: &Layer,
    lt: f64,
    context: &Arc<ExpressionContext>,
    picture: &dyn Fn(&EffectInstance, &str) -> Option<crate::draw::DofInputDraw>,
) -> Option<Made> {
    let kept_rows = lumit_core::extrude::kept(layer);
    if let LayerKind::Mesh { shape } = layer.kind {
        let scene = shape_scene(layer, shape, lt, context);
        let rows = kept_rows.get(1..).unwrap_or(&[]);
        let looks = crate::model_material::looks_of(rows, &faces(layer), lt, context, picture);
        remember(layer.id, &scene);
        return Some(Made {
            scene,
            looks,
            tinted: [false; 4],
        });
    }
    let options = kept_rows.first()?.as_ref()?;
    let read = |p: &lumit_core::anim::Property| p.value_at_with_context(lt, Arc::clone(context));
    let profile = Profile::of(options, &read);
    let pieces = pieces(layer, lt, context);
    let file = faces(layer);
    let rows = kept_rows.get(1..).unwrap_or(&[]);
    let mut looks = crate::model_material::looks_of(rows, &file, lt, context, picture);
    let plain = crate::model_material::plain_faces(layer.id, rows, &file);
    let mut tinted = [true; 4];
    for look in &mut looks {
        match plain.get(look.index) {
            // Its rows don't change its colour, which its vertices carry.
            Some(true) => {
                let a = look.material.base_colour[3];
                look.material.base_colour = [1.0, 1.0, 1.0, a];
            }
            _ => {
                if let Some(t) = tinted.get_mut(look.index) {
                    *t = false;
                }
            }
        }
    }
    let fading = pieces.iter().any(|p| p.fill[3] < 1.0);
    if fading {
        for index in 0..4 {
            if !looks.iter().any(|l| l.index == index) {
                looks.push(Look {
                    index,
                    material: Material {
                        metallic: 0.0,
                        roughness: 0.5,
                        soft_turns: true,
                        ..Material::default()
                    },
                    pictures: Vec::new(),
                    textures: true,
                    projector: None,
                    plate_from: None,
                    film: None,
                });
            }
        }
        for look in &mut looks {
            look.material.alpha_mode = AlphaMode::Blend;
        }
    }
    let scene = scene_of(&pieces, &profile, tinted);
    remember(layer.id, &scene);
    Some(Made {
        scene,
        looks,
        tinted,
    })
}

fn remember(layer: Uuid, scene: &Arc<ModelScene>) {
    if let Ok(mut last) = LAST.lock() {
        let last = last.get_or_insert_with(HashMap::new);
        if last.len() > 4096 {
            last.retain(|_, s| s.strong_count() > 0);
        }
        last.insert(layer, Arc::downgrade(scene));
    }
}

/// 3D shape `layer` of `shape` at layer time `lt`, kept by the values its rows
/// come to, so a shape that holds still is meshed once.
fn shape_scene(
    layer: &Layer,
    shape: MeshShape,
    lt: f64,
    context: &Arc<ExpressionContext>,
) -> Arc<ModelScene> {
    let kept_rows = lumit_core::extrude::kept(layer)
        .first()
        .and_then(Option::as_ref);
    let options = lumit_core::mesh_shape::options_of(shape, kept_rows);
    let read = |p: &lumit_core::anim::Property| p.value_at_with_context(lt, Arc::clone(context));
    let mut h = blake3::Hasher::new();
    h.update(b"mesh-shape/");
    h.update(shape.options().as_bytes());
    for p in options.iter().flat_map(|o| &o.params) {
        if let lumit_core::model::EffectValue::Float(v) = &p.value {
            h.update(p.id.as_bytes());
            h.update(&read(v).to_le_bytes());
        }
    }
    kept(&SCENES, SCENE_BYTES, name_of(&h), || {
        let face = lumit_core::mesh_shape::build::mesh(shape, options.as_ref(), &read);
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &face.positions {
            for a in 0..3 {
                low[a] = low[a].min(p[a]);
                high[a] = high[a].max(p[a]);
            }
        }
        if low[0] > high[0] {
            (low, high) = ([0.0; 3], [0.0; 3]);
        }
        let bounds = Bounds {
            min: low,
            max: high,
        };
        ModelScene {
            nodes: vec![Node {
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
                mesh: Some(0),
                ..Node::default()
            }],
            roots: vec![0],
            meshes: vec![lumit_scene::Mesh {
                name: String::new(),
                bounds,
                primitives: vec![Primitive {
                    positions: face.positions,
                    normals: face.normals,
                    tangents: face.tangents,
                    uv0: face.uv0,
                    indices: face.indices,
                    material: Some(0),
                    ..Primitive::default()
                }],
            }],
            materials: faces(layer),
            bounds,
            ..ModelScene::default()
        }
    })
}

#[must_use]
pub fn last_scene(layer: Uuid) -> Option<Arc<ModelScene>> {
    LAST.lock().ok()?.as_ref()?.get(&layer)?.upgrade()
}

/// The eight corners of the box layer `layer` was last drawn in, in its own
/// pixels, numbered by the bits of x, y and z.
#[must_use]
pub fn layer_box(layer: Uuid) -> Option<[[f32; 3]; 8]> {
    Some(corners(last_scene(layer)?.bounds))
}

#[must_use]
pub fn shape_box(layer: &Layer) -> Option<[[f32; 3]; 8]> {
    let LayerKind::Mesh { shape } = layer.kind else {
        return None;
    };
    let context = Arc::new(ExpressionContext::detached());
    Some(corners(shape_scene(layer, shape, 0.0, &context).bounds))
}

fn corners(bounds: Bounds) -> [[f32; 3]; 8] {
    std::array::from_fn(|i| {
        std::array::from_fn(|k| match i >> k & 1 {
            0 => bounds.min[k],
            _ => bounds.max[k],
        })
    })
}

/// How far along the ray from `origin` by `direction`, in its own pixels,
/// layer `layer` as last drawn is first met, in parts of `direction`.
#[must_use]
pub fn hit(layer: Uuid, origin: [f32; 3], direction: [f32; 3]) -> Option<f32> {
    let scene = last_scene(layer)?;
    crate::model::scene_hit(&scene, glam::Mat4::IDENTITY, None, origin, direction)
        .map(|(along, _)| along)
}

/// Layer `layer`'s rows: its options, then, once it has a depth or a bevel,
/// its faces'.
#[must_use]
pub fn rows(layer: &Layer) -> Vec<EffectInstance> {
    let kept_rows = lumit_core::extrude::kept(layer);
    let mut rows: Vec<EffectInstance> = lumit_core::fx::builtins::instantiate(options_match(layer))
        .map(|rows| options_named(layer.id, kept_rows.first().and_then(Option::as_ref), rows))
        .into_iter()
        .collect();
    if lumit_core::extrude::is_extruded(layer) {
        let tail = kept_rows.get(1..).unwrap_or(&[]);
        rows.extend(crate::model_material::rows_from(
            layer.id,
            tail,
            &faces(layer),
            1,
        ));
    }
    rows
}

/// The options' rows as a layer's list carries them: what it keeps, else the
/// defaults, under this layer's id.
pub(crate) fn options_named(
    layer: Uuid,
    kept: Option<&EffectInstance>,
    defaults: EffectInstance,
) -> EffectInstance {
    let rows = kept.cloned().unwrap_or(defaults);
    EffectInstance {
        id: lumit_core::model_material::material_id(layer, 0),
        custom_name: Some("Geometry options".to_owned()),
        ..rows
    }
}

/// What layer `layer`'s row list says beyond its defaults, for it to keep:
/// each row by its place, `None` where it's as it was.
#[must_use]
pub fn kept_of(layer: &Layer, list: &[EffectInstance]) -> Option<Vec<Option<EffectInstance>>> {
    let file = faces(layer);
    let mut out: Vec<Option<EffectInstance>> = vec![None; 1 + file.len()];
    for rows in list {
        let i = lumit_core::model_material::index_of(layer.id, rows.id)?;
        let baseline = file_rows(layer, i, &file)?;
        let slot = out.get_mut(i)?;
        if rows.params != baseline.params || !rows.enabled {
            *slot = Some(rows.clone());
        }
    }
    // Rows the list doesn't carry, as a flat layer's faces, stay as kept.
    for (i, kept) in lumit_core::extrude::kept(layer).iter().enumerate() {
        if let (Some(slot), false) = (out.get_mut(i), list_holds(list, layer.id, i)) {
            slot.clone_from(kept);
        }
    }
    while out.last().is_some_and(Option::is_none) {
        out.pop();
    }
    Some(out)
}

fn list_holds(list: &[EffectInstance], layer: Uuid, i: usize) -> bool {
    list.iter()
        .any(|r| lumit_core::model_material::index_of(layer, r.id) == Some(i))
}

pub(crate) fn file_rows(layer: &Layer, index: usize, file: &[Material]) -> Option<EffectInstance> {
    match index.checked_sub(1) {
        None => lumit_core::fx::builtins::instantiate(options_match(layer))
            .map(|rows| options_named(layer.id, None, rows)),
        Some(face) => crate::model_material::offered(layer.id, index, file.get(face)?),
    }
}

fn options_match(layer: &Layer) -> &'static str {
    match layer.kind {
        LayerKind::Mesh { shape } => shape.options(),
        _ => lumit_core::extrude::MATCH_NAME,
    }
}
