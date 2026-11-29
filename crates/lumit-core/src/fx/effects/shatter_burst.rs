//! Shatter burst: shards of glass flying out of a centre toward the eye, as a
//! star burst throws dots.
//!
//! The shards are Voronoi cells shrunk apart, in Layers that fly at different
//! speeds. A shard moving straight out of Centre is its layer's pattern growing
//! about Centre, so each layer is the same pattern zoomed by Disperse: no shard
//! is ever looked for far from the pixel, however far it has flown, and the
//! cost does not grow with Disperse.
//!
//! Each shard tumbles: a plate turning about an axis of its own, squeezed
//! toward a sliver as it goes edge-on, lit from Light angle, with a flash where
//! its face meets the light. Depth shows its side, darker, behind the face, as
//! a solid would; at nought the shards are flat. The glass is a translucent
//! body over a little of the picture behind it, bent by Refraction, a gradient
//! across the face and a bright rim along its edges.
//!
//! The pattern is drawn from whole-number hashes, so the CPU and the GPU pick
//! the same shards.

use crate::fx::{
    params::ParamId, params::Params, params::Value, registry::EffectDef, registry::EffectMetadata,
    registry::ResolveCx, schema::EffectSchema, schema::ParamGroup,
};
use lumit_fx_macros::Effect;

/// The most layers.
pub const MAX_LAYERS: u32 = 4;

/// Shatter burst's panel: the shards' look and the glass fold away.
pub const SHATTER_BURST_GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "Shards",
        params: &[
            "shard_size",
            "density",
            "gap",
            "stretch",
            "jagged",
            "tumble",
            "tumble_variation",
            "tilt_range",
            "spin",
            "depth",
        ],
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Glass",
        params: &[
            "colour",
            "colour_2",
            "edge_colour",
            "edge_width",
            "body_opacity",
            "shine",
            "light_angle",
            "refraction",
            "highlight",
            "highlight_width",
            "bevel",
            "bevel_inset",
            "clarity",
            "reflection",
            "facets",
            "heat",
        ],
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    },
];

/// Shatter burst's controls.
#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "shatter_burst",
    label = "Shatter burst",
    version = 1,
    category = Generate,
    // A 3 by 3 and two 5 by 5 searches a layer.
    cost = Moderate,
    // Refraction reads the picture away from the pixel.
    roi = FullFrame,
    // The shards tumble with time under fixed controls.
    seeded = true,
    groups = SHATTER_BURST_GROUPS,
)]
pub struct ShatterBurst {
    /// Where the shards fly out of, px@comp.
    #[slider(label = "Centre X", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub centre_x: f32,

    /// px@comp; see [`centre_x`](Self::centre_x).
    #[slider(label = "Centre Y", min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub centre_y: f32,

    /// How far the shards have flown, per cent. Key it from 0 to 100.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub disperse: f32,

    /// How big the ball of shards is at Disperse 0, px@comp.
    #[slider(
        label = "Start radius",
        min = 0.0,
        max = 2000.0,
        default = 160.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub start_radius: f32,

    /// How much of the middle of that ball is empty, per cent of it: the
    /// shards that would fly straight at the eye, gone, so the burst opens
    /// up in the middle as it spreads.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub hollow: f32,

    /// How fast the shards fly at Disperse 100: they grow by e to this power.
    #[slider(
        min = 0.0,
        max = 10.0,
        default = 3.0,
        hard_min = 0.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub speed: f32,

    /// How many layers of shards fly at their own speed, for depth.
    #[counter(min = 1, max = 4, default = 3, hard_min = 1, hard_max = 4, unit = Raw)]
    pub layers: i32,

    /// How much faster the nearest layer flies than the farthest, per cent.
    #[slider(
        label = "Speed spread",
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub speed_spread: f32,

