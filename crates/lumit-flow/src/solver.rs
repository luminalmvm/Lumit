use super::*;

pub(super) fn sample_scalar(data: &[f32], w: usize, h: usize, x: f32, y: f32) -> f32 {
    if w == 0 || h == 0 {
        return 0.0;
    }
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let a = data[y0 * w + x0] * (1.0 - fx) + data[y0 * w + x1] * fx;
    let b = data[y1 * w + x0] * (1.0 - fx) + data[y1 * w + x1] * fx;
    a * (1.0 - fy) + b * fy
}

/// Box-downsample by 2 (the pyramid step; mirrored exactly in WGSL).
pub(crate) fn downsample(g: &Gray) -> Gray {
    rows::downsample(g)
}

/// Sobel gradients of `g`, normalised to intensity-per-pixel (÷8), clamped
/// borders (impl note §1: Sobel gradient textures per level).
pub(crate) fn sobel(g: &Gray) -> (Vec<f32>, Vec<f32>) {
    let (w, h) = (g.w, g.h);
    let mut gx = vec![0f32; w * h];
    let mut gy = vec![0f32; w * h];
    let at = |x: usize, y: usize| g.at(x, y);
    for y in 0..h {
        for x in 0..w {
            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(w - 1);
            let ym = y.saturating_sub(1);
            let yp = (y + 1).min(h - 1);
            let (tl, t, tr) = (at(xm, ym), at(x, ym), at(xp, ym));
            let (l, r) = (at(xm, y), at(xp, y));
            let (bl, b, br) = (at(xm, yp), at(x, yp), at(xp, yp));
            gx[y * w + x] = ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) / 8.0;
            gy[y * w + x] = ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) / 8.0;
        }
    }
    (gx, gy)
}

