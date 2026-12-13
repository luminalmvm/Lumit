use super::{across, add, cross, flipped, sub, times, Grip, Particulate, Settings, Wires, V};
use crate::fx::phys::settings::{ForceShape, ForceSlot};

struct Field {
    c: V,
    d: V,
    u: V,
    v: V,
    r: f32,
    half: f32,
}

impl Field {
    fn new(slot: &ForceSlot, shape: &ForceShape, ppm: f32) -> Self {
        let d = flipped(slot.towards);
        let u = across(d);
        Self {
            c: times(flipped(slot.at), ppm),
            d,
            u,
            v: cross(d, u),
            r: slot.reach * ppm,
            half: shape.span * ppm * 0.5,
        }
    }

    fn at(&self, along: f32) -> V {
        add(self.c, times(self.d, along))
    }

    fn rim(&self, turn: f32) -> V {
        let (s, c) = turn.to_radians().sin_cos();
        add(times(self.u, c), times(self.v, s))
    }

    fn outline(&self, w: &mut Wires, kind: u32) {
        let r = self.r;
        let u = times(self.u, r);
        let v = times(self.v, r);
        if kind == 8 {
            w.ring(self.c, u, v, true);
            return;
        }
        if kind == 9 {
            let end = if self.half > 0.0 {
                self.half * 2.0
            } else {
                r * 2.0
            };
            w.ring(self.c, u, v, false);
            w.ring(self.at(end), u, v, false);
            for side in [u, v, times(u, -1.0), times(v, -1.0)] {
                w.line(add(self.c, side), add(self.at(end), side), false);
            }
            return;
        }
        if self.half == 0.0 {
            w.ball(self.c, r, false);
            return;
        }
        for side in [u, v, times(u, -1.0), times(v, -1.0)] {
            w.line(
                add(self.at(-self.half), side),
                add(self.at(self.half), side),
                true,
            );
        }
        for end in [-self.half, self.half] {
            let cap = self.at(end);
            w.ring(cap, u, v, true);
            for side in [u, v] {
                let mut prev = add(cap, side);
                for i in 1..=16 {
                    let (s, c) = (i as f32 * std::f32::consts::PI / 16.0).sin_cos();
                    let next = add(self.at(end + end.signum() * s * r), times(side, c));
                    w.line(prev, next, false);
                    prev = next;
                }
            }
        }
    }

    fn flow(&self, w: &mut Wires, kind: u32, shape: &ForceShape) {
        let r = self.r;
        match kind {
            1 | 2 => {
                let (a, b) = if self.half == 0.0 {
                    (super::X, super::Y)
                } else {
                    (self.u, self.v)
                };
                for axis in [a, b] {
                    for k in [-r, r] {
                        let inner = add(self.c, times(axis, k * 0.32));
                        let outer = add(self.c, times(axis, k * 0.88));
                        w.arrows.push(if kind == 1 {
                            vec![outer, inner]
                        } else {
                            vec![inner, outer]
                        });
                    }
                }
            }
            3 | 9 => {
                let funnel = kind == 9;
                let span = if self.half > 0.0 { self.half } else { r };
                for sign in [-1.0, 1.0] {
                    let start = if sign > 0.0 { 20.0 } else { 200.0 };
                    let arc = (0..=24)
                        .map(|i| {
                            let t = i as f32 / 24.0;
                            let (h, radius) = if funnel {
                                (span * (0.18 + 1.6 * t), r * (0.58 + 0.42 * t))
                            } else {
                                let rise = shape.second.clamp(-1.0, 1.0);
                                let draw = shape.first.clamp(-1.0, 1.0);
                                let shift = sign * 0.24 * span;
                                let edge = if self.half == 0.0 {
                                    (1.0 - (shift / span + (t - 0.5) * rise).powi(2)).sqrt()
                                } else {
                                    1.0
                                };
                                let radius =
                                    edge * r * (1.0 - 0.45 * draw.abs() - (t - 0.5) * 0.8 * draw);
                                (shift + (t - 0.5) * span * rise, radius)
                            };
                            add(self.at(h), times(self.rim(start + 130.0 * t), radius))
                        })
                        .collect();
                    w.arrows.push(arc);
                }
                if !funnel && shape.centre > 0.0 && shape.centre < 1.0 {
                    let core = r * shape.centre;
                    w.ring(self.c, times(self.u, core), times(self.v, core), false);
                }
            }
            5 => {
                let span = self.half + r * 0.65;
                for side in [-1.0, 1.0] {
                    let offset = times(self.u, side * 0.48 * r);
                    let fan = shape.first.clamp(-1.0, 1.0) * 0.65;
                    w.arrows.push(vec![
                        add(self.at(-span), times(offset, 1.0 - fan)),
                        add(self.at(span), times(offset, 1.0 + fan)),
                    ]);
                }
            }
            8 => {
                for side in [self.u, times(self.u, -1.0)] {
                    let centre = add(self.c, times(side, r));
                    let arc = (0..=24)
                        .map(|i| {
                            let (s, c) = (i as f32 * 10.0 - 80.0).to_radians().sin_cos();
                            add(
                                centre,
                                times(sub(times(side, c), times(self.d, s)), 0.33 * r),
                            )
                        })
                        .collect();
                    w.arrows.push(arc);
                }
            }
            _ => {}
        }
    }
}

