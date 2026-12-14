use super::schedule::Schedule;
use super::*;

/// Which per-particle draw is being made. A particle is a pure function of its
/// birth index, and these separate the dice it rolls (particulate.md §3.1).
pub mod attr {
    pub const EMIT_U: u32 = 0;
    pub const EMIT_V: u32 = 1;
    pub const DIRECTION: u32 = 2;
    pub const SPEED: u32 = 3;
    pub const LIFE: u32 = 4;
    pub const SIZE: u32 = 5;
    pub const TURB_PHASE: u32 = 6;
    pub const ROTATION: u32 = 7;
    /// Where in the emitter's **depth** this particle starts. A new id
    /// rather than a reuse: every earlier draw keeps the number it always drew,
    /// so a project made before the axis existed is untouched.
    pub const EMIT_W: u32 = 8;
    pub const DIRECTION_Z: u32 = 9;
    /// The stable draws a Random [`Drive`](super::Drive) reads, one each for
    /// size, opacity and colour so the three do not move together.
    pub const RANDOM_SIZE: u32 = 10;
    pub const RANDOM_OPACITY: u32 = 11;
    pub const RANDOM_COLOUR: u32 = 12;
    /// The die a birth point's brightness has to beat to be kept, on the
    /// first try. Later tries draw from [`DENSITY_TRIES_BASE`] up.
    pub const DENSITY: u32 = 13;
    /// Where the later tries' dice start: four a try, where to and whether.
    pub const DENSITY_TRIES_BASE: u32 = 128;
}

pub const DENSITY_TRIES: u32 = 16;

/// A picture births are weighted by: the brightness under a birth point is
/// the chance a particle is born there. Linear premultiplied RGBA, `w × h`,
/// in the raster the particles are evaluated in.
#[derive(Debug, Clone, Copy)]
pub struct Density<'a> {
    pub rgba: &'a [f32],
    pub w: u32,
    pub h: u32,
}

impl Density<'_> {
    /// The brightness of the pixel under `(x, y)`, 0 to 1. Off the picture is
    /// dark.
    #[must_use]
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (fx, fy) = (x.floor(), y.floor());
        if fx < 0.0 || fy < 0.0 || fx >= self.w as f32 || fy >= self.h as f32 {
            return 0.0;
        }
        let i = ((fy as usize) * self.w as usize + fx as usize) * 4;
        self.rgba.get(i..i + 3).map_or(0.0, |c| {
            let l = crate::fx::cpu::LUMA;
            (c[0] * l[0] + c[1] * l[1] + c[2] * l[2]).clamp(0.0, 1.0)
        })
    }
}

/// The noise lattices turbulence displaces along, one per axis. Channels of the
/// **shared** value-noise core ([`value3`]) — Wiggle's and Fractal noise's own
/// lattice, not a second one (particulate.md §3.2).
const TURB_CHANNEL_X: u32 = 64;
const TURB_CHANNEL_Y: u32 = 65;
const TURB_CHANNEL_Z: u32 = 66;

/// One per-particle draw in `[0, 1)`: `hash(seed, birth index, attribute)`.
///
/// Stateless and exact — the top 24 bits of an integer fold, which WGSL
/// performs identically (docs/08 §2.4).
#[must_use]
pub fn draw(seed: u32, birth: u64, attribute: u32) -> f32 {
    hash01(
        seed,
        attribute,
        birth as u32 as i32,
        (birth >> 32) as u32 as i32,
        0,
    )
}

/// A per-particle spread about `base`: `±amount` of it, never below zero.
pub fn jitter(base: f32, amount: f32, u: f32) -> f32 {
    (base * (1.0 + amount * (2.0 * u - 1.0))).max(0.0)
}