    /// How big a shard is at Disperse 0, px@comp.
    #[slider(
        label = "Shard size",
        min = 4.0,
        max = 400.0,
        default = 26.0,
        hard_min = 1.0,
        unit = Px
    )]
    pub shard_size: f32,

    /// How many of the cells are shards, per cent.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 55.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub density: f32,

    /// How far each shard is shrunk from its neighbours, per cent of it.
    #[slider(
        min = 0.0,
        max = 90.0,
        default = 35.0,
        hard_min = 0.0,
        hard_max = 95.0,
        unit = Percent
    )]
    pub gap: f32,

    /// How thin a shard can be, for slivers, per cent.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 95.0,
        unit = Percent
    )]
    pub stretch: f32,

    /// How much of each shard is cut away along a line of its own, for broken
    /// edges and points, per cent.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 70.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub jagged: f32,

    /// How fast the shards turn over, in turns a second.
    #[slider(
        min = 0.0,
        max = 10.0,
        default = 1.5,
        hard_min = 0.0,
        unit = Raw
    )]
    pub tumble: f32,

    /// How much the shards' turning speeds differ, per cent: 0 turns them all
    /// alike.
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

    /// How far a shard tips, degrees: 180 turns it right over, less rocks it
    /// to and fro within that angle, 0 keeps it facing the eye.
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

    /// How fast the shards turn in the picture's plane, degrees a second.
    #[slider(min = -720.0, max = 720.0, default = 0.0, unit = Degrees)]
    pub spin: f32,

    /// How thick a shard is, px@comp. 0 is a flat shard.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 6.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub depth: f32,

    /// The glass in the shade, scene-linear; Colour 2 is the glass in the
    /// light.
    #[colour(default = [0.06, 0.08, 0.09, 1.0], max = 4.0)]
    pub colour: [f32; 4],

    #[colour(label = "Colour 2", default = [0.7, 0.8, 0.85, 1.0], max = 4.0)]
    pub colour_2: [f32; 4],

    /// The light along a shard's edges, scene-linear.
    #[colour(label = "Edge colour", default = [0.9, 0.97, 1.0, 1.0], max = 4.0)]
    pub edge_colour: [f32; 4],

    /// How wide the bright rim is, px@comp.
    #[slider(
        label = "Edge width",
        min = 0.0,
        max = 20.0,
        default = 3.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub edge_width: f32,

    /// How opaque the glass is, per cent. The rim and the flash are always
    /// solid.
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

    /// How bright the flash and the rim are, per cent.
    #[slider(
        min = 0.0,
        max = 400.0,
        default = 120.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub shine: f32,

    /// Where the light comes from, degrees. 0 is from the right.
    #[dial(label = "Light angle", default = -45.0, step = 15.0)]
    pub light_angle: f32,

    /// How far the glass bends the picture behind it, px@comp.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 12.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub refraction: f32,

    /// A sharp band of light sweeping across each face as it turns, as a
    /// strip light on glass, per cent.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub highlight: f32,

    /// How wide that band is, per cent of a shard.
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

    /// A second line of light just inside the rim, as the bevelled edge of
    /// a thick piece of glass, per cent.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub bevel: f32,

    /// How far inside the edge the bevel line runs, px@comp.
    #[slider(
        label = "Bevel inset",
        min = 0.0,
        max = 20.0,
        default = 5.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub bevel_inset: f32,

    /// How much clearer the middle of a face is than its edges, per cent:
    /// glass is thin to look through and thick at its rim.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 20.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub clarity: f32,

    /// How much each face reflects a studio's lights, per cent: a softbox
    /// from Light angle, a strip overhead and a soft horizon, sliding across
    /// the face as it turns.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub reflection: f32,

    /// How far each face is cut into three planes meeting at a ridge, per
    /// cent: each plane catches the light on its own, as cut glass does.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub facets: f32,

    /// How hot the light on the glass runs, per cent: brighter goes from the
    /// glass's colour through Edge colour to white, as glowing metal does,
    /// rather than toward a pale tint of the glass.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub heat: f32,

    /// Where in Disperse the shards start to fade out, per cent; they are
    /// gone at 100.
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

    /// Per instance, so two bursts do not match.
    #[seed]
    pub seed: u32,

    /// On, the shards fly over the layer's own picture. Off, they are all
    /// there is.
    #[toggle(label = "Composite on original", default = true)]
    pub composite_on_original: bool,

    /// The host-uniform Mix every effect ends with (docs/08 §1.5), per cent.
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

