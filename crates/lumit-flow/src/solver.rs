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
    sobel_slice(&g.data, g.w, g.h)
}

/// [`sobel`] on a bare scalar plane, so a caller holding plain `Vec<f32>`s
/// (the refine loop's warped gradients) need not clone them into a `Gray`.
pub(crate) fn sobel_slice(data: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let mut gx = vec![0f32; w * h];
    let mut gy = vec![0f32; w * h];
    let at = |x: usize, y: usize| data[y * w + x];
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
            for dy in 0..PATCH {
                for dx in 0..PATCH {
                    let i = (y0 + dy) * w + (x0 + dx);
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
                let mut ssd = 0f32;
                for dy in 0..PATCH {
                    for dx in 0..PATCH {
                        let i = (y0 + dy) * w + (x0 + dx);
                        let e = a.data[i] - b.sample((x0 + dx) as f32 + cu, (y0 + dy) as f32 + cv);
                        ssd += e * e;
                    }
                }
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
                    let (mut r1, mut r2, mut cost) = (0f32, 0f32, 0f32);
                    for dy in 0..PATCH {
                        for dx in 0..PATCH {
                            let i = (y0 + dy) * w + (x0 + dx);
                            let e =
                                a.data[i] - b.sample((x0 + dx) as f32 + u, (y0 + dy) as f32 + v);
                            r1 += gx[i] * e;
                            r2 += gy[i] * e;
                            cost += e * e;
                        }
                    }
                    if cost >= best {
                        u = bu;
                        v = bv;
                        break;
                    }
                    best = cost;
                    bu = u;
                    bv = v;
                    let du = (h22 * r1 - h12 * r2) / det;
                    let dv = (h11 * r2 - h12 * r1) / det;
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
/// slightly (the "over-relaxation" in SOR) because that converges in a handful
/// of passes rather than dozens.
///
/// Returns the refined flow and a per-pixel validity: after this pass every
/// pixel *has* an answer, so validity means "the residual says this answer is
/// right", not "somebody found one".
fn refine(
    a: &Gray,
    b: &Gray,
    u_in: &[f32],
    v_in: &[f32],
    outer: usize,
    finest: bool,
) -> (Vec<f32>, Vec<f32>, Vec<u8>) {
    let (w, h) = (a.w, a.h);
    let n = w * h;
    let (mut u, mut v) = (u_in.to_vec(), v_in.to_vec());
    if w < 3 || h < 3 {
        return (u, v, vec![0; n]);
    }
    let (ax, ay) = sobel(a);
    // B's gradients once, not once per outer iteration: the frame never
    // changes inside the loop, only where it is sampled.
    let (bx, by) = sobel(b);
    let idx = |x: usize, y: usize| y * w + x;

    for _ in 0..outer {
        // Warp B by the current flow and take its gradients there. The system
        // below solves for the *increment* (du, dv) around this linearisation,
        // which is what makes one sweep of a non-linear problem legitimate.
        let mut bw = vec![0f32; n];
        let mut bwx = vec![0f32; n];
        let mut bwy = vec![0f32; n];
        for y in 0..h {
            for x in 0..w {
                let i = idx(x, y);
                let (sx, sy) = (x as f32 + u[i], y as f32 + v[i]);
                bw[i] = b.sample(sx, sy);
                bwx[i] = sample_scalar(&bx, w, h, sx, sy);
                bwy[i] = sample_scalar(&by, w, h, sx, sy);
            }
        }
        let mut du = vec![0f32; n];
        let mut dv = vec![0f32; n];
        let (bwxx, bwxy) = sobel_slice(&bwx, w, h);
        let (bwyx, bwyy) = sobel_slice(&bwy, w, h);
        // Red–black (checkerboard) sweeps rather than plain raster order.
        //
        // SOR wants each pixel to use its neighbours' *just-updated* values,
        // which in raster order makes the sweep strictly sequential — every
        // pixel waits for the one before it. On a checkerboard the four
        // neighbours of any red pixel are all black, so a whole colour updates
        // at once with no pixel reading another pixel of its own colour: the
        // same algorithm, reordered into something a GPU can run a million
        // threads of. The oracle is written this way so the WGSL can mirror it
        // exactly and the 1e-3 parity contract still means something —
        // a sequential oracle would have condemned the shader to disagree with
        // it by construction.
        for _ in 0..VR_SOR {
            for colour in 0..2usize {
                for y in 0..h {
                    for x in 0..w {
                        if (x + y) % 2 != colour {
                            continue;
                        }
                        let i = idx(x, y);
                        // Intensity constancy: Iz + Ix·du + Iy·dv ≈ 0.
                        let iz = bw[i] - a.data[i];
                        let (ix, iy) = (bwx[i], bwy[i]);
                        let e_i = iz + ix * du[i] + iy * dv[i];
                        // Normalised so a high-contrast pixel does not shout down a
                        // low-contrast one (the paper's J̄ tensors).
                        let n_i = 1.0 / (ix * ix + iy * iy + VR_ZETA2);
                        let psi_i = VR_SIGMA * n_i / (2.0 * (e_i * e_i + VR_EPS2).sqrt());

                        let gzx = bwx[i] - ax[i];
                        let gzy = bwy[i] - ay[i];
                        let e_gx = gzx + bwxx[i] * du[i] + bwxy[i] * dv[i];
                        let e_gy = gzy + bwyx[i] * du[i] + bwyy[i] * dv[i];
                        let n_g = 1.0
                            / (bwxx[i] * bwxx[i]
                                + bwxy[i] * bwxy[i]
                                + bwyx[i] * bwyx[i]
                                + bwyy[i] * bwyy[i]
                                + VR_ZETA2);
                        let psi_g =
                            VR_GAMMA * n_g / (2.0 * (e_gx * e_gx + e_gy * e_gy + VR_EPS2).sqrt());

                        // Data system: A·[du dv]ᵀ = b.
                        let a11 = psi_i * ix * ix + psi_g * (bwxx[i] * bwxx[i] + bwyx[i] * bwyx[i]);
                        let a12 = psi_i * ix * iy + psi_g * (bwxx[i] * bwxy[i] + bwyx[i] * bwyy[i]);
                        let a22 = psi_i * iy * iy + psi_g * (bwxy[i] * bwxy[i] + bwyy[i] * bwyy[i]);
                        let b1 = -(psi_i * ix * iz + psi_g * (bwxx[i] * gzx + bwyx[i] * gzy));
                        let b2 = -(psi_i * iy * iz + psi_g * (bwxy[i] * gzx + bwyy[i] * gzy));

                        // Smoothness: pull toward the neighbours' *total* flow, each
                        // neighbour weighted by how smooth the field already is
                        // across that edge. A strong flow discontinuity earns a low
                        // weight, so a motion boundary survives instead of being
                        // averaged away.
                        let (mut s_acc_u, mut s_acc_v, mut s_wsum) = (0f32, 0f32, 0f32);
                        for (nx, ny) in [
                            (x.wrapping_sub(1), y),
                            (x + 1, y),
                            (x, y.wrapping_sub(1)),
                            (x, y + 1),
                        ] {
                            if nx >= w || ny >= h {
                                continue; // outside: no neighbour, no pull
                            }
                            let j = idx(nx, ny);
                            let (dux, dvy) =
                                (u[j] + du[j] - u[i] - du[i], v[j] + dv[j] - v[i] - dv[i]);
                            let wgt = VR_ALPHA / (2.0 * (dux * dux + dvy * dvy + VR_EPS2).sqrt());
                            s_wsum += wgt;
                            s_acc_u += wgt * (u[j] + du[j] - u[i]);
                            s_acc_v += wgt * (v[j] + dv[j] - v[i]);
                        }

                        // One SOR step per component, each using the other's current
                        // value (Gauss–Seidel), over-relaxed by ω.
                        let den_u = a11 + s_wsum;
                        if den_u > 1e-12 {
                            let target = (b1 - a12 * dv[i] + s_acc_u) / den_u;
                            du[i] += VR_OMEGA * (target - du[i]);
                        }
                        let den_v = a22 + s_wsum;
                        if den_v > 1e-12 {
                            let target = (b2 - a12 * du[i] + s_acc_v) / den_v;
                            dv[i] += VR_OMEGA * (target - dv[i]);
                        }
                    }
                }
            }
        }
        for i in 0..n {
            u[i] += du[i];
            v[i] += dv[i];
        }
    }

    let (u, v) = match finest {
        true => pick(a, b, &u, &v),
        false => (u, v),
    };

    // Validity from the residual of the *refined* field, forgiven in
    // proportion to how much contrast is there to be wrong about.
    let mut valid = vec![0u8; n];
    for y in 0..h {
        for x in 0..w {
            let i = idx(x, y);
            let r = b.sample(x as f32 + u[i], y as f32 + v[i]) - a.data[i];
            let contrast = (ax[i] * ax[i] + ay[i] * ay[i]).sqrt();
            valid[i] = u8::from(r.abs() <= VR_RESIDUAL_FLOOR + VR_RESIDUAL_REL * contrast);
        }
    }
    (u, v, valid)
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
    let near = |f: (f32, f32), g: (f32, f32)| (f.0 - g.0).abs().max((f.1 - g.1).abs()) < PICK_NEAR;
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
                let reach = PICK_REACH[usize::from(n >= 8)];
                let (qx, qy) = (x + (k % 3 - 1) * reach, y + (k / 3 - 1) * reach);
                if qx < 0 || qy < 0 || qx >= w || qy >= h {
                    continue;
                }
                let q = index(qx, qy);
                let f = (u[q], v[q]);
                if near(f, own) || near(f, best) {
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
            // DIS part three. The paper runs more fixed-point
            // iterations at finer scales — θ_vo = 1·(s+1), s counting down from
            // the coarsest — because that is where the field has the most detail
            // left to resolve and the most room to be wrong.
            let scale_from_coarse = levels - lvl;
            let outer = set.refine_iters as usize * scale_from_coarse;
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
