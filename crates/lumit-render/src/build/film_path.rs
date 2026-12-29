use std::sync::{Arc, Mutex};

use glam::{DMat4, DVec3, Mat4};
use lumit_core::expression::{ExpressionContext, OnLayer};
use lumit_core::fx::effects::film_strip::bed::{self, Bed};
use lumit_core::fx::effects::film_strip::reel::{Reel, MOST_FRAMES};
use lumit_core::fx::effects::film_strip::FilmStrip;
use lumit_core::fx::params::ResolvedStack;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::{Composition, Document, Layer, ShadowMode};
use lumit_core::ribbon::Row;
use lumit_gpu::fx::film_strip::{SheetCells, SheetLay, SheetPart, SheetRow, SHEET_ROWS};
use lumit_scene::{AlphaMode, Material};

use super::raster_scale::Seen;
use crate::draw::LayerInputDraw;
use crate::fxops::LayerInput;
use crate::model::{Behind, ModelDraw};
use crate::model_material::Look;
use crate::realise::Realiser;

mod mesh;
mod pack;

const WIDER: f64 = 1.03;
const CUP: f64 = 0.05;
const MOST_PIECES: f64 = 160.0;
const FINER: f64 = 1.3;
const FRAMES: f64 = 3.0;
const GUTTER: f32 = 8.0;
const LONGEST: f64 = 4096.0;
const LEAST: f64 = 1.0 / 16.0;
const NEAR: f64 = 0.02;
const PAST: f64 = 0.05;
const CELL: f32 = 1.1;
const GLOW: f32 = 0.24;
const ROUGH: f32 = 0.32;

type Place = [[f32; 4]; 4];

pub(super) struct Shot<'a> {
    pub comp: &'a Composition,
    pub layer: &'a Layer,
    pub t: f64,
    pub lt: f64,
    pub context: &'a Arc<ExpressionContext>,
    pub seen: &'a Seen,
}

pub(crate) struct Film {
    strip: FilmStrip,
    reel: Reel,
    lay: SheetLay,
    pieces: Vec<Piece>,
    mm: f32,
    size: [f32; 2],
    cells: LayerInputDraw,
    finest: Vec<f32>,
    made: Mutex<Option<(bool, wgpu::Texture)>>,
}

#[derive(Clone)]
struct Piece {
    rows: std::ops::Range<usize>,
    along: [f64; 2],
    detail: f64,
    seen: bool,
    inner: [f32; 4],
    held: [SheetRow; SHEET_ROWS],
}

struct Strip<'a> {
    rows: &'a [Row],
    width: f64,
    cup: f64,
    across: f64,
    front: f64,
}

pub(crate) fn bed(
    doc: &Document,
    layer: &Layer,
    lt: f64,
    context: &Arc<ExpressionContext>,
) -> Option<(usize, Bed)> {
    let strip = bed::carries(doc, layer)?;
    let at = layer.effects.iter().position(|e| e.id == strip)?;
    let _on = OnLayer::at(Arc::clone(context), lt);
    let strip = lumit_core::comp_graph::time::settled_on_layer(&layer.effects[at], lt);
    Bed::of(&strip, lt).map(|bed| (at, bed))
}

pub(super) fn apart(layer: &Layer, at: usize) -> (Layer, Layer) {
    let (mut strip, mut rest) = (layer.clone(), layer.clone());
    strip.effects = vec![layer.effects[at].clone()];
    strip.styles.clear();
    rest.effects.drain(..=at);
    (strip, rest)
}