/// One frame of Shatter burst, as both render paths draw it. Distances are
/// raster pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShatterBurstParams {
    pub centre: [f32; 2],
    /// 0..2: Disperse as a fraction.
    pub disperse: f32,
    pub start_radius: f32,
    /// 0..1 of Start radius.
    pub hollow: f32,
    pub size: f32,
    pub density: f32,
    pub layers: u32,
    pub speed: f32,
    pub spread: f32,
    pub gap: f32,
    pub stretch: f32,
    pub jagged: f32,
    /// Turns so far: Tumble times the layer time.
    pub turns: f32,
    pub depth: f32,
    pub colour: [f32; 3],
    pub colour_2: [f32; 3],
    pub edge: [f32; 3],
    pub edge_width: f32,
    pub body: f32,
    pub shine: f32,
    /// Toward the light, normalised.
    pub light: [f32; 3],
    pub refraction: f32,
    /// 0..4: the sweeping band's strength, and its width in cells.
    pub highlight: f32,
    pub highlight_width: f32,
    /// 0..4, and the line's distance in from the edge, raster pixels.
    pub bevel: f32,
    pub bevel_inset: f32,
    /// 0..1.
    pub clarity: f32,
    /// 0..4.
    pub reflection: f32,
    /// 0..2: how far the facets tip from the face.
    pub facets: f32,
    /// 0..1.
    pub heat: f32,
    /// 0..1: how much turning speeds differ.
    pub variation: f32,
    /// Radians; pi turns right over.
    pub tilt_range: f32,
    /// Turns in the plane so far: Spin times the layer time.
    pub spin_turns: f32,
    pub fade_from: f32,
    pub seed: u32,
    pub composite: bool,
    pub mix: f32,
}

impl ShatterBurstParams {
    /// Nothing drawn: the picture goes through untouched, bit for bit.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.mix == 0.0 || (self.density == 0.0 && self.composite)
    }
}

impl ShatterBurst {
    /// Layer time, seconds. Never a panel row.
    pub const DERIVED_TIME: ParamId = ParamId::new("derived.time");