impl Wires {
    pub(super) fn influences(&mut self, r: &Particulate, s: &Settings, ppm: f32, flat: bool) {
        let m = &r.physical_motion;
        let inline = m.beside(r.inline_force(1.0), 1.0);
        let rows = [
            ["force_direction", "force_tilt"],
            ["force_2_direction", "force_2_tilt"],
            ["force_3_direction", "force_3_tilt"],
        ];
        let mut editable = inline
            .iter()
            .zip(rows)
            .zip([1.0, 0.76, 0.52])
            .filter(|((f, _), _)| f.kind != 0);
        let mut shared = false;
        let mut ball = false;
        for (slot, shape) in s
            .force_slots
            .iter()
            .zip(&s.force_forms)
            .filter(|(f, _)| f.what != 0)
        {
            let field = Field::new(slot, shape, ppm);
            let local = editable.next();
            let sphere = field.half == 0.0 && slot.what < 8;
            if local.is_none() || !sphere || !ball {
                field.outline(self, slot.what);
            }
            ball |= sphere;
            if slot.power != 0.0 {
                field.flow(self, slot.what, shape);
            }
            let Some(((force, rows), scale)) = local else {
                continue;
            };
            let f = field.c;
            if !sphere || matches!(slot.what, 3 | 5) {
                let tip = field.at(field.r * scale);
                self.line(f, tip, false);
                self.grip(
                    flat,
                    tip,
                    f,
                    None,
                    Grip::Aim {
                        rows,
                        was: [force.direction, force.tilt],
                        speed: None,
                    },
                );
            }
            if shared {
                continue;
            }
            shared = true;
            if field.half > 0.0 {
                self.length_grip(
                    flat,
                    f,
                    times(field.d, -1.0),
                    field.half,
                    "force_length",
                    2.0,
                    m.force_length,
                );
            }
            self.length_grip(
                flat,
                f,
                field.u,
                field.r,
                "force_radius",
                1.0,
                m.force_radius,
            );
            self.grip(
                flat,
                f,
                f,
                None,
                Grip::Move {
                    rows: ["force_offset_x", "force_offset_y", "force_offset_z"],
                    was: [m.force_offset_x, m.force_offset_y, m.force_offset_z],
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::phys::{forces, prepared::Prepared, wires::dot};

    #[test]
    fn curved_arrows_follow_the_simulated_air_on_tilted_axes() {
        for what in [3, 8] {
            let mut s = Settings::default();
            let slot = ForceSlot {
                what,
                at: [2.0, -1.0, 4.0],
                towards: [0.36, -0.48, 0.8],
                reach: 2.0,
                power: 3.0,
            };
            let shape = ForceShape {
                span: 3.0,
                ..ForceShape::DEFAULT
            };
            s.force_slots[0] = slot;
            s.force_forms[0] = shape;
            let sim = Prepared::new(&s);
            let mut wires = Wires::default();
            Field::new(&slot, &shape, 1.0).flow(&mut wires, what, &shape);
            assert!(!wires.arrows.is_empty());
            for arc in wires.arrows {
                for pair in arc.windows(2) {
                    let [a, b] = pair else { continue };
                    let mid = flipped(times(add(*a, *b), 0.5));
                    let sample = if what == 3 {
                        add(slot.at, times(sub(mid, slot.at), 0.8))
                    } else {
                        mid
                    };
                    let (air, _) = forces::forces_flow(&sim, sample, 0.0, 0.0);
                    assert!(dot(air, flipped(sub(*b, *a))) > 0.0);
                }
            }
        }
    }
}
