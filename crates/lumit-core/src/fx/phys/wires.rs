use super::emit_plan::{self, cross, perpendicular};
use super::settings::{Settings, LIT};
use crate::fx::effects::particulate::Particulate;
use crate::fx::schema::ParamKind;

mod influences;

type V = [f32; 3];

const CONE_SECONDS: f32 = 0.25;
const RISE_SECONDS: f32 = 0.5;
const LIGHT_REACH: f32 = 120.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grip {
    Move {
        rows: [&'static str; 3],
        was: V,
    },
    Length {
        row: &'static str,
        was: f32,
        per_px: f32,
    },
    Aim {
        rows: [&'static str; 2],
        was: [f32; 2],
        speed: Option<(&'static str, f32)>,
    },
    Turn {
        row: &'static str,
        was: f32,
    },
    Spread {
        row: &'static str,
        per_degree: f32,
        axis: V,
    },
    Light {
        rows: [&'static str; 3],
        was: V,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Handle {
    pub at: V,
    pub from: V,
    pub axis: Option<V>,
    pub grip: Grip,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wires {
    pub lines: Vec<[V; 2]>,
    pub faint: Vec<[V; 2]>,
    pub arrows: Vec<Vec<V>>,
    pub handles: Vec<Handle>,
}

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn times(a: V, k: f32) -> V {
    a.map(|c| c * k)
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}

fn unit(a: V) -> V {
    let l = length(a);
    if l > 1e-9 {
        times(a, 1.0 / l)
    } else {
        [0.0; 3]
    }
}

fn flipped(d: V) -> V {
    [d[0], -d[1], -d[2]]
}

fn aim(direction: f32, tilt: f32) -> V {
    let (sa, ca) = direction.to_radians().sin_cos();
    let (st, ct) = tilt.to_radians().sin_cos();
    [sa * ct, -ca * ct, -st]
}

fn across(d: V) -> V {
    let flat = unit([-d[1], d[0], 0.0]);
    if length(flat) > 0.0 {
        flat
    } else {
        flipped(perpendicular(flipped(d)))
    }
}

fn wrap(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

fn angle(v: V) -> f32 {
    v[1].atan2(v[0]).to_degrees()
}

const X: V = [1.0, 0.0, 0.0];
const Y: V = [0.0, 1.0, 0.0];
const Z: V = [0.0, 0.0, 1.0];
const UP: V = [0.0, -1.0, 0.0];

fn around(degrees: f32) -> V {
    let (s, c) = degrees.to_radians().sin_cos();
    [c, s, 0.0]
}

impl Wires {
    fn line(&mut self, a: V, b: V, lit: bool) {
        (if lit {
            &mut self.lines
        } else {
            &mut self.faint
        })
        .push([a, b]);
    }

    fn ring(&mut self, c: V, u: V, v: V, lit: bool) {
        let at = |k: usize| {
            let (s, co) = (k as f32 * std::f32::consts::TAU / 32.0).sin_cos();
            add(c, add(times(u, co), times(v, s)))
        };
        for k in 0..32 {
            self.line(at(k), at(k + 1), lit);
        }
    }

    fn ball(&mut self, c: V, r: f32, lit: bool) {
        self.ring(c, times(X, r), times(Y, r), lit);
        self.ring(c, times(X, r), times(Z, r), lit);
        self.ring(c, times(Y, r), times(Z, r), lit);
    }

    fn cube(&mut self, c: V, half: [V; 3], lit: bool) {
        let corner = |i: usize| {
            (0..3).fold(c, |p, k| {
                add(p, times(half[k], if i >> k & 1 == 0 { -1.0 } else { 1.0 }))
            })
        };
        for i in 0..8 {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    self.line(corner(i), corner(i | bit), lit);
                }
            }
        }
    }

    fn arrow(&mut self, from: V, to: V, lit: bool) {
        self.line(from, to, lit);
        let run = sub(to, from);
        let head = (length(run) * 0.2).min(14.0);
        let back = times(unit(run), -head);
        let side = times(across(unit(run)), head * 0.5);
        self.line(to, add(to, add(back, side)), lit);
        self.line(to, add(to, sub(back, side)), lit);
    }

    fn grip(&mut self, flat: bool, at: V, from: V, axis: Option<V>, grip: Grip) {
        if flat && axis.is_some_and(|a| a[0].hypot(a[1]) < 0.2) {
            return;
        }
        self.handles.push(Handle {
            at,
            from,
            axis,
            grip,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn length_grip(
        &mut self,
        flat: bool,
        from: V,
        dir: V,
        reach: f32,
        row: &'static str,
        per_px: f32,
        was: f32,
    ) {
        self.grip(
            flat,
            add(from, times(dir, reach)),
            from,
            Some(dir),
            Grip::Length { row, was, per_px },
        );
    }
}

#[must_use]
#[allow(clippy::too_many_lines)]
pub fn build(
    r: &Particulate,
    s: &Settings,
    time: f64,
    air: bool,
    flat: bool,
    frame: [f32; 2],
) -> Wires {
    let mut w = Wires::default();
    let ppm = r.physical_time.pixels_per_metre.max(0.001);
    let px = |p: V| times(flipped(p), ppm);
    let e = &r.physical_emitter;
    let m = &r.physical_motion;
    let pose = emit_plan::pose(s, time);
    let c = px(pose.pos);
    let shape = s.shape;
    let positioned = matches!(shape, 0..=4 | 6 | emit_plan::GRID);
    let size = e.emitter_size;
    let radius = s.circle_radius * ppm;
    let (sn, cs) = (-s.shape_turn).sin_cos();
    let rot = |v: V| [v[0] * cs - v[1] * sn, v[0] * sn + v[1] * cs, v[2]];

    match shape {
        0 => {
            for a in [X, Y, Z] {
                w.line(sub(c, times(a, 8.0)), add(c, times(a, 8.0)), true);
            }
        }
        1 => {
            let e1 = rot(flipped(perpendicular(pose.axis)));
            let e2 = rot(flipped(cross(pose.axis, perpendicular(pose.axis))));
            let [sx, sy] = s.shape_squash;
            w.ring(c, times(e1, radius * sx), times(e2, radius * sy), true);
            if radius > 0.0 {
                w.length_grip(
                    flat,
                    c,
                    e1,
                    radius * sx,
                    "ellipse_width",
                    100.0 / radius,
                    e.ellipse_width,
                );
                w.length_grip(
                    flat,
                    c,
                    e2,
                    radius * sy,
                    "ellipse_height",
                    100.0 / radius,
                    e.ellipse_height,
                );
            }
            let diagonal = unit(add(e1, e2));
            w.length_grip(flat, c, diagonal, radius, "emitter_size", 1.0, size);
            let side = if e2[0].hypot(e2[1]) >= e1[0].hypot(e1[1]) {
                e2
            } else {
                e1
            };
            w.grip(
                flat,
                add(c, times(side, radius * 1.3)),
                c,
                None,
                Grip::Turn {
                    row: "emitter_turn",
                    was: e.emitter_turn,
                },
            );
        }
        2 | emit_plan::GRID => {
            let half = times(flipped(s.box_extent), 0.5 * ppm).map(f32::abs);
            let [hx, hy, hz] = half;
            w.cube(
                c,
                [rot(times(X, hx)), rot(times(Y, hy)), times(Z, hz)],
                true,
            );
            if shape == emit_plan::GRID {
                let per = s.grid_points.map(|n| 2.0 / n.saturating_sub(1) as f32);
                let sides = [
                    (rot(X), hx, "grid_spacing_x", e.grid_spacing_x),
                    (rot(UP), hy, "grid_spacing_y", e.grid_spacing_y),
                    (Z, hz, "grid_spacing_z", e.grid_spacing_z),
                ];
                for ((dir, reach, row, was), per) in sides.into_iter().zip(per) {
                    if per.is_finite() {
                        w.length_grip(flat, c, dir, reach, row, per, was);
                    }
                }
            } else if size > 0.0 {
                let per = 200.0 / size;
                w.length_grip(flat, c, rot(X), hx, "box_width", per, e.box_width);
                w.length_grip(flat, c, rot(UP), hy, "box_height", per, e.box_height);
                w.length_grip(flat, c, Z, hz, "box_depth", per, e.box_depth);
            }
            w.grip(
                flat,
                add(c, times(rot([hx, -hy, 0.0]), 1.15)),
                c,
                None,
                Grip::Turn {
                    row: "emitter_turn",
                    was: e.emitter_turn,
                },
            );
        }
        3 => {
            w.ball(c, radius, true);
            w.length_grip(flat, c, X, radius, "emitter_size", 1.0, size);
        }
        _ => {}
    }

    if shape == 4 || shape == emit_plan::SHOT || r.physical_arc.arc != 0 {
        let t = px(pose.end);
        if shape == emit_plan::SHOT {
            w.arrow(c, t, true);
        } else {
            w.line(c, t, true);
        }
        w.grip(
            flat,
            t,
            t,
            None,
            Grip::Move {
                rows: ["target_x", "target_y", "target_z"],
                was: [e.target_x, e.target_y, e.target_z],
            },
        );
        if e.converge_on {
            w.ball(t, s.homing_reach * ppm, true);
            w.length_grip(
                flat,
                t,
                around(45.0),
                s.homing_reach * ppm,
                "converge_distance",
                1.0,
                e.converge_distance,
            );
        }
    }

    if positioned {
        w.grip(
            flat,
            c,
            c,
            None,
            Grip::Move {
                rows: [
                    "emitter_position_x",
                    "emitter_position_y",
                    "emitter_position_z",
                ],
                was: [
                    e.emitter_position_x,
                    e.emitter_position_y,
                    e.emitter_position_z,
                ],
            },
        );
    }

    let launch = s.launch_speed * ppm * CONE_SECONDS;
    if (shape <= 4 || shape == emit_plan::GRID) && launch > 0.0 {
        let d = unit(flipped(s.aim));
        let h = s.cone.clamp(0.0, 179.9).to_radians();
        let (p1, p2) = (across(d), cross(d, across(d)));
        let tip = add(c, times(d, launch));
        w.line(c, tip, true);
        let rim = add(c, times(d, launch * h.cos()));
        w.ring(
            rim,
            times(p1, launch * h.sin()),
            times(p2, launch * h.sin()),
            true,
        );
        for p in [p1, p2, times(p1, -1.0), times(p2, -1.0)] {
            w.line(c, add(rim, times(p, launch * h.sin())), false);
        }
        let share = r.overall.overall_launch_speed / 100.0;
        w.grip(
            flat,
            tip,
            c,
            None,
            Grip::Aim {
                rows: ["emitter_direction", "emitter_tilt"],
                was: [e.emitter_direction, e.emitter_tilt],
                speed: (share > 0.0).then_some(("particle_speed", 1.0 / (CONE_SECONDS * share))),
            },
        );
        let spread = r.overall.overall_spread / 100.0;
        if spread > 0.0 {
            w.grip(
                flat,
                add(rim, times(p1, launch * h.sin())),
                c,
                None,
                Grip::Spread {
                    row: "launch_spread",
                    per_degree: 1.0 / spread,
                    axis: d,
                },
            );
        }
    }

    let moving = [e.emitter_speed_x, e.emitter_speed_y, e.emitter_speed_z];
    if positioned && length(moving) > 0.0 {
        let tip = add(c, moving);
        w.arrow(c, tip, true);
        w.grip(
            flat,
            tip,
            c,
            None,
            Grip::Move {
                rows: ["emitter_speed_x", "emitter_speed_y", "emitter_speed_z"],
                was: moving,
            },
        );
    }
    if positioned && s.orbit_radius != 0.0 {
        let still = Settings {
            orbit_radius: 0.0,
            ..*s
        };
        let o = px(emit_plan::pose(&still, time).pos);
        let a = flipped(perpendicular(s.shape_axis));
        let b = flipped(cross(s.shape_axis, perpendicular(s.shape_axis)));
        let reach = s.orbit_radius * ppm;
        w.ring(o, times(a, reach), times(b, reach), true);
        w.length_grip(
            flat,
            o,
            a,
            reach,
            "emitter_orbit_radius",
            1.0,
            e.emitter_orbit_radius,
        );
    }

    w.influences(r, s, ppm, flat);

    if m.breeze_speed != 0.0 {
        let base = add(c, [size.max(40.0) * 1.5, 0.0, 0.0]);
        let d = aim(m.breeze_direction, m.breeze_tilt);
        let tip = add(base, times(d, m.breeze_speed * CONE_SECONDS));
        w.arrow(base, tip, true);
        if m.gusts > 0.0 {
            let mid = add(base, times(sub(tip, base), 0.5));
            let tick = times(across(d), 6.0);
            w.line(sub(mid, tick), add(mid, tick), false);
        }
        w.grip(
            flat,
            tip,
            base,
            None,
            Grip::Aim {
                rows: ["breeze_direction", "breeze_tilt"],
                was: [m.breeze_direction, m.breeze_tilt],
                speed: Some(("breeze_speed", 1.0 / CONE_SECONDS)),
            },
        );
    }

    if m.rising_air != 0.0 {
        let half = m.rising_air_width.max(0.0) * 0.5;
        let top = add(c, times(UP, m.rising_air * RISE_SECONDS));
        w.arrows.push(vec![c, top]);
        for at in [c, top] {
            w.ring(at, times(X, half), times(Z, half), true);
        }
        for p in [X, Z, times(X, -1.0), times(Z, -1.0)] {
            w.line(add(c, times(p, half)), add(top, times(p, half)), false);
        }
        w.length_grip(
            flat,
            c,
            UP,
            m.rising_air * RISE_SECONDS,
            "rising_air",
            1.0 / RISE_SECONDS,
            m.rising_air,
        );
        w.length_grip(
            flat,
            top,
            X,
            half,
            "rising_air_width",
            2.0,
            m.rising_air_width,
        );
    }

    if m.turbulence != 0.0 {
        let half = m.turbulence_size.max(0.0) * 0.5;
        w.cube(c, [times(X, half), times(Y, half), times(Z, half)], true);
        let fine = half / 2f32.powi(m.turbulence_detail.clamp(1, 6) - 1);
        if m.turbulence_detail > 1 {
            w.cube(c, [times(X, fine), times(Y, fine), times(Z, fine)], false);
        }
        w.length_grip(
            flat,
            c,
            around(-45.0),
            half * 2f32.sqrt(),
            "turbulence_size",
            2.0f32.sqrt(),
            m.turbulence_size,
        );
    }

    let a = &r.physical_atmosphere;
    if air {
        if !a.atmosphere_fit {
            let at = add(
                if a.atmosphere_follow { c } else { px(s.origin) },
                [
                    a.atmosphere_offset_x,
                    a.atmosphere_offset_y,
                    a.atmosphere_offset_z,
                ],
            );
            w.length_grip(
                flat,
                at,
                X,
                a.atmosphere_width * 0.5,
                "atmosphere_width",
                2.0,
                a.atmosphere_width,
            );
            w.length_grip(
                flat,
                at,
                UP,
                a.atmosphere_height * 0.5,
                "atmosphere_height",
                2.0,
                a.atmosphere_height,
            );
            w.length_grip(
                flat,
                at,
                Z,
                a.atmosphere_depth * 0.5,
                "atmosphere_depth",
                2.0,
                a.atmosphere_depth,
            );
            w.grip(
                flat,
                at,
                at,
                None,
                Grip::Move {
                    rows: [
                        "atmosphere_offset_x",
                        "atmosphere_offset_y",
                        "atmosphere_offset_z",
                    ],
                    was: [
                        a.atmosphere_offset_x,
                        a.atmosphere_offset_y,
                        a.atmosphere_offset_z,
                    ],
                },
            );
        }
        for (on, reach, row, turn) in [
            (
                a.atmosphere_heat_source,
                a.atmosphere_heat_source_size,
                "atmosphere_heat_source_size",
                90.0,
            ),
            (
                a.atmosphere_blast,
                a.atmosphere_blast_radius,
                "atmosphere_blast_radius",
                225.0,
            ),
        ] {
            if on != 0.0 {
                w.ring(c, times(X, reach), times(Y, reach), true);
                w.length_grip(flat, c, around(turn), reach, row, 1.0, reach);
            }
        }
    }

    let fl = &r.physical_floor;
    if fl.floor_on {
        let ground = [c[0], fl.floor_height, c[2]];
        let span = (size * 2.0).max(300.0);
        for k in 0..5 {
            let o = span * (k as f32 / 2.0 - 1.0);
            w.line(
                add(ground, [-span, 0.0, o]),
                add(ground, [span, 0.0, o]),
                false,
            );
            w.line(
                add(ground, [o, 0.0, -span]),
                add(ground, [o, 0.0, span]),
                false,
            );
        }
        w.length_grip(flat, ground, Y, 0.0, "floor_height", 1.0, fl.floor_height);
    }

    if m.physical_edge != 0 {
        let g = m.physical_edge_margin;
        let [fw, fh] = frame;
        let corners = [
            [-g, -g, 0.0],
            [fw + g, -g, 0.0],
            [fw + g, fh + g, 0.0],
            [-g, fh + g, 0.0],
        ];
        for k in 0..4 {
            w.line(corners[k], corners[(k + 1) % 4], true);
        }
        w.length_grip(
            flat,
            [fw, fh * 0.5, 0.0],
            X,
            g,
            "physical_edge_margin",
            1.0,
            g,
        );
    }

    if s.flock[0] > 0.0 {
        let reach = m.physical_flock_radius;
        w.ring(c, times(X, reach), times(Y, reach), true);
        w.length_grip(
            flat,
            c,
            around(135.0),
            reach,
            "physical_flock_radius",
            1.0,
            reach,
        );
    }

    let col = &r.physical_colour;
    let l = &r.physical_lit;
    let light = [col.light_x, col.light_y, col.light_z];
    if s.glow_kind == LIT && length(light) > 0.0 {
        let d = unit(light);
        let tip = add(c, times(d, LIGHT_REACH));
        w.arrow(tip, c, true);
        w.grip(
            flat,
            tip,
            c,
            None,
            Grip::Light {
                rows: ["light_x", "light_y", "light_z"],
                was: light,
            },
        );
        if l.beam_width > 0.0 {
            let b = add(c, [l.beam_offset_x, l.beam_offset_y, l.beam_offset_z]);
            let half = l.beam_width * 0.5;
            let (p1, p2) = (across(d), cross(d, across(d)));
            w.ring(b, times(p1, half), times(p2, half), true);
            w.line(b, add(b, times(d, l.beam_lamp)), true);
            w.length_grip(flat, b, p1, half, "beam_width", 2.0, l.beam_width);
            w.length_grip(flat, b, d, l.beam_lamp, "beam_lamp", 1.0, l.beam_lamp);
            w.grip(
                flat,
                b,
                b,
                None,
                Grip::Move {
                    rows: ["beam_offset_x", "beam_offset_y", "beam_offset_z"],
                    was: [l.beam_offset_x, l.beam_offset_y, l.beam_offset_z],
                },
            );
        }
    }
    w
}

impl Handle {
    #[must_use]
    pub fn rows(&self, flat: bool) -> Vec<&'static str> {
        let deep = if flat { 2 } else { 3 };
        match self.grip {
            Grip::Move { rows, .. } | Grip::Light { rows, .. } => rows[..deep].to_vec(),
            Grip::Length { row, .. } | Grip::Turn { row, .. } | Grip::Spread { row, .. } => {
                vec![row]
            }
            Grip::Aim { rows, speed, .. } => rows[..deep - 1]
                .iter()
                .copied()
                .chain(speed.map(|(row, _)| row))
                .collect(),
        }
    }

    #[must_use]
    pub fn drag(&self, to: V, flat: bool) -> Vec<(&'static str, f32)> {
        let moved = sub(to, self.at);
        let v = sub(to, self.from);
        let out = match self.grip {
            Grip::Move { rows, was } => (0..3).map(|k| (rows[k], was[k] + moved[k])).collect(),
            Grip::Length { row, was, per_px } => {
                vec![(
                    row,
                    was + dot(moved, self.axis.unwrap_or([0.0; 3])) * per_px,
                )]
            }
            Grip::Aim { rows, was, speed } => {
                let towards = v[0].atan2(-v[1]).to_degrees();
                let tilt = (-v[2]).atan2(v[0].hypot(v[1])).to_degrees();
                let mut out = vec![(rows[0], was[0] + wrap(towards - was[0])), (rows[1], tilt)];
                out.extend(speed.map(|(row, per)| (row, length(v) * per)));
                out
            }
            Grip::Turn { row, was } => {
                vec![(row, was + wrap(angle(v) - angle(sub(self.at, self.from))))]
            }
            Grip::Spread {
                row,
                per_degree,
                axis,
            } => {
                let cos = dot(unit(v), axis).clamp(-1.0, 1.0);
                vec![(row, cos.acos().to_degrees() * per_degree)]
            }
            Grip::Light { rows, was } => {
                let d = times(unit(v), length(was));
                (0..3).map(|k| (rows[k], d[k])).collect()
            }
        };
        let kept = self.rows(flat);
        out.into_iter()
            .filter(|(row, _)| kept.contains(row))
            .map(|(row, v)| (row, clamped(row, v)))
            .collect()
    }
}

fn clamped(row: &str, v: f32) -> f32 {
    let declared = crate::fx::catalogue::BUILTIN_DEFS
        .get("particulate")
        .and_then(|d| d.schema().params.iter().find(|p| p.id == row));
    let (lo, hi) = match declared.map(|p| &p.kind) {
        Some(ParamKind::Float { hard, .. }) => *hard,
        Some(ParamKind::Slider { range, .. }) => (Some(range.0), Some(range.1)),
        _ => (None, None),
    };
    let v = f64::from(v);
    let v = lo.map_or(v, |lo| v.max(lo));
    hi.map_or(v, |hi| v.min(hi)) as f32
}