/// Bilinearly resample a flow component `src` (`sw×sh`) to `dw×dh`, scaling the
/// *values* by `dw/sw` (a flow field grows with the image).
pub(crate) fn upsample_flow(src: &[f32], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<f32> {
    let mut out = vec![0f32; dw * dh];
    let scale = dw as f32 / sw.max(1) as f32;
    for y in 0..dh {
        for x in 0..dw {
            let sx = x as f32 * sw as f32 / dw as f32;
            let sy = y as f32 * sh as f32 / dh as f32;
            out[y * dw + x] = sample_scalar(src, sw, sh, sx, sy) * scale;
        }
    }
    out
}

/// Resample a whole field (bilinear flow, nearest validity) to `dw×dh`.
pub(super) fn upsample_field(f: &FlowField, dw: usize, dh: usize) -> FlowField {
    let u = upsample_flow(&f.u, f.w, f.h, dw, dh);
    let v = upsample_flow(&f.v, f.w, f.h, dw, dh);
    let mut valid = vec![0u8; dw * dh];
    for y in 0..dh {
        for x in 0..dw {
            let sx = (x * f.w / dw.max(1)).min(f.w.saturating_sub(1));
            let sy = (y * f.h / dh.max(1)).min(f.h.saturating_sub(1));
            valid[y * dw + x] = f.valid[sy * f.w + sx];
        }
    }
    FlowField {
        w: dw,
        h: dh,
        u,
        v,
        valid,
    }
}

/// Patch grid along one dimension: positions `4·i` clamped so the last patch
/// ends exactly at the image edge (mirrored in WGSL).
pub(crate) fn patch_count(dim: usize) -> usize {
    if dim < PATCH {
        return 0;
    }
    let span = dim - PATCH;
    let mut n = span / STRIDE + 1;
    if !span.is_multiple_of(STRIDE) {
        n += 1;
    }
    n
}

pub(crate) fn patch_origin(i: usize, dim: usize) -> usize {
    (i * STRIDE).min(dim - PATCH)
}

fn capped_light(off: f32) -> f32 {
    let mean2 = off * off / 4096.0;
    64.0 * mean2 * LIGHT_CAP2 / (mean2 + LIGHT_CAP2)
}

struct PatchField {
    npx: usize,
    npy: usize,
    u: Vec<f32>,
    v: Vec<f32>,
    valid: Vec<u8>,
}

/// The inverse search (impl note §1 step 2): every 8×8 patch refines its flow
/// by inverse-compositional Gauss–Newton — the Hessian comes from the template
/// patch's gradients (fixed across iterations), so each step only re-samples B.
fn inverse_search(
    a: &Gray,
    b: &Gray,
    gx: &[f32],
    gy: &[f32],
    init_u: &[f32],
    init_v: &[f32],
    iterations: u32,
) -> PatchField {
    let (w, h) = (a.w, a.h);
    let (npx, npy) = (patch_count(w), patch_count(h));
    let mut out = PatchField {
        npx,
        npy,
        u: vec![0.0; npx * npy],
        v: vec![0.0; npx * npy],
        valid: vec![0; npx * npy],
    };
    for pj in 0..npy {
        for pi in 0..npx {
            let x0 = patch_origin(pi, w);
            let y0 = patch_origin(pj, h);
            // Template Hessian H = Σ [gx², gx·gy; gx·gy, gy²] over the patch,
            // plus the patch's own mean and energy (for the variance-relative
            // cost test below).
            let (mut h11, mut h12, mut h22) = (0f32, 0f32, 0f32);
            let (mut sum_a, mut sum_a2) = (0f32, 0f32);
            let (mut lean_x, mut lean_y) = (0f32, 0f32);
            for dy in 0..PATCH {
                for dx in 0..PATCH {
                    let i = (y0 + dy) * w + (x0 + dx);
                    lean_x += gx[i];
                    lean_y += gy[i];
                    h11 += gx[i] * gx[i];
                    h12 += gx[i] * gy[i];
                    h22 += gy[i] * gy[i];
                    sum_a += a.data[i];
                    sum_a2 += a.data[i] * a.data[i];
                }
            }
            let np = (PATCH * PATCH) as f32;
            let var = sum_a2 - sum_a * sum_a / np; // Σ(a − ā)² over the patch
            let det = h11 * h22 - h12 * h12;
            // Start from the coarser level's flow — sampled at the patch
            // centre *and* its corners, keeping the candidate whose SSD is
            // lowest. Near a blurred motion edge the corners straddle both
            // motions, so the true one is always on the ballot (the
            // data-parallel stand-in for OpenCV's neighbour propagation).
            let cands = [
                (x0 as f32 + 3.5, y0 as f32 + 3.5),
                (x0 as f32 + 0.5, y0 as f32 + 0.5),
                (x0 as f32 + 6.5, y0 as f32 + 0.5),
                (x0 as f32 + 0.5, y0 as f32 + 6.5),
                (x0 as f32 + 6.5, y0 as f32 + 6.5),
                // Far samples one patch out: near a blurred motion boundary
                // the whole patch sits inside the blur, and only a sample
                // from beyond it puts the true motion on the ballot.
                (x0 as f32 - 4.5, y0 as f32 + 3.5),
                (x0 as f32 + 11.5, y0 as f32 + 3.5),
                (x0 as f32 + 3.5, y0 as f32 - 4.5),
                (x0 as f32 + 3.5, y0 as f32 + 11.5),
            ];
            let (mut u, mut v) = (0f32, 0f32);
            let mut cand_best = f32::INFINITY;
            for (sx, sy) in cands {
                let cu = sample_scalar(init_u, w, h, sx, sy);
                let cv = sample_scalar(init_v, w, h, sx, sy);
                let (mut ssd, mut off) = (0f32, 0f32);
                for dy in 0..PATCH {
                    for dx in 0..PATCH {
                        let i = (y0 + dy) * w + (x0 + dx);
                        let e = a.data[i] - b.sample((x0 + dx) as f32 + cu, (y0 + dy) as f32 + cv);
                        ssd += e * e;
                        off += e;
                    }
                }
                let ssd = ssd - off * off / np + capped_light(off);
                if ssd < cand_best {
                    cand_best = ssd;
                    u = cu;
                    v = cv;
                }
            }
            let mut ok = det >= DET_MIN;
            if ok {
                // Best-so-far bookkeeping: a Gauss–Newton step that makes the
                // patch match *worse* is reverted and the search stops (the
                // classic guard against near-singular H throwing the patch
                // somewhere absurd; mirrored exactly in WGSL).
                let (mut bu, mut bv) = (u, v);
                let mut best = f32::INFINITY;
                for _ in 0..iterations {
                    // r = Σ g·(A(x) − B(x+u)); Δu = H⁻¹ r reduces the residual.
                    let (mut r1, mut r2, mut square, mut off) = (0f32, 0f32, 0f32, 0f32);
                    for dy in 0..PATCH {
                        for dx in 0..PATCH {
                            let i = (y0 + dy) * w + (x0 + dx);
                            let e =
                                a.data[i] - b.sample((x0 + dx) as f32 + u, (y0 + dy) as f32 + v);
                            r1 += gx[i] * e;
                            r2 += gy[i] * e;
                            square += e * e;
                            off += e;
                        }
                    }
                    let mean = off / np;
                    let cost = square - off * mean + capped_light(off);
                    if cost >= best {
                        u = bu;
                        v = bv;
                        break;
                    }
                    best = cost;
                    bu = u;
                    bv = v;
                    let kept = LIGHT_CAP2 / (mean * mean + LIGHT_CAP2);
                    let free = 1.0 - kept * kept;
                    let (r1, r2) = (r1 - free * lean_x * mean, r2 - free * lean_y * mean);
                    let damp = 0.01 * free * (h11 + h22);
                    let k11 = h11 + damp - free * lean_x * lean_x / np;
                    let k12 = h12 - free * lean_x * lean_y / np;
                    let k22 = h22 + damp - free * lean_y * lean_y / np;
                    let k = (k11 * k22 - k12 * k12).max(DET_MIN);
                    let du = (k22 * r1 - k12 * r2) / k;
                    let dv = (k11 * r2 - k12 * r1) / k;
                    u += du;
                    v += dv;
                    if du * du + dv * dv < CONV2 {
                        break;
                    }
                }
                // A patch that never got close to explaining its own contrast
                // is straddling a motion boundary or occluded — its vector
                // must not vote in densification.
                ok = best <= COST_VAR_RATIO * var + COST_FLOOR;
            }
            let p = pj * npx + pi;
            out.u[p] = u;
            out.v[p] = v;
            out.valid[p] = u8::from(ok);
        }
    }
    out
}

/// Densification (impl note §1 step 3): each pixel averages the patch vectors
/// covering it, weighted by how well each patch's motion photometrically
/// explains this pixel — that weighting is what keeps edges crisp.
fn densify(
    a: &Gray,
    b: &Gray,
    patches: &PatchField,
    init_u: &[f32],
    init_v: &[f32],
) -> (Vec<f32>, Vec<f32>, Vec<u8>) {
    let (w, h) = (a.w, a.h);
    let mut u = vec![0f32; w * h];
    let mut v = vec![0f32; w * h];
    let mut valid = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let gi = (x / STRIDE) as i32;
            let gj = (y / STRIDE) as i32;
            let (mut best_w, mut best_u, mut best_v) = (0f32, 0f32, 0f32);
            let mut votes = [(0f32, 0f32, 0f32); 9];
            let mut n_votes = 0usize;
            for oj in -1i32..=1 {
                let cj = gj + oj;
                if cj < 0 || cj >= patches.npy as i32 {
                    continue;
                }
                for oi in -1i32..=1 {
                    let ci = gi + oi;
                    if ci < 0 || ci >= patches.npx as i32 {
                        continue;
                    }
                    let (ci, cj) = (ci as usize, cj as usize);
                    let x0 = patch_origin(ci, w);
                    let y0 = patch_origin(cj, h);
                    if x < x0 || x > x0 + (PATCH - 1) || y < y0 || y > y0 + (PATCH - 1) {
                        continue;
                    }
                    let p = cj * patches.npx + ci;
                    if patches.valid[p] == 0 {
                        continue;
                    }
                    let err =
                        b.sample(x as f32 + patches.u[p], y as f32 + patches.v[p]) - a.data[i];
                    let wgt = (-(err * err) / SIGMA2).exp();
                    votes[n_votes] = (wgt, patches.u[p], patches.v[p]);
                    n_votes += 1;
                    if wgt > best_w {
                        best_w = wgt;
                        best_u = patches.u[p];
                        best_v = patches.v[p];
                    }
                }
            }
            // Second pass: average only the votes that agree with the winner.
            // Averaging *across* a motion boundary would manufacture a vector
            // belonging to neither motion — the classic rubber-sheet edge.
            let (mut acc_u, mut acc_v, mut wsum) = (0f32, 0f32, 0f32);
            for &(wgt, vu, vv) in votes.iter().take(n_votes) {
                let d2 = (vu - best_u) * (vu - best_u) + (vv - best_v) * (vv - best_v);
                if d2 <= FLOW_SIGMA2 * 4.0 {
                    wsum += wgt;
                    acc_u += wgt * vu;
                    acc_v += wgt * vv;
                }
            }
            if wsum <= 1e-12 {
                // Second chance: no covering patch explains this pixel (its
                // own patches straddled a motion boundary, or it is occluded).
                // Borrow motion *hypotheses* from the wider 5×5 patch
                // neighbourhood and keep whichever photometrically fit —
                // the gate means a hypothesis can never leak across a content
                // edge, unlike smoothing the flow field harder.
                for oj in -2i32..=2 {
                    let cj = gj + oj;
                    if cj < 0 || cj >= patches.npy as i32 {
                        continue;
                    }
                    for oi in -2i32..=2 {
                        let ci = gi + oi;
                        if ci < 0 || ci >= patches.npx as i32 {
                            continue;
                        }
                        let p = cj as usize * patches.npx + ci as usize;
                        if patches.valid[p] == 0 {
                            continue;
                        }
                        let err =
                            b.sample(x as f32 + patches.u[p], y as f32 + patches.v[p]) - a.data[i];
                        let wgt = (-(err * err) / SIGMA2).exp();
                        wsum += wgt;
                        acc_u += wgt * patches.u[p];
                        acc_v += wgt * patches.v[p];
                    }
                }
            }
            if wsum > 1e-12 {
                u[i] = acc_u / wsum;
                v[i] = acc_v / wsum;
                valid[i] = 1;
            } else {
                // Nothing explains this pixel (occlusion / textureless):
                // keep the coarse initialisation and mark it suspect.
                u[i] = init_u[i];
                v[i] = init_v[i];
            }
        }
    }
    (u, v, valid)
}

