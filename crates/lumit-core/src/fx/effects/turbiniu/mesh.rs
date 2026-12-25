use std::f32::consts::TAU;

use super::geometry::{add, length, normal, scale, sub, unit, Color, Vec2};

pub type TurbiniuVertex = [f32; 11];

pub(super) const MAX_VERTICES: usize = 1_500_000;
const FAR: f32 = 1.0e6;
const PLAIN: [f32; 5] = [0.0, -1.0, 1.0, -FAR, -FAR];

#[derive(Clone, Copy)]
pub(super) struct Station {
    pub(super) xy: Vec2,
    pub(super) shift: f32,
    pub(super) half: f32,
    pub(super) feather: f32,
    pub(super) color: Color,
    pub(super) opacity: f32,
}

pub(super) fn centred(s: Station, n: Vec2) -> Station {
    Station {
        xy: add(s.xy, scale(n, s.shift)),
        shift: 0.0,
        ..s
    }
}

fn spread(s: &Station) -> f32 {
    (s.feather * 0.55).max(0.3)
}

fn vertex(p: Vec2, mut c: Color, opacity: f32, across: [f32; 5]) -> TurbiniuVertex {
    c[3] = (c[3] * opacity).clamp(0.0, 1.0);
    [
        p[0],
        p[1],
        c[0] * c[3],
        c[1] * c[3],
        c[2] * c[3],
        c[3],
        across[0],
        across[1],
        across[2],
        across[3],
        across[4],
    ]
}

pub(super) struct Mesh {
    pub(super) vertices: Vec<TurbiniuVertex>,
    pub(super) soft: bool,
    pub(super) scratch: Vec<(Station, f32)>,
}

impl Mesh {
    fn row(&self, s: Station, n: Vec2, tips: Vec2) -> [TurbiniuVertex; 4] {
        let centre = add(s.xy, scale(n, s.shift));
        if self.soft {
            let k = spread(&s);
            let outer = s.half + 2.0 * k;
            let at = |d: f32| {
                vertex(
                    add(centre, scale(n, d)),
                    s.color,
                    s.opacity,
                    [d, s.half, k, tips[0], tips[1]],
                )
            };
            return [at(-outer), at(-s.half), at(s.half), at(outer)];
        }
        let band = s.feather.max(0.5);
        let inner = (s.half - band * 0.5).max(0.0);
        let outer = s.half + band * 0.5;
        let coverage = s.opacity * (s.half * 2.0 / band).clamp(0.0, 1.0);
        let at = |d: f32, opacity: f32| {
            vertex(
                add(centre, scale(n, d)),
                s.color,
                opacity,
                [d, s.half, band * 0.5, -FAR, -FAR],
            )
        };
        [
            at(-outer, 0.0),
            at(-inner, coverage),
            at(inner, coverage),
            at(outer, 0.0),
        ]
    }

    fn triangles(&mut self, vertices: &[TurbiniuVertex]) {
        if self.vertices.len() + vertices.len() <= MAX_VERTICES
            && vertices.iter().flatten().all(|n| n.is_finite())
        {
            self.vertices.extend_from_slice(vertices);
        }
    }

    fn quad(&mut self, a: TurbiniuVertex, b: TurbiniuVertex, c: TurbiniuVertex, d: TurbiniuVertex) {
        self.triangles(&[a, b, c, b, d, c]);
    }

