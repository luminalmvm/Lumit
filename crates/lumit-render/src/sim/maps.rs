use std::sync::Arc;

use lumit_budget::{Reservation, Tier};
use lumit_core::fx::params::{ParamId, ResolvedFx, ResolvedStack};
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::points::stepped::collider::Collider;
use lumit_core::model::Layer;
use lumit_gpu::fx::phys_map::{map_size, MapCells, PhysMap};
use lumit_gpu::fx::phys_sim::MAP_HEAD;
use lumit_gpu::GpuContext;

use super::Source;

const ROW: &str = "physical_emitter_layer";
const LAYER: u32 = 5;
const COLOUR: u32 = 1;
const EMPTY: u32 = 2;
const EDGE: u32 = 25;

#[derive(Clone, Copy)]
pub(crate) struct Picture<'a> {
    pub(crate) tex: &'a wgpu::Texture,
    pub(crate) size: [f32; 2],
    pub(crate) name: Option<u128>,
}

#[derive(Clone)]
pub(super) struct Map {
    pub(super) name: [u8; 32],
    pub(super) size: [f32; 2],
    head: [u32; 8],
    body: Arc<Vec<u32>>,
    _held: Arc<Reservation>,
}

pub(super) fn emitter<'a>(src: &Source<'a>) -> Option<&'a Layer> {
    let Some(id) = src.inst.layer_ref(ROW) else {
        return Some(src.layer);
    };
    src.comp
        .layers
        .iter()
        .find(|l| l.id == id && l.id != src.layer.id)
}

pub(crate) fn own_slot(op: &ResolvedFx<'_>) -> Option<usize> {
    let physical =
        op.def.schema().match_name == "particulate" && !op.params.layer_bound(ParamId::new(ROW));
    physical.then(|| op.def.schema().layer_inputs().position(|row| row == ROW))?
}

pub(crate) fn own_input_at(ops: &ResolvedStack) -> Option<usize> {
    let mut systems = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| op.def.schema().match_name == "particulate");
    let (first, _) = systems.next()?;
    systems
        .any(|(_, op)| own_slot(&op).is_some())
        .then_some(first)
}

#[must_use]
pub(super) fn wanted(s: &Settings) -> bool {
    s.shape == LAYER || s.shape_density != 0
}

fn resolution(src: &Source<'_>) -> u32 {
    match src.inst.param("emitter_resolution") {
        Some(lumit_core::model::EffectValue::Choice(value)) => *value,
        _ => 0,
    }
}

pub(super) fn name_of(picture: &Picture<'_>, s: &Settings, src: &Source<'_>) -> Option<u128> {
    let words = [
        picture.tex.width(),
        picture.tex.height(),
        picture.size[0].to_bits(),
        picture.size[1].to_bits(),
        resolution(src),
        s.layer_reads,
        s.layer_contrast.to_bits(),
        s.layer_threshold.to_bits(),
        u32::from(s.layer_colour > 0.0),
    ];
    let words: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    Some(crate::cache::folded(b"emittermap/", picture.name?, &words))
}

pub(super) fn refusal(ctx: &GpuContext, picture: &Picture<'_>, src: &Source<'_>) -> (u64, u64) {
    let (w, h) = map_size(picture.tex.width(), picture.tex.height(), resolution(src));
    let bytes = u64::from(w) * u64::from(h) * 8;
    let free = |tier| ctx.ledger().free(tier);
    (bytes, free(Tier::Vram).min(free(Tier::Ram)))
}

pub(super) fn read(
    ctx: &GpuContext,
    pipe: &PhysMap,
    picture: &Picture<'_>,
    s: &Settings,
    src: &Source<'_>,
) -> Option<Map> {
    let cells = pipe.cells(
        ctx,
        picture.tex,
        resolution(src),
        s.layer_reads,
        s.layer_contrast,
        s.layer_threshold,
    )?;
    let bytes = cells.cells.len() as u64 * 8;
    let held = ctx.ledger().reserve(Tier::Ram, bytes).ok()?;
    Some(made(&cells, picture.size, s.layer_colour > 0.0, held))
}

