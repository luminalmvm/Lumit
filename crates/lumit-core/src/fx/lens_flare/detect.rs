use super::params::{FlareLight, DETECT_TILE, MAX_SOURCES};
use super::shape::{ShapeSums, ShapedLight, SHAPE_SPARE};

/// The soft threshold gate: 0 at and below `threshold`, 1 at
/// `threshold + softness`, smoothstep between. Never open below the threshold,
/// so black doesn't flare at a threshold of 0.
pub fn threshold_gate(luma: f32, threshold: f32, softness: f32) -> f32 {
    if softness <= 0.0 {
        return f32::from(luma > threshold);
    }
    let t = ((luma - threshold) / softness).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The [`threshold_gate`]'s width for a Threshold softness: the softness itself
/// below white, where footage's clipped whites must flare in full, and the
/// whole threshold at a quarter from white up. Two dim things crossing just
/// past white would otherwise flash a whole flare on.
pub fn threshold_fade(threshold: f32, softness: f32) -> f32 {
    let wider = if threshold >= 1.0 {
        4.0 * threshold
    } else {
        1.0 + 3.0 * threshold.max(0.0).powi(16)
    };
    softness.max(0.0) * wider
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
/// `(use_source ? tile rgb : white) × count` per tile ([`tile_counts`]), times the tint — so the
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
    lo: [f32; 2],
    hi: [f32; 2],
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
        lo: [DETECT_TILE as f32; 2],
        hi: [0.0; 2],
    };
}

fn tile_counts(tiles: &[TileStat], gates: &[f32], w: u32, h: u32, scale: f32) -> Vec<f32> {
    let tx = w.div_ceil(DETECT_TILE) as usize;
    let ty = h.div_ceil(DETECT_TILE) as usize;
    let side = DETECT_TILE as f32;
    let scale = scale.min(w.min(h) as f32 / 64.0).clamp(1.0 / 64.0, 1.0);
    let reach = (side - 1.0) * scale;
    let whole = (side * scale).powi(2);
    let mut out = vec![0.0_f32; tiles.len()];
    for y in 0..ty {
        for x in 0..tx {
            let last = [
                w as f32 - reach - (x as f32) * side,
                h as f32 - reach - (y as f32) * side,
            ]
            .map(|v| v.clamp(0.0, side));
            // Where a cell may start and still touch each of the four tiles.
            let near = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| {
                let t = (y + j) * tx + x + i;
                if x + i >= tx || y + j >= ty || gates[t] <= 0.0 {
                    return (t, 0.0, [0.0; 2], [0.0; 2]);
                }
                let off = [i as f32 * side, j as f32 * side];
                let from = [0, 1].map(|k| (off[k] + tiles[t].lo[k] - reach).max(0.0));
                let to = [0, 1].map(|k| (off[k] + tiles[t].hi[k]).min(last[k]));
                (t, gates[t], from, to)
            });
            if near.iter().all(|n| n.1 <= 0.0) {
                continue;
            }
            let next = |k: usize, at: f32| {
                near.iter()
                    .filter(|n| n.1 > 0.0)
                    .flat_map(|n| [n.2[k], n.3[k]])
                    .filter(|&v| v > at)
                    .fold(last[k], f32::min)
            };
            let mut top = 0.0;
            while top < last[1] {
                let bottom = next(1, top);
                let mut left = 0.0;
                while left < last[0] {
                    let right = next(0, left);
                    let mid = [0.5 * (left + right), 0.5 * (top + bottom)];
                    let held = near.map(|(t, gate, from, to)| {
                        let inside =
                            gate > 0.0 && (0..2).all(|k| mid[k] > from[k] && mid[k] < to[k]);
                        (t, if inside { gate } else { 0.0 })
                    });
                    let strongest = held.iter().fold(0.0_f32, |m, n| m.max(n.1));
                    if strongest > 0.0 {
                        let lit: f32 = held
                            .iter()
                            .filter(|n| n.1 > 0.0)
                            .map(|n| tiles[n.0].wsum)
                            .sum();
                        let area = (right - left) * (bottom - top) * strongest / (whole * lit);
                        for (t, gate) in held {
                            if gate > 0.0 {
                                out[t] += area * tiles[t].wsum;
                            }
                        }
                    }
                    left = right;
                }
                top = bottom;
            }
        }
    }
    out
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
    scale: f32,
) -> Vec<FlareLight> {
    find_lights(
        matte,
        w,
        h,
        threshold,
        softness,
        use_source_colour,
        tint,
        invert,
        scale,
    )
    .0
}