/// `(1 − e^(−x)) / x`, and `(1 − that) / x` — the two shapes the closed forms
/// need, written so **neither divides by the drag** (particulate.md §3.2).
///
/// The published formulas carry `g/k`, which is infinite at zero drag and
/// enormous just above it; the same algebra rearranged puts `age·r(x)` where
/// `(1 − e^(−k·age))/k` was and `age²·s(x)` where the gravity term was, and
/// both are finite everywhere.
///
/// **The guard sits at `x = 0.1`, not at particulate.md's `1e−4`.** The note
/// put it where `1 − e^(−x)` starts to cancel at all; in `f32` it has lost
/// three of its seven digits by then, so a threshold that low leaves the two
/// branches disagreeing by parts in a thousand — a visible seam in a
/// trajectory, and far past the ≤ 2 ULP the GPU twin owes this (particulate.md
/// §5). One more term of the series moves the crossing to where the two are
/// each accurate to about a part in a million, which is where they genuinely
/// meet. The formulas are the note's; only the number changed, and
/// `the_closed_forms_match_the_analytic_solutions` pins it.
fn drag_terms(x: f32) -> (f32, f32) {
    if x < 0.1 {
        let r = 1.0 - x * 0.5 + x * x / 6.0 - x * x * x / 24.0;
        let s = 0.5 - x / 6.0 + x * x / 24.0 - x * x * x / 120.0;
        (r, s)
    } else {
        let r = (1.0 - (-x).exp()) / x;
        (r, (1.0 - r) / x)
    }
}

/// Where a particle born at `p0` with speed `v0` is, `age` seconds later
/// (particulate.md §3.2) — position and speed, before turbulence.
///
/// The forces are constants over the particle's life, **sampled at the current
/// frame**: keyframe gravity and every live trajectory re-solves under the new
/// value, so the whole system leans when the keyframe lands. That is
/// physically wrong and visually right, and integrating the changing force
/// instead *is* the simulation this design excludes.
///
/// **Three axes, one algebra**: the depth component integrates under
/// exactly the same drag and wind terms as the other two. Gravity does not,
/// because gravity is `[0, g, 0]` — down is down, and a depth component would
/// be a control nobody asked for.
#[must_use]
pub fn integrate(p0: [f32; 3], v0: [f32; 3], f: &Forces, age: f32) -> ([f32; 3], [f32; 3]) {
    let k = f.drag.max(0.0);
    let x = k * age;
    let (r, s) = drag_terms(x);
    // No cancellation in this one, at any x, so it needs no branch.
    let decay = (-x).exp();
    let g = [0.0, f.gravity, 0.0];
    let mut pos = [0.0f32; 3];
    let mut vel = [0.0f32; 3];
    for i in 0..3 {
        let w = f.wind[i];
        pos[i] = p0[i] + w * age + (v0[i] - w) * age * r + g[i] * age * age * s;
        vel[i] = w + (v0[i] - w) * decay + g[i] * age * r;
    }
    (pos, vel)
}

/// Turbulence's displacement at `age` — a displacement, not an integrated
/// force, which is the standard trick that keeps it closed form
/// (particulate.md §3.2).
pub(super) fn turbulence(p0: [f32; 3], phase: f32, f: &Forces, seed: u32, age: f32) -> [f32; 3] {
    if f.turbulence == 0.0 {
        return [0.0; 3];
    }
    let scale = f.turbulence_scale.max(1e-3);
    let (qx, qy) = (p0[0] / scale + phase, p0[1] / scale + phase);
    let z = age * f.turbulence_speed;
    // The lattice is sampled at the birth point's own x and y, as it always
    // was: a third *input* coordinate would move every existing sample and
    // repaint every project. The third *output* is a third channel of the same
    // lattice, which is what "a jitter gains z where x and y have one" means.
    [
        f.turbulence * value3(seed, TURB_CHANNEL_X, qx, qy, z, 0),
        f.turbulence * value3(seed, TURB_CHANNEL_Y, qx, qy, z, 0),
        f.turbulence * value3(seed, TURB_CHANNEL_Z, qx, qy, z, 0),
    ]
}