/// Smoothing (impl note §1 step 4): one 3×3 edge-aware blur. Neighbours count
/// less the more their luma differs (flow must not bleed across image edges)
/// and the more their *flow* differs (vectors from the two sides of a motion
/// boundary must never average into a phantom in-between motion).
fn smooth(a: &Gray, u: &[f32], v: &[f32], flow_sigma2: f32) -> (Vec<f32>, Vec<f32>) {
    let (w, h) = (a.w, a.h);
    let mut su = vec![0f32; w * h];
    let mut sv = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let c = a.at(x, y);
            let (mut acc_u, mut acc_v, mut wsum) = (0f32, 0f32, 0f32);
            for oy in -1i32..=1 {
                for ox in -1i32..=1 {
                    let qx = (x as i32 + ox).clamp(0, w as i32 - 1) as usize;
                    let qy = (y as i32 + oy).clamp(0, h as i32 - 1) as usize;
                    let d = a.at(qx, qy) - c;
                    let q = qy * w + qx;
                    let fd = (u[q] - u[i]) * (u[q] - u[i]) + (v[q] - v[i]) * (v[q] - v[i]);
                    let wgt = (-(d * d) / SIGMA2).exp() * (-fd / flow_sigma2).exp();
                    wsum += wgt;
                    acc_u += wgt * u[q];
                    acc_v += wgt * v[q];
                }
            }
            su[i] = acc_u / wsum; // centre weight is 1, so wsum ≥ 1
            sv[i] = acc_v / wsum;
        }
    }
    (su, sv)
}