/// The bright patches of a picture, each with the shape of its lit area.
#[allow(clippy::too_many_arguments)]
pub fn detect_shapes(
    matte: &[f32],
    w: u32,
    h: u32,
    threshold: f32,
    softness: f32,
    use_source_colour: bool,
    tint: [f32; 3],
    invert: bool,
    scale: f32,
) -> Vec<ShapedLight> {
    let (lights, patch, span) = find_lights(
        matte,
        w,
        h,
        threshold,
        softness,
        use_source_colour,
        tint,
        invert,
        scale,
    );
    let tx = w.div_ceil(DETECT_TILE);
    let lit = |x: u32, y: u32| -> Option<(usize, [f32; 3], f32)> {
        let n = patch[(y / DETECT_TILE * tx + x / DETECT_TILE) as usize]?;
        let i = ((y * w + x) * 4) as usize;
        let c = [0, 1, 2].map(|k| {
            if invert {
                1.0 - matte[i + k]
            } else {
                matte[i + k]
            }
        });
        let luma = crate::fx::cpu::LUMA[0] * c[0]
            + crate::fx::cpu::LUMA[1] * c[1]
            + crate::fx::cpu::LUMA[2] * c[2];
        let g = threshold_gate(luma, threshold, softness);
        let flux = luma * g;
        let rgb = if use_source_colour {
            c.map(|v| v.max(0.0) * g)
        } else {
            [flux; 3]
        };
        (g > 0.0).then_some((n, rgb, flux))
    };
    let mut sums: Vec<ShapeSums> = lights.iter().map(|_| ShapeSums::new()).collect();
    for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
        if let Some((n, rgb, flux)) = lit(x, y) {
            let (mid, half) = span[n];
            let at = [
                (x as f32 + 0.5 - mid[0]) / half[0],
                (y as f32 + 0.5 - mid[1]) / half[1],
            ];
            sums[n].add(at, rgb, flux);
        }
    }
    let raster = [w as f32, h as f32];
    lights
        .into_iter()
        .zip(sums.into_iter().zip(span))
        .map(|(light, (sums, (mid, half)))| ShapedLight {
            light,
            shape: sums.finish(
                [mid[0] / raster[0], mid[1] / raster[1]],
                [half[0] / raster[0], half[1] / raster[1]],
            ),
        })
        .collect()
}

type Span = ([f32; 2], [f32; 2]);

#[allow(clippy::too_many_arguments)]
fn find_lights(
    matte: &[f32],
    w: u32,
    h: u32,
    threshold: f32,
    softness: f32,
    use_source_colour: bool,
    tint: [f32; 3],
    invert: bool,
    scale: f32,
) -> (Vec<FlareLight>, Vec<Option<usize>>, Vec<Span>) {
    if w == 0 || h == 0 || matte.len() < (w * h * 4) as usize {
        return (Vec::new(), Vec::new(), Vec::new());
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
                for (k, at) in [ox as f32, oy as f32].into_iter().enumerate() {
                    tile.lo[k] = tile.lo[k].min(at + 1.0 - g);
                    tile.hi[k] = tile.hi[k].max(at + g);
                }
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
    let gates: Vec<f32> = tiles
        .iter()
        .map(|s| threshold_gate(s.luma_max, threshold, softness))
        .collect();
    let lit: Vec<bool> = gates.iter().map(|&g| g > 0.0).collect();
    let counts = tile_counts(&tiles, &gates, w, h, scale);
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
    let mut edges = vec![[f32::MAX, f32::MAX, f32::MIN, f32::MIN]; tiles.len()];
    for (t, stat) in tiles.iter().enumerate() {
        if !lit[t] {
            continue;
        }
        let root = find(&mut parent, t);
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
            acc[root][c] += src[c] * counts[t];
        }
        let from = [t % tx, t / tx].map(|k| k as f32 * DETECT_TILE as f32);
        for k in 0..2 {
            edges[root][k] = edges[root][k].min(from[k] + stat.lo[k]);
            edges[root][2 + k] = edges[root][2 + k].max(from[k] + stat.hi[k]);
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
    let patch = (0..tiles.len())
        .map(|t| {
            let root = find(&mut parent, t);
            roots.iter().position(|&r| lit[t] && r == root)
        })
        .collect();
    let spans = roots
        .iter()
        .map(|&r| {
            let [x0, y0, x1, y1] = edges[r];
            (
                [0.5 * (x0 + x1), 0.5 * (y0 + y1)],
                [0.5 * (x1 - x0), 0.5 * (y1 - y0)].map(|half| half.max(0.5) * SHAPE_SPARE),
            )
        })
        .collect();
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
    let lights = anchors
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
            // zero; a practical measures its real width.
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
        .collect();
    (lights, patch, spans)
}