/// Whether a particle born at `p0` with speed `v0` has left `bounds`,
/// `[left, top, right, bottom]`, at any step of its own life up to `age`.
///
/// The steps are whole multiples of one fixed at birth, so a later frame
/// looks at every step an earlier one did, and a particle that has left stays
/// gone however it moves after.
#[allow(clippy::too_many_arguments)]
fn has_left(
    bounds: [f32; 4],
    f: &Forces,
    seed: u32,
    p0: [f32; 3],
    v0: [f32; 3],
    phase: f32,
    life: f32,
    age: f32,
    dt: f32,
) -> bool {
    // How far it can possibly have gone: drag only ever pulls the speed
    // towards the wind's, and turbulence is at most its amount either way.
    // Born well inside that, it cannot have left, and nothing is walked.
    let reach = |i: usize| {
        let g = if i == 1 { f.gravity.abs() } else { 0.0 };
        (f.wind[i].abs() + (v0[i] - f.wind[i]).abs()) * age + 0.5 * g * age * age + f.turbulence
    };
    let (rx, ry) = (reach(0), reach(1));
    if p0[0] - rx > bounds[0]
        && p0[0] + rx < bounds[2]
        && p0[1] - ry > bounds[1]
        && p0[1] + ry < bounds[3]
    {
        return false;
    }
    let step = dt.max(life / EDGE_SAMPLES);
    let mut k = 1.0f32;
    while k * step <= age {
        let a = k * step;
        let x = integrate(p0, v0, f, a).0;
        let d = turbulence(p0, phase, f, seed, a);
        let (px, py) = (x[0] + d[0], x[1] + d[1]);
        if px < bounds[0] || px > bounds[2] || py < bounds[1] || py > bounds[3] {
            return true;
        }
        k += 1.0;
    }
    false
}

/// `p` brought back inside `bounds` across and down, by whole widths and
/// heights of it.
pub(super) fn wrapped(bounds: [f32; 4], p: [f32; 3]) -> [f32; 3] {
    let mut q = p;
    for i in 0..2 {
        let span = bounds[i + 2] - bounds[i];
        q[i] = p[i] - span * ((p[i] - bounds[i]) / span).floor();
    }
    q
}

/// Where `speed` sits in `range`, 0 at its low end and 1 at its high end. A
/// range with no width is a step at its low end.
fn drive_speed(speed: f32, range: [f32; 2]) -> f32 {
    let span = range[1] - range[0];
    if span > 0.0 {
        ((speed - range[0]) / span).clamp(0.0, 1.0)
    } else if speed >= range[0] {
        1.0
    } else {
        0.0
    }
}

pub fn launch(p: &PointsParams, b: u64) -> [f32; 3] {
    let e = &p.emitter;
    let dir = e.direction_deg.to_radians()
        + (draw(p.seed, b, attr::DIRECTION) - 0.5) * e.spread_deg.to_radians();
    let dir_z = e.direction_z_deg.to_radians()
        + (draw(p.seed, b, attr::DIRECTION_Z) - 0.5) * e.spread_z_deg.to_radians();
    let speed = jitter(e.speed, e.speed_jitter, draw(p.seed, b, attr::SPEED));
    let (sd, cd) = dir.sin_cos();
    // The elevation tilts the launch out of the plane. At nought — every
    // project saved before the axis existed — `cos` is exactly 1 and `sin`
    // exactly 0, so the two in-plane components are the bits they always
    // were.
    let (sz, cz) = dir_z.sin_cos();
    [speed * cd * cz, speed * sd * cz, speed * sz]
}

pub(super) fn look_of(
    p: &PointsParams,
    b: u64,
    age: f32,
    life: f32,
    speed: [f32; 3],
) -> (f32, [f32; 4], f32) {
    let look = &p.particle;
    let u = (age / life).clamp(0.0, 1.0);
    let fast = speed[0].hypot(speed[1]).hypot(speed[2]);
    let drive = |by: Drive, die: u32| match by {
        Drive::Age => u,
        Drive::Speed => drive_speed(fast, look.speed_range),
        Drive::Random => draw(p.seed, b, die),
    };
    let size = jitter(look.size, look.size_jitter, draw(p.seed, b, attr::SIZE))
        * curve_at(drive(look.size_by, attr::RANDOM_SIZE), &look.size_curve);
    let alpha = look.colour[3]
        * curve_at(
            drive(look.opacity_by, attr::RANDOM_OPACITY),
            &look.opacity_curve,
        );
    let colour = colour::tint(look, drive(look.colour_by, attr::RANDOM_COLOUR), alpha);
    // The per-particle rotation spread: a uniform draw of ±half the
    // dial about Rotation, from the seed hash like every other die, so two
    // sprites born together do not point the same way.
    let spread_rot =
        (draw(p.seed, b, attr::ROTATION) - 0.5) * look.rotation_jitter_deg.to_radians();
    // Align to motion follows the motion **in the layer's plane**: a
    // rotation is one angle in the picture the sprite is stamped into, and
    // the depth component of the speed is not an angle that picture has.
    let rotation = if look.align_to_motion {
        speed[1].atan2(speed[0]) + look.rotation_deg.to_radians()
    } else {
        look.rotation_deg.to_radians()
    } + spread_rot
        + look.spin_deg.to_radians() * age;
    (size, colour, rotation)
}

