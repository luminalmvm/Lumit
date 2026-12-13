use super::params::{FlareLight, DETECT_TILE, MAX_SOURCES};

/// The soft threshold gate: 0 at and below `threshold`, 1 at
/// `threshold + softness`, smoothstep between. **One-sided by decision**: the
/// threshold is the absolute scene-linear luma a pixel must EXCEED to flare
/// at all. At 1.0 only over-range highlights flare; at 0.0 anything brighter
/// than black does — and black itself never flares, which the earlier
/// symmetric gate (open from `threshold - softness`) got wrong: at threshold
/// 0 it let pure black through at half strength. Softness softens the onset
/// *above* the line, never below it.
pub fn threshold_gate(luma: f32, threshold: f32, softness: f32) -> f32 {
    if softness <= 0.0 {
        return f32::from(luma > threshold);
    }
    let t = ((luma - threshold) / softness).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Matte-mode source detection (impl note §6), the CPU twin of the WGSL
/// kernels: tile the matte into [`DETECT_TILE`]-sided cells, keep each cell's
/// brightest pixel (Rec. 709 luma of the premultiplied buffer; ties break to
/// the lowest linear index). A cell is lit when that pixel passes
/// [`threshold_gate`]. Lit cells whose lit pixels touch across the edge
/// between them, corners included, form one patch, and each patch is one
/// light: the [`MAX_SOURCES`] patches with the
/// most light flare (ties to the patch with the lower first cell), the rest
/// are dropped. Deterministic by construction — no float reduction order
/// depends on threading.
///
/// Each light's colour is the summed flux of its patch's tiles —
/// `(use_source ? tile rgb : white) × gate` per tile, times the tint — so the
/// same function serves "the practical's own colour flares", "this matte only
/// says *where*", and area sources whose light is their whole lit extent
/// rather than one pixel.
///
/// Patches replaced folding every lit tile into the nearest of the brightest
/// cells. On a street of lamps that merged lamps far apart into one light
/// sitting in the dark between them, and as the camera moved it jumped and
/// changed size from frame to frame. Joining cells only because they touch
/// still did it for small lamps a few cells apart down a street, so cells now
/// join only where their lit pixels do.
/// What one detection tile knows about the light inside it.
///
/// A tile used to be a single pair — its brightest pixel's luma and
/// index — and everything downstream used that one pixel for the tile's
/// position AND its colour. That is what made a flare *jump* on real footage:
/// inside a practical, which pixel is brightest changes frame to frame with
/// sensor noise and specular sparkle, so the light's reported position hopped
/// about inside a source that had not moved at all. These sums describe the
/// whole lit area of the tile instead, and none of them can be moved by one
/// pixel changing its mind.
#[derive(Clone, Copy, Debug)]
struct TileStat {
    /// The brightest pixel's luma and linear index — still how anchors are
    /// ranked and gated, so a small bright source is still found.
    luma_max: f32,
    index: u32,
    /// Σ gate, Σ colour·gate: the tile's gated coverage and colour, whose
    /// ratio is the mean colour of the light in it.
    wsum: f32,
    csum: [f32; 3],
    /// Σ luma·gate and its first moments — the tile's flux and where in the
    /// tile that flux actually sits.
    fsum: f32,
    fx: f32,
    fy: f32,
    /// Which pixels along the tile's edges are lit, one bit a pixel: the
    /// left column in the low 16 bits and the right in the high, then the
    /// top row and the bottom. Two tiles join only where these touch.
    edge_lr: u32,
    edge_tb: u32,
}

impl TileStat {
    const EMPTY: Self = Self {
        luma_max: -1.0,
        index: 0,
        wsum: 0.0,
        csum: [0.0; 3],
        fsum: 0.0,
        fx: 0.0,
        fy: 0.0,
        edge_lr: 0,
        edge_tb: 0,
    };
}

/// How much of a kept light's strength survives the cut: none at the light
/// of the strongest patch that missed it, all at half as much again, smoothly between.
/// Everything is kept whole when nothing missed the cut.
pub fn cut_fade(flux: f32, cut: f32) -> f32 {
    if cut <= 0.0 {
        return 1.0;
    }
    let t = ((flux - cut) / (0.5 * cut)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[allow(clippy::too_many_arguments)]
pub fn detect_lights(
    matte: &[f32],
    w: u32,
    h: u32,
    threshold: f32,
    softness: f32,
    use_source_colour: bool,
    tint: [f32; 3],
    invert: bool,
) -> Vec<FlareLight> {
    if w == 0 || h == 0 || matte.len() < (w * h * 4) as usize {
        return Vec::new();
    }
    let tx = w.div_ceil(DETECT_TILE) as usize;
    let ty = h.div_ceil(DETECT_TILE) as usize;
    let mut tiles: Vec<TileStat> = vec![TileStat::EMPTY; tx * ty];
    // The Matte row's Invert, and the only place the flare's matte is
    // read — so `1 − rgb` here IS the switch, for luma, gate and source colour
    // alike. The WGSL twin inverts at the same two loads.
    let rgb = |i: usize| {
        let c = [matte[i], matte[i + 1], matte[i + 2]];
        if invert {
            [1.0 - c[0], 1.0 - c[1], 1.0 - c[2]]
        } else {
            c
        }
    };
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let c = rgb(i);
            let luma = crate::fx::cpu::LUMA[0] * c[0]
                + crate::fx::cpu::LUMA[1] * c[1]
                + crate::fx::cpu::LUMA[2] * c[2];
            let t = (y / DETECT_TILE) as usize * tx + (x / DETECT_TILE) as usize;
            let tile = &mut tiles[t];
            if luma > tile.luma_max {
                tile.luma_max = luma;
                tile.index = y * w + x;
            }
            // Every lit pixel contributes, not just the brightest:
            // `w` is the pixel's own gate, `f` its gated flux.
            let g = threshold_gate(luma, threshold, softness);
            if g > 0.0 {
                let f = luma * g;
                tile.wsum += g;
                tile.csum[0] += c[0].max(0.0) * g;
                tile.csum[1] += c[1].max(0.0) * g;
                tile.csum[2] += c[2].max(0.0) * g;
                tile.fsum += f;
                tile.fx += x as f32 * f;
                tile.fy += y as f32 * f;
                let (ox, oy) = (x % DETECT_TILE, y % DETECT_TILE);
                if ox == 0 {
                    tile.edge_lr |= 1 << oy;
                }
                if ox == DETECT_TILE - 1 {
                    tile.edge_lr |= 1 << (16 + oy);
                }
                if oy == 0 {
                    tile.edge_tb |= 1 << ox;
                }
                if oy == DETECT_TILE - 1 {
                    tile.edge_tb |= 1 << (16 + ox);
                }
            }
        }
    }
    let lit: Vec<bool> = tiles
        .iter()
        .map(|s| s.luma_max > 0.0 && threshold_gate(s.luma_max, threshold, softness) > 0.0)
        .collect();
    // Patches: lit tiles whose lit pixels touch across the edge between
    // them, corners included, joined in reading order with each patch named
    // after its first tile. The shader runs the same loop, so both sides find
    // the same patches.
    let mut parent: Vec<usize> = (0..tiles.len()).collect();
    let find = |parent: &mut Vec<usize>, mut t: usize| {
        while parent[t] != t {
            parent[t] = parent[parent[t]];
            t = parent[t];
        }
        t
    };
    for t in 0..tiles.len() {
        if !lit[t] {
            continue;
        }
        let (x, y) = (t % tx, t / tx);
        let here = &tiles[t];
        // A lit edge pixel touches the three facing pixels across the edge.
        let meets = |a: u32, b: u32| a & (b | b << 1 | b >> 1) & 0xffff != 0;
        // The four neighbours already visited: left, and the three above,
        // each with whether lit pixels meet across the shared edge or corner.
        let earlier = [
            (x > 0).then(|| (t - 1, meets(here.edge_lr, tiles[t - 1].edge_lr >> 16))),
            (x > 0 && y > 0).then(|| {
                let n = t - tx - 1;
                (n, here.edge_tb & 1 != 0 && tiles[n].edge_tb >> 31 != 0)
            }),
            (y > 0).then(|| (t - tx, meets(here.edge_tb, tiles[t - tx].edge_tb >> 16))),
            (x + 1 < tx && y > 0).then(|| {
                let n = t - tx + 1;
                (
                    n,
                    here.edge_tb >> 15 & 1 != 0 && tiles[n].edge_tb >> 16 & 1 != 0,
                )
            }),
        ];
        for (n, touching) in earlier.into_iter().flatten() {
            if lit[n] && touching {
                let (a, b) = (find(&mut parent, t), find(&mut parent, n));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut acc = vec![[0.0_f32; 3]; tiles.len()];
    // Per patch: the flux centroid as (Σ f·x, Σ f·y, Σ f), and the second
    // moment (Σ f·x², Σ f·y²) that gives the source its EXTENT — how wide the
    // light actually is, which is what an area source needs sampling across.
    let mut centroid = vec![[0.0_f32; 3]; tiles.len()];
    let mut spread = vec![[0.0_f32; 2]; tiles.len()];
    for (t, stat) in tiles.iter().enumerate() {
        if !lit[t] {
            continue;
        }
        let root = find(&mut parent, t);
        let weight = threshold_gate(stat.luma_max, threshold, softness);
        // The tile's MEAN colour over its lit pixels, not its brightest
        // pixel's. One sparkle among a thousand lit pixels now
        // shifts the colour by a thousandth instead of defining it.
        let src = if !use_source_colour {
            [1.0, 1.0, 1.0]
        } else if stat.wsum > 0.0 {
            [
                stat.csum[0] / stat.wsum,
                stat.csum[1] / stat.wsum,
                stat.csum[2] / stat.wsum,
            ]
        } else {
            let c = rgb((stat.index * 4) as usize);
            [c[0].max(0.0), c[1].max(0.0), c[2].max(0.0)]
        };
        for c in 0..3 {
            acc[root][c] += src[c] * weight;
        }
        // The tile's own first moments carry straight over: summing them
        // across a patch's tiles gives that light's flux centroid, with no
        // pixel anywhere able to move it on its own.
        centroid[root][0] += stat.fx;
        centroid[root][1] += stat.fy;
        centroid[root][2] += stat.fsum;
        // Σ f·x² is accumulated from the tile's mean position rather than
        // per pixel: the tiles are what span a source, and a tile-grained
        // extent is all the sampling below can use anyway.
        if stat.fsum > 0.0 {
            let (mx, my) = (stat.fx / stat.fsum, stat.fy / stat.fsum);
            spread[root][0] += stat.fsum * mx * mx;
            spread[root][1] += stat.fsum * my * my;
        }
    }
    // The patches with the most light flare, brightest first. Ranked on the
    // whole patch, so lamps that all clip at the same value no longer swap
    // places from frame to frame on their single brightest pixel.
    let mut roots: Vec<usize> = (0..tiles.len())
        .filter(|&t| lit[t] && parent[t] == t)
        .collect();
    roots.sort_by(|&a, &b| centroid[b][2].total_cmp(&centroid[a][2]).then(a.cmp(&b)));
    // The strongest patch that missed the cut. Each light kept fades out as
    // its light falls towards that one's, so two lights swapping places at
    // the cut are both dark at that moment and neither pops in or out.
    let cut = roots.get(MAX_SOURCES).map_or(0.0, |&r| centroid[r][2]);
    roots.truncate(MAX_SOURCES);
    let anchors: Vec<(usize, u32)> = roots.iter().map(|&r| (r, tiles[r].index)).collect();
    let acc: Vec<[f32; 3]> = roots
        .iter()
        .map(|&r| {
            let fade = cut_fade(centroid[r][2], cut);
            [acc[r][0] * fade, acc[r][1] * fade, acc[r][2] * fade]
        })
        .collect();
    let centroid: Vec<[f32; 3]> = roots.iter().map(|&r| centroid[r]).collect();
    let spread: Vec<[f32; 2]> = roots.iter().map(|&r| spread[r]).collect();
    anchors
        .iter()
        .zip(acc.iter().zip(centroid.iter().zip(&spread)))
        .map(|(&(_, idx), (rgb, (cen, spr)))| {
            // **Where the light IS, is the centre of its light**, and no one
            // pixel can move it. Pinning the anchor to its brightest pixel
            // quantised the light to one pixel of a source that may span
            // hundreds, and on FOOTAGE that pixel wanders: sensor noise and
            // specular sparkle move it frame to frame, so the whole flare
            // jittered even though the practical had not moved.
            let (px, py) = if cen[2] > 0.0 {
                (cen[0] / cen[2], cen[1] / cen[2])
            } else {
                ((idx % w) as f32, (idx / w) as f32)
            };
            // The source's half-extent, as the standard deviation of its flux
            // about that centre (√(E[x²] − E[x]²)). A point source measures
            // zero and every ray takes it from the same place; a practical
            // measures its real width and each ray integrates a different
            // point of it (see [`source_jitter`]).
            let half = |m2: f32, mean: f32| {
                if cen[2] <= 0.0 {
                    return 0.0;
                }
                (m2 / cen[2] - mean * mean).max(0.0).sqrt()
            };
            FlareLight {
                pos: [(px + 0.5) / w as f32, (py + 0.5) / h as f32],
                rgb: [rgb[0] * tint[0], rgb[1] * tint[1], rgb[2] * tint[2]],
                extent: [half(spr[0], px) / w as f32, half(spr[1], py) / h as f32],
            }
        })
        .collect()
}