pub(super) fn draw(
    shot: &Shot<'_>,
    bed: &Bed,
    stack: &ResolvedStack,
    cells: Vec<LayerInputDraw>,
) -> Option<ModelDraw> {
    let op = stack.get(0)?;
    let (strip, reel) = (FilmStrip::read(op.params), Reel::read(op.params));
    let placement =
        super::parent_world_placement(shot.comp, shot.layer, shot.t, Arc::clone(shot.context))
            .unwrap_or(Mat4::IDENTITY.to_cols_array_2d());
    let rows = bed.laid();
    let across = if strip.across() { -1.0 } else { 1.0 };
    let ribbon = Strip {
        rows: &rows,
        width: bed.width,
        cup: bed.width * CUP * f64::from(strip.curl.clamp(0.0, 100.0)) / 100.0,
        across,
        front: bed.ribbon.front,
    };
    let (mut pieces, size) = pieces(shot.seen, &ribbon, placement);
    let world = shot.seen.placed_by(placement);
    let eye = shot.seen.eye();
    for piece in &mut pieces {
        piece.held = held(bed, piece.along, &ribbon, (world, eye));
    }
    let shape = strip.shape();
    let mm = shape.pitch / bed.pitch as f32;
    let start = f64::from(reel.base) + f64::from(reel.at);
    let offsets = reel.offsets();
    let mut finest = vec![0.0f32; offsets.len()];
    for piece in pieces.iter().filter(|p| p.seen) {
        for film in shown(bed, &reel, piece.along, start) {
            if let Ok(k) = offsets.binary_search(&reel.shown(film)) {
                finest[k] = finest[k].max(piece.detail as f32 / mm);
            }
        }
    }
    let cells = match cells.into_iter().next() {
        Some(LayerInputDraw::Several(list)) if list.len() == finest.len() => {
            let wanted = |(cell, detail): (LayerInputDraw, &f32)| match *detail > 0.0 {
                true => cell,
                false => LayerInputDraw::Absent,
            };
            LayerInputDraw::Several(list.into_iter().zip(&finest).map(wanted).collect())
        }
        _ => LayerInputDraw::Absent,
    };
    let material = Material {
        name: "Film".to_owned(),
        metallic: 0.0,
        roughness: ROUGH,
        alpha_mode: AlphaMode::Blend,
        alpha_cutoff: -1.0,
        double_sided: true,
        ..Material::default()
    };
    let own = &shot.layer.transform.material;
    let casts = (own.casts_shadows != ShadowMode::Off).then(|| {
        let hole = shape.film;
        let turns = f64::from(shape.pitch / hole.hole_pitch);
        let phase = (f64::from(reel.at) * turns).rem_euclid(1.0) - f64::from(hole.hole_phase);
        mesh::casting(
            &ribbon,
            &pieces,
            &shape,
            (bed.window, bed.pitch / turns, phase),
        )
    });
    let scene = mesh::scene(&ribbon, &pieces, size, &material);
    let film = Film {
        lay: SheetLay {
            ends: bed.window.map(|at| at as f32 * mm),
            cut: bed.cut,
            flight: bed.flight.map(|at| at as f32 * mm),
            width: (bed.width * scale_of(world)) as f32,
            cup: (ribbon.cup * scale_of(world)) as f32,
            front: bed.ribbon.front as f32,
            across: across as f32,
            baked: true,
        },
        strip,
        reel,
        size,
        cells,
        finest,
        made: Mutex::new(None),
        pieces,
        mm,
    };
    Some(ModelDraw {
        item: shot.layer.id,
        scene,
        casts,
        placement,
        model_to_comp: Mat4::IDENTITY.to_cols_array_2d(),
        shutter: shutter(shot, placement),
        shutter_scenes: Vec::new(),
        poses: Vec::new(),
        opacity: shot
            .layer
            .transform
            .opacity
            .value_at_with_context(shot.lt, Arc::clone(shot.context)) as f32,
        casts_shadows: own.casts_shadows,
        accepts_shadows: own.accepts_shadows,
        accepts_lights: shot.layer.switches.accepts_lights,
        holdout: own.holdout,
        looks: vec![Look {
            index: 0,
            material,
            pictures: Vec::new(),
            textures: true,
            projector: None,
            plate_from: None,
            film: Some(film),
        }],
        behind: Mutex::new(Behind::Unset),
        own_maps: Mutex::new(None),
    })
}

