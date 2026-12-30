use crate::fx::presets::EffectPreset;
use crate::fx::{
    params::ParamId, params::Params, params::Value, registry::EffectDef, registry::EffectMetadata,
    registry::ResolveCx, schema::EffectSchema,
};
use lumit_fx_macros::Effect;
use panel::{SHATTER_BURST_GROUPS, SHATTER_ENABLED_WHEN, SHATTER_PRESETS};

mod panel;

pub const MAX_PLANES: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "shatter_burst",
    label = "Shatter burst",
    version = 1,
    category = Generate,
    cost = Moderate,
    roi = FullFrame,
    seeded = true,
    groups = SHATTER_BURST_GROUPS,
    enabled_when = SHATTER_ENABLED_WHEN,
)]
pub struct ShatterBurst {
    #[toggle(label = "Layer texture", default = false)]
    pub layer_texture: bool,

    #[slider(label = "Centre X", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub centre_x: f32,

    #[slider(label = "Centre Y", min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub centre_y: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub disperse: f32,

    #[slider(
        label = "Start radius",
        min = 0.0,
        max = 2000.0,
        default = 160.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub start_radius: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub hollow: f32,

    #[slider(
        min = 0.0,
        max = 10.0,
        default = 3.0,
        hard_min = 0.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub speed: f32,

    #[counter(min = 1, max = 4, default = 3, hard_min = 1, hard_max = 4, unit = Raw)]
    pub planes: i32,

    #[slider(
        label = "Speed spread",
        min = 0.0,
        max = 200.0,
        default = 120.0,
        hard_min = 0.0,
        hard_max = 800.0,
        unit = Percent
    )]
    pub speed_spread: f32,

    #[slider(
        label = "Fade from",
        min = 0.0,
        max = 100.0,
        default = 80.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub fade_from: f32,

    #[slider(
        label = "Shard size",
        min = 4.0,
        max = 400.0,
        default = 26.0,
        hard_min = 1.0,
        unit = Px
    )]
    pub shard_size: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 55.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub density: f32,

    #[slider(
        min = 0.0,
        max = 90.0,
        default = 35.0,
        hard_min = 0.0,
        hard_max = 95.0,
        unit = Percent
    )]
    pub gap: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 95.0,
        unit = Percent
    )]
    pub stretch: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 70.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub jagged: f32,

    #[slider(
        min = 0.0,
        max = 10.0,
        default = 1.5,
        hard_min = 0.0,
        unit = Raw
    )]
    pub tumble: f32,

    #[slider(
        label = "Tumble variation",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub tumble_variation: f32,

    #[slider(
        label = "Tilt range",
        min = 0.0,
        max = 180.0,
        default = 180.0,
        hard_min = 0.0,
        hard_max = 180.0,
        unit = Degrees
    )]
    pub tilt_range: f32,

    #[slider(min = -720.0, max = 720.0, default = 0.0, unit = Degrees)]
    pub spin: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 6.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub thickness: f32,

    #[colour(default = [0.06, 0.08, 0.09, 1.0], max = 4.0)]
    pub colour: [f32; 4],

    #[colour(label = "Colour 2", default = [0.7, 0.8, 0.85, 1.0], max = 4.0)]
    pub colour_2: [f32; 4],

    #[colour(label = "Edge colour", default = [0.9, 0.97, 1.0, 1.0], max = 4.0)]
    pub edge_colour: [f32; 4],

    #[slider(
        label = "Edge width",
        min = 0.0,
        max = 20.0,
        default = 3.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub edge_width: f32,

    #[slider(
        label = "Body opacity",
        min = 0.0,
        max = 100.0,
        default = 35.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub body_opacity: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 20.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub clarity: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 12.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub refraction: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub facets: f32,

    #[dial(label = "Light direction", default = 45.0, step = 15.0)]
    pub light_direction: f32,

    #[slider(
        min = 0.0,
        max = 400.0,
        default = 120.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub shine: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub heat: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub highlight: f32,

    #[slider(
        label = "Highlight width",
        min = 1.0,
        max = 50.0,
        default = 10.0,
        hard_min = 0.5,
        hard_max = 100.0,
        unit = Percent
    )]
    pub highlight_width: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub bevel: f32,

    #[slider(
        label = "Bevel inset",
        min = 0.0,
        max = 20.0,
        default = 5.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub bevel_inset: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub reflection: f32,

    #[seed]
    pub seed: u32,

    #[toggle(label = "Composite on original", default = true)]
    pub composite_on_original: bool,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub mix: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShatterBurstParams {
    pub centre: [f32; 2],
    pub disperse: f32,
    pub start_radius: f32,
    pub hollow: f32,
    pub size: f32,
    pub density: f32,
    pub planes: u32,
    pub speed: f32,
    pub spread: f32,
    pub gap: f32,
    pub stretch: f32,
    pub jagged: f32,
    pub turns: f32,
    pub thickness: f32,
    pub colour: [f32; 3],
    pub colour_2: [f32; 3],
    pub edge: [f32; 3],
    pub edge_width: f32,
    pub body: f32,
    pub shine: f32,
    pub light: [f32; 3],
    pub refraction: f32,
    pub highlight: f32,
    pub highlight_width: f32,
    pub bevel: f32,
    pub bevel_inset: f32,
    pub clarity: f32,
    pub reflection: f32,
    pub facets: f32,
    pub heat: f32,
    pub variation: f32,
    pub tilt_range: f32,
    pub spin_turns: f32,
    pub fade_from: f32,
    pub seed: u32,
    pub composite: bool,
    pub textured: bool,
    pub mix: f32,
}