/// Variational refinement (impl note §1 step 4) — the third part of DIS,
/// run once per pyramid level after densification.
///
/// # In plain terms
///
/// Everything before this point is *local*: each patch hunted for its own
/// match, and each pixel took a vote among the patches covering it. That works
/// wherever there is something to match, and has nothing to say wherever there
/// isn't — a patch of sky, smoke, or a dark corner offers no evidence at all, so
/// those pixels came out of densification with whatever the coarse level
/// guessed, flagged as untrustworthy. Since occlusion counts untrustworthy as
/// occluded and synthesis crossfades occluded, whole regions of frame turned
/// into ghosted mush. That is the artefact this pass exists to remove.
///
/// The fix is to stop treating pixels one at a time and solve the *whole field*
/// at once, balancing three demands:
///
/// - **Intensity constancy**: a pixel should land on a pixel of the same
///   brightness in the other frame.
/// - **Gradient constancy**: it should also land on the same *edge structure*.
///   This is the term that survives a brightness change — a muzzle flash or an
///   explosion lifts the whole frame's intensity, which the first term reads as
///   motion in every direction at once, while edges stay put and stay matchable.
/// - **Smoothness**: neighbouring pixels should move alike, *unless* the first
///   two terms give a strong reason otherwise.
///
/// Smoothness is what fills the empty regions: a pixel with no evidence of its
/// own inherits motion from neighbours that do have some, diffusing inward from
/// the textured edges of the region over a few passes. All three demands are
/// wrapped in the robust penaliser `Ψ(a²) = √(a² + ε²)`, which grows far more
/// slowly than a square, so one badly-matched pixel bends the field near it
/// instead of dragging the whole neighbourhood off — that is what keeps a motion
/// boundary sharp rather than smearing across it.
///
/// Balancing the three is a system of equations too big to solve directly at
/// video sizes, so it is swept iteratively: repeatedly nudge every pixel toward
/// agreement with its neighbours and its own evidence, over-shooting each nudge
/// slightly (the "over-relaxation" in SOR) because that converges in a few
/// passes rather than dozens. The equations are formed once a round and swept
/// a tile at a time, exactly as the shader does it.
///
/// Returns the refined flow and a per-pixel validity: after this pass every
/// pixel *has* an answer, so validity means "the residual says this answer is
/// right", not "somebody found one".
fn refine(
    a: &Gray,
    b: &Gray,
    u_in: &[f32],
    v_in: &[f32],
    rounds: usize,
    finest: bool,
) -> (Vec<f32>, Vec<f32>, Vec<u8>) {
    let (w, h) = (a.w, a.h);
    let n = w * h;
    if w < 3 || h < 3 {
        return (u_in.to_vec(), v_in.to_vec(), vec![0; n]);
    }
    let (ax, ay) = sobel(a);
    let (from, to) = (Sides::new(a), Sides::new(b));
    let mut flow: Vec<[f32; 2]> = u_in.iter().zip(v_in).map(|(&u, &v)| [u, v]).collect();
    for round in 0..rounds {
        flow = refine_round(&from, &to, &flow, VR_TILE / 2 * (round % 2));
    }
    let (u, v): (Vec<f32>, Vec<f32>) = flow.into_iter().map(|[u, v]| (u, v)).unzip();

    let (u, v) = match finest {
        true => pick(a, b, &u, &v),
        false => (u, v),
    };

    // Validity from the residual of the *refined* field, forgiven in
    // proportion to how much contrast is there to be wrong about.
    let mut valid = vec![0u8; n];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let r = b.sample(x as f32 + u[i], y as f32 + v[i]) - a.data[i];
            let contrast = (ax[i] * ax[i] + ay[i] * ay[i]).sqrt();
            valid[i] = u8::from(r.abs() <= VR_RESIDUAL_FLOOR + VR_RESIDUAL_REL * contrast);
        }
    }
    (u, v, valid)
}

