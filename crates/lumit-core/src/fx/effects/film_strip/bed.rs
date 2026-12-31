use std::sync::{Arc, Mutex, PoisonError};

use super::reel::{self, MOST_FRAMES};
use super::{live, FilmStrip, MOTION_PATH};
use crate::fx::effects::grade_group::is_reference;
use crate::grade::groups;
use crate::model::{
    Composition, Document, EffectInstance, EffectNamespace, EffectValue, Layer, LayerKind,
};
use crate::motion_path::Trail;
use crate::ribbon::{between, Lay, Ribbon, Row, Way};
use uuid::Uuid;

const KEPT: usize = 24;
const ROLLS: usize = 32;
const MOST_LAPS: f64 = 1.0e6;

type Kept = Vec<(u128, Option<Arc<Ribbon>>)>;

static RIBBONS: Mutex<Kept> = Mutex::new(Vec::new());

#[derive(Debug, Clone, PartialEq)]
pub struct Bed {
    pub ribbon: Arc<Ribbon>,
    pub width: f64,
    pub pitch: f64,
    pub laps: i32,
    pub window: [f64; 2],
    pub cut: bool,
    pub flight: [f64; 2],
    flies: bool,
    name: u128,
}

pub(super) fn follows(e: &EffectInstance) -> bool {
    matches!(e.param("follow"), Some(EffectValue::Choice(v)) if *v == MOTION_PATH)
}

fn first(doc: &Document, layer: &Layer) -> Option<Uuid> {
    let able = |e: &&EffectInstance| live(e) && follows(e) && !on_a_clip(doc, layer, e.id);
    let of = |stack: &[EffectInstance]| stack.iter().find(able).map(|e| e.id);
    match layer.effects.iter().any(is_reference) {
        true => of(&groups::expanded(doc, &layer.effects, layer.start_offset.0)),
        false => of(&layer.effects),
    }
}

fn on_a_clip(doc: &Document, layer: &Layer, id: Uuid) -> bool {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return false;
    };
    let on = |stack: &[EffectInstance]| {
        stack.iter().any(|e| e.id == id) || groups::holder(doc, stack, id).is_some()
    };
    clips.iter().any(|clip| on(&clip.effects))
}

fn over_what_is_below(e: &EffectInstance) -> bool {
    let def = crate::fx::catalogue::BUILTIN_DEFS.get(&e.effect.match_name);
    let ours = e.effect.namespace == EffectNamespace::Lfx;
    e.enabled && ours && def.is_some_and(|def| def.backdrop())
}

#[must_use]
pub fn carries(doc: &Document, layer: &Layer) -> Option<Uuid> {
    let able = layer.switches.fx
        && layer.switches.three_d
        && !layer.is_adjustment()
        && !crate::extrude::draws_mesh(layer)
        && !layer.effects.iter().any(over_what_is_below);
    let strip = able.then(|| first(doc, layer)).flatten()?;
    let trail = Trail::of(&layer.transform, false)?;
    let moves = trail.points.windows(2).any(|pair| pair[0] != pair[1]);
    moves.then_some(strip)
}

impl Bed {
    #[must_use]
    pub fn of(inst: &EffectInstance, lt: f64) -> Option<Self> {
        if !live(inst) || !follows(inst) {
            return None;
        }
        let cx = crate::expression::on_layer(lt)?;
        let comp = cx.document.comp(cx.comp?)?;
        let layer = comp.layers.iter().find(|l| Some(l.id) == cx.layer)?;
        (carries(&cx.document, layer) == Some(inst.id))
            .then(|| Self::under(inst, comp, layer, lt))?
    }