impl ShatterBurstParams {
    #[must_use]
    pub fn is_identity(&self) -> bool {
        let spent = if self.textured {
            self.disperse == 0.0
        } else {
            self.disperse >= 1.0
        };
        self.mix == 0.0 || (self.composite && (self.density == 0.0 || spent))
    }
}

impl ShatterBurst {
    pub const DERIVED_TIME: ParamId = ParamId::new("derived.time");
    pub const DERIVED_TUMBLE: ParamId = ParamId::new("derived.tumble");
    pub const DERIVED_SPIN: ParamId = ParamId::new("derived.spin");

    #[must_use]
    pub fn packed(self, p: Params<'_>) -> ShatterBurstParams {
        let t = p.float(Self::DERIVED_TIME, 0.0);
        let rgb = |c: [f32; 4]| [c[0].max(0.0), c[1].max(0.0), c[2].max(0.0)];
        let (sin, cos) = self.light_direction.to_radians().sin_cos();
        let l = [sin, -cos, 0.8];
        let ln = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        ShatterBurstParams {
            centre: [self.centre_x, self.centre_y],
            disperse: (self.disperse / 100.0).clamp(0.0, 1.0),
            start_radius: self.start_radius.max(0.0),
            hollow: (self.hollow / 100.0).clamp(0.0, 1.0),
            size: self.shard_size.max(1.0),
            density: if self.layer_texture {
                1.0
            } else {
                (self.density / 100.0).clamp(0.0, 1.0)
            },
            planes: self.planes.clamp(1, MAX_PLANES as i32) as u32,
            speed: self.speed.max(0.0),
            spread: (self.speed_spread / 100.0).max(0.0),
            gap: (self.gap / 100.0).clamp(0.0, 0.95),
            stretch: (self.stretch / 100.0).clamp(0.0, 0.95),
            jagged: (self.jagged / 100.0).clamp(0.0, 1.0),
            turns: p.float(Self::DERIVED_TUMBLE, self.tumble).max(0.0) * t,
            thickness: self.thickness.max(0.0),
            colour: rgb(self.colour),
            colour_2: rgb(self.colour_2),
            edge: rgb(self.edge_colour),
            edge_width: self.edge_width.max(0.0),
            body: (self.body_opacity / 100.0).clamp(0.0, 1.0),
            shine: (self.shine / 100.0).max(0.0),
            light: [l[0] / ln, l[1] / ln, l[2] / ln],
            refraction: self.refraction.max(0.0),
            highlight: (self.highlight / 100.0).clamp(0.0, 4.0),
            highlight_width: (self.highlight_width / 100.0).max(0.005),
            bevel: (self.bevel / 100.0).clamp(0.0, 4.0),
            bevel_inset: self.bevel_inset.max(0.0),
            clarity: (self.clarity / 100.0).clamp(0.0, 1.0),
            reflection: (self.reflection / 100.0).clamp(0.0, 4.0),
            facets: (self.facets / 100.0).clamp(0.0, 2.0),
            heat: (self.heat / 100.0).clamp(0.0, 1.0),
            variation: (self.tumble_variation / 100.0).clamp(0.0, 1.0),
            tilt_range: self.tilt_range.clamp(0.0, 180.0).to_radians(),
            spin_turns: p.float(Self::DERIVED_SPIN, self.spin) / 360.0 * t,
            fade_from: (self.fade_from / 100.0).clamp(0.0, 0.999),
            seed: self.seed,
            composite: self.composite_on_original,
            textured: self.layer_texture,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }
}

const TAU: f32 = std::f32::consts::TAU;
const MAX_ZOOM_LOG: f32 = 20.0;
const EASE_IN: f32 = 0.15;
const TEXTURE_GLINT: f32 = 0.25;

fn pcg(v: u32) -> u32 {
    let s = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
    (w >> 22) ^ w
}

fn rnd(g: [i32; 2], k: u32, n: u32, seed: u32) -> f32 {
    let h = pcg(pcg(pcg(pcg(seed ^ k.wrapping_mul(0x9E37_79B9)) ^ g[0] as u32) ^ g[1] as u32) ^ n);
    (h >> 8) as f32 / 16_777_216.0
}

fn site(g: [i32; 2], k: u32, seed: u32) -> [f32; 2] {
    [
        g[0] as f32 + 0.1 + 0.8 * rnd(g, k, 0, seed),
        g[1] as f32 + 0.1 + 0.8 * rnd(g, k, 1, seed),
    ]
}

fn inside(x: [f32; 2], s: [f32; 2], g: [i32; 2], k: u32, seed: u32) -> (f32, [f32; 2]) {
    let mut e = 1e9f32;
    let mut out = [1.0f32, 0.0];
    for j in -2..=2 {
        for i in -2..=2 {
            if i == 0 && j == 0 {
                continue;
            }
            let n = site([g[0] + i, g[1] + j], k, seed);
            let d = [n[0] - s[0], n[1] - s[1]];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
            let m = [(s[0] + n[0]) * 0.5 - x[0], (s[1] + n[1]) * 0.5 - x[1]];
            let here = (m[0] * d[0] + m[1] * d[1]) / l;
            if here < e {
                e = here;
                out = [d[0] / l, d[1] / l];
            }
        }
    }
    (e, out)
}

fn nearest(q: [f32; 2], k: u32, seed: u32) -> ([f32; 2], [i32; 2]) {
    let gq = [q[0].floor() as i32, q[1].floor() as i32];
    let mut best = 1e9f32;
    let mut s = [0.0f32; 2];
    let mut g = [0i32; 2];
    for j in -1..=1 {
        for i in -1..=1 {
            let c = [gq[0] + i, gq[1] + j];
            let si = site(c, k, seed);
            let d = (si[0] - q[0]) * (si[0] - q[0]) + (si[1] - q[1]) * (si[1] - q[1]);
            if d < best {
                best = d;
                s = si;
                g = c;
            }
        }
    }
    (s, g)
}

fn flies(home: [f32; 2], g: [i32; 2], k: u32, p: &ShatterBurstParams) -> bool {
    let home = [home[0] * p.size, home[1] * p.size];
    let reach = (home[0] * home[0] + home[1] * home[1]).sqrt();
    reach <= p.start_radius
        && reach >= p.hollow * p.start_radius
        && rnd(g, k, 5, p.seed) < p.density
}

fn hole_at(pos: [f32; 2], p: &ShatterBurstParams) -> f32 {
    let mut hole = 0.0;
    for (dx, dy) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
        let q = [
            (pos[0] + dx - p.centre[0]) / p.size,
            (pos[1] + dy - p.centre[1]) / p.size,
        ];
        let (s, g) = nearest(q, 0, p.seed);
        if flies(s, g, 0, p) {
            hole += 0.25;
        }
    }
    hole
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sgn(x: f32) -> f32 {
    if x < 0.0 {
        -1.0
    } else {
        1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Hit {
    rgb: [f32; 3],
    a: f32,
}

const NONE: Hit = Hit {
    rgb: [0.0; 3],
    a: 0.0,
};

fn layer(
    pos: [f32; 2],
    k: u32,
    z: f32,
    p: &ShatterBurstParams,
    behind: &dyn Fn(f32, f32) -> [f32; 4],
) -> Hit {
    let size = p.size;
    let plane = k;
    let k = if p.textured { 0 } else { k };
    let ease = if p.textured {
        smoothstep(0.0, EASE_IN, p.disperse)
    } else {
        1.0
    };
    let kf = k as f32;
    let off = [kf * 37.0, kf * 11.0];
    let q = [
        (pos[0] - p.centre[0]) / (z * size) + off[0],
        (pos[1] - p.centre[1]) / (z * size) + off[1],
    ];
    let (s, g) = nearest(q, k, p.seed);
    if !flies([s[0] - off[0], s[1] - off[1]], g, k, p)
        || (p.textured && (rnd(g, k, 18, p.seed) * p.planes as f32) as u32 != plane)
    {
        return NONE;
    }
    let r0 = rnd(g, k, 2, p.seed);
    let r1 = rnd(g, k, 3, p.seed);
    let r2 = rnd(g, k, 4, p.seed);
    let r3 = rnd(g, k, 9, p.seed);
    let spun = r0 + p.spin_turns * (1.0 + p.variation * (2.0 * r3 - 1.0));
    let ax = TAU * (spun - spun.floor());
    let a = [ax.cos(), ax.sin()];
    let b = [-a[1], a[0]];
    let turn = r1 + p.turns * (1.0 + p.variation * (2.0 * r2 - 1.0));
    let full = TAU * (turn - turn.floor());
    let th = if p.tilt_range >= std::f32::consts::PI - 1e-4 {
        full
    } else {
        p.tilt_range * full.sin()
    };
    let tilt = 1.0 + (th.cos() - 1.0) * ease;
    let st = th.sin() * ease;
    let stretch = 1.0 - p.stretch * r2 * ease;
    let sq = (tilt.abs() * stretch).max(0.04);
    let shrink = (1.0 - p.gap * ease).max(0.05);
    let scale = shrink * sq.min(1.0);
    let cut_a = TAU * rnd(g, k, 7, p.seed);
    let cut_n = [cut_a.cos(), cut_a.sin()];
    let cut_at = (rnd(g, k, 8, p.seed) - 0.5) * 0.4 + (1.0 - p.jagged * ease) * 2.0;
    let dot = |u: [f32; 2], v: [f32; 2]| u[0] * v[0] + u[1] * v[1];
    let test = |d: [f32; 2]| {
        let da = dot(d, a) / stretch;
        let db = dot(d, b) / sq;
        let x = [
            s[0] + (a[0] * da + b[0] * db) / shrink,
            s[1] + (a[1] * da + b[1] * db) / shrink,
        ];
        let cut = cut_at - ((x[0] - s[0]) * cut_n[0] + (x[1] - s[1]) * cut_n[1]);
        let (e, n) = inside(x, s, g, k, p.seed);
        let (e, n) = if cut < e { (cut, cut_n) } else { (e, n) };
        let na = dot(n, a) / stretch;
        let nb = dot(n, b) / sq;
        let ns = [a[0] * na + b[0] * nb, a[1] * na + b[1] * nb];
        let nl = (ns[0] * ns[0] + ns[1] * ns[1]).sqrt().max(1e-6);
        (e * scale, [ns[0] / nl, ns[1] / nl])
    };
    let d = [q[0] - s[0], q[1] - s[1]];
    let (face, edge_n) = test(d);
    let px_per = z * size;
    let soft = smoothstep(0.0, 1.0, face * px_per);
    let cover = if face > 0.0 {
        soft + (1.0 - soft) * (1.0 - ease)
    } else {
        0.0
    };
    let back = sgn(tilt) * st * p.thickness / px_per;
    let side = if cover < 1.0 && back != 0.0 {
        test([d[0] + b[0] * back, d[1] + b[1] * back]).0
    } else {
        0.0
    };
    if face <= 0.0 && side <= 0.0 {
        return NONE;
    }
    let nn = [b[0] * st, b[1] * st, tilt.abs()];
    let nl = (nn[0] * nn[0] + nn[1] * nn[1] + nn[2] * nn[2]).sqrt();
    let n = [nn[0] / nl, nn[1] / nl, nn[2] / nl];
    let l = p.light;
    let nd = n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
    let diffuse = nd.max(0.0);
    let mixr = rnd(g, k, 6, p.seed);
    let warm = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        [0, 1, 2].map(|c| p.colour[c] + (p.colour_2[c] - p.colour[c]) * v)
    };
    let side_cover = smoothstep(0.0, 1.0, side * px_per);
    let da = dot(d, a) / stretch;
    let db = dot(d, b) / sq;
    let tex = if p.textured {
        let from = |c: usize| s[c] - off[c] + (a[c] * da + b[c] * db) / shrink;
        behind(p.centre[0] + from(0) * size, p.centre[1] + from(1) * size)
    } else {
        [0.0; 4]
    };
    let tint = warm(mixr);
    let wall = if p.textured {
        Hit {
            rgb: [0, 1, 2].map(|c| tex[c] * 0.35 * (0.4 + diffuse) * side_cover),
            a: tex[3] * side_cover,
        }
    } else {
        Hit {
            rgb: tint.map(|c| c * 0.35 * (0.4 + diffuse) * side_cover),
            a: side_cover * p.body.max(0.6),
        }
    };
    if face > 0.0 {
        let rel = [
            (a[0] * da + b[0] * db) / shrink - (rnd(g, k, 10, p.seed) - 0.5) * 0.3,
            (a[1] * da + b[1] * db) / shrink - (rnd(g, k, 11, p.seed) - 0.5) * 0.3,
        ];
        let f0 = TAU * rnd(g, k, 12, p.seed);
        let f1 = f0 + TAU * (0.28 + 0.1 * rnd(g, k, 13, p.seed));
        let f2 = f0 + TAU * (0.62 + 0.1 * rnd(g, k, 14, p.seed));
        let ray = |f: f32| [f.cos(), f.sin()];
        let (r0, r1, r2) = (ray(f0), ray(f1), ray(f2));
        let cross = |r: [f32; 2]| r[0] * rel[1] - r[1] * rel[0];
        let (c0, c1, c2) = (cross(r0), cross(r1), cross(r2));
        let (mid, pick) = if c0 >= 0.0 && c1 < 0.0 {
            (0.5 * (f0 + f1), 15)
        } else if c1 >= 0.0 && c2 < 0.0 {
            (0.5 * (f1 + f2), 16)
        } else {
            (0.5 * (f2 + f0 + TAU), 17)
        };
        let tip = p.facets * (0.3 + 0.5 * rnd(g, k, pick, p.seed)) * ease;
        let fw = ray(mid);
        let fnn = [n[0] + tip * fw[0], n[1] + tip * fw[1], n[2]];
        let fl = (fnn[0] * fnn[0] + fnn[1] * fnn[1] + fnn[2] * fnn[2]).sqrt();
        let n = [fnn[0] / fl, fnn[1] / fl, fnn[2] / fl];
        let to_ray = |r: [f32; 2], c: f32| {
            if dot(rel, r) < 0.0 {
                (rel[0] * rel[0] + rel[1] * rel[1]).sqrt()
            } else {
                c.abs()
            }
        };
        let ridge_d = to_ray(r0, c0).min(to_ray(r1, c1)).min(to_ray(r2, c2)) * scale * px_per;
        let nd = n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
        let diffuse = nd.max(0.0);
        let rz = 2.0 * nd * n[2] - l[2];
        let flash = rz.max(0.0).powf(16.0);
        let fresnel = (1.0 - n[2]).max(0.0);
        let rw = ridge_d / (0.035 * size);
        let ridge = p.facets.min(1.0) * 0.6 * (-(rw * rw)).exp() * (0.3 + 0.7 * diffuse);
        let toward = sgn(b[0] * l[0] + b[1] * l[1]);
        let across = (0.5 + dot(d, b) / (0.5 * sq).max(0.05) * 0.5 * toward).clamp(0.0, 1.0);
        let body = warm(across * (0.3 + 0.7 * diffuse) + 0.3 * (mixr - 0.5));
        let lit = 0.35 + 0.75 * diffuse;
        let under = behind(pos[0] + n[0] * p.refraction, pos[1] + n[1] * p.refraction);
        let ll = (l[0] * l[0] + l[1] * l[1]).sqrt().max(1e-6);
        let facing = ((edge_n[0] * l[0] + edge_n[1] * l[1]) / ll).clamp(0.0, 1.0);
        let rim =
            (1.0 - smoothstep(0.0, p.edge_width.max(0.01), face * px_per)) * (0.2 + 0.8 * facing);
        let bright = 1.0 + p.shine * (0.5 + diffuse);
        let inset = face * px_per - p.bevel_inset;
        let bevel_w = 0.023 * size + 0.15 * p.bevel_inset;
        let bevel = p.bevel
            * (-(inset / bevel_w) * (inset / bevel_w)).exp()
            * (0.35 + 0.65 * (1.0 - facing))
            * (0.4 + 0.6 * diffuse);
        let du = (da - 0.6 * st) / p.highlight_width;
        let sweep = p.highlight * (-(du * du)).exp();
        let deep = (face * px_per / (4.0 * p.edge_width + 0.3 * size)).clamp(0.0, 1.0);
        let body_a = p.body * (1.0 - p.clarity * deep);
        let bent = [
            n[0] + 0.35 * (da * a[0] + db * b[0]),
            n[1] + 0.35 * (da * a[1] + db * b[1]),
            n[2],
        ];
        let bl = (bent[0] * bent[0] + bent[1] * bent[1] + bent[2] * bent[2]).sqrt();
        let nc = [bent[0] / bl, bent[1] / bl, bent[2] / bl];
        let rv = [
            2.0 * nc[2] * nc[0],
            2.0 * nc[2] * nc[1],
            2.0 * nc[2] * nc[2] - 1.0,
        ];
        let key = smoothstep(0.8, 0.86, rv[0] * l[0] + rv[1] * l[1] + rv[2] * l[2]);
        let top = 0.6 * smoothstep(0.55, 0.62, -rv[1]);
        let horizon = 0.12 * (1.0 - rv[1].abs());
        let refl = p.reflection * (key + top + horizon) * (0.15 + 0.85 * fresnel * fresnel);
        let shine_c = |c: usize| (0.5 * p.edge[c] + 0.6) * (1.0 - p.heat) + p.edge[c] * p.heat;
        let light_on = |c: usize| {
            p.edge[c] * (fresnel * 0.08 + flash) * p.shine
                + p.edge[c] * (sweep + bevel + ridge) * bright
                + shine_c(c) * refl
        };
        let (rgb, alpha) = if p.textured {
            let lit = (1.0 + 0.75 * (diffuse - l[2])).max(0.0);
            let glint = TEXTURE_GLINT * ease;
            let rgb = [0, 1, 2].map(|c| {
                let c0 = tex[c] * lit + light_on(c) * tex[3] * glint;
                (c0 + (p.edge[c] * bright * tex[3] - c0) * rim * glint) * cover
            });
            (rgb, tex[3] * cover)
        } else {
            let lights = rim
                .max(flash)
                .max(sweep.min(1.0))
                .max(bevel.min(1.0))
                .max(refl.min(1.0))
                .max(ridge.min(1.0));
            let alpha = (body_a + (1.0 - body_a) * lights) * cover;
            let col = [0, 1, 2].map(|c| {
                let glass = body[c] * lit + under[c] * 0.2 + light_on(c);
                glass + (p.edge[c] * bright - glass) * rim
            });
            let g2 = col[1] + p.heat * 0.5 * (col[0] - 1.0).max(0.0);
            let b2 = col[2] + p.heat * 0.5 * (g2 - 1.0).max(0.0);
            ([col[0] * alpha, g2 * alpha, b2 * alpha], alpha)
        };
        let under_face = 1.0 - cover;
        Hit {
            rgb: [0, 1, 2].map(|c| rgb[c] + wall.rgb[c] * under_face),
            a: alpha + wall.a * under_face,
        }
    } else {
        wall
    }
}

#[must_use]
pub fn shards_at(
    pos: [f32; 2],
    p: &ShatterBurstParams,
    behind: &dyn Fn(f32, f32) -> [f32; 4],
) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    let fade = 1.0 - smoothstep(p.fade_from, 1.0, p.disperse);
    let last = (p.planes.max(2) - 1) as f32;
    for k in 0..p.planes {
        let rate = 1.0 + p.spread * k as f32 / last;
        let z = (p.disperse * p.speed * rate).min(MAX_ZOOM_LOG).exp();
        let h = layer(pos, k, z, p, behind);
        let a = h.a * fade;
        for (o, c) in out.iter_mut().zip(h.rgb) {
            *o = c * fade + *o * (1.0 - a);
        }
        out[3] = a + out[3] * (1.0 - a);
    }
    out
}

pub fn shatter_burst(rgba: &mut [f32], w: u32, h: u32, p: &ShatterBurstParams) {
    if p.is_identity() || w == 0 || h == 0 {
        return;
    }
    let original = rgba.to_vec();
    let behind = |x: f32, y: f32| crate::fx::cpu::bilinear_edge(&original, w, h, x, y, 0);
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % w) as f32 + 0.5, (i as u32 / w) as f32 + 0.5);
        let s = shards_at([x, y], p, &behind);
        let o = [
            original[i * 4],
            original[i * 4 + 1],
            original[i * 4 + 2],
            original[i * 4 + 3],
        ];
        let kept = if p.textured {
            1.0 - hole_at([x, y], p)
        } else {
            1.0
        };
        let under = if p.composite {
            kept * (1.0 - s[3])
        } else {
            0.0
        };
        for c in 0..4 {
            let out = s[c] + o[c] * under;
            px[c] = o[c] + (out - o[c]) * p.mix;
        }
    }
}