fn shutter(shot: &Shot<'_>, now: Place) -> Vec<Place> {
    let blur = shot.layer.switches.motion_blur;
    let offsets = blur.then(|| shot.comp.motion_blur.sample_offsets());
    let dt = shot.comp.frame_seconds();
    let placed = |off: &f64| {
        let t = shot.t + off * dt;
        let context = Arc::new(ExpressionContext {
            comp_time: t,
            ..(**shot.context).clone()
        });
        super::parent_world_placement(shot.comp, shot.layer, t, context).unwrap_or(now)
    };
    let shutter: Vec<Place> = offsets.iter().flatten().map(placed).collect();
    match shutter.iter().all(|place| *place == now) {
        true => Vec::new(),
        false => shutter,
    }
}

pub(super) fn carried(m: &mut ModelDraw, outer: Place) {
    if m.looks.iter().any(|look| look.film.is_some()) {
        for place in m.shutter.iter_mut().chain([&mut m.placement]) {
            *place = lumit_gpu::composite::concat_place(outer, *place);
        }
    }
}

fn scale_of(world: DMat4) -> f64 {
    world.determinant().abs().cbrt()
}

fn point(p: [f64; 3]) -> DVec3 {
    DVec3::from_array(p)
}

fn shown(bed: &Bed, reel: &Reel, along: [f64; 2], start: f64) -> std::ops::RangeInclusive<i64> {
    let [a, b] = along.map(|at| bed.film(at, start));
    let ran = [reel.open, reel.close].map(|then| f64::from(then - reel.at));
    let flown = bed.flight.map(|px| (px / bed.pitch).abs());
    let soft = 0.1 + (ran[1] - ran[0]).abs() * 0.3 + flown[0].max(flown[1]);
    let low = a.min(b) + ran[0].min(ran[1]).min(0.0) - soft;
    let high = a.max(b) + ran[0].max(ran[1]).max(0.0) + soft;
    let (low, high) = (low.floor() as i64, high.floor() as i64);
    low..=high.min(low + 2 * i64::from(MOST_FRAMES))
}

fn pieces(seen: &Seen, ribbon: &Strip<'_>, placement: Place) -> (Vec<Piece>, [f32; 2]) {
    let rows = ribbon.rows;
    let ends = |rows: &[Row]| [rows.first(), rows.last()].map(|r| r.map_or(0.0, |r| r.along));
    let [from, to] = ends(rows);
    let long = ribbon.width.max((to - from) / MOST_PIECES);
    let mut out: Vec<Piece> = Vec::new();
    let mut first = 0;
    for i in 1..rows.len() {
        let last = i + 1 == rows.len();
        if last || rows[i].along - rows[first].along >= long * 0.999 {
            out.push(piece(seen, ribbon, first..i + 1, placement));
            first = i;
        }
    }
    within(
        &mut out,
        ribbon.width,
        seen.frame().iter().product::<f64>() * seen.gain().powi(2) * FRAMES,
    );
    let sides = |p: &Piece| {
        let long = (p.along[1] - p.along[0]) * p.detail;
        [long, ribbon.width * WIDER * p.detail].map(|v| v as f32)
    };
    let sizes: Vec<[f32; 2]> = out.iter().map(sides).collect();
    let roomy: Vec<_> = sizes.iter().map(|s| s.map(|v| v + 2.0 * GUTTER)).collect();
    let (places, size) = pack::shelves(&roomy, 2.0 * LONGEST as f32);
    for ((piece, [x, y]), [w, h]) in out.iter_mut().zip(places).zip(sizes) {
        piece.inner = [x + GUTTER, y + GUTTER, w, h];
    }
    (out, size)
}