fn made(m: &MapCells, size: [f32; 2], colour: bool, held: Reservation) -> Map {
    let weight = |c: u32| c >> 24;
    let total: u64 = m.cells.iter().map(|&c| u64::from(weight(c))).sum();
    let mut sum = 0u64;
    let cdf = m.cells.iter().map(|&c| {
        sum += u64::from(weight(c));
        if total == 0 {
            0.0f32.to_bits()
        } else {
            ((sum as f64 / total as f64) as f32).to_bits()
        }
    });
    let mut body = Vec::with_capacity(m.cells.len() * 2);
    body.extend(cdf);
    body.extend_from_slice(&m.cells);
    let w = m.w.max(1) as usize;
    let mut lo = [u32::MAX; 2];
    let mut hi = [0u32; 2];
    for (i, &c) in m.cells.iter().enumerate() {
        if weight(c) > EDGE {
            let at = [(i % w) as u32, (i / w) as u32];
            for k in 0..2 {
                lo[k] = lo[k].min(at[k]);
                hi[k] = hi[k].max(at[k] + 1);
            }
        }
    }
    let (bw, bh) = (m.w.max(1) as f32, m.h.max(1) as f32);
    let bbox = if lo[0] > hi[0] {
        [0.0, 1.0, 0.0, 1.0]
    } else {
        [
            lo[0] as f32 / bw,
            hi[0] as f32 / bw,
            lo[1] as f32 / bh,
            hi[1] as f32 / bh,
        ]
    };
    let flags = (u32::from(colour) * COLOUR) | (u32::from(total == 0) * EMPTY);
    let head = [
        m.w,
        m.h,
        flags,
        0,
        bbox[0].to_bits(),
        bbox[1].to_bits(),
        bbox[2].to_bits(),
        bbox[3].to_bits(),
    ];
    let mut h = blake3::Hasher::new_derive_key("lumit physical map 1");
    for word in head.iter().chain(&m.cells) {
        h.update(&word.to_le_bytes());
    }
    Map {
        name: *h.finalize().as_bytes(),
        size,
        head,
        body: Arc::new(body),
        _held: Arc::new(held),
    }
}

pub(super) fn quad(
    src: &Source<'_>,
    size: Option<[f32; 2]>,
    lt: f64,
    ppm: f64,
    or: [f32; 3],
) -> [f32; 12] {
    let point = [
        or[0], or[1], or[2], 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0,
    ];
    let (Some(size), Some(layer)) = (size, emitter(src)) else {
        return point;
    };
    if matches!(
        src.inst.param("emitter_density"),
        Some(lumit_core::model::EffectValue::Bool(true))
    ) && !matches!(
        src.inst.param("emitter_shape"),
        Some(lumit_core::model::EffectValue::Choice(5))
    ) {
        let frame = [src.comp.width as f32, src.comp.height as f32];
        let extent = match src.inst.param("density_placement") {
            Some(lumit_core::model::EffectValue::Choice(1)) => Some(frame),
            Some(lumit_core::model::EffectValue::Choice(2)) => Some(size),
            _ => None,
        };
        if let Some([w, h]) = extent {
            let scale = (1.0 / ppm.max(1e-6)) as f32;
            return [
                (frame[0] - w) * 0.5 * scale,
                (h - frame[1]) * 0.5 * scale,
                0.0,
                w * scale,
                1.0,
                0.0,
                0.0,
                h * scale,
                0.0,
                -1.0,
                0.0,
                0.0,
            ];
        }
    }
    let tc = lt + src.layer.start_offset.0.to_f64();
    let context = src.context(tc);
    let seen = Collider::of_in_3d(src.doc, src.comp, src.layer, layer, tc, &context);
    let place = seen.to_layer();
    let at = |x: f32, y: f32| {
        let p = place.point((f64::from(x), f64::from(y), 0.0));
        [p.0 / ppm, -p.1 / ppm, -p.2 / ppm]
    };
    let o = at(0.0, 0.0);
    let edge = |p: [f64; 3]| {
        let d = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let unit = if len > 0.0 {
            d.map(|c| c / len)
        } else {
            [0.0; 3]
        };
        (unit.map(|c| c as f32), len as f32)
    };
    let (x, w) = edge(at(size[0], 0.0));
    let (y, h) = edge(at(0.0, size[1]));
    let o = o.map(|c| c as f32);
    if !o.iter().chain(&x).chain(&y).all(|v| v.is_finite()) {
        return point;
    }
    [
        o[0], o[1], o[2], w, x[0], x[1], x[2], h, y[0], y[1], y[2], 0.0,
    ]
}

impl Map {
    pub(super) fn bbox(&self) -> [f32; 4] {
        [4, 5, 6, 7].map(|i| f32::from_bits(self.head[i]))
    }
}