/// The stream at layer time `t`: every live particle, in birth-index order
/// (particulate.md §3.2–§3.3).
///
/// `path` is the flattened mask path for a Mask path emitter, and
/// [`MaskPolyline::default`] — an empty one — for every other shape.
///
/// **Units are the caller's.** Hand it px@comp parameters and the stream is
/// px@comp, which is what a consumer reading it as data wants; hand it the
/// raster-scaled bag an effect resolves to and the stream is in raster pixels,
/// which is what the draw wants. The formulas are the same either way, which
/// is why there is one of them.
#[must_use]
pub fn evaluate(p: &PointsParams, sched: &Schedule, t: f64, path: &MaskPolyline) -> PointsStream {
    evaluate_with_tail(p, sched, t, path, 0.0).0
}

/// [`evaluate`], and beside it **where each particle was `tail` seconds ago** —
/// what Streak mode draws its capsule back to (particulate.md §2, Render).
///
/// The tail is deliberately *not* a field of [`PointsStream`]: the stream's
/// layout is the finalised one consumers read as data (particulate.md §4), and
/// a tail is a fact about one render mode, not about a particle. It rides
/// beside, in the same order, exactly as the GPU's own tail buffer does.
///
/// A tail of zero — every mode but Streak — is the head, so the capsule
/// degenerates to the disc and the three modes really are one kernel.
#[must_use]
pub fn evaluate_with_tail(
    p: &PointsParams,
    sched: &Schedule,
    t: f64,
    path: &MaskPolyline,
    tail: f32,
) -> (PointsStream, Vec<[f32; 3]>) {
    evaluate_dense(p, sched, t, path, tail, None)
}