fn piece(seen: &Seen, ribbon: &Strip<'_>, rows: std::ops::Range<usize>, placement: Place) -> Piece {
    let world = seen.placed_by(placement);
    let grown = scale_of(world);
    let these = &ribbon.rows[rows.clone()];
    let [mut low, mut high] = [[f64::MAX; 2], [f64::MIN; 2]];
    let (mut nearest, mut in_front, mut behind) = (f64::MAX, false, false);
    for row in these {
        for side in [-0.5, 0.0, 0.5] {
            let at = point(row.at) + point(row.across) * side * ribbon.width;
            let [x, y, w] = seen.project(world.transform_point3(at));
            if w <= NEAR {
                behind = true;
                continue;
            }
            in_front = true;
            nearest = nearest.min(w);
            for (k, v) in [x / w, y / w].into_iter().enumerate() {
                (low[k], high[k]) = (low[k].min(v), high[k].max(v));
            }
        }
    }
    let frame = seen.frame();
    let overlaps = (0..2).all(|k| {
        let past = frame[k] * PAST;
        low[k] < frame[k] + past && high[k] > -past
    });
    let seen_now = in_front && (behind || overlaps);
    let along = [these.first(), these.last()].map(|r| r.map_or(0.0, |r| r.along));
    let longest = (along[1] - along[0]).max(ribbon.width * WIDER).max(1e-6);
    let most = (LONGEST - 2.0 * f64::from(GUTTER)) / longest;
    let wanted = match seen_now {
        true => grown / nearest.max(NEAR) * FINER * seen.gain(),
        false => LEAST,
    };
    Piece {
        rows,
        along,
        detail: (((wanted.max(LEAST)).log2() * 4.0).ceil() / 4.0)
            .exp2()
            .min(most),
        seen: seen_now,
        inner: [0.0; 4],
        held: [SheetRow::default(); SHEET_ROWS],
    }
}

fn within(pieces: &mut [Piece], width: f64, area: f64) {
    let step = 0.25f64.exp2();
    let covers = |pieces: &[Piece]| -> f64 {
        let each = |p: &Piece| (p.along[1] - p.along[0]) * width * WIDER * p.detail * p.detail;
        pieces.iter().map(each).sum()
    };
    let mut most = pieces.iter().map(|p| p.detail).fold(LEAST, f64::max);
    while covers(pieces) > area && most > LEAST / 4.0 {
        most /= step;
        for piece in pieces.iter_mut() {
            piece.detail = piece.detail.min(most);
        }
    }
}

fn held(
    bed: &Bed,
    [from, to]: [f64; 2],
    ribbon: &Strip<'_>,
    (world, eye): (DMat4, DVec3),
) -> [SheetRow; SHEET_ROWS] {
    let turned = |v: [f64; 3], by: f64| {
        let v = world.transform_vector3(point(v) * by).normalize_or_zero();
        v.as_vec3().to_array()
    };
    std::array::from_fn(|k| {
        let part = k as f64 / (SHEET_ROWS - 1) as f64;
        let row = bed.at(from + (to - from) * part);
        let at = world.transform_point3(point(row.at)) - eye;
        SheetRow {
            at: at.as_vec3().to_array(),
            across: turned(row.across, ribbon.across),
            ahead: turned(row.ahead, ribbon.front),
        }
    })
}

impl Film {
    pub(crate) fn pictures(&self) -> &[LayerInputDraw] {
        match &self.cells {
            LayerInputDraw::Several(list) => list,
            _ => &[],
        }
    }

    fn sizes(&self, scale: f32, most: u32) -> ([u32; 2], [f32; 2], [u32; 2]) {
        let of = self.pictures().iter().find_map(LayerInputDraw::size);
        let of = of.unwrap_or([1.0; 2]);
        let fits = |side: f32| (side as u32).clamp(1, most);
        let sheet = self.size.map(|side| fits((side * scale).round()));
        (sheet, of, of.map(|side| fits((side * scale).ceil())))
    }

    pub(crate) fn holds(&self, scale: f32, most: u32) -> [[u32; 2]; 3] {
        let (sheet, _, side) = self.sizes(scale, most);
        let cells = self.cells(side.map(|v| v as f32), scale, most);
        [sheet, cells.size, side]
    }