    /// The numbers both kernels read, from the rows and the time in `p`.
    /// Positions and sizes arrive already scaled to the raster.
    #[must_use]
    pub fn packed(self, p: Params<'_>) -> ShatterBurstParams {
        let t = p.float(Self::DERIVED_TIME, 0.0);
        let rgb = |c: [f32; 4]| [c[0].max(0.0), c[1].max(0.0), c[2].max(0.0)];
        let la = self.light_angle.to_radians();
        let l = [la.cos(), la.sin(), 0.8];
        let ln = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        ShatterBurstParams {
            centre: [self.centre_x, self.centre_y],
            disperse: (self.disperse / 100.0).clamp(0.0, 2.0),
            start_radius: self.start_radius.max(0.0),
            hollow: (self.hollow / 100.0).clamp(0.0, 1.0),
            size: self.shard_size.max(1.0),
            density: (self.density / 100.0).clamp(0.0, 1.0),
            layers: (self.layers.clamp(1, MAX_LAYERS as i32)) as u32,
            speed: self.speed.max(0.0),
            spread: (self.speed_spread / 100.0).max(0.0),
            gap: (self.gap / 100.0).clamp(0.0, 0.95),
            stretch: (self.stretch / 100.0).clamp(0.0, 0.95),
            jagged: (self.jagged / 100.0).clamp(0.0, 1.0),
            turns: self.tumble.max(0.0) * t,
            depth: self.depth.max(0.0),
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
            spin_turns: self.spin / 360.0 * t,
            fade_from: (self.fade_from / 100.0).clamp(0.0, 1.0),
            seed: self.seed,
            composite: self.composite_on_original,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }
}

const TAU: f32 = std::f32::consts::TAU;

/// PCG's output stage. The WGSL twin is the same.
fn pcg(v: u32) -> u32 {
    let s = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
    (w >> 22) ^ w
}

/// 0..1 from grid cell `g` of layer `k`, the `n`th number of that cell.
fn rnd(g: [i32; 2], k: u32, n: u32, seed: u32) -> f32 {
    let h = pcg(pcg(pcg(pcg(seed ^ k.wrapping_mul(0x9E37_79B9)) ^ g[0] as u32) ^ g[1] as u32) ^ n);
    (h >> 8) as f32 / 16_777_216.0
}

/// Grid cell `g`'s site, in cell units.
fn site(g: [i32; 2], k: u32, seed: u32) -> [f32; 2] {
    [
        g[0] as f32 + 0.1 + 0.8 * rnd(g, k, 0, seed),
        g[1] as f32 + 0.1 + 0.8 * rnd(g, k, 1, seed),
    ]
}

/// How far `x` lies inside the cell of site `s` of grid cell `g`, cell units
/// (below nought, outside), and the outward normal of the nearest edge.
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

/// What a layer draws over a pixel: premultiplied colour and coverage.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hit {
    rgb: [f32; 3],
    a: f32,
}

const NONE: Hit = Hit {
    rgb: [0.0; 3],
    a: 0.0,
};