/// A frame's luma and slopes as the shader keeps them, slopes in 16 bits.
struct Sides {
    w: usize,
    h: usize,
    of: Vec<[f32; 3]>,
}

impl Sides {
    fn new(g: &Gray) -> Self {
        let (gx, gy) = sobel(g);
        let short = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() / 32767.0;
        let slopes = gx.iter().zip(&gy);
        let of = g.data.iter().zip(slopes);
        Self {
            w: g.w,
            h: g.h,
            of: of.map(|(&l, (&x, &y))| [l, short(x), short(y)]).collect(),
        }
    }

    fn under(&self, x: f32, y: f32) -> [f32; 3] {
        let (x, y) = (
            x.clamp(0.0, (self.w - 1) as f32),
            y.clamp(0.0, (self.h - 1) as f32),
        );
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| self.of[y * self.w + x];
        let (tl, tr, bl, br) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        std::array::from_fn(|k| {
            (tl[k] * (1.0 - fx) + tr[k] * fx) * (1.0 - fy) + (bl[k] * (1.0 - fx) + br[k] * fx) * fy
        })
    }
}

const SIDE: usize = VR_TILE + 2;

fn refine_round(from: &Sides, to: &Sides, flow: &[[f32; 2]], over: usize) -> Vec<[f32; 2]> {
    use rayon::prelude::*;
    let (w, h) = (from.w, from.h);
    let across = (w + over).div_ceil(VR_TILE);
    let tiles = across * (h + over).div_ceil(VR_TILE);
    let start = |n: usize, k: usize| (n * VR_TILE + k) as isize - over as isize;
    let swept: Vec<Vec<[f32; 2]>> = (0..tiles)
        .into_par_iter()
        .map(|t| refine_tile(from, to, flow, [start(t % across, 0), start(t / across, 0)]))
        .collect();
    let mut out = flow.to_vec();
    for (t, held) in swept.iter().enumerate() {
        for k in 0..VR_TILE * VR_TILE {
            let (kx, ky) = (k % VR_TILE, k / VR_TILE);
            let (x, y) = (start(t % across, kx), start(t / across, ky));
            if x >= 0 && y >= 0 && x < w as isize && y < h as isize {
                out[y as usize * w + x as usize] = held[(ky + 1) * SIDE + kx + 1];
            }
        }
    }
    out
}

