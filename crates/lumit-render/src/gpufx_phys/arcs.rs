use std::sync::{Arc, Mutex};

use lumit_budget::{Ledger, Tier};
use lumit_cache::{ByteLru, ByteSized};
use lumit_core::fx::phys::arcs::light::{self as glow, Shot, STAMPS};
use lumit_core::fx::phys::arcs::{strike, ArcMode, ArcSettings, Ends, Segment};
use lumit_core::fx::phys::emit_plan::{self, Plan};
use lumit_core::fx::phys::settings::Settings;
use lumit_gpu::fx::phys_draw::{
    DrawCamera, DrawLight, DrawPipelines, LightBatch, LightSum, Pose, EXPOSURE_FSTOP, EXPOSURE_ISO,
};
use lumit_gpu::GpuContext;

const BOLT_BYTES: usize = 64 << 20;

struct Kept(Arc<Vec<Segment>>);

impl ByteSized for Kept {
    fn byte_size(&self) -> usize {
        self.0.len() * size_of::<Segment>()
    }
}

static BOLTS: Mutex<Option<ByteLru<u128, Kept>>> = Mutex::new(None);

fn key(s: &ArcSettings, seed: u32, flash: i32) -> u128 {
    let mut h = blake3::Hasher::new();
    for v in [
        s.detail as u32,
        s.branch.to_bits(),
        s.rough.to_bits(),
        s.forks as u32,
        s.subforks as u32,
        s.fork_angle.to_bits(),
        s.fork_length.to_bits(),
        s.fork_width.to_bits(),
        seed,
        flash as u32,
    ] {
        h.update(&v.to_le_bytes());
    }
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(k)
}

fn shelf<R>(ledger: &Arc<Ledger>, f: impl FnOnce(&mut ByteLru<u128, Kept>) -> R) -> Option<R> {
    let mut slot = BOLTS.lock().ok()?;
    let lru = slot.get_or_insert_with(|| {
        let mut lru = ByteLru::new(BOLT_BYTES);
        lru.account_against(Arc::clone(ledger), Tier::Ram);
        lru
    });
    Some(f(lru))
}

fn bolt(
    ledger: &Arc<Ledger>,
    stop: &dyn Fn() -> bool,
    s: &ArcSettings,
    seed: u32,
    flash: i32,
) -> Option<Arc<Vec<Segment>>> {
    let k = key(s, seed, flash);
    if let Some(found) = shelf(ledger, |lru| lru.get(&k).map(|b| Arc::clone(&b.0))).flatten() {
        return Some(found);
    }
    let made = Arc::new(strike::bolt(s, seed, flash, stop)?);
    shelf(ledger, |lru| {
        if lru
            .pressure()
            .is_some_and(lumit_budget::Pressure::should_trim)
        {
            lru.evict_cold_half();
        }
        lru.insert(k, Kept(Arc::clone(&made)));
    });
    Some(made)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lay(
    ctx: &GpuContext,
    pipes: &DrawPipelines,
    sum: &LightSum,
    (camera, light, occluder): (&DrawCamera, &DrawLight, Option<&wgpu::Texture>),
    s: &Settings,
    shutter: [f64; 2],
    frame: [f64; 2],
) -> Option<Option<(wgpu::Buffer, u32)>> {
    let a = ArcSettings::of(s);
    if a.mode == ArcMode::Off {
        return Some(None);
    }
    let ledger = ctx.ledger();
    let stop = crate::cancel::requested;
    let bolts = |a: &ArcSettings, seed: u32, flash: i32| bolt(ledger, &stop, a, seed, flash);
    let [p0, p1] = shutter.map(|t| emit_plan::pose(s, t));
    let eye: Pose = camera.open;
    let f = camera.f_px;
    let project = |p: [f32; 3], _: f64| {
        let d = [0, 1, 2].map(|i| p[i] - eye.pos[i]);
        let dot = |v: [f32; 3]| d[0] * v[0] + d[1] * v[1] + d[2] * v[2];
        let z = dot(eye.fwd).max(1e-6);
        ([f * dot(eye.right) / z, f * dot(eye.up) / z], z)
    };
    let shot = Shot {
        ends: Ends {
            open: [p0.pos, p0.end],
            close: [p1.pos, p1.end],
            times: shutter,
        },
        shutter,
        frame,
        exposure: glow::exposure(s.ev, EXPOSURE_FSTOP, EXPOSURE_ISO, light.lod),
        focal_px: f,
        project: Some(&project),
        bolts: &bolts,
    };
    let Some(jobs) = glow::frame(&a, s.seed as u32, &shot) else {
        crate::cancel::cut_short();
        return None;
    };
    let jobs: Vec<LightBatch> = jobs
        .iter()
        .map(|j| LightBatch {
            p0: j.p0,
            p1: j.p1,
            u0: j.shutter,
            u1: j.shutter,
            colour: j.rgb,
            diameter: j.diameter,
            weight: j.intensity,
            samples: STAMPS,
        })
        .collect();
    if jobs.is_empty() {
        return Some(None);
    }
    let bytes = (jobs.len() * size_of::<LightBatch>()) as u64;
    let Some(_held) = crate::sim::phys::with_room(
        ctx,
        || ledger.try_reserve(Tier::Vram, bytes),
        || (bytes, ledger.free(Tier::Vram)),
    ) else {
        return Some(None);
    };
    let buffer = pipes.jobs(ctx, &jobs);
    let count = jobs.len() as u32;
    pipes.lay_in_scene(ctx, sum, camera, light, &buffer, count, occluder);
    Some(Some((buffer, count)))
}

pub(crate) fn sparks(
    ledger: &Arc<Ledger>,
    plan: &Plan,
    stop: &dyn Fn() -> bool,
) -> Option<Vec<[f32; 4]>> {
    let a = ArcSettings::of(&plan.settings);
    if a.mode == ArcMode::Off {
        return Some(Vec::new());
    }
    let window = [plan.span.begin, plan.span.end];
    let [p0, p1] = plan.poses;
    let ends = Ends {
        open: [p0.pos, p0.end],
        close: [p1.pos, p1.end],
        times: window,
    };
    let bolts = |a: &ArcSettings, seed: u32, flash: i32| bolt(ledger, stop, a, seed, flash);
    let trace = glow::spark_trace(&a, plan.settings.seed as u32, &ends, window, &bolts);
    (!stop()).then(|| trace.map(|t| t.nodes).unwrap_or_default())
}