/// Layer `k`'s shard over the pixel at `pos`, zoomed by `z`. `behind` reads
/// the picture at a raster position.
fn layer(
    pos: [f32; 2],
    k: u32,
    z: f32,
    p: &ShatterBurstParams,
    behind: &dyn Fn(f32, f32) -> [f32; 4],
) -> Hit {
    let size = p.size;
    let kf = k as f32;
    let off = [kf * 37.0, kf * 11.0];
    let q = [
        (pos[0] - p.centre[0]) / (z * size) + off[0],
        (pos[1] - p.centre[1]) / (z * size) + off[1],
    ];
    let gq = [q[0].floor() as i32, q[1].floor() as i32];
    let mut best = 1e9f32;
    let mut s = [0.0f32; 2];
    let mut g = [0i32; 2];
    for j in -1..=1 {
        for i in -1..=1 {
            let c = [gq[0] + i, gq[1] + j];
            let si = site(c, k, p.seed);
            let d = (si[0] - q[0]) * (si[0] - q[0]) + (si[1] - q[1]) * (si[1] - q[1]);
            if d < best {
                best = d;
                s = si;
                g = c;
            }
        }
    }
    // Only the shards that start inside Start radius and out of Hollow,
    // Density of them.
    let home = [(s[0] - off[0]) * size, (s[1] - off[1]) * size];
    let reach = (home[0] * home[0] + home[1] * home[1]).sqrt();
    if reach > p.start_radius
        || reach < p.hollow * p.start_radius
        || rnd(g, k, 5, p.seed) >= p.density
    {
        return NONE;
    }
    let r0 = rnd(g, k, 2, p.seed);
    let r1 = rnd(g, k, 3, p.seed);
    let r2 = rnd(g, k, 4, p.seed);
    let r3 = rnd(g, k, 9, p.seed);
    // Spin turns the shard's axis in the picture; each shard's speeds are
    // off the set ones by up to Tumble variation.
    let spun = r0 + p.spin_turns * (1.0 + p.variation * (2.0 * r3 - 1.0));
    let ax = TAU * (spun - spun.floor());
    let a = [ax.cos(), ax.sin()];
    let b = [-a[1], a[0]];
    let turn = r1 + p.turns * (1.0 + p.variation * (2.0 * r2 - 1.0));
    let full = TAU * (turn - turn.floor());
    // Under Tilt range a shard rocks within the angle rather than turning over.
    let th = if p.tilt_range >= std::f32::consts::PI - 1e-4 {
        full
    } else {
        p.tilt_range * full.sin()
    };
    let tilt = th.cos();
    let st = th.sin();
    // Edge-on a plate is a line: squeezed along b by |cos|, and by Stretch
    // more along one way than the other, for slivers.
    let stretch = 1.0 - p.stretch * r2;
    let sq = (tilt.abs() * stretch).max(0.04);
    let shrink = (1.0 - p.gap).max(0.05);
    let scale = shrink * sq.min(1.0);
    // Jagged cuts each cell along a line of its own, for a broken edge.
    let cut_a = TAU * rnd(g, k, 7, p.seed);
    let cut_n = [cut_a.cos(), cut_a.sin()];
    let cut_at = (rnd(g, k, 8, p.seed) - 0.5) * 0.4 + (1.0 - p.jagged) * 2.0;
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
        // The edge's normal on the picture: through the squeeze's inverse
        // transpose.
        let na = dot(n, a) / stretch;
        let nb = dot(n, b) / sq;
        let ns = [a[0] * na + b[0] * nb, a[1] * na + b[1] * nb];
        let nl = (ns[0] * ns[0] + ns[1] * ns[1]).sqrt().max(1e-6);
        (e * scale, [ns[0] / nl, ns[1] / nl])
    };
    let d = [q[0] - s[0], q[1] - s[1]];
    let (face, edge_n) = test(d);
    // The side: the face moved back along b by Depth as the plate tips.
    let back = sgn(tilt) * st * p.depth / (z * size);
    let (side, _) = test([d[0] + b[0] * back, d[1] + b[1] * back]);
    let px_per = z * size;
    if face <= 0.0 && side <= 0.0 {
        return NONE;
    }
    // The face's normal tips toward b as the plate turns.
    let nn = [b[0] * st, b[1] * st, tilt.abs()];
    let nl = (nn[0] * nn[0] + nn[1] * nn[1] + nn[2] * nn[2]).sqrt();
    let n = [nn[0] / nl, nn[1] / nl, nn[2] / nl];
    let l = p.light;
    let nd = n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
    let diffuse = nd.max(0.0);
    let mixr = rnd(g, k, 6, p.seed);
    // Colour in the shade, Colour 2 in the light, each shard a little off.
    let warm = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        [0, 1, 2].map(|c| p.colour[c] + (p.colour_2[c] - p.colour[c]) * v)
    };
    let tint = warm(mixr);
    if face > 0.0 {
        // Facets: three planes meeting at a ridge point near the middle, in
        // the shard's own frame, each tipped out along its middle line.
        let da = dot(d, a) / stretch;
        let db = dot(d, b) / sq;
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
        let tip = p.facets * (0.3 + 0.5 * rnd(g, k, pick, p.seed));
        let fw = ray(mid);
        let fnn = [n[0] + tip * fw[0], n[1] + tip * fw[1], n[2]];
        let fl = (fnn[0] * fnn[0] + fnn[1] * fnn[1] + fnn[2] * fnn[2]).sqrt();
        let n = [fnn[0] / fl, fnn[1] / fl, fnn[2] / fl];
        // The ridges: the three lines out of the ridge point.
        let to_ray = |r: [f32; 2], c: f32| {
            if dot(rel, r) < 0.0 {
                (rel[0] * rel[0] + rel[1] * rel[1]).sqrt()
            } else {
                c.abs()
            }
        };
        let ridge_d = to_ray(r0, c0).min(to_ray(r1, c1)).min(to_ray(r2, c2)) * scale * px_per;
        // The light again, on the facet, and reflected about its normal
        // against the eye (0, 0, 1).
        let nd = n[0] * l[0] + n[1] * l[1] + n[2] * l[2];
        let diffuse = nd.max(0.0);
        let rz = 2.0 * nd * n[2] - l[2];
        let flash = rz.max(0.0).powf(16.0);
        let fresnel = (1.0 - n[2]).max(0.0);
        let rw = ridge_d / 0.9;
        let ridge = p.facets.min(1.0) * 0.6 * (-(rw * rw)).exp() * (0.3 + 0.7 * diffuse);
        // A gradient across the face, darker away from the light.
        let toward = sgn(b[0] * l[0] + b[1] * l[1]);
        let across = (0.5 + dot(d, b) / (0.5 * sq).max(0.05) * 0.5 * toward).clamp(0.0, 1.0);
        let body = warm(across * (0.3 + 0.7 * diffuse) + 0.3 * (mixr - 0.5));
        let lit = 0.35 + 0.75 * diffuse;
        let under = behind(pos[0] + n[0] * p.refraction, pos[1] + n[1] * p.refraction);
        // The rim is lit where the edge faces the light.
        let ll = (l[0] * l[0] + l[1] * l[1]).sqrt().max(1e-6);
        let facing = ((edge_n[0] * l[0] + edge_n[1] * l[1]) / ll).clamp(0.0, 1.0);
        let rim =
            (1.0 - smoothstep(0.0, p.edge_width.max(0.01), face * px_per)) * (0.2 + 0.8 * facing);
        let bright = 1.0 + p.shine * (0.5 + diffuse);
        let cover = smoothstep(0.0, 1.0, face * px_per);
        // Bevel: a second line just inside the rim, brightest on the far side,
        // where light that came in through the near edge leaves.
        let inset = face * px_per - p.bevel_inset;
        let bevel_w = 0.6 + 0.15 * p.bevel_inset;
        let bevel = p.bevel
            * (-(inset / bevel_w) * (inset / bevel_w)).exp()
            * (0.35 + 0.65 * (1.0 - facing))
            * (0.4 + 0.6 * diffuse);
        // Highlight: a sharp band sweeping across the face as it turns.
        let u = dot(d, a) / stretch;
        let du = (u - 0.6 * st) / p.highlight_width;
        let sweep = p.highlight * (-(du * du)).exp();
        // Clarity: the middle of the face clearer than its rim.
        let deep = (face * px_per / (4.0 * p.edge_width + 8.0)).clamp(0.0, 1.0);
        let body_a = p.body * (1.0 - p.clarity * deep);
        // Reflection: the face bends a little, so the studio's lights slide
        // across it with hard edges as it turns.
        let ca = dot(d, a) / stretch;
        let cb = dot(d, b) / sq;
        let bent = [
            n[0] + 0.35 * (ca * a[0] + cb * b[0]),
            n[1] + 0.35 * (ca * a[1] + cb * b[1]),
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
        // Glass reflects little face on and much at a glancing angle.
        let refl = p.reflection * (key + top + horizon) * (0.15 + 0.85 * fresnel * fresnel);
        let lights = rim
            .max(flash)
            .max(sweep.min(1.0))
            .max(bevel.min(1.0))
            .max(refl.min(1.0))
            .max(ridge.min(1.0));
        let alpha = (body_a + (1.0 - body_a) * lights) * cover;
        let col = [0, 1, 2].map(|c| {
            // Heat lights the glass in Edge colour rather than in white.
            let shine_c = (0.5 * p.edge[c] + 0.6) * (1.0 - p.heat) + p.edge[c] * p.heat;
            let glass = body[c] * lit
                + under[c] * 0.2
                + p.edge[c] * (fresnel * 0.08 + flash) * p.shine
                + p.edge[c] * (sweep + bevel + ridge) * bright
                + shine_c * refl;
            glass + (p.edge[c] * bright - glass) * rim
        });
        // And spills what red cannot hold into green, then green into blue:
        // red, orange, yellow, white.
        let g2 = col[1] + p.heat * 0.5 * (col[0] - 1.0).max(0.0);
        let b2 = col[2] + p.heat * 0.5 * (g2 - 1.0).max(0.0);
        let rgb = [col[0] * alpha, g2 * alpha, b2 * alpha];
        Hit { rgb, a: alpha }
    } else {
        // The side, a darker band of the same glass.
        let cover = smoothstep(0.0, 1.0, side * px_per);
        Hit {
            rgb: tint.map(|c| c * 0.35 * (0.4 + diffuse) * cover),
            a: cover * p.body.max(0.6),
        }
    }
}