#[derive(Clone, Copy, Default)]
struct Equations {
    a: [f32; 3],
    b: [f32; 2],
    ties: [f32; 4],
}

fn refine_tile(from: &Sides, to: &Sides, flow: &[[f32; 2]], start: [isize; 2]) -> Vec<[f32; 2]> {
    let (w, h) = (from.w, from.h);
    let last = [w as isize - 1, h as isize - 1];
    let place = |i: usize| {
        let (x, y) = ((i % SIDE) as isize - 1, (i / SIDE) as isize - 1);
        (start[0] + x, start[1] + y)
    };
    let mut held = vec![[0f32; 2]; SIDE * SIDE];
    let mut landed = vec![[0f32; 3]; SIDE * SIDE];
    for i in 0..SIDE * SIDE {
        let (x, y) = place(i);
        let (x, y) = (x.clamp(0, last[0]) as usize, y.clamp(0, last[1]) as usize);
        held[i] = flow[y * w + x];
        landed[i] = to.under(x as f32 + held[i][0], y as f32 + held[i][1]);
    }
    let mut cells = Vec::with_capacity(VR_TILE * VR_TILE);
    for ky in 1..=VR_TILE {
        for kx in 1..=VR_TILE {
            let i = ky * SIDE + kx;
            let (x, y) = place(i);
            if x < 0 || y < 0 || x > last[0] || y > last[1] {
                continue;
            }
            let own = from.of[y as usize * w + x as usize];
            let mut e = equations(&landed, i, own, held[i]);
            let there = [x > 0, x < last[0], y > 0, y < last[1]];
            for (k, j) in [i - 1, i + 1, i - SIDE, i + SIDE].into_iter().enumerate() {
                let (dx, dy) = (held[j][0] - held[i][0], held[j][1] - held[i][1]);
                if there[k] {
                    e.ties[k] = 0.5 * VR_ALPHA / (dx * dx + dy * dy + VR_EPS2).sqrt();
                }
            }
            let all_ties: f32 = e.ties.iter().sum();
            e.a[0] += all_ties;
            e.a[2] += all_ties;
            cells.push((i, e));
        }
    }
    // Red then black: the four neighbours of a red pixel are all black, so a
    // whole colour steps at once and no pixel waits for another.
    let (red, black): (Vec<_>, Vec<_>) = cells
        .into_iter()
        .partition(|&(i, _)| (i % SIDE + i / SIDE).is_multiple_of(2));
    for _ in 0..VR_SWEEPS {
        for (i, e) in red.iter().chain(&black) {
            let i = *i;
            let near = [held[i - 1], held[i + 1], held[i - SIDE], held[i + SIDE]];
            let pull = |k: usize| -> f32 { (0..4).map(|n| e.ties[n] * near[n][k]).sum() };
            let [mut u, mut v] = held[i];
            u += VR_OMEGA / e.a[0].max(1e-12) * (e.b[0] + pull(0) - e.a[0] * u - e.a[1] * v);
            v += VR_OMEGA / e.a[2].max(1e-12) * (e.b[1] + pull(1) - e.a[1] * u - e.a[2] * v);
            held[i] = [u, v];
        }
    }
    held
}