pub(crate) fn unsquare(c: [[f64; 2]; 4]) -> Option<[[f32; 4]; 3]> {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = c;
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
    let den = dx1 * dy2 - dx2 * dy1;
    if den.abs() < 1e-12 {
        return None;
    }
    let g = (sx * dy2 - dx2 * sy) / den;
    let h = (dx1 * sy - sx * dy1) / den;
    let m = [
        [x1 - x0 + g * x1, x3 - x0 + h * x3, x0],
        [y1 - y0 + g * y1, y3 - y0 + h * y3, y0],
        [g, h, 1.0],
    ];
    let cof =
        |r0: usize, c0: usize, r1: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
    let inv = [
        [cof(1, 1, 2, 2), -cof(0, 1, 2, 2), cof(0, 1, 1, 2)],
        [-cof(1, 0, 2, 2), cof(0, 0, 2, 2), -cof(0, 0, 1, 2)],
        [cof(1, 0, 2, 1), -cof(0, 0, 2, 1), cof(0, 0, 1, 1)],
    ];
    let det = m[0][0] * inv[0][0] + m[0][1] * inv[1][0] + m[0][2] * inv[2][0];
    if det.abs() < 1e-12 || !inv.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let k = if det > 0.0 { 1.0 } else { -1.0 };
    Some(inv.map(|r| [(r[0] * k) as f32, (r[1] * k) as f32, (r[2] * k) as f32, 0.0]))
}

#[must_use]
pub(super) fn words(
    map: Option<&Map>,
    quads: [[f32; 12]; 2],
    bursts: [[u32; 12]; 2],
    trace: &[[f32; 4]],
) -> Vec<u32> {
    let body = map.map_or(0, |m| m.body.len());
    let mut out = Vec::with_capacity(MAP_HEAD + body + trace.len() * 4);
    out.extend_from_slice(&map.map_or([0; 8], |m| m.head));
    if let Some(nodes) = out.get_mut(3) {
        *nodes = trace.len() as u32;
    }
    out.extend(quads.iter().flatten().map(|v| v.to_bits()));
    out.extend(bursts.iter().flatten());
    if let Some(m) = map {
        out.extend_from_slice(&m.body);
    }
    out.extend(trace.iter().flatten().map(|v| v.to_bits()));
    out
}

pub(super) fn missing_path(src: &Source<'_>, shape: u32, trace: &[[f32; 4]]) -> bool {
    shape == 7
        && trace.len() < 2
        && matches!(
            src.inst.param("path_from"),
            Some(lumit_core::model::EffectValue::Choice(2))
        )
}

pub(crate) fn path_trace(src: &Source<'_>, lt: f64, ppm: f64) -> Vec<[f32; 4]> {
    use lumit_core::model::EffectValue;
    if !matches!(src.inst.param("path_from"), Some(EffectValue::Choice(2))) {
        return trace(&emitter_path(src, lt), ppm);
    }
    let Some(layer) = src
        .inst
        .layer_ref("motion_path_layer")
        .and_then(|id| src.comp.layers.iter().find(|l| l.id == id))
    else {
        return Vec::new();
    };
    let tc = lt + src.layer.start_offset.0.to_f64();
    let mut points = lumit_core::motion_path::trace(src.comp, src.layer, layer, &src.context(tc));
    if super::drape::lay(src, lt, &mut points).is_none() {
        return Vec::new();
    }
    let mut out: Vec<[f32; 4]> = Vec::with_capacity(points.len());
    for [x, y, z] in points {
        let [x, y, z] = [x, -y, -z].map(|v| (v / ppm) as f32);
        let mut arc = 0.;
        if let Some(&[a, b, c, last]) = out.last() {
            arc = last + ((x - a).powi(2) + (y - b).powi(2) + (z - c).powi(2)).sqrt();
            if arc <= last {
                continue;
            }
        }
        if ![x, y, z, arc].iter().all(|v| v.is_finite()) {
            return Vec::new();
        }
        out.push([x, y, z, arc]);
    }
    out
}

pub(super) fn follow(
    src: &Source<'_>,
    shape: u32,
    trace: &[[f32; 4]],
    words: &mut Vec<u32>,
) -> u32 {
    if shape != 7 || trace.len() < 2 || !follows(src) {
        return 0;
    }
    words.extend(trace.iter().flatten().map(|v| v.to_bits()));
    trace.len() as u32
}

pub(super) fn parts_in(src: &Source<'_>, s: &lumit_core::fx::phys::settings::Settings) -> u32 {
    let behaves = s.shape == 7 && follows(src);
    let extra = if behaves {
        lumit_gpu::fx::phys_pipes::STEP_BEHAVIOURS
    } else {
        0
    };
    super::phys::parts(s) | extra
}