/// [`evaluate_with_tail`], with births weighted by a Density layer's
/// picture. Each particle is offered up to [`DENSITY_TRIES`] places in the
/// emitter, each kept with the brightness under it as its chance, and one
/// none of them kept is not born at all.
#[must_use]
pub fn evaluate_dense(
    p: &PointsParams,
    sched: &Schedule,
    t: f64,
    path: &MaskPolyline,
    tail: f32,
    density: Option<Density<'_>>,
) -> (PointsStream, Vec<[f32; 3]>) {
    let mut out = PointsStream {
        projection: p.projection,
        ..PointsStream::default()
    };
    let mut tails: Vec<[f32; 3]> = Vec::new();
    let cap = p.cap.min(CAP_HARD as u32) as usize;
    if cap == 0 {
        return (out, tails);
    }
    let e = &p.emitter;
    let look = &p.particle;
    // The polyline this emitter walks: the layer's mask for a Mask path
    // shape, the emitter's own outline for the two outline shapes, and nothing
    // at all for the interiors — one flattening, done once for the whole
    // evaluation rather than per particle.
    let outline = outline_polyline(e);
    let walk = if e.shape.is_outline() { &outline } else { path };
    // The turbulence rate of change, by central difference at a **fixed** ε —
    // fixed, so one frame key names one picture whatever raster or refresh the
    // preview happens to be running at (particulate.md §3.2).
    let eps = (sched.dt() as f32 * 0.5).max(1e-6);
    let bounds = p.edge_box();
    let dt = sched.dt() as f32;

    for (b, t_b) in sched.newest_first() {
        let age = (t - t_b) as f32;
        // Not yet born. The walk is newest first, so its neighbours are no
        // more born than it is — but a frame's births are spread inside the
        // frame, so this is a skip and not a stop.
        if age < 0.0 {
            continue;
        }
        let life = jitter(look.life, look.life_jitter, draw(p.seed, b, attr::LIFE));
        if life <= 0.0 || age >= life {
            continue;
        }
        let Some(p0) = birth_point(
            e,
            walk,
            p.frame,
            [attr::EMIT_U, attr::EMIT_V, attr::EMIT_W].map(|a| draw(p.seed, b, a)),
        ) else {
            // A Mask path emitter with nothing to walk emits nothing at all,
            // and no later birth will find a path either.
            break;
        };
        let p0 = match &density {
            None => p0,
            Some(d) => {
                let mut kept = (draw(p.seed, b, attr::DENSITY) < d.at(p0[0], p0[1])).then_some(p0);
                for k in 1..DENSITY_TRIES {
                    if kept.is_some() {
                        break;
                    }
                    let die = attr::DENSITY_TRIES_BASE + 4 * k;
                    let q = birth_point(
                        e,
                        walk,
                        p.frame,
                        [die, die + 1, die + 2].map(|a| draw(p.seed, b, a)),
                    );
                    kept = q.filter(|q| draw(p.seed, b, die + 3) < d.at(q[0], q[1]));
                }
                match kept {
                    Some(q) => q,
                    None => continue,
                }
            }
        };
        let v0 = launch(p, b);
        let phase = draw(p.seed, b, attr::TURB_PHASE) * 1000.0;
        if let Some(bx) = bounds.filter(|_| p.edge == Edge::Kill) {
            if has_left(bx, &p.forces, p.seed, p0, v0, phase, life, age, dt) {
                continue;
            }
        }
        let (pos, vel) = integrate(p0, v0, &p.forces, age);
        let d = turbulence(p0, phase, &p.forces, p.seed, age);
        let d_next = turbulence(p0, phase, &p.forces, p.seed, age + eps);
        let d_prev = turbulence(p0, phase, &p.forces, p.seed, age - eps);
        let speed_out = [
            vel[0] + (d_next[0] - d_prev[0]) / (2.0 * eps),
            vel[1] + (d_next[1] - d_prev[1]) / (2.0 * eps),
            vel[2] + (d_next[2] - d_prev[2]) / (2.0 * eps),
        ];
        let (size, colour, rotation) = look_of(p, b, age, life, speed_out);

        let mut head = [pos[0] + d[0], pos[1] + d[1], pos[2] + d[2]];
        // Wrapped back into the frame. The tail moves with the head, so a
        // streak crossing the edge is not drawn across the whole picture.
        let mut shift = None;
        if let Some(bx) = bounds.filter(|_| p.edge == Edge::Wrap) {
            let w = wrapped(bx, head);
            shift = Some([w[0] - head[0], w[1] - head[1]]);
            head = w;
        }
        // Where it was a Streak length ago — the same closed form at an earlier
        // age, never a remembered position. Clamped at birth: a particle
        // younger than the tail streaks from where it was born.
        if tail > 0.0 {
            let back = (age - tail).max(0.0);
            let (bp, _) = integrate(p0, v0, &p.forces, back);
            let bd = turbulence(p0, phase, &p.forces, p.seed, back);
            let mut was = [bp[0] + bd[0], bp[1] + bd[1], bp[2] + bd[2]];
            if let Some([sx, sy]) = shift {
                was[0] += sx;
                was[1] += sy;
            }
            tails.push(was);
        }
        out.position.push(head);
        out.speed.push(speed_out);
        out.age.push(age);
        out.life.push(life);
        out.size.push(size);
        out.rotation.push(rotation);
        out.colour.push(colour);
        out.id.push(b);
        // **The cap rule**: over budget, the newest `cap` by birth
        // index survive. Walking newest first makes that a stop rather than a
        // sort, and old particles vanishing early under overload is visible,
        // deterministic and the same from any scrub direction.
        if out.len() >= cap {
            break;
        }
    }

    // Birth-index ascending, which is the order the GPU's prefix-sum
    // compaction produces and the order `id` is promised in (particulate.md
    // §5). Reversing a walk that ran newest-first is the whole of it.
    out.position.reverse();
    out.speed.reverse();
    out.age.reverse();
    out.life.reverse();
    out.size.reverse();
    out.rotation.reverse();
    out.colour.reverse();
    out.id.reverse();
    tails.reverse();
    (out, tails)
}