/// The shards over one pixel, every layer far to near, premultiplied.
#[must_use]
pub fn shards_at(
    pos: [f32; 2],
    p: &ShatterBurstParams,
    behind: &dyn Fn(f32, f32) -> [f32; 4],
) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    let fade = 1.0 - smoothstep(p.fade_from, 1.0, p.disperse);
    let last = (p.layers.max(2) - 1) as f32;
    for k in 0..p.layers {
        let rate = 1.0 + p.spread * 2.0 * k as f32 / last;
        let z = (p.disperse * p.speed * rate).exp();
        let h = layer(pos, k, z, p, behind);
        let a = h.a * fade;
        for (o, c) in out.iter_mut().zip(h.rgb) {
            *o = c * fade + *o * (1.0 - a);
        }
        out[3] = a + out[3] * (1.0 - a);
    }
    out
}

/// The CPU oracle.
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
        let under = if p.composite { 1.0 - s[3] } else { 0.0 };
        for c in 0..4 {
            let out = s[c] + o[c] * under;
            px[c] = o[c] + (out - o[c]) * p.mix;
        }
    }
}

/// Shatter burst's behaviour.
pub struct ShatterBurstDef;

impl EffectDef for ShatterBurstDef {
    fn schema(&self) -> &'static EffectSchema {
        &<ShatterBurst as EffectMetadata>::SCHEMA
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        push(ShatterBurst::DERIVED_TIME, Value::Float(cx.lt as f32));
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
        let (w, h) = (64u32, 64u32);
        let mut img = vec![0.0f32; (w * h * 4) as usize];
        shatter_burst(&mut img, w, h, &s.packed(Params::EMPTY));
        img
    }

    fn coverage(img: &[f32], r0: f32, r1: f32) -> f32 {
        let mut sum = 0.0;
        for (i, px) in img.chunks_exact(4).enumerate() {
            let (x, y) = ((i % 64) as f32 + 0.5 - 32.0, (i / 64) as f32 + 0.5 - 32.0);
            let r = x.hypot(y);
            if r >= r0 && r < r1 {
                sum += px[3];
            }
        }
        sum
    }

    #[test]
    fn at_rest_the_shards_fill_the_start_ball_and_nothing_else() {
        let img = render(fresh());
        assert!(coverage(&img, 0.0, 16.0) > 50.0, "shards in the ball");
        assert_eq!(coverage(&img, 40.0, 100.0), 0.0, "none outside it");
    }

    #[test]
    fn clarity_clears_the_middle_and_highlight_and_bevel_add_light() {
        let sum = |img: &[f32], c: usize| img.chunks_exact(4).map(|px| px[c]).sum::<f32>();
        let mut s = fresh();
        s.shard_size = 16.0;
        s.clarity = 0.0;
        s.highlight = 0.0;
        s.bevel = 0.0;
        let plain = render(s);
        s.clarity = 100.0;
        assert!(
            sum(&render(s), 3) < sum(&plain, 3),
            "a clearer middle covers less"
        );
        s.clarity = 0.0;
        s.highlight = 200.0;
        assert!(
            sum(&render(s), 1) > sum(&plain, 1),
            "the highlight adds light"
        );
        s.highlight = 0.0;
        s.bevel = 200.0;
        assert!(sum(&render(s), 1) > sum(&plain, 1), "the bevel adds light");
    }

    #[test]
    fn tilt_range_nought_keeps_them_facing_and_reflection_adds_light() {
        let (w, h) = (64u32, 64u32);
        let draw = |p: &ShatterBurstParams| {
            let mut img = vec![0.0f32; (w * h * 4) as usize];
            shatter_burst(&mut img, w, h, p);
            img
        };
        let mut s = fresh();
        s.tilt_range = 0.0;
        let mut p = s.packed(Params::EMPTY);
        let still = draw(&p);
        p.turns = 0.37;
        assert_eq!(draw(&p), still, "at 0 degrees turning changes nothing");
        s.tilt_range = 180.0;
        let mut p = s.packed(Params::EMPTY);
        let a = draw(&p);
        p.turns = 0.37;
        assert_ne!(draw(&p), a, "at 180 degrees they turn");
        p.spin_turns = 0.2;
        assert_ne!(draw(&p), a, "spin turns them in the plane");
        let mut dull = fresh();
        dull.reflection = 0.0;
        let mut shiny = fresh();
        shiny.reflection = 300.0;
        let sum = |img: &[f32]| img.chunks_exact(4).map(|px| px[1]).sum::<f32>();
        assert!(sum(&render(shiny)) > sum(&render(dull)));
    }

    #[test]
    fn facets_split_the_light_and_heat_keeps_it_from_turning_pale() {
        let mut s = fresh();
        s.shard_size = 16.0;
        s.facets = 0.0;
        let flat = render(s);
        s.facets = 150.0;
        assert_ne!(render(s), flat, "facets light the planes apart");
        // Heat: the reflections are yellow, not a pale pink. Only they light
        // the glass here.
        s.colour = [0.55, 0.03, 0.0, 1.0];
        s.colour_2 = [1.0, 0.45, 0.02, 1.0];
        s.edge_colour = [1.0, 0.8, 0.25, 1.0];
        s.facets = 0.0;
        s.shine = 0.0;
        s.edge_width = 0.0;
        s.highlight = 0.0;
        s.bevel = 0.0;
        let blue = |img: &[f32]| {
            let (g, b) = img
                .chunks_exact(4)
                .fold((0.0f32, 0.0f32), |(g, b), px| (g + px[1], b + px[2]));
            b / g.max(1e-6)
        };
        s.heat = 0.0;
        let cool = blue(&render(s));
        s.heat = 100.0;
        assert!(blue(&render(s)) < cool, "less blue in the light with heat");
    }

    #[test]
    fn hollow_empties_the_middle() {
        let mut s = fresh();
        s.hollow = 60.0;
        let img = render(s);
        assert_eq!(coverage(&img, 0.0, 9.0), 0.0, "nothing in the middle");
        assert!(coverage(&img, 16.0, 24.0) > 20.0, "shards round it");
    }

    #[test]
    fn disperse_sends_them_outward() {
        let mut s = fresh();
        s.disperse = 30.0;
        let img = render(s);
        assert!(
            coverage(&img, 40.0, 100.0) > 20.0,
            "shards past the ball once dispersed"
        );
    }

    #[test]
    fn the_gap_keeps_shards_apart_and_density_drops_them() {
        let full = coverage(&render(fresh()), 0.0, 20.0);
        let mut s = fresh();
        s.gap = 80.0;
        assert!(coverage(&render(s), 0.0, 20.0) < full * 0.6);
        s.density = 0.0;
        s.composite_on_original = false;
        assert_eq!(coverage(&render(s), 0.0, 100.0), 0.0);
    }

    #[test]
    fn the_seed_and_time_change_the_shards() {
        let a = render(fresh());
        let mut s = fresh();
        s.seed = 7;
        assert_ne!(a, render(s));
    }

    #[test]
    fn mix_nought_leaves_the_picture() {
        let mut s = fresh();
        s.mix = 0.0;
        let (w, h) = (64u32, 64u32);
        let img: Vec<f32> = (0..w * h * 4).map(|i| (i % 5) as f32 / 5.0).collect();
        let mut out = img.clone();
        shatter_burst(&mut out, w, h, &s.packed(Params::EMPTY));
        assert_eq!(img, out);
    }
}