fn follows(src: &Source<'_>) -> bool {
    matches!(
        src.inst.param("follow_path"),
        Some(lumit_core::model::EffectValue::Bool(true))
    )
}

pub(super) fn emitter_path(src: &Source<'_>, lt: f64) -> lumit_core::mask::MaskPolyline {
    lumit_core::mask::effect_path_at(src.inst, "mask_path", true, Some(src.layer), lt)
}

pub(super) fn trace(path: &lumit_core::mask::MaskPolyline, ppm: f64) -> Vec<[f32; 4]> {
    let k = (1.0 / ppm) as f32;
    path.points
        .iter()
        .zip(&path.arc)
        .map(|(p, arc)| [p[0] * k, -p[1] * k, 0.0, arc * k])
        .filter(|n| n.iter().all(|v| v.is_finite()))
        .collect()
}

pub(super) fn bursts(plan: &lumit_core::fx::phys::emit_plan::Plan) -> [[u32; 12]; 2] {
    let mut out = [[0; 12]; 2];
    let shots = plan.launches.iter().filter(|l| l.mode != 0);
    for (slot, l) in out.iter_mut().zip(shots) {
        let pose = &plan.births[usize::from(l.mode != 1)];
        let bias = if l.mode == 1 {
            [0.0; 3]
        } else {
            pose.dir.map(|v| -v)
        };
        let f = |v: f32| v.to_bits();
        *slot = [
            l.base as u32,
            l.mode,
            f(plan.settings.shot_burst_speed),
            0,
            f(bias[0]),
            f(bias[1]),
            f(bias[2]),
            0,
            f(pose.pos[0]),
            f(pose.pos[1]),
            f(pose.pos[2]),
            0,
        ];
    }
    out
}