fn equations(landed: &[[f32; 3]], i: usize, own: [f32; 3], flow: [f32; 2]) -> Equations {
    let slope = |i: usize, k: usize| landed[i][k + 1];
    let second = |k: usize| {
        let [tl, t, tr] = [i - SIDE - 1, i - SIDE, i - SIDE + 1].map(|i| slope(i, k));
        let [bl, b, br] = [i + SIDE - 1, i + SIDE, i + SIDE + 1].map(|i| slope(i, k));
        let (l, r) = (slope(i - 1, k), slope(i + 1, k));
        [
            ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) / 8.0,
            ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) / 8.0,
        ]
    };
    let ([xx, xy], [yx, yy]) = (second(0), second(1));
    let [l, ix, iy] = landed[i];
    let iz = l - own[0];
    let (gx, gy) = (ix - own[1], iy - own[2]);
    // Both terms are normalised so a high-contrast pixel does not shout down a
    // low-contrast one (the paper's J̄ tensors).
    let psi_i = 0.5 * VR_SIGMA / (ix * ix + iy * iy + VR_ZETA2) / (iz * iz + VR_EPS2).sqrt();
    let bend = xx * xx + yx * yx + (xy * xy + yy * yy) + VR_ZETA2;
    let psi_g = 0.5 * VR_GAMMA / bend / (gx * gx + gy * gy + VR_EPS2).sqrt();
    let a = [
        psi_i * ix * ix + psi_g * (xx * xx + yx * yx),
        psi_i * ix * iy + psi_g * (xx * xy + yx * yy),
        psi_i * iy * iy + psi_g * (xy * xy + yy * yy),
    ];
    let b = [
        a[0] * flow[0] + a[1] * flow[1] - psi_i * iz * ix - psi_g * (xx * gx + yx * gy),
        a[1] * flow[0] + a[2] * flow[1] - psi_i * iz * iy - psi_g * (xy * gx + yy * gy),
    ];
    Equations {
        a,
        b,
        ties: [0.0; 4],
    }
}

fn pick(a: &Gray, b: &Gray, u: &[f32], v: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (w, h) = (a.w as i32, a.h as i32);
    let index = |x: i32, y: i32| y as usize * a.w + x as usize;
    let misfit = |x: i32, y: i32, f: (f32, f32)| {
        let c = a.data[index(x, y)];
        let (mut sum, mut wsum) = (0f32, 0f32);
        for oy in -2..=2 {
            for ox in -2..=2 {
                let (qx, qy) = ((x + ox).clamp(0, w - 1), (y + oy).clamp(0, h - 1));
                let t = a.data[index(qx, qy)];
                let d = t - c;
                let wgt = (-(d * d) / PICK_SIGMA2).exp();
                let (px, py) = (qx as f32 + f.0, qy as f32 + f.1);
                let away = px.min(py) < -0.5 || px > w as f32 - 0.5 || py > h as f32 - 0.5;
                let r = match away {
                    true => PICK_CAP,
                    false => (b.sample(px, py) - t).abs(),
                };
                sum += wgt * r.min(PICK_CAP);
                wsum += wgt;
            }
        }
        sum / wsum
    };
    let alone = |x: i32, y: i32, f: (f32, f32)| {
        let c = a.data[index(x, y)];
        let (mut sum, mut wsum) = (0f32, 0f32);
        for n in 0..9 {
            let q = index(
                (x + n % 3 - 1).clamp(0, w - 1),
                (y + n / 3 - 1).clamp(0, h - 1),
            );
            let d = a.data[q] - c;
            let wgt = (-(d * d) / PICK_SIGMA2).exp();
            let (gx, gy) = (u[q] - f.0, v[q] - f.1);
            sum += wgt * (gx * gx + gy * gy).sqrt().min(1.0);
            wsum += wgt;
        }
        sum / wsum
    };
    let apart = |f: (f32, f32), g: (f32, f32)| (f.0 - g.0).abs().max((f.1 - g.1).abs());
    let mut out = vec![(0f32, 0f32); u.len()];
    crate::rows::rows(&mut out, a.w, |y, row| {
        for (x, to) in row.iter_mut().enumerate() {
            let i = y * a.w + x;
            let (x, y) = (x as i32, y as i32);
            let own = (u[i], v[i]);
            let mut best = own;
            let mut least = None;
            let mut fit = 0.0;
            for n in 0..16 {
                let k = n % 8 + i32::from(n % 8 >= 4);
                let (reach, enough) = match n < 8 {
                    true => (PICK_REACH[0], PICK_NEAR),
                    false => (PICK_REACH[1], PICK_NEAR_FAR),
                };
                let (qx, qy) = (x + (k % 3 - 1) * reach, y + (k / 3 - 1) * reach);
                if qx < 0 || qy < 0 || qx >= w || qy >= h {
                    continue;
                }
                let q = index(qx, qy);
                let f = (u[q], v[q]);
                if apart(f, own) < enough || apart(f, best) < PICK_NEAR {
                    continue;
                }
                let to_beat = *least.get_or_insert_with(|| {
                    fit = misfit(x, y, own);
                    (fit + PICK_ALONE * alone(x, y, own)) * PICK_GAIN - PICK_FLOOR
                });
                let miss = misfit(x, y, f);
                let m = miss + PICK_ALONE * alone(x, y, f);
                if m < to_beat && miss < fit {
                    least = Some(m);
                    best = f;
                }
            }
            *to = best;
        }
    });
    out.into_iter().unzip()
}