    fn cells(&self, side: [f32; 2], scale: f32, most: u32) -> SheetCells {
        let across = self.strip.across();
        let gate = self.strip.shape().gate_upright(across);
        let crop = self
            .strip
            .crop(gate[0] / gate[1], side[0] / side[1].max(1.0));
        let size = |detail: &f32| -> [f32; 2] {
            std::array::from_fn(|k| {
                let wanted = gate[k] * detail * scale * CELL;
                wanted.min(side[k] * crop[k]).ceil().max(1.0)
            })
        };
        let mut sizes: Vec<[f32; 2]> = self.finest.iter().map(size).collect();
        let covers: f32 = sizes.iter().map(|[w, h]| w * h).sum();
        let shrink = (side[0] * side[1] * FRAMES as f32 / covers.max(1.0)).sqrt();
        if shrink < 1.0 {
            for side in sizes.iter_mut().flatten() {
                *side = (*side * shrink).ceil().max(1.0);
            }
        }
        let (places, size) = pack::shelves(&sizes, most as f32);
        let rects = places.iter().zip(&sizes);
        SheetCells {
            rects: rects
                .map(|(at, size)| [at[0], at[1], size[0], size[1]].map(|v| v as u32))
                .collect(),
            size: size.map(|v| v as u32),
            crop,
        }
    }
}

impl Realiser<'_> {
    pub(crate) fn film_look(&self, look: &Look, film: &Film, baked: bool) -> Option<Filmed> {
        let sheet = self.film_sheet(film, baked)?;
        let mut material = look.material.clone();
        if !baked {
            material.emissive = [1.0; 3];
            material.emissive_strength = GLOW * film.strip.backlight.max(0.0) / 100.0;
        }
        let glow = (!baked).then(|| sheet.clone());
        Some((material, [Some(sheet), glow, None, None]))
    }

    fn film_sheet(&self, film: &Film, baked: bool) -> Option<wgpu::Texture> {
        let mut made = film.made.lock().ok()?;
        if let Some((_, sheet)) = made.as_ref().filter(|(as_baked, _)| *as_baked == baked) {
            return Some(sheet.clone());
        }
        let scale = self.render_scale;
        let most = self.ctx.device.limits().max_texture_dimension_2d;
        let (size, of, side) = film.sizes(scale, most);
        let by = [0, 1].map(|k| size[k] as f32 / film.size[k].max(1.0));
        let parts: Vec<SheetPart> = (film.pieces.iter())
            .map(|p| p.part(film.mm, by, size))
            .collect();
        let picture = |k: usize| {
            let slot = std::slice::from_ref(film.pictures().get(k)?);
            match self.several(slot, side[0], side[1], (of[0], of[1]), None) {
                LayerInput::Several(mut made) => match made.pop()?.0 {
                    LayerInput::Texture(t) | LayerInput::Named(t, _) => Some(t),
                    _ => None,
                },
                _ => None,
            }
        };
        let pictures = (0..film.finest.len()).map(picture);
        let cells = film.cells(side.map(|v| v as f32), scale, most);
        let finest = film.finest.iter().copied().fold(0.0, f32::max) * scale;
        let sheet = crate::gpufx_film_strip::sheet(
            (self.fx, &self.ctx),
            (&film.strip, &film.reel),
            (&SheetLay { baked, ..film.lay }, &parts, size),
            (&cells, pictures, finest),
        );
        *made = Some((baked, sheet.clone()));
        Some(sheet)
    }
}

pub(crate) type Filmed = (Material, [Option<wgpu::Texture>; 4]);

impl Piece {
    fn part(&self, mm: f32, by: [f32; 2], size: [u32; 2]) -> SheetPart {
        let [x, y, w, h] = self.inner;
        let [left, top, wide, tall] = [x * by[0], y * by[1], w * by[0], h * by[1]];
        let room = GUTTER * by[0].min(by[1]);
        let [x, y] = [left - room, top - room].map(|v| v.floor().max(0.0));
        let to = [left + wide + room, top + tall + room];
        let to = [0, 1].map(|k| to[k].ceil().min(size[k] as f32));
        let [from, long] = [self.along[0], self.along[1] - self.along[0]].map(|v| v as f32 * mm);
        SheetPart {
            rect: [x, y, to[0] - x, to[1] - y].map(|v| v as u32),
            inner: [left - x, top - y, wide, tall],
            along: [from, long],
            px: long / wide.max(1e-6),
            rows: self.held,
        }
    }
}