pub(crate) fn ppm_at(src: &Source<'_>, lt: f64) -> f64 {
    super::reads::inputs(src, lt)
        .map_or(600.0, |i| f64::from(i.rows.physical_time.pixels_per_metre))
        .max(0.001)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::sync::Arc;

    use lumit_core::anim::Property;
    use lumit_core::model::{
        Composition, Document, EffectValue, Layer, LayerKind, LinearColour, ProjectItem, SolidDef,
        Switches, TransformGroup,
    };
    use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
    use uuid::Uuid;

    use crate::headless::HeadlessRenderer;

    fn solid(doc: &mut Document, w: u32, h: u32, colour: [f32; 4]) -> Layer {
        let def = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Solid".into(),
            colour: LinearColour(colour),
            width: w,
            height: h,
            extra: serde_json::Map::new(),
        }));
        Layer {
            graph: Default::default(),
            markers: Vec::new(),
            id: Uuid::now_v7(),
            name: "Solid".into(),
            kind: LayerKind::Solid { def },
            in_point: CompTime(Rational::ZERO),
            out_point: CompTime(Rational::new(10, 1).unwrap()),
            start_offset: CompTime(Rational::ZERO),
            transform: TransformGroup {
                anchor_x: Property::fixed(f64::from(w) * 0.5),
                anchor_y: Property::fixed(f64::from(h) * 0.5),
                position_x: Property::fixed(160.0),
                position_y: Property::fixed(90.0),
                rotation: Property::fixed(-20.0),
                ..TransformGroup::default()
            },
            matte: None,
            parent: None,
            label: 2,
            volume_db: Property::zero(),
            pan: Property::zero(),
            audio_only: false,
            audio_streams: Default::default(),
            adjustment: false,
            pitch_follows_speed: false,
            audio_routes: Default::default(),
            audio_gain_db: 0.0,
            automation: Default::default(),
            duck: None,
            retime: None,
            interpolation: Default::default(),
            parked_flow: None,
            grade_versions: None,
            graph_inputs: None,
            blend: Default::default(),
            masks: Vec::new(),
            paint: Vec::new(),
            puppet: None,
            effects: Vec::new(),
            styles: Vec::new(),
            switches: Switches::default(),
            extra: serde_json::Map::new(),
        }
    }

    fn document() -> (Arc<Document>, Uuid) {
        let mut doc = Document::new();
        let mut mark = solid(&mut doc, 320, 120, [0.9, 0.3, 0.1, 1.0]);
        mark.masks = vec![lumit_core::mask::Mask::star(160.0, 60.0, 140.0, 40.0, 5)];
        let mut ground = solid(&mut doc, 320, 180, [0.0; 4]);
        ground.transform.rotation = Property::fixed(0.0);
        let mut e = lumit_core::fx::builtins::instantiate("particulate").unwrap();
        let mut set = |id: &str, value: EffectValue| {
            e.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
        };
        set("emitter_shape", EffectValue::Choice(5));
        set("physical_emitter_layer", EffectValue::Layer(Some(mark.id)));
        set("layer_colour", EffectValue::Float(Property::fixed(1.0)));
        set("physical_rate", EffectValue::Float(Property::fixed(3000.0)));
        let key = |frame: i64, value: f64| lumit_core::anim::Keyframe {
            time: Rational::new(frame, 30).unwrap(),
            value,
            interp_in: lumit_core::anim::SideInterp::Linear,
            interp_out: lumit_core::anim::SideInterp::Linear,
        };
        let keys = |k: Vec<lumit_core::anim::Keyframe>| {
            EffectValue::Float(Property {
                animation: lumit_core::anim::Animation::Keyframed(k),
                extra: serde_json::Map::new(),
            })
        };
        set("burst_mode", EffectValue::Choice(2));
        set(
            "emit_burst_interval",
            EffectValue::Float(Property::fixed(3.0)),
        );
        set(
            "simulation_speed",
            keys(vec![key(0, 100.0), key(3, 0.0), key(5, 250.0)]),
        );
        let mut back = lumit_core::fx::builtins::instantiate("timewarp").unwrap();
        let mut warp = |id: &str, value: EffectValue| {
            back.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
        };
        warp("adjust", EffectValue::Choice(1));
        warp("method", EffectValue::Choice(0));
        warp("source_frame", keys(vec![key(0, 8.0), key(8, 0.0)]));
        let mut lap = lumit_core::fx::builtins::instantiate("time_loop").unwrap();
        let mut looped = |id: &str, v: f64| {
            lap.params.iter_mut().find(|p| p.id == id).unwrap().value =
                EffectValue::Float(Property::fixed(v));
        };
        looped("duration", 0.2);
        looped("fade_length", 0.0);
        ground.effects = vec![e, back, lap];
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
            id: Uuid::now_v7(),
            name: "Map".into(),
            width: 320,
            height: 180,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(10, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![ground, mark],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        let id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        (Arc::new(doc), id)
    }

    #[test]
    fn a_map_is_read_once_while_its_picture_keeps_its_name() {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            return;
        };
        let (doc, comp, layer, [_, effect]) = super::super::phys_air::tests::document();
        let with = |contrast: f64| {
            let mut doc = (*doc).clone();
            let effects = &mut doc.comp_mut(comp).unwrap().layers[0].effects;
            let e = effects.iter_mut().find(|e| e.id == effect).unwrap();
            let mut set = |id: &str, value| {
                e.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
            };
            set("emitter_shape", EffectValue::Choice(5));
            let contrast = Property::fixed(contrast);
            set("layer_reads", EffectValue::Choice(1));
            set("emit_contrast", EffectValue::Float(contrast));
            Arc::new(doc)
        };
        let picture = |lit: usize| {
            let mut px = vec![0.0f32; 16 * 8 * 4];
            for p in px.chunks_exact_mut(4).take(lit) {
                p.copy_from_slice(&[0.35, 0.35, 0.35, 0.7]);
            }
            lumit_gpu::fx::common::upload_linear_f32(&ctx, &px, 16, 8)
        };
        let (one, two) = (picture(16), picture(64));
        let docs = [with(1.0), with(3.0)];
        let read = |doc: usize, tex: &wgpu::Texture, name: Option<u128>| {
            let none = lumit_core::fx::drivers::NO_CLONE;
            let src = super::Source::find(&docs[doc], comp, layer, effect, none).unwrap();
            let picture = super::Picture {
                tex,
                size: [16.0, 8.0],
                name,
            };
            let map = super::super::phys::map_of(&ctx, &src, 0.0, Some(picture));
            map.unwrap().name
        };
        let first = read(0, &one, None);
        let second = read(0, &two, None);
        assert_ne!(first, second);
        assert_eq!(read(0, &one, Some(1)), first);
        assert_eq!(read(0, &two, Some(1)), first, "the kept map was read");
        assert_eq!(read(0, &two, Some(2)), second);
        assert_ne!(read(1, &one, Some(1)), first, "Contrast makes a new map");
        assert_eq!(read(0, &one, Some(1)), first);
    }

    #[test]
    fn a_jump_and_a_play_give_the_same_map() {
        let _alone = lumit_gpu::test_support::lease();
        let Ok(mut played) = HeadlessRenderer::new() else {
            return;
        };
        let (doc, comp) = document();
        let quality = crate::plan::Quality::default();
        let mut last = Vec::new();
        for f in 0..=8 {
            last = played
                .render_preview_linear(&doc, comp, f, quality)
                .unwrap()
                .0;
        }
        let mut jumped = HeadlessRenderer::new().unwrap();
        let jump = jumped
            .render_preview_linear(&doc, comp, 8, quality)
            .unwrap()
            .0;
        let still = played
            .render_preview_linear(&doc, comp, 0, quality)
            .unwrap()
            .0;
        assert!(last != still, "particles were born");
        assert!(jump == last, "the jump drew what the play drew");

        let mut fine = (*doc).clone();
        let layers = &mut fine.comp_mut(comp).unwrap().layers;
        let params = &mut layers[0].effects[0].params;
        let resolution = params
            .iter_mut()
            .find(|p| p.id == "emitter_resolution")
            .unwrap();
        resolution.value = EffectValue::Choice(2);
        let fine = Arc::new(fine);
        let detail = played
            .render_preview_linear(&fine, comp, 0, quality)
            .unwrap()
            .0;
        assert!(detail != still, "the finer emitter reused the standard map");
        let fresh = jumped
            .render_preview_linear(&fine, comp, 0, quality)
            .unwrap()
            .0;
        assert!(
            fresh == detail,
            "the finer map depended on playback history"
        );

        let mut plain = (*doc).clone();
        let mut e = lumit_core::fx::builtins::instantiate("particulate").unwrap();
        for p in &mut e.params {
            p.value = match p.id.as_str() {
                "emitter_position_x" => EffectValue::Float(Property::fixed(160.0)),
                "emitter_position_y" => EffectValue::Float(Property::fixed(90.0)),
                "physical_rate" | "particle_speed" => EffectValue::Float(Property::fixed(300.0)),
                _ => continue,
            };
        }
        for item in &mut plain.items {
            if let ProjectItem::Composition(c) = item {
                let c = std::sync::Arc::make_mut(c);
                c.layers[0].effects = vec![e.clone()];
            }
        }
        let plain = Arc::new(plain);
        let frames: Vec<_> = (0..=12)
            .map(|f| {
                played
                    .render_preview_linear(&plain, comp, f, quality)
                    .unwrap()
                    .0
            })
            .collect();
        for f in [12, 8, 6, 4, 2] {
            let back = jumped
                .render_preview_linear(&plain, comp, f, quality)
                .unwrap()
                .0;
            assert!(
                back == frames[f as usize],
                "a jump back to {f} drew the play"
            );
        }

        let mut shaped = (*plain).clone();
        for item in &mut shaped.items {
            if let ProjectItem::Composition(c) = item {
                let c = std::sync::Arc::make_mut(c);
                let mark = c.layers[1].id;
                for p in &mut c.layers[0].effects[0].params {
                    p.value = match p.id.as_str() {
                        "emitter_shape" => EffectValue::Choice(1),
                        "emitter_filled" | "emitter_density" => EffectValue::Bool(true),
                        "ellipse_height" => EffectValue::Float(Property::fixed(40.0)),
                        "emitter_depth" => EffectValue::Float(Property::fixed(200.0)),
                        "emitter_turn" => EffectValue::Float(Property::fixed(30.0)),
                        "physical_emitter_layer" => EffectValue::Layer(Some(mark)),
                        _ => continue,
                    };
                }
            }
        }
        let shaped = Arc::new(shaped);
        let mut play = HeadlessRenderer::new().unwrap();
        let mut last = Vec::new();
        for f in 0..=8 {
            last = play
                .render_preview_linear(&shaped, comp, f, quality)
                .unwrap()
                .0;
        }
        let jump = HeadlessRenderer::new()
            .unwrap()
            .render_preview_linear(&shaped, comp, 8, quality)
            .unwrap()
            .0;
        assert!(last != frames[8], "the shaped emitter drew its own picture");
        assert!(jump == last, "the shaped emitter's jump drew the play");

        let mut tight = HeadlessRenderer::new().unwrap();
        tight.set_memory_budgets(4 << 20, 8 << 30);
        assert!(
            tight
                .render_preview_linear(&plain, comp, 4, quality)
                .is_err(),
            "a walk with no room fails the frame rather than drawing the layer"
        );
        assert!(tight.over_budget().is_some_and(|o| o.wanted > o.budget));
    }
}