    pub(super) fn strip(
        &mut self,
        stations: &[Station],
        before_start: Option<Vec2>,
        after_end: Option<Vec2>,
        fade: [bool; 2],
    ) {
        if stations.len() < 2 {
            return;
        }
        let fade = fade.map(|end| end && self.soft);
        let mut line = std::mem::take(&mut self.scratch);
        line.clear();
        let last = stations.len() - 1;
        if fade[0] {
            let k = 2.0 * spread(&stations[0]);
            let back = unit(sub(stations[0].xy, stations[1].xy));
            let mut s = stations[0];
            s.xy = add(s.xy, scale(back, k));
            line.push((s, -k));
        }
        let mut run = 0.0;
        for (i, &s) in stations.iter().enumerate() {
            if i > 0 && (fade[0] || fade[1]) {
                run += length(sub(s.xy, stations[i - 1].xy));
            }
            line.push((s, run));
        }
        if fade[1] {
            let k = 2.0 * spread(&stations[last]);
            let on = unit(sub(stations[last].xy, stations[last - 1].xy));
            let mut s = stations[last];
            s.xy = add(s.xy, scale(on, k));
            line.push((s, run + k));
        }
        let tips = |d: f32| {
            [
                if fade[0] { -d } else { -FAR },
                if fade[1] { d - run } else { -FAR },
            ]
        };
        let last = line.len() - 1;
        let (first, first_tip) = line[0];
        let before = before_start.unwrap_or(first.xy);
        let mut previous = self.row(
            first,
            normal(unit(sub(line[1].0.xy, before))),
            tips(first_tip),
        );
        for i in 1..=last {
            let before = line[i - 1].0.xy;
            let after = line
                .get(i + 1)
                .map_or(after_end.unwrap_or(line[last].0.xy), |next| next.0.xy);
            let current = self.row(line[i].0, normal(unit(sub(after, before))), tips(line[i].1));
            for band in 0..3 {
                self.quad(
                    previous[band],
                    previous[band + 1],
                    current[band],
                    current[band + 1],
                );
            }
            previous = current;
        }
        self.scratch = line;
    }

    pub(super) fn disk(&mut self, s: Station, segments: usize, angle: f32, sweep: f32) {
        let (soft, k) = (self.soft, spread(&s));
        let (inner, outer, alpha, rim) = if soft {
            (s.half, s.half + 2.0 * k, s.opacity, s.opacity)
        } else {
            let feather = s.feather.max(0.5);
            (
                (s.half - feather * 0.5).max(0.0),
                s.half + feather * 0.5,
                s.opacity * (s.half * 2.0 / feather).clamp(0.0, 1.0),
                0.0,
            )
        };
        let across = move |d: f32| {
            if soft {
                [d, s.half, k, -FAR, -FAR]
            } else {
                PLAIN
            }
        };
        let centre = vertex(s.xy, s.color, alpha, across(0.0));
        let pair = |i| {
            let t = angle + sweep * i as f32 / segments as f32;
            let direction = [t.cos(), t.sin()];
            [
                vertex(
                    add(s.xy, scale(direction, inner)),
                    s.color,
                    alpha,
                    across(inner),
                ),
                vertex(
                    add(s.xy, scale(direction, outer)),
                    s.color,
                    rim,
                    across(outer),
                ),
            ]
        };
        let mut previous = pair(0);
        for i in 1..=segments {
            let next = pair(i);
            self.triangles(&[centre, previous[0], next[0]]);
            self.quad(previous[0], previous[1], next[0], next[1]);
            previous = next;
        }
    }

    pub(super) fn cap(&mut self, s: Station, outward: Vec2, kind: u32, size: f32, angle: f32) {
        match kind {
            1 | 2 if size > 0.0 => {
                let wing = angle.to_radians();
                let tip = add(s.xy, scale(outward, size * wing.cos()));
                let arms = [-1.0, 1.0].map(|sign| {
                    add(
                        tip,
                        add(
                            scale(outward, -size * wing.cos()),
                            scale(normal(outward), sign * size * wing.sin()),
                        ),
                    )
                });
                if kind == 1 {
                    let alpha = s.opacity * (s.half * 2.0 / s.feather.max(0.5)).clamp(0.0, 1.0);
                    if alpha <= 0.0 {
                        return;
                    }
                    self.triangles(&[
                        vertex(tip, s.color, alpha, PLAIN),
                        vertex(arms[0], s.color, alpha, PLAIN),
                        vertex(arms[1], s.color, alpha, PLAIN),
                    ]);
                } else {
                    let at = |xy| Station {
                        xy,
                        shift: 0.0,
                        ..s
                    };
                    self.strip(&[at(arms[0]), at(tip), at(arms[1])], None, None, [false; 2]);
                }
            }
            3 => self.disk(s, 12, outward[1].atan2(outward[0]) - TAU * 0.25, TAU * 0.5),
            _ => {}
        }
    }
}
