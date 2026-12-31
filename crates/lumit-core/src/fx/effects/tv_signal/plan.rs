use super::rows::{
    AWAY, BLEND_NAMES, BOXED_CROSSES, BURSTS, CENTRE_LINE, CROSSES, DASHES, PLUS_SIGNS,
    SHOW_RESULT, TOWARD,
};
use super::sort::SortPlan;
use super::stages::reach;
use super::tiles::Tiles;
use super::TvSignal;
use crate::fx::maths::lattice_hash;
use crate::fx::noise::{hash01, value3};

pub const SHAPE_LIMIT: i32 = 30_000;
pub const JPEG_THREADS: u32 = 8;

const S_X: u32 = 1;
const S_Y: u32 = 2;
const S_W: u32 = 3;
const S_H: u32 = 4;
const S_DX: u32 = 5;
const S_DY: u32 = 6;
const S_SIDE: u32 = 7;
const S_SIZE: u32 = 8;
const S_GAP: u32 = 9;
const S_COUNT: u32 = 10;
const S_CALM: u32 = 11;
const S_BURST: u32 = 12;
pub const DAMAGE: u32 = 13;

const STAGE_SHIFT: i32 = 1;
const STAGE_SHAPES: i32 = 2;
const STAGE_BLUR: i32 = 3;
const STAGE_GRAIN: i32 = 4;
const STAGE_WARP: i32 = 5;
const STAGE_CALM: i32 = 6;
const STAGE_BURST: i32 = 7;
const STAGE_JPEG: i32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub dx: i32,
    pub dy: i32,
}