/// Build the pyramid: L0 is the input, then box-downsample ×2 until the next
/// level would drop under `min_level_dim` in either dimension (Vector detail
/// sets the floor — see [`FlowSettings`]).
pub(crate) fn build_pyramid_to(g: &Gray, min_level_dim: usize) -> Vec<Gray> {
    let mut p = vec![g.clone()];
    loop {
        let last = &p[p.len() - 1];
        if (last.w / 2).max(1).min((last.h / 2).max(1)) < min_level_dim {
            break;
        }
        let next = downsample(last);
        p.push(next);
    }
    p
}

/// Coarse-to-fine DIS over prebuilt pyramids (`grads` are `pa`'s Sobel fields
/// per level — the template side).
pub(super) fn flow_core(
    pa: &[Gray],
    pb: &[Gray],
    grads: &[(Vec<f32>, Vec<f32>)],
    set: &FlowSettings,
) -> FlowField {
    let (w0, h0) = (pa[0].w, pa[0].h);
    if w0 < PATCH || h0 < PATCH {
        return FlowField::zeroed(w0, h0);
    }
    let levels = pa.len();
    let top = &pa[levels - 1];
    let mut du = vec![0f32; top.w * top.h];
    let mut dv = vec![0f32; top.w * top.h];
    let mut valid = vec![0u8; top.w * top.h];
    let (mut pw, mut ph) = (top.w, top.h);
    for lvl in (0..levels).rev() {
        let (a, b) = (&pa[lvl], &pb[lvl]);
        if a.w != pw || a.h != ph {
            du = upsample_flow(&du, pw, ph, a.w, a.h);
            dv = upsample_flow(&dv, pw, ph, a.w, a.h);
        }
        let (gx, gy) = (&grads[lvl].0, &grads[lvl].1);
        let patches = inverse_search(a, b, gx, gy, &du, &dv, set.iterations);
        let (tu, tv, tvalid) = densify(a, b, &patches, &du, &dv);
        let (su, sv) = smooth(a, &tu, &tv, set.flow_sigma2());
        if set.refine_iters > 0 {
            // DIS part three, with a round more for each finer level as the
            // paper has it, up to the few these sweeps need.
            let outer = set.refine_iters as usize * (levels - lvl).min(VR_ROUNDS);
            let (ru, rv, rvalid) = refine(a, b, &su, &sv, outer, lvl == 0);
            du = ru;
            dv = rv;
            valid = rvalid;
        } else {
            du = su;
            dv = sv;
            valid = tvalid;
        }
        pw = a.w;
        ph = a.h;
    }
    FlowField {
        w: w0,
        h: h0,
        u: du,
        v: dv,
        valid,
    }
}
