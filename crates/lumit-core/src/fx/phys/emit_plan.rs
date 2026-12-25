use super::forces::Air;
use super::prepared::Prepared;
use super::settings::Settings;
use super::timeline::{Clock, Span, Timing};
use crate::time::{Duration, FrameRate, Rational};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Births {
    pub carry: f64,
    pub serial: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Burst {
    pub at: f64,
    pub count: u32,
    pub mode: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Launch {
    pub count: u32,
    pub base: u64,
    pub offset: f64,
    pub span: f64,
    pub mode: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walk {
    pub clock: Clock,
    pub births: Births,
    pub bound: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    pub pos: [f32; 3],
    pub dir: [f32; 3],
    pub axis: [f32; 3],
    pub end: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub span: Span,
    pub poses: [Pose; 2],
    pub births: [Pose; 2],
    pub launches: Vec<Launch>,
    pub bound: u32,
    pub settings: Settings,
    pub derived: Prepared,
    pub air: Air,
}

impl Births {
    pub fn plan(&mut self, span: &Span, s: &Settings, bursts: &[Burst], most: u32) -> Vec<Launch> {
        let mut out = Vec::new();
        let mut from = span.begin.max(f64::from(s.births_from));
        let mut to = span.end.min(f64::from(s.births_until));
        if s.shape == SHOT {
            let on = f64::from(s.births_from.max(0.0));
            from = from.max(on);
            to = to.min(on + f64::from(s.shot_time));
        }
        let rate = f64::from(s.birth_rate).max(0.0);
        if to > from && rate > 0.0 {
            let due = self.carry + rate * (to - from);
            let whole = due.floor();
            self.carry = due - whole;
            let count = whole.min(f64::from(most)) as u32;
            if count > 0 {
                out.push(Launch {
                    count,
                    base: self.serial,
                    offset: from - span.begin,
                    span: to - from,
                    mode: 0,
                });
                self.serial = self.serial.wrapping_add(u64::from(count));
            }
        }
        for b in bursts {
            if b.count > 0 && span.begin <= b.at && b.at < span.end {
                let count = b.count.min(most);
                out.push(Launch {
                    count,
                    base: self.serial,
                    offset: b.at - span.begin,
                    span: 0.0,
                    mode: b.mode,
                });
                self.serial = self.serial.wrapping_add(u64::from(count));
            }
        }
        out
    }
}

#[must_use]
pub fn timing(rate: FrameRate, s: &Settings) -> Timing {
    let warm_up = Rational::from_f64_on_grid(f64::from(s.warm_up.max(0.0)), Rational::FLICK_DEN)
        .unwrap_or(Rational::ZERO);
    Timing {
        rate,
        warm_up: Duration(warm_up),
        phase: f64::from(s.shutter_offset),
    }
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn times(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|c| c * k)
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let len = (v[2] * v[2] + (v[0] * v[0] + v[1] * v[1])).sqrt();
    if len <= 0.0 {
        [0.0; 3]
    } else {
        times(v, 1.0 / len)
    }
}

#[must_use]
pub fn perpendicular(d: [f32; 3]) -> [f32; 3] {
    if d[1].abs() < 0.9 {
        unit([-d[2], 0.0, d[0]])
    } else {
        unit([0.0, d[2], -d[1]])
    }
}

#[must_use]
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub const SHOT: u32 = 6;
pub const GRID: u32 = 9;
pub const WHOLE_VIEW: u32 = 8;

fn wobble(x: f64, salt: u32) -> f32 {
    use super::twin::{mix32, unit_float};
    let fl = x.floor();
    let f = (x - fl) as f32;
    let i = (fl as i32 as u32).wrapping_mul(0x27D4_EB2D);
    let a = unit_float(mix32(i ^ salt)) * 2.0 - 1.0;
    let b = unit_float(mix32(i.wrapping_add(0x27D4_EB2D) ^ salt)) * 2.0 - 1.0;
    (3.0 - (f + f)) * (b - a) * f * f + a
}

fn shot(s: &Settings, t: f64, mut p: Pose) -> Pose {
    let on = f64::from(s.births_from.max(0.0));
    let u = ((t - on) / f64::from(s.shot_time.max(0.001))).clamp(0.0, 1.0);
    let d = [
        p.end[0] - p.pos[0],
        p.end[1] - p.pos[1],
        p.end[2] - p.pos[2],
    ];
    let mut at = add(p.pos, times(d, u as f32));
    let len = (d[2] * d[2] + (d[0] * d[0] + d[1] * d[1])).sqrt();
    if len > 1e-6 {
        let n = times(d, 1.0 / len);
        if s.shot_wobble > 0.0 {
            let side = if n[1].abs() >= 0.9 {
                cross(n, [1.0, 0.0, 0.0])
            } else {
                cross(n, [0.0, 1.0, 0.0])
            };
            let side = unit(side);
            let amp = ((u as f32) * std::f32::consts::PI).sin() * s.shot_wobble;
            let seed = super::prepared::seed_hash(s.seed);
            let w1 = wobble(u * 2.5, seed ^ 0x9E2B) * amp;
            let w2 = wobble(u * 2.5, seed ^ 0x51A7) * amp;
            at = add(at, add(times(cross(n, side), w1), times(side, w2)));
        }
        p.dir = n;
    }
    p.pos = at;
    p
}

#[must_use]
pub fn shot_bursts(s: &Settings) -> [Burst; 2] {
    let on = f64::from(s.births_from.max(0.0));
    let count = |n: f32| (n + 0.5).max(0.0) as u32;
    [
        Burst {
            at: on,
            count: count(s.shot_launch_burst),
            mode: 1,
        },
        Burst {
            at: on + f64::from(s.shot_time),
            count: count(s.shot_impact_burst),
            mode: 2,
        },
    ]
}

#[must_use]
pub fn pose(s: &Settings, t: f64) -> Pose {
    s.carried_pose(t, pose_on_layer(s, t))
}

#[must_use]
pub fn pose_on_layer(s: &Settings, t: f64) -> Pose {
    let tc = if s.path_loop > 0.0 {
        t.rem_euclid(f64::from(s.path_loop))
    } else {
        t
    } as f32;
    let mut shift = add(s.origin_shift, times(s.origin_speed, tc));
    if s.orbit_radius != 0.0 {
        let a = perpendicular(s.shape_axis);
        let b = cross(s.shape_axis, a);
        let (sin, cos) = (std::f32::consts::TAU * s.orbit_rate * tc).sin_cos();
        shift = add(
            shift,
            times(add(times(a, cos), times(b, sin)), s.orbit_radius),
        );
    }
    let mut pos = add(s.origin, shift);
    let mut end = add(s.target, shift);
    if s.line_opening != 0.0 && s.shape == 4 {
        let n = unit([end[0] - pos[0], end[1] - pos[1], end[2] - pos[2]]);
        let apart = times(n, 0.5 * s.line_opening * tc);
        pos = [pos[0] - apart[0], pos[1] - apart[1], pos[2] - apart[2]];
        end = add(end, apart);
    }
    let p = Pose {
        pos,
        dir: s.aim,
        axis: s.shape_axis,
        end,
    };
    if s.shape == SHOT {
        shot(s, t, p)
    } else {
        p
    }
}

#[must_use]
pub fn coarse(s: &Settings, d: &Prepared) -> (f32, f32) {
    if s.adaptive_steps == 0 || (s.drawn_as != 0 && s.flake_flight == 1) {
        return (0.0, 0.0);
    }
    let h0 = d.base_step;
    let mut step = (8.0 * h0).min(1.0 / 240.0).max(h0);
    let mut len = 1e6_f32;
    if s.churn > 0.0 {
        let q = 2.03_f32.powi((s.churn_detail.min(8) - 1).max(0));
        len = len.min(s.churn_size / q);
        if s.churn_evolve > 0.0 {
            step = step.min(0.1 / (s.churn_evolve * q));
        }
    }
    if s.rise_speed != 0.0 && s.rise_width > 0.0 {
        len = len.min(0.5 * s.rise_width);
    }
    if s.emitter_swirl != 0.0 {
        len = len.min(0.5 * s.circle_radius.max(0.01));
    }
    let slots = d
        .kind
        .iter()
        .zip(d.reach)
        .zip(d.centre.iter().zip(d.first))
        .zip(d.fade_inv)
        .take(d.force_count as usize);
    for (((&kind, r), (&core, p1)), fi) in slots {
        let k = match kind {
            8 | 9 => 0.3,
            3 => core / r,
            1 | 2 => 0.24,
            4 => (3.0 / (r * p1)).min(1.0),
            _ => 1.0,
        };
        let k = if (1..=7).contains(&kind) {
            k.min((1.0 / fi).max(0.25))
        } else {
            k
        };
        len = len.min(0.5 * r.max(0.01) * k);
    }
    if s.gusts > 0.0 && s.gust_rate > 0.0 {
        step = step.min(0.1 / s.gust_rate);
    }
    if s.homing != 0 && s.homing_wander > 0.0 {
        step = h0;
    }
    if s.twinkle > 0.0 {
        step = step.min(0.1 / s.twinkle_rate.max(1.0));
    }
    if s.glint > 0.0 {
        step = step.min(0.05 / s.glint_rate.max(0.1));
    }
    (len, step)
}

#[must_use]
pub fn steps(s: &Settings, d: &Prepared, dt: f64) -> u32 {
    let (_, coarse) = coarse(s, d);
    let cold = s.glow_kind == 2 || (s.glow_kind == 1 && s.ember_share <= 0.0);
    let h = if cold && coarse > d.base_step {
        coarse
    } else {
        d.base_step
    };
    (dt / f64::from(h.max(1e-6))).ceil().clamp(1.0, 1e6) as u32
}

#[must_use]
pub fn spawns(s: &Settings, hits: bool) -> bool {
    let cold = s.glow_kind == 2 || (s.glow_kind == 1 && s.ember_share <= 0.0);
    let shatter = !cold && s.shatter > 0.0 && (s.floor_on != 0 || hits);
    let bursts = s.split_generations >= 1 && s.split_chance > 0.0 && s.burn_secs > 0.0;
    let events =
        (s.event_on != 0 && s.event_count > 0.0) || (s.event2_on != 0 && s.event2_count > 0.0);
    shatter || bursts || events || s.grain_trail_rate > 0.0
}

const SHATTERS_TO: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Splits {
    pieces: u32,
    deep: u32,
    shards: u32,
}

fn most_pieces(count: f32, least: f64) -> Option<u32> {
    let most = (f64::from(count) * 1.5 + 0.5).ceil().max(least);
    (count.is_finite() && most <= 1e6).then_some(most as u32)
}

impl Splits {
    #[must_use]
    pub fn of(s: &Settings, hits: bool) -> Option<Self> {
        let whole = Settings {
            split_chance: 0.0,
            ..*s
        };
        let uncracked = Settings { shatter: 0.0, ..*s };
        let neither = Settings {
            split_chance: 0.0,
            ..uncracked
        };
        if spawns(&neither, hits) {
            return None;
        }
        if !spawns(s, hits) {
            return Some(Self::default());
        }
        let splitting = spawns(&uncracked, hits);
        let shards = if spawns(&whole, hits) {
            most_pieces(s.shatter_fragments, 1.0)?
        } else {
            0
        };
        Some(Self {
            pieces: most_pieces(s.split_count, 2.0)?,
            deep: if splitting {
                s.split_generations.clamp(1, 8) as u32
            } else {
                1
            },
            shards,
        })
    }

    #[must_use]
    pub fn most(self, other: Self) -> Self {
        Self {
            pieces: self.pieces.max(other.pieces),
            deep: self.deep.max(other.deep),
            shards: self.shards.max(other.shards),
        }
    }

    #[must_use]
    pub fn generations(self) -> u32 {
        if self.shards > 0 {
            self.deep.max(SHATTERS_TO)
        } else {
            self.deep
        }
    }

    #[must_use]
    pub fn family(self) -> u64 {
        let (mut whole, mut shard) = (1u64, 1u64);
        for g in (0..self.generations()).rev() {
            let shards = if g < SHATTERS_TO {
                shard.saturating_mul(u64::from(self.shards))
            } else {
                0
            };
            let pieces = if g < self.deep {
                whole.saturating_mul(u64::from(self.pieces))
            } else {
                0
            };
            whole = pieces.max(shards).saturating_add(1);
            shard = shards.saturating_add(1);
        }
        whole
    }
}

macro_rules! words {
    ($out:ident, $ty:ty, $tag:literal, [$($f:ident),* $(,)?]) => {
        $(
            $out.push_str(&format!(
                "const {}_{}: u32 = {}u;\n",
                $tag,
                stringify!($f).to_ascii_uppercase(),
                std::mem::offset_of!($ty, $f) / 4
            ));
        )*
    };
}

#[must_use]
pub fn kernel_words() -> String {
    let mut out = format!(
        "const PHYS_SETTINGS_VEC4S: u32 = {}u;\nconst PHYS_DERIVED_VEC4S: u32 = {}u;\n",
        size_of::<Settings>() / 16,
        size_of::<Prepared>() / 16
    );
    words!(
        out,
        Settings,
        "PS",
        [
            shape,
            births_from,
            births_until,
            sweep_from,
            sweep_width,
            ragged,
            ragged_size,
            ragged_lines,
            ragged_drift,
            box_feather,
            view_from,
            view_to,
            view_fill,
            view_border,
            line_sag,
            line_sag_rate,
            cone,
            cone_flat,
            launch_speed,
            launch_jitter,
            fan_depth,
            fan_count,
            carry_motion,
            circle_radius,
            circle_spin,
            circle_push,
            circle_lift,
            circle_bright_points,
            circle_bright_width,
            circle_opening,
            circle_opening_turns,
            ball_along_surface,
            ball_dome,
            ball_dome_rise,
            ball_grow,
            glow_kind,
            ember_share,
            grain_jitter,
            grain_power,
            kelvin_start,
            kelvin_jitter,
            burn_kelvin,
            burn_secs,
            burn_jitter,
            split_generations,
            split_chance,
            floor_on,
            floor_height,
            life,
            life_jitter,
            grain_density,
            drag_scale,
            specific_heat,
            emissivity,
            cool_rate,
            burn_out_kelvin,
            atmos_density,
            atmos_kelvin,
            contact_cooling,
            grip,
            bounciness,
            bounce_jitter,
            scuff,
            shatter,
            shatter_fragments,
            split_count,
            split_speed,
            split_heat,
            grain_trail_rate,
            grain_trail_size,
            grain_trail_speed,
            grain_trail_carry,
            grain_trail_burn,
            event_on,
            event2_on,
            event_life,
            event2_life,
            grain_trail_life,
            seed,
            homing,
            homing_reach,
            homing_spiral,
            homing_turns,
            homing_orbit_start,
            homing_orbit_jitter,
            homing_wander,
            homing_sheets,
            homing_sheet_size,
            churn_size,
            churn_evolve,
            churn_detail,
            churn_roughness,
            drawn_as,
            flake_spin,
            flake_flutter,
            flake_tumble,
            flake_glide,
            flake_flight,
            flake_weight,
            flake_turn,
            flock,
            contact,
            edge,
            edge_box,
            carried,
            carry_from,
            carry_to,
            grid_points,
        ]
    );
    words!(
        out,
        Prepared,
        "PD",
        [
            seed_hash,
            gravity_len,
            box_extent,
            up,
            gravity,
            eye,
            cam_right,
            cam_up,
            cam_forward,
            tan_half_x,
            tan_half_y,
            diameter,
            emit_on,
        ]
    );
    out
}

impl Walk {
    #[must_use]
    pub fn start(timing: &Timing) -> Self {
        Self {
            clock: Clock::start(timing),
            births: Births::default(),
            bound: 0,
        }
    }

    #[must_use]
    pub fn born(
        &self,
        timing: &Timing,
        s: &Settings,
        bursts: &[Burst],
        cap: u32,
    ) -> (Self, Span, Vec<Launch>) {
        let mut next = *self;
        let span = next.clock.step(timing, s.sim_speed);
        let mut all = bursts.to_vec();
        if s.shape == SHOT {
            all.extend(shot_bursts(s));
        }
        let launches = next.births.plan(&span, s, &all, cap);
        let born: u64 = launches.iter().map(|l| u64::from(l.count)).sum();
        let grown = if spawns(s, true) {
            u64::from(cap)
        } else {
            u64::from(self.bound) + born
        };
        next.bound = grown.min(u64::from(cap)) as u32;
        (next, span, launches)
    }

    #[must_use]
    pub fn next(
        &self,
        timing: &Timing,
        mut s: Settings,
        bursts: &[Burst],
        cap: u32,
    ) -> (Self, Plan) {
        let (next, span, launches) = self.born(timing, &s, bursts, cap);
        if s.carried != 0 {
            s.carried_over(span.begin, span.end - span.begin);
        }
        let derived = Prepared::new(&s);
        let plan = Plan {
            poses: [pose(&s, span.begin), pose(&s, span.end)],
            births: [span.begin, span.end].map(|t| pose_on_layer(&s, t)),
            span,
            launches,
            bound: next.bound,
            derived,
            air: Air::new(&s, &derived),
            settings: s,
        };
        (next, plan)
    }
}

impl Plan {
    #[must_use]
    pub fn settings_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(&self.settings)
    }

    #[must_use]
    pub fn derived_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(&self.derived)
    }

    #[must_use]
    pub fn air_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(&self.air)
    }
}