impl Block {
    fn lands(&self, w: u32, h: u32) -> [i32; 8] {
        let clip = |at: i32, by: i32, long: i32, size: i32| {
            let first = (at + by).max(by).max(0);
            let end = (at + by + long).min(by + size).min(size);
            (first, end)
        };
        let (l, r) = clip(self.x, self.dx, self.w, w as i32);
        let (t, b) = clip(self.y, self.dy, self.h, h as i32);
        [l, t, r, b, self.dx, self.dy, 0, 0]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShiftPlan {
    pub blocks: Vec<[i32; 8]>,
    pub blend: u32,
    pub tiles: Tiles,
}

impl ShiftPlan {
    #[must_use]
    pub fn new(blocks: &[Block], blend: u32, w: u32, h: u32) -> Self {
        let blocks: Vec<[i32; 8]> = blocks.iter().rev().map(|b| b.lands(w, h)).collect();
        let lands = blocks.iter().map(|b| [b[0], b[1], b[2], b[3]]).collect();
        Self {
            blocks,
            blend,
            tiles: Tiles::new(&[lands], w, h),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeLayer {
    pub colour: [f32; 4],
    pub blend: u32,
    pub shapes: Vec<[i32; 8]>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShapePlan {
    pub layers: Vec<ShapeLayer>,
    pub tiles: Tiles,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainPlan {
    pub seed: u32,
    pub scale: f32,
    pub layers: u32,
    pub roughness: f32,
    pub colour: [f32; 3],
    pub depth: f32,
    pub origin: [i32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlurPlan {
    pub size: f32,
    pub rects: Vec<[i32; 4]>,
    pub area: [u32; 4],
    pub tiles: Tiles,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JpegPlan {
    pub size: u32,
    pub key: u32,
    pub step: i32,
    pub damaged: f32,
    pub detail: f32,
    pub levels: u32,
    pub lead: [i32; 2],
    pub skip: [i32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Keeps {
    pub shift: f32,
    pub sort: f32,
    pub blur: f32,
    pub jpeg: f32,
    pub warp: f32,
    pub split: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Channel {
    pub dx: i32,
    pub dy: i32,
    pub invert: bool,
    pub hide: bool,
    pub mirror_x: bool,
    pub mirror_y: bool,
}

impl Channel {
    #[must_use]
    pub fn flags(self) -> i32 {
        i32::from(self.invert)
            | (i32::from(self.hide) << 1)
            | (i32::from(self.mirror_x) << 2)
            | (i32::from(self.mirror_y) << 3)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub shift: Option<ShiftPlan>,
    pub sort: Option<SortPlan>,
    pub shapes: Option<ShapePlan>,
    pub blur: Option<BlurPlan>,
    pub jpeg: Option<JpegPlan>,
    pub grain: Option<GrainPlan>,
    pub warp: Option<Vec<i32>>,
    pub split: Option<[Channel; 3]>,
    pub keep: Keeps,
}

impl Plan {
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.shift.is_none()
            && self.sort.is_none()
            && self.shapes.is_none()
            && self.blur.is_none()
            && self.jpeg.is_none()
            && self.grain.is_none()
            && self.warp.is_none()
            && self.split.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moment {
    pub step: i32,
    pub time: f32,
}

fn pick(key: u32, stream: u32, i: usize, step: i32) -> f32 {
    hash01(key, stream, i as i32, step, 0)
}

fn key(seed: u32, own: u32, stage: i32) -> u32 {
    lattice_hash(seed, own, stage, 0, 0)
}

fn px_whole(v: f32) -> i32 {
    v.max(0.0).round().min(SHAPE_LIMIT as f32) as i32
}

struct SetRows {
    on: bool,
    kind: u32,
    count: i32,
    seed: u32,
    size: f32,
    vary: f32,
    line: f32,
    gap: f32,
    gap_vary: f32,
    dashes: i32,
    extra: i32,
    colour: [f32; 4],
    opacity: f32,
    blend: u32,
}

fn blend(v: u32) -> u32 {
    v.min(BLEND_NAMES.len() as u32 - 1)
}

impl TvSignal {
    #[must_use]
    pub fn plan(self, w: u32, h: u32, at: Moment) -> Plan {
        self.plan_in(w, h, [0, 0, w as i32, h as i32], at)
    }

    #[must_use]
    pub fn plan_in(self, w: u32, h: u32, frame: [i32; 4], at: Moment) -> Plan {
        if w == 0 || h == 0 {
            return Plan::default();
        }
        let [left, top, fw, fh] = frame;
        let step = if self.time_on { at.step } else { 0 };
        let a = self.strength(step);
        if a <= 0.0 {
            return Plan::default();
        }
        let sets = self.sets();
        let mix = |on: bool, m: f32| on && m > 0.0;
        let keep = |m: f32| 1.0 - (m / 100.0).clamp(0.0, 1.0);
        Plan {
            shift: mix(self.shift_on, self.shift_mix)
                .then(|| self.shifted(w, h, frame, step, a))
                .filter(|s| s.blend != 0 || s.blocks.iter().any(|b| (b[4], b[5]) != (0, 0)))
                .filter(|s| !s.blocks.is_empty()),
            sort: mix(self.sort_on, self.sort_mix)
                .then(|| self.sorting(w, h, frame, a))
                .filter(|s| s.progress > 0.0 || s.show != SHOW_RESULT),
            shapes: shape_plan(self.seed, &sets, [w, h], frame, step, a),
            blur: mix(self.blur_on, self.blur_mix)
                .then(|| self.blurred(w, h, frame, step, a))
                .flatten(),
            jpeg: mix(self.jpeg_on, self.jpeg_mix)
                .then(|| (self.jpeg_size.round() as u32).clamp(4, 256))
                .map(|size| JpegPlan {
                    size,
                    lead: [left, top].map(|v| (-v).rem_euclid(size as i32)),
                    skip: [left, top].map(|v| -(-v).div_euclid(size as i32)),
                    key: key(self.seed, self.jpeg_seed, STAGE_JPEG),
                    step,
                    damaged: (self.jpeg_amount / 100.0).clamp(0.0, 1.0) * a,
                    detail: (self.jpeg_detail / 100.0).clamp(0.0, 1.0),
                    levels: self.jpeg_levels.clamp(2, 256) as u32,
                })
                .filter(|j| j.damaged > 0.0),
            grain: self
                .grain_on
                .then(|| self.grained([left, top], step, a))
                .filter(|g| g.colour != [0.0; 3]),
            warp: mix(self.warp_on, self.warp_mix)
                .then(|| self.warped(h, top, fh, step, at.time, a))
                .filter(|rows| rows.iter().any(|v| *v != 0)),
            split: mix(self.split_on, self.split_mix)
                .then(|| self.split([2 * left + fw - w as i32, 2 * top + fh - h as i32], a))
                .filter(|c| *c != [Channel::default(); 3]),
            keep: Keeps {
                shift: keep(self.shift_mix),
                sort: keep(self.sort_mix),
                blur: keep(self.blur_mix),
                jpeg: keep(self.jpeg_mix),
                warp: keep(self.warp_mix),
                split: keep(self.split_mix),
            },
        }
    }

    #[must_use]
    pub fn strength(self, step: i32) -> f32 {
        let a = (self.amount / 100.0).clamp(0.0, 1.0);
        if !self.time_on {
            return a;
        }
        if self.time_mode == BURSTS {
            if self.in_burst(step) {
                a
            } else {
                a * (self.burst_rest / 100.0).clamp(0.0, 1.0)
            }
        } else if self.time_calm > 0.0
            && pick(key(self.seed, 0, STAGE_CALM), S_CALM, 0, step) < self.time_calm / 100.0
        {
            0.0
        } else {
            a
        }
    }

    #[must_use]
    pub fn in_burst(self, step: i32) -> bool {
        let chance = (self.burst_chance / 100.0).clamp(0.0, 1.0);
        let k = key(self.seed, 0, STAGE_BURST);
        let len = self.burst_length.clamp(1, 240);
        (0..len).any(|back| pick(k, S_BURST, 0, step.saturating_sub(back)) < chance)
    }

    fn shifted(self, w: u32, h: u32, frame: [i32; 4], step: i32, a: f32) -> ShiftPlan {
        let [left, top, fw, fh] = frame;
        let mut blocks = self.blocks(fw as u32, fh as u32, step, a);
        for b in &mut blocks {
            let (x, y) = (b.x.max(0), b.y.max(0));
            (b.w, b.h) = ((b.x + b.w).min(fw) - x, (b.y + b.h).min(fh) - y);
            (b.x, b.y) = (x + left, y + top);
        }
        ShiftPlan::new(&blocks, blend(self.shift_blend), w, h)
    }

    #[must_use]
    pub fn blocks(self, w: u32, h: u32, step: i32, a: f32) -> Vec<Block> {
        let n = scaled(self.shift_count.clamp(0, 10_000), a);
        let k = key(self.seed, self.shift_seed, STAGE_SHIFT);
        let (wf, hf) = (w as f32, h as f32);
        (0..n)
            .map(|i| {
                let r = |s: u32| pick(k, s, i, step);
                let bw = (self.shift_width.max(1.0) + r(S_W) * self.shift_width_vary.max(0.0))
                    .round()
                    .max(1.0);
                let bh = (self.shift_height.max(1.0) + r(S_H) * self.shift_height_vary.max(0.0))
                    .round()
                    .max(1.0);
                let cx = r(S_X) * wf;
                let cy = r(S_Y) * hf;
                let side = |centre: f32, middle: f32| -> f32 {
                    let toward = if centre > middle { -1.0 } else { 1.0 };
                    match self.shift_direction {
                        TOWARD => toward,
                        AWAY => -toward,
                        _ => {
                            if r(S_SIDE) < 0.5 {
                                -1.0
                            } else {
                                1.0
                            }
                        }
                    }
                };
                let dx = (r(S_DX) * self.shift_across * a * side(cx, wf * 0.5)).round();
                let dy = (r(S_DY) * self.shift_down * a * side(cy, hf * 0.5)).round();
                Block {
                    x: (cx - bw * 0.5).round() as i32,
                    y: (cy - bh * 0.5).round() as i32,
                    w: bw.min(1e6) as i32,
                    h: bh.min(1e6) as i32,
                    dx: dx.clamp(-1e6, 1e6) as i32,
                    dy: dy.clamp(-1e6, 1e6) as i32,
                }
            })
            .collect()
    }

    fn grained(self, origin: [i32; 2], step: i32, a: f32) -> GrainPlan {
        let k = self.grain_strength.max(0.0) / 100.0 * a;
        let [r, g, b, _] = self.grain_colour;
        GrainPlan {
            seed: key(self.seed, self.grain_seed, STAGE_GRAIN),
            scale: 1.0 / self.grain_size.max(0.01),
            layers: self.grain_layers.clamp(1, 8) as u32,
            roughness: (self.grain_roughness / 100.0).clamp(0.0, 1.0),
            colour: [r * k, g * k, b * k],
            depth: step as f32,
            origin,
        }
    }

    fn split(self, [across, down]: [i32; 2], a: f32) -> [Channel; 3] {
        let pulse = if self.pulse_gate > 0 { self.pulse } else { 0 };
        let moved = |v: f32| (-v * a).round() as i32;
        [
            Channel {
                dx: moved(self.red_across),
                dy: moved(self.red_down),
                invert: self.red_invert ^ (pulse == 1),
                hide: self.red_hide,
                mirror_x: self.red_mirror_across ^ (pulse == 4),
                mirror_y: self.red_mirror_down,
            },
            Channel {
                dx: moved(self.green_across),
                dy: moved(self.green_down),
                invert: self.green_invert ^ (pulse == 2),
                hide: self.green_hide,
                mirror_x: self.green_mirror_across ^ (pulse == 5),
                mirror_y: self.green_mirror_down,
            },
            Channel {
                dx: moved(self.blue_across),
                dy: moved(self.blue_down),
                invert: self.blue_invert ^ (pulse == 3),
                hide: self.blue_hide,
                mirror_x: self.blue_mirror_across ^ (pulse == 6),
                mirror_y: self.blue_mirror_down,
            },
        ]
        .map(|c| Channel {
            dx: c.dx + i32::from(c.mirror_x) * across,
            dy: c.dy + i32::from(c.mirror_y) * down,
            ..c
        })
    }

    fn sets(self) -> [SetRows; 3] {
        [
            SetRows {
                on: self.s1_on,
                kind: self.s1_kind,
                count: self.s1_count,
                seed: self.s1_seed,
                size: self.s1_size,
                vary: self.s1_vary,
                line: self.s1_line,
                gap: self.s1_gap,
                gap_vary: self.s1_gap_vary,
                dashes: self.s1_dashes,
                extra: self.s1_extra,
                colour: self.s1_colour,
                opacity: self.s1_opacity,
                blend: self.s1_blend,
            },
            SetRows {
                on: self.s2_on,
                kind: self.s2_kind,
                count: self.s2_count,
                seed: self.s2_seed,
                size: self.s2_size,
                vary: self.s2_vary,
                line: self.s2_line,
                gap: self.s2_gap,
                gap_vary: self.s2_gap_vary,
                dashes: self.s2_dashes,
                extra: self.s2_extra,
                colour: self.s2_colour,
                opacity: self.s2_opacity,
                blend: self.s2_blend,
            },
            SetRows {
                on: self.s3_on,
                kind: self.s3_kind,
                count: self.s3_count,
                seed: self.s3_seed,
                size: self.s3_size,
                vary: self.s3_vary,
                line: self.s3_line,
                gap: self.s3_gap,
                gap_vary: self.s3_gap_vary,
                dashes: self.s3_dashes,
                extra: self.s3_extra,
                colour: self.s3_colour,
                opacity: self.s3_opacity,
                blend: self.s3_blend,
            },
        ]
    }

    fn blurred(
        self,
        w: u32,
        h: u32,
        [left, top, fw, fh]: [i32; 4],
        step: i32,
        a: f32,
    ) -> Option<BlurPlan> {
        let size = self.blur_size.max(0.0) * a;
        if size <= 0.0 {
            return None;
        }
        let n = scaled(self.blur_count.clamp(0, 10_000), a);
        let k = key(self.seed, self.blur_seed, STAGE_BLUR);
        let (wf, hf) = (fw as f32, fh as f32);
        let rects: Vec<[i32; 4]> = (0..n)
            .map(|i| {
                let r = |s: u32| pick(k, s, i, step);
                let bw = self.blur_width.max(0.0) + r(S_W) * self.blur_width_vary.max(0.0);
                let bh = self.blur_height.max(0.0) + r(S_H) * self.blur_height_vary.max(0.0);
                let (cx, cy) = (r(S_X) * wf, r(S_Y) * hf);
                let c = |v: f32| v.round().clamp(-1e6, 1e6) as i32;
                [
                    c(cx - bw * 0.5) + left,
                    c(cy - bh * 0.5) + top,
                    c(cx + bw * 0.5) + left,
                    c(cy + bh * 0.5) + top,
                ]
            })
            .filter(|r| r[2] > r[0] && r[3] > r[1])
            .collect();
        let mut cover = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for r in &rects {
            cover = [
                cover[0].min(r[0]),
                cover[1].min(r[1]),
                cover[2].max(r[2]),
                cover[3].max(r[3]),
            ];
        }
        let (wi, hi) = (w as i32, h as i32);
        let cover = [
            cover[0].max(0),
            cover[1].max(0),
            cover[2].min(wi),
            cover[3].min(hi),
        ];
        if cover[2] <= cover[0] || cover[3] <= cover[1] {
            return None;
        }
        let reach = (size.ceil() as i32).min(wi.max(hi)) + 1;
        let area = [
            (cover[0] - reach).max(0) as u32,
            (cover[1] - reach).max(0) as u32,
            (cover[2] + reach).min(wi) as u32,
            (cover[3] + reach).min(hi) as u32,
        ];
        let tiles = Tiles::new(std::slice::from_ref(&rects), w, h);
        Some(BlurPlan {
            size,
            rects,
            area,
            tiles,
        })
    }

    fn warped(self, h: u32, top: i32, fh: i32, step: i32, time: f32, a: f32) -> Vec<i32> {
        let k = key(self.seed, self.warp_seed, STAGE_WARP);
        let hf = fh as f32;
        let travel = self.warp_phase + self.warp_speed * time;
        let distance = self.warp_distance.max(0.0) * a;
        (0..h as i32)
            .map(|y| {
                let t = ((y - top) as f32 + 0.5) / hf * self.warp_waves.max(0.0) + travel;
                (value3(k, 0, t, 0.5, step as f32, 0) * distance)
                    .round()
                    .clamp(-1e6, 1e6) as i32
            })
            .collect()
    }
}

fn scaled(n: i32, a: f32) -> usize {
    (n.max(0) as f32 * a.clamp(0.0, 1.0)).round() as usize
}

fn shape_plan(
    seed: u32,
    sets: &[SetRows; 3],
    [w, h]: [u32; 2],
    [left, top, fw, fh]: [i32; 4],
    step: i32,
    a: f32,
) -> Option<ShapePlan> {
    let (wf, hf) = (fw as f32, fh as f32);
    let mut layers = Vec::new();
    for (n, r) in sets.iter().enumerate() {
        if !r.on || r.opacity <= 0.0 {
            continue;
        }
        if r.kind == CENTRE_LINE {
            let width = px_whole(r.size);
            let height = px_whole(r.line);
            if width > 0 && height > 0 {
                let x = left + fw / 2 - width / 2;
                let y = top + fh / 2 - height / 2;
                layers.push(ShapeLayer {
                    colour: paint(r.colour, r.opacity * a),
                    blend: blend(r.blend),
                    shapes: vec![[DASHES as i32, x, y, x + width, y + height, width, width, 0]],
                });
            }
            continue;
        }
        let k = key(seed, r.seed, STAGE_SHAPES + 16 * n as i32);
        let line = px_whole(r.line).max(1);
        let count = scaled(r.count.min(10_000), a);
        if count == 0 {
            continue;
        }
        let shapes = (0..count)
            .map(|i| {
                let p = |s: u32| pick(k, s, i, step);
                let x = left + (p(S_X) * wf) as i32;
                let y = top + (p(S_Y) * hf) as i32;
                let size = px_whole(r.size + p(S_SIZE) * r.vary.max(0.0));
                let half = size / 2;
                if r.kind == DASHES {
                    let dash = size.max(1);
                    let gap = px_whole(r.gap + p(S_GAP) * r.gap_vary.max(0.0));
                    let count = r.dashes.max(1)
                        + (p(S_COUNT) * (r.extra.max(0) as f32 + 1.0)).floor() as i32;
                    let period = dash + gap;
                    let len = (i64::from(period) * i64::from(count) - i64::from(gap))
                        .clamp(1, i64::from(SHAPE_LIMIT) * 4) as i32;
                    let (l, t) = (x - len / 2, y - line / 2);
                    return [DASHES as i32, l, t, l + len, t + line, period, dash, 0];
                }
                let (b, c) = match r.kind {
                    PLUS_SIGNS | CROSSES => (line, 0),
                    BOXED_CROSSES => ((half - line).max(0), line),
                    _ => ((half - line).max(0), 0),
                };
                [r.kind as i32, x, y, half, b, c, 0, 0]
            })
            .collect();
        layers.push(ShapeLayer {
            colour: paint(r.colour, r.opacity),
            blend: blend(r.blend),
            shapes,
        });
    }
    if layers.is_empty() {
        return None;
    }
    let reaches: Vec<Vec<[i32; 4]>> = layers
        .iter()
        .map(|l| l.shapes.iter().map(reach).collect())
        .collect();
    Some(ShapePlan {
        tiles: Tiles::new(&reaches, w, h),
        layers,
    })
}

fn paint(c: [f32; 4], opacity: f32) -> [f32; 4] {
    let a = (opacity / 100.0).clamp(0.0, 1.0);
    [c[0] * a, c[1] * a, c[2] * a, a]
}
