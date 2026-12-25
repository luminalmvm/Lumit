use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use lumit_core::anim::Animation;
use lumit_core::fx::phys::emit_plan;
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::points::{burst_count, Burst};
use lumit_core::graph::{InputRef, NodeRef};
use lumit_core::model::EffectValue;
use lumit_gpu::GpuContext;
use uuid::Uuid;
use web_time::Instant;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alive {
    pub particles: u32,
    pub step_ms: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub time: f64,
    pub air: Option<[[f32; 3]; 2]>,
}

struct Seen {
    asked: Instant,
    frames: BTreeMap<i64, Alive>,
}

static SEEN: Mutex<Option<HashMap<Uuid, Seen>>> = Mutex::new(None);

static PLACES: Mutex<Option<HashMap<Uuid, BTreeMap<i64, Place>>>> = Mutex::new(None);

const ASKED_FOR_MS: u128 = 2000;

const FRAMES_KEPT: usize = 4096;

const EFFECTS_PLACED: usize = 64;

fn trimmed<T>(frames: &mut BTreeMap<i64, T>) {
    while frames.len() > FRAMES_KEPT {
        frames.pop_first();
    }
}

#[must_use]
pub fn of(effect: Uuid, frame: i64) -> Option<Alive> {
    let mut seen = SEEN.lock().ok()?;
    let all = seen.get_or_insert_with(HashMap::new);
    all.retain(|id, s| *id == effect || s.asked.elapsed().as_millis() < ASKED_FOR_MS);
    let s = all.entry(effect).or_insert(Seen {
        asked: Instant::now(),
        frames: BTreeMap::new(),
    });
    s.asked = Instant::now();
    s.frames.get(&frame).copied()
}

#[must_use]
pub fn place(effect: Uuid, frame: i64) -> Option<Place> {
    PLACES
        .lock()
        .ok()?
        .as_ref()?
        .get(&effect)?
        .get(&frame)
        .copied()
}

pub(super) fn placed(effect: Uuid, frame: i64, place: Place) {
    let Ok(mut places) = PLACES.lock() else {
        return;
    };
    let all = places.get_or_insert_with(HashMap::new);
    if all.len() >= EFFECTS_PLACED && !all.contains_key(&effect) {
        all.clear();
    }
    let frames = all.entry(effect).or_default();
    frames.insert(frame, place);
    trimmed(frames);
}

fn wanted(effect: Uuid) -> bool {
    SEEN.lock().ok().is_some_and(|seen| {
        seen.as_ref()
            .and_then(|all| all.get(&effect))
            .is_some_and(|s| s.asked.elapsed().as_millis() < ASKED_FOR_MS)
    })
}

pub(super) fn note(
    ctx: &GpuContext,
    (effect, frame): (Uuid, i64),
    state: &wgpu::Buffer,
    began: Instant,
    steps: i64,
) {
    if !wanted(effect) {
        return;
    }
    use wgpu::BufferUsages as U;
    let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fx-phys-alive"),
        size: 4,
        usage: U::COPY_DST | U::MAP_READ,
        mapped_at_creation: false,
    });
    ctx.encoder("fx-phys-alive")
        .copy_buffer_to_buffer(state, 0, &staging, 0, 4);
    ctx.flush();
    let words = lumit_gpu::device::read_buffer::<u32>(ctx, ("phys-alive", effect), &staging);
    let Some(&particles) = words.as_deref().and_then(<[u32]>::first) else {
        return;
    };
    if let Ok(mut seen) = SEEN.lock() {
        if let Some(s) = seen.as_mut().and_then(|all| all.get_mut(&effect)) {
            let step_ms = if steps > 0 {
                (began.elapsed().as_secs_f64() * 1000.0 / steps as f64) as f32
            } else {
                s.frames.last_key_value().map_or(0.0, |(_, a)| a.step_ms)
            };
            s.frames.insert(frame, Alive { particles, step_ms });
            trimmed(&mut s.frames);
        }
    }
}

const COUNTED: &[&str] = &[
    "physical_rate",
    "overall_amount",
    "particle_life",
    "overall_life",
    "simulation_speed",
    "launch_burst",
    "impact_burst",
    "burst_mode",
    "emit_burst_count",
    "emit_burst_interval",
];

pub(super) fn most(src: &super::Source<'_>, s: &Settings) -> Option<u64> {
    let fixed = |id: &&str| match src.inst.param(id) {
        Some(EffectValue::Float(p)) => matches!(p.animation, Animation::Static(_)),
        _ => true,
    };
    let wired = src.layer.graph.edges.iter().any(
        |e| matches!(&e.to, InputRef::Param { node: NodeRef::Effect(n), .. } if *n == src.inst.id),
    );
    if wired || !COUNTED.iter().all(fixed) || emit_plan::spawns(s, true) {
        return None;
    }
    count(src, s, 1.0, f64::INFINITY)
}

pub(super) fn likely(src: &super::Source<'_>, s: &Settings, time: f64) -> Option<u64> {
    let gens = s.split_generations.clamp(0, 8);
    let k = f64::from((s.split_chance * s.split_count).max(0.0));
    let split = if s.burn_secs > 0.0 {
        (1..=gens).map(|g| k.powi(g)).sum()
    } else {
        0.0
    };
    let trail = f64::from(s.grain_trail_rate.max(0.0) * s.life.max(0.0));
    let events = [(s.event_on, s.event_count), (s.event2_on, s.event2_count)]
        .iter()
        .filter(|(on, _)| *on != 0)
        .map(|(_, n)| f64::from(n.max(0.0)))
        .sum::<f64>();
    let shatter = f64::from(s.shatter.clamp(0.0, 1.0) * s.shatter_fragments.max(0.0));
    count(
        src,
        s,
        (1.0 + split + events + shatter) * (1.0 + trail),
        time.max(0.0) + f64::from(s.warm_up.max(0.0)),
    )
}

fn count(src: &super::Source<'_>, s: &Settings, times: f64, since: f64) -> Option<u64> {
    let span = src.dt * f64::from(s.sim_speed);
    if span <= 0.0 || !span.is_finite() {
        return None;
    }
    let life = (3.0 * f64::from(s.life.max(0.0))).min(since) + 2.0 * span;
    let e = src.inputs(0.0)?.rows.physical_emitter;
    let each = f64::from(burst_count(e.burst_mode, e.emit_burst_count, 1.0, 0, true));
    let apart = match Burst::from_code(e.burst_mode) {
        Burst::Every => f64::from(e.emit_burst_interval.round().max(1.0)) * span,
        Burst::Trigger => span,
        Burst::Off | Burst::Once => f64::INFINITY,
    };
    let bursts = each * ((life / apart).floor() + 1.0);
    let shots =
        f64::from((s.shot_launch_burst + 0.5).max(0.0) + (s.shot_impact_burst + 0.5).max(0.0));
    let n = (f64::from(s.birth_rate.max(0.0)) * life + bursts + shots) * 1.25 * times + 1024.0;
    (n.is_finite() && n < 4e9).then_some(n.ceil() as u64)
}