    fn under(inst: &EffectInstance, comp: &Composition, layer: &Layer, lt: f64) -> Option<Self> {
        let strip = FilmStrip::at(inst, lt);
        let tr = &layer.transform;
        let trail = Trail::of(tr, false)?;
        let width = f64::from(strip.width) * (tr.scale_x.value_at(lt) / 100.0).abs();
        let shape = strip.shape();
        let mut pitch = width * f64::from(shape.pitch / shape.film.width);
        let flies = strip.flies();
        let long = f64::from(strip.length) * pitch;
        let lay = Lay {
            width,
            twist: f64::from(strip.twist),
            curl: f64::from(strip.curl) / 100.0,
            spare: if flies && !trail.closed { long } else { 0.0 },
            turned: strip.turned,
        };
        let far = |lt: f64| trail.reached(tr, false, lt);
        let times = trail.times();
        let share = |j: usize| j as f64 / ROLLS as f64;
        let spans = times.windows(2);
        let spans = spans.flat_map(|w| (0..ROLLS).map(move |j| w[0] + (w[1] - w[0]) * share(j)));
        let mut held = 0.0_f64;
        let rolls: Vec<[f64; 2]> = (spans.chain(times.last().copied()))
            .map(|lt| {
                held = held.max(far(lt));
                [held, tr.rotation_x.value_at(lt).to_radians()]
            })
            .collect();
        let [reached, opens, shuts] = {
            let drawn = comp.frame_seconds();
            let [open, close] = reel::ends(reel::shutter(comp, layer));
            [lt, lt + open * drawn, lt + close * drawn].map(far)
        };
        let way = Way {
            closed: trail.closed,
            points: trail.points,
            along: trail.along,
        };
        let name = name(&way, &lay, &rolls);
        let ribbon = kept(name, || {
            Ribbon::of(&way, &lay, &|along| between(&rolls, along))
        })?;
        let length = ribbon.length;
        let mut laps = -1;
        if ribbon.closed {
            laps = (length / pitch).round().clamp(1.0, MOST_LAPS) as i32;
            pitch = length / f64::from(laps);
        }
        let long = f64::from(strip.length) * pitch;
        let whole = !flies || (ribbon.closed && long >= length);
        let head = match flies {
            true => ribbon.reached(reached),
            false => length,
        };
        let most = f64::from(MOST_FRAMES) * pitch;
        let flight = [opens, shuts].map(|at| match flies {
            true => (ribbon.reached(at) - head).clamp(-most, most),
            false => 0.0,
        });
        Some(Self {
            width,
            pitch,
            laps,
            window: [head - if whole { length } else { long }, head],
            cut: !(whole && ribbon.closed),
            flight,
            flies,
            name,
            ribbon,
        })
    }

    #[must_use]
    pub fn start(&self, travelled: f64) -> f64 {
        let front = self.ribbon.front;
        let [tail, head] = self.window;
        let from = match (self.flies, front > 0.0) {
            (true, true) => -tail / self.pitch,
            (true, false) => head / self.pitch,
            (false, true) => 0.0,
            (false, false) => 1.0,
        };
        from - front * travelled
    }

    #[must_use]
    pub fn film(&self, at: f64, start: f64) -> f64 {
        self.ribbon.front * at / self.pitch + start
    }

    fn lap(&self, at: f64) -> f64 {
        match self.ribbon.closed {
            true => (at / self.ribbon.length).floor() * self.ribbon.length,
            false => 0.0,
        }
    }

    #[must_use]
    pub fn at(&self, along: f64) -> Row {
        Row {
            along,
            ..self.ribbon.row(along - self.lap(along))
        }
    }

    #[must_use]
    pub fn laid(&self) -> Vec<Row> {
        let slack = self.flight[0].abs().max(self.flight[1].abs());
        let [from, to] = [self.window[0] - slack, self.window[1] + slack];
        let (ribbon, length) = (&*self.ribbon, self.ribbon.length);
        let mut rows = vec![self.at(from)];
        let mut turn = self.lap(from);
        loop {
            let inside = ribbon.rows.iter().map(|r| Row {
                along: r.along + turn,
                ..*r
            });
            let near = self.width * 1e-3;
            rows.extend(inside.filter(|r| r.along > from + near && r.along < to - near));
            turn += length;
            let more = ribbon.closed && turn < to;
            if !more {
                break;
            }
        }
        rows.push(self.at(to));
        rows.dedup_by(|b, a| b.along - a.along <= 1e-6);
        rows
    }

    pub(super) fn told(&self) -> Vec<f64> {
        let name = self.name.to_le_bytes();
        let name = name.chunks_exact(4).map(|b| {
            let part = <[u8; 4]>::try_from(b).unwrap_or_default();
            f64::from(u32::from_le_bytes(part))
        });
        name.chain(self.window).chain(self.flight).collect()
    }
}

fn name(way: &Way, lay: &Lay, rolls: &[[f64; 2]]) -> u128 {
    let mut h = blake3::Hasher::new();
    let flags = [way.closed, lay.turned].map(u8::from);
    h.update(&flags);
    let sizes = [way.points.len() as f64, rolls.len() as f64];
    let spots = way.points.iter().flatten().chain(&way.along);
    let spots = spots.chain(rolls.iter().flatten());
    let laid = [lay.width, lay.twist, lay.curl, lay.spare];
    for v in sizes.iter().chain(&laid).chain(spots) {
        h.update(&v.to_bits().to_le_bytes());
    }
    let mut name = [0u8; 16];
    name.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(name)
}

fn kept(name: u128, make: impl FnOnce() -> Option<Ribbon>) -> Option<Arc<Ribbon>> {
    let held = || RIBBONS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut kept = held();
    if let Some(i) = kept.iter().position(|(n, _)| *n == name) {
        let found = kept.remove(i);
        let ribbon = found.1.clone();
        kept.push(found);
        return ribbon;
    }
    drop(kept);
    let ribbon = make().map(Arc::new);
    let mut kept = held();
    if kept.len() >= KEPT {
        kept.remove(0);
    }
    kept.push((name, ribbon.clone()));
    ribbon
}