pub struct ShatterBurstDef;

impl EffectDef for ShatterBurstDef {
    fn schema(&self) -> &'static EffectSchema {
        &<ShatterBurst as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [EffectPreset] {
        SHATTER_PRESETS
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        push(ShatterBurst::DERIVED_TIME, Value::Float(cx.lt as f32));
        for (row, id) in [
            ("tumble", ShatterBurst::DERIVED_TUMBLE),
            ("spin", ShatterBurst::DERIVED_SPIN),
        ] {
            if let Some(rate) = (cx.inst).mean_rate(row, (0.0, cx.lt), cx.context.clone()) {
                push(id, Value::Float(rate as f32));
            }
        }
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        shatter_burst(rgba, w, h, &ShatterBurst::read(p).packed(p));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn fresh() -> ShatterBurst {
        let mut s = ShatterBurst::read(Params::EMPTY);
        s.centre_x = 32.0;
        s.centre_y = 32.0;
        s.start_radius = 24.0;
        s.shard_size = 8.0;
        s.density = 100.0;
        s
    }

    fn render(s: ShatterBurst) -> Vec<f32> {
        let mut img = vec![0.0f32; 64 * 64 * 4];
        shatter_burst(&mut img, 64, 64, &s.packed(Params::EMPTY));
        img
    }

    fn coverage(img: &[f32], r0: f32, r1: f32) -> f32 {
        img.chunks_exact(4)
            .enumerate()
            .filter(|(i, _)| {
                let (x, y) = ((i % 64) as f32 - 31.5, (i / 64) as f32 - 31.5);
                (r0..r1).contains(&x.hypot(y))
            })
            .map(|(_, px)| px[3])
            .sum()
    }

    #[test]
    fn shards_start_in_the_ball_and_disperse_sends_them_out() {
        let mut s = fresh();
        let rest = render(s);
        assert!(coverage(&rest, 0.0, 16.0) > 50.0);
        assert_eq!(coverage(&rest, 40.0, 100.0), 0.0);
        s.disperse = 30.0;
        assert!(coverage(&render(s), 40.0, 100.0) > 20.0);
    }

    #[test]
    fn layer_texture_at_rest_is_the_picture_in_pieces() {
        let img: Vec<f32> = (0..64 * 64 * 4)
            .map(|i| {
                if i % 4 == 3 {
                    1.0
                } else {
                    (i % 7) as f32 / 7.0
                }
            })
            .collect();
        let mut s = fresh();
        s.layer_texture = true;
        s.start_radius = 200.0;
        s.composite_on_original = false;
        let mut out = img.clone();
        shatter_burst(&mut out, 64, 64, &s.packed(Params::EMPTY));
        assert!(img.iter().zip(&out).all(|(a, b)| (a - b).abs() < 1e-3));
    }

    #[test]
    fn the_far_ends_of_the_controls_stay_finite() {
        let mut s = fresh();
        s.fade_from = 100.0;
        s.disperse = 100.0;
        s.composite_on_original = false;
        assert!(render(s).iter().all(|v| *v == 0.0));
        s.disperse = 99.0;
        s.speed = 20.0;
        s.speed_spread = 800.0;
        assert!(render(s).iter().all(|v| v.is_finite()));
    }
}
