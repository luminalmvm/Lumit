//! Optical flow and frame synthesis (docs/impl/optical-flow.md). This file is
//! the CPU DIS implementation — the deterministic oracle the WGSL
//! backend must match within 1e-3 — plus the shared synthesis code and the
//! backend-choosing `FlowEngine` that callers use.
//!
//! In plain terms: given two frames A and B, we work out how every pixel moved
//! from one to the other (the *flow*), then paint a brand-new frame that sits
//! part-way between them — A and B each dragged along their motion to where
//! they'd be at that moment, then blended. That's what smooth slow motion is:
//! frames that were never filmed, invented from the motion between real ones.
//!
//! The algorithm is DIS — Dense Inverse Search (Kroeger et al., ECCV 2016) —
//! exactly as pinned in the impl note: a coarse-to-fine pyramid; at each level
//! small 8×8 patches each hunt for where they went (the "inverse search",
//! a handful of Newton steps per patch); every pixel then averages the
//! patches covering it, trusting each patch by how well it photometrically
//! matches (that weighting is what keeps edges crisp); finally one edge-aware
//! blur tidies the field. Occlusion — pixels visible in only one frame —
//! is found by checking the two flow directions against each other, and the
//! synthesis step falls back to a plain crossfade wherever both frames lost
//! sight of a pixel (the documented graceful degradation).

pub mod between;
mod card;
pub mod chain;
pub mod gpu;
pub mod onto;
mod rows;

pub(crate) const PATCH: usize = 8;
pub(crate) const STRIDE: usize = 4;
pub(crate) const MAX_ITERS: usize = 12;
/// Convergence: stop when |Δu| < 0.02 px (squared here).
pub(crate) const CONV2: f32 = 0.02 * 0.02;
/// Hessian determinant floor — below this the patch is textureless (§1).
pub(crate) const DET_MIN: f32 = 1e-6;
/// A patch whose final matching cost stays above this fraction of its own
/// variance never actually found its content in the other frame — it is
/// straddling a motion boundary or occluded. Contrast-relative, so it means
/// the same thing at every pyramid level.
pub(crate) const COST_VAR_RATIO: f32 = 0.25;
/// Absolute cost allowance under the same test: sub-pixel convergence and
/// bilinear interpolation leave ~0.03 residual per pixel even on a perfect
/// match, and low-contrast patches must not fail on that noise.
pub(crate) const COST_FLOOR: f32 = 0.05;
/// Densification / smoothing photometric sigma, in encoded luma (§1: σ ≈ 0.08).
pub(crate) const SIGMA2: f32 = 0.08 * 0.08;
/// Flow-range sigma (squared, px²) in the smoothing bilateral: vectors more
/// than a couple of pixels apart belong to different motions and must not mix.
pub(crate) const FLOW_SIGMA2: f32 = 1.0;
/// Pyramid floor: stop when the next level would drop under ~24 px. Any
/// smaller and the 8×8 patches are frame-scale — every patch straddles every
/// motion boundary, and whole strips of the coarsest field start as garbage
/// that finer levels can't always heal (measured in the §6.1 occlusion test).
pub(crate) const MIN_LEVEL_DIM: usize = 24;
pub(crate) const OCC_ABS: f32 = 1.5;
pub(crate) const OCC_REL: f32 = 0.05;
const SYNTH_EPS: f32 = 1e-4;
/// How much confidence a pixel keeps when the flow does not explain it but the
/// two directions still agree (FX-19). Not zero: a hard cut-off is exactly the
/// visible seam that decision existed to remove.
const VALID_DIM: f32 = 0.4;

// --- Variational refinement (impl note §1 step 4) ---------------------------
// The paper's weights, unchanged: intensity constancy, gradient constancy,
// smoothness. Gradient constancy is weighted as heavily as smoothness because
// it is the term that survives a brightness change — a muzzle flash is a step
// in intensity across a moving frame, which plain intensity constancy reads as
// motion everywhere.
/// Intensity-constancy weight σ (Kroeger et al., §3.3).
pub(crate) const VR_SIGMA: f32 = 5.0;
pub(crate) const VR_GAMMA: f32 = 10.0;
pub(crate) const VR_ALPHA: f32 = 10.0;
/// Robust penaliser floor: Ψ(a²) = √(a² + ε²).
pub(crate) const VR_EPS2: f32 = 0.001 * 0.001;
/// Successive over-relaxation factor. Above 1 the sweep overshoots on purpose,
/// which is what makes it converge in a handful of passes instead of dozens;
/// 1.6 is the usual choice for this class of system and is stable here.
pub(crate) const VR_OMEGA: f32 = 1.6;
/// SOR sweeps per fixed-point iteration (the paper's θ_vi = 5).
pub(crate) const VR_SOR: usize = 5;
/// Normalisation floor for the motion tensors, so a flat region divides by its
/// own noise rather than by zero.
pub(crate) const VR_ZETA2: f32 = 0.1 * 0.1;
/// After refinement, a pixel whose residual exceeds its allowance is not
/// explained by the flow it was given. Replaces "no patch covered me" as the
/// meaning of invalid: a refined field has an answer everywhere, so the
/// honest question is whether the answer is right, not whether one was found.
///
/// The allowance is **relative to local contrast**, not a flat number. A busy
/// region leaves a larger residual than a flat one *even when the flow is
/// exactly right* — a half-pixel error across a strong edge moves the value far
/// more than the same error across a wall — so a single absolute threshold
/// calls detailed footage invalid and flat footage valid regardless of whether
/// either is correct. That is not a hypothetical: shipping one cost Fast motion
/// blur most of its picture, because `confidence` zeroes on invalid and a fast
/// camera move over detailed geometry failed the test nearly everywhere.
pub(crate) const VR_RESIDUAL_FLOOR: f32 = 0.12;
/// How much of the local gradient magnitude to forgive on top of the floor.
/// Generous on purpose: this decides whether a vector is *usable*, and the
/// forward–backward test in §2 is the sharper instrument for whether it is
/// right.
pub(crate) const VR_RESIDUAL_REL: f32 = 3.0;
pub(crate) const PICK_NEAR: f32 = 0.25;
pub(crate) const PICK_SIGMA2: f32 = 0.0025;
pub(crate) const PICK_CAP: f32 = 0.03;
pub(crate) const PICK_GAIN: f32 = 0.9;
pub(crate) const PICK_FLOOR: f32 = 0.0005;
pub(crate) const PICK_ALONE: f32 = 0.015;
pub(crate) const PICK_REACH: [i32; 2] = [2, 8];

/// A single-channel image in 0..1 (encoded luma), row-major.
#[derive(Clone)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
}

impl Gray {
    fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.w + x]
    }

    /// Bilinear sample with edge clamp.
    fn sample(&self, x: f32, y: f32) -> f32 {
        sample_scalar(&self.data, self.w, self.h, x, y)
    }
}

/// A dense flow field: `(u, v)` per pixel, in pixels, such that `A(x) ≈
/// B(x + (u, v))` — the displacement of the pixel at `x` from A to B.
/// `valid` marks pixels whose flow came from at least one photometrically
/// trusted patch (0 = textureless or mismatched everywhere; treat as suspect).
#[derive(Clone)]
pub struct FlowField {
    pub w: usize,
    pub h: usize,
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    pub valid: Vec<u8>,
}

impl FlowField {
    /// An all-zero, all-invalid field (the degenerate answer for tiny images).
    fn zeroed(w: usize, h: usize) -> Self {
        FlowField {
            w,
            h,
            u: vec![0.0; w * h],
            v: vec![0.0; w * h],
            valid: vec![0; w * h],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OcclusionMode {
    /// Take only the frame the pixel is visible in.
    #[default]
    VisibleOnly,
    /// Weight both anyway: ghosting instead of holes when the mask is wrong.
    Blend,
}

/// What shows where confidence is too low to synthesise (docs/08 §3.1
/// "Fallback"). Flow failure degrades to a picture, never to garbage.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Fallback {
    /// Crossfade the two frames — soft, identical to the Blend policy.
    #[default]
    Blend,
    /// Show the nearer source frame — crisp, no ghosted double image.
    Nearest,
}

/// Every knob the flow engine takes (docs/08 §3.1).
///
/// `lumit-flow` is an engine crate and knows nothing of the document, so this
/// is the plain-numbers form its caller translates `FlowParams` into — the same
/// split the effect ops use. Defaults match `FlowParams::default`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FlowSettings {
    /// Divide the source dimensions by this before measuring: 1 native (the
    /// default), 2 half, 4 quarter. Never derived from the preview scale —
    /// flow measured on a shrunk decode is a different measurement.
    pub divisor: u32,
    /// Inverse-search iterations per patch per level ("Vector detail").
    pub iterations: u32,
    pub min_level_dim: u32,
    /// Regularisation, 0–100 ("Smoothness"): scales the flow-range sigma of the
    /// edge-aware smoothing pass, so high means fewer tears and a gloopier
    /// field, low means crisper motion boundaries.
    pub smoothness: f32,
    pub occlusion: OcclusionMode,
    pub fallback: Fallback,
    /// Bias static, well-textured regions toward pure blending (docs/08 §3.1
    /// step 5) — what stops a game HUD smearing across the frame.
    pub hud_guard: bool,
    /// Variational-refinement fixed-point iterations per pyramid level, scaled
    /// by depth (the paper's θ_vo base). `0` disables the third part of DIS
    /// entirely — which is what Lumit shipped before refinement landed, and
    /// what the A/B test measures against. Vector detail sets it.
    pub refine_iters: u32,
}

impl Default for FlowSettings {
    fn default() -> Self {
        Self {
            divisor: 1,
            iterations: MAX_ITERS as u32,
            min_level_dim: MIN_LEVEL_DIM as u32,
            smoothness: 50.0,
            occlusion: OcclusionMode::VisibleOnly,
            fallback: Fallback::Blend,
            hud_guard: true,
            refine_iters: 1,
        }
    }
}

impl FlowSettings {
    /// The flow-range sigma² the smoothing bilateral uses, from `smoothness`.
    ///
    /// Smoothness is a 0–100 dial; the thing it actually moves is how far apart
    /// two vectors may be and still average together. At 50 it is the tuned
    /// [`FLOW_SIGMA2`] the analytic tests were fitted against, so the default
    /// behaves exactly as it did before the dial existed. It scales
    /// quadratically — the sigma is a squared distance — over a 4× span each
    /// way, which is the range where the difference is visible without either
    /// end degenerating (0 would refuse to smooth at all, 100 would average
    /// across any motion boundary).
    pub fn flow_sigma2(&self) -> f32 {
        let s = (self.smoothness / 50.0).clamp(0.25, 2.0);
        FLOW_SIGMA2 * s * s
    }

    /// Working dimensions for a source of `w × h`.
    ///
    /// A source too small to divide stays whole: halving an already-tiny frame
    /// starves the pyramid, and a frame under one patch cannot be searched at
    /// all (`flow` degrades to a zero field there).
    pub fn working_size(&self, w: usize, h: usize) -> (usize, usize) {
        let d = self.divisor.max(1) as usize;
        if d == 1 || w.min(h) < PATCH * d * 2 {
            (w, h)
        } else {
            (w / d, h / d)
        }
    }
}

/// BT.709 luma of sRGB-encoded RGBA bytes, in 0..1 (correlation happens on
/// perceptual/encoded values — docs/impl/optical-flow.md §1).
pub fn to_gray(rgba: &[u8], w: usize, h: usize) -> Gray {
    let mut data = vec![0f32; w * h];
    for (i, px) in data.iter_mut().enumerate() {
        let base = i * 4;
        if base + 2 < rgba.len() {
            let r = f32::from(rgba[base]);
            let g = f32::from(rgba[base + 1]);
            let b = f32::from(rgba[base + 2]);
            *px = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
        }
    }
    Gray { w, h, data }
}

/// [`to_gray`] over whichever width [`Texel`] describes.
///
/// The 0..1 range is kept for the eight-bit case exactly as it was. A float
/// frame is scene-linear and may run above white, and the HUD guard's own
/// gradient measure works on differences, so nothing is clamped on the way in.
pub fn to_gray_as<T: Texel>(rgba: &[u8], w: usize, h: usize) -> Gray {
    rows::to_gray_as::<T>(rgba, w, h)
}

mod solver;
use solver::*;

pub fn flow_with(a: &Gray, b: &Gray, set: &FlowSettings) -> FlowField {
    if a.w < PATCH || a.h < PATCH || a.w != b.w || a.h != b.h {
        return FlowField::zeroed(a.w, a.h);
    }
    let floor = set.min_level_dim.max(PATCH as u32) as usize;
    let pa = build_pyramid_to(a, floor);
    let pb = build_pyramid_to(b, floor);
    let grads: Vec<(Vec<f32>, Vec<f32>)> = pa.iter().map(sobel).collect();
    flow_core(&pa, &pb, &grads, set)
}

/// Both directions at once (A→B, B→A), sharing the pyramids — the impl note's
/// "reuse everything; it is 2× cost".
pub fn flow_pair_with(a: &Gray, b: &Gray, set: &FlowSettings) -> (FlowField, FlowField) {
    if a.w < PATCH || a.h < PATCH || a.w != b.w || a.h != b.h {
        return (FlowField::zeroed(a.w, a.h), FlowField::zeroed(b.w, b.h));
    }
    let floor = set.min_level_dim.max(PATCH as u32) as usize;
    let pa = build_pyramid_to(a, floor);
    let pb = build_pyramid_to(b, floor);
    let ga: Vec<(Vec<f32>, Vec<f32>)> = pa.iter().map(sobel).collect();
    let gb: Vec<(Vec<f32>, Vec<f32>)> = pb.iter().map(sobel).collect();
    (flow_core(&pa, &pb, &ga, set), flow_core(&pb, &pa, &gb, set))
}

/// Forward–backward occlusion mask (impl note §2), on `f`'s pixel grid:
/// 1 where the pixel has no consistent match in the other frame (it got
/// covered, or its flow was untrustworthy). Dilated by one pixel, as the
/// consistency test under-detects at exact boundaries.
pub fn occlusion(f: &FlowField, g: &FlowField) -> Vec<u8> {
    dilate3(&occlusion_raw(f, g), f.w, f.h)
}

/// The §2 consistency test itself, before the safety dilation (the §6.1
/// accuracy test measures this; synthesis uses the dilated form).
fn occlusion_raw(f: &FlowField, g: &FlowField) -> Vec<u8> {
    let (w, h) = (f.w, f.h);
    let n = w * h;
    if g.w != w || g.h != h || f.u.len() != n || g.u.len() != n {
        return vec![0; n]; // mismatched fields: claim nothing
    }
    let mut raw = vec![0u8; n];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if f.valid[i] == 0 {
                raw[i] = 1;
                continue;
            }
            let (fu, fv) = (f.u[i], f.v[i]);
            let gu = sample_scalar(&g.u, w, h, x as f32 + fu, y as f32 + fv);
            let gv = sample_scalar(&g.v, w, h, x as f32 + fu, y as f32 + fv);
            let cn = ((fu + gu) * (fu + gu) + (fv + gv) * (fv + gv)).sqrt();
            let fn_ = (fu * fu + fv * fv).sqrt();
            let gn = (gu * gu + gv * gv).sqrt();
            let thr = (OCC_REL * (fn_ + gn)).max(OCC_ABS);
            raw[i] = u8::from(cn > thr);
        }
    }
    raw
}

/// A smooth per-pixel **confidence** in 0..1 for the forward flow `f` measured
/// against its backward twin `g` (docs/08 §3.2, FX-19): 1 where the two agree
/// (a trustworthy vector), tapering to 0 where they disagree — occlusion, a
/// motion boundary, or textureless drift. The *smooth* cousin of the binary
/// [`occlusion`] mask, with **no hard threshold**: Motion blur scales each
/// pixel's streak length by this, so unreliable regions fade toward unblurred
/// gradually instead of leaving a hard cut. The raw consistency (1 at a perfect
/// match, ramping linearly to 0 at the same rel/abs mismatch the binary test
/// cuts at, an invalid patch fully suspect) is then 3×3 box-blurred, so the
/// falloff widens by a pixel and has no seam. Deterministic and side-effect
/// free, so preview and export derive the identical field. A
/// mismatched-size `g` returns all-1 (claim nothing suspect — degrade to the
/// plain smear, never a fault).
pub fn confidence(f: &FlowField, g: &FlowField) -> Vec<f32> {
    rows::blur3(&agreement(f, g), f.w, f.h)
}

/// [`confidence`] before its blur: each pixel's own agreement between the two
/// fields, exactly 0 where its vector fails the consistency test. The blur
/// lends a pixel some of its neighbours' trust, which is right for tapering a
/// streak and wrong for weighting a vector, since the pixel keeps its own bad
/// vector while gaining the trust. [`borrow_uncertain`] reads this one.
#[must_use]
pub fn agreement(f: &FlowField, g: &FlowField) -> Vec<f32> {
    rows::agreement(f, g)
}

/// `f` with every uncertain vector replaced by the motion of the nearest
/// pixels the measurement is confident about, ready for synthesis. Each pixel
/// blends its own vector with that borrowed one by its [`agreement`] with `g`,
/// the way Motion blur steers an uncertain pixel (docs/impl/optical-flow.md
/// §4.7), so a confident pixel keeps its vector to the bit and a pixel nothing
/// explains takes the borrowed one whole. The agreement rather than the
/// blurred [`confidence`], because a bad vector must weigh nothing at all.
///
/// The borrowed motion is the confidence-weighted average of the confident
/// pixels round about, nearer ones counting for more: a push-pull pyramid,
/// where each level averages the level below with confidence as the weight and
/// a pixel short of confidence takes the rest from the level above. It is not
/// the tile's longest vector the blur borrows, and deliberately. A still thing
/// in front of a moving background, a rifle scope in a game capture, say,
/// shares its tiles with the background, so the tile's dominant motion is the
/// background's and its featureless inside would be warped along with the
/// wall behind it. Its nearest confident pixels are its own rim, which stands
/// still, which is the right answer. A streak can afford to be short and
/// roughly directed, but a warp has to land a pixel where its neighbours
/// land, or the seam is a tear.
///
/// Why synthesis needs it: a pixel whose vector the measurement does not trust
/// used to be warped along that vector anyway, and a wild vector drops the
/// pixel somewhere unrelated. Every pixel comes back valid, so the consistency
/// test in synthesis judges the borrowed vector on its merits rather than
/// writing the patch off unseen. A CPU pass over the field, so a caller that
/// draws many moments from one pair keeps the result beside the pair.
#[must_use]
pub fn borrow_uncertain(f: &FlowField, g: &FlowField) -> FlowField {
    let (w, h) = (f.w, f.h);
    let n = w * h;
    if n == 0 || f.u.len() != n || f.v.len() != n {
        return f.clone();
    }
    let conf = agreement(f, g);
    // Push: each level is the confidence-weighted average of the one below,
    // carried premultiplied as (u * c, v * c, c) so the weights ride along.
    let weighted = |i: usize| {
        let c = conf[i].clamp(0.0, 1.0);
        [f.u[i] * c, f.v[i] * c, c]
    };
    let first = if n == 1 {
        vec![weighted(0)]
    } else {
        Vec::new()
    };
    let mut levels = vec![(w, h, first)];
    while let Some(&(lw, lh, _)) = levels.last().filter(|(lw, lh, _)| *lw > 1 || *lh > 1) {
        let src = &levels[levels.len() - 1].2;
        let (nw, nh) = (lw.div_ceil(2), lh.div_ceil(2));
        let mut next = vec![[0.0f32; 3]; nw * nh];
        rows::rows(&mut next, nw, |cy, row| {
            for (cx, cell) in row.iter_mut().enumerate() {
                let mut sum = [0.0f32; 3];
                let mut count = 0.0f32;
                for y in (cy * 2)..((cy * 2) + 2).min(lh) {
                    for x in (cx * 2)..((cx * 2) + 2).min(lw) {
                        let i = y * lw + x;
                        let s = if src.is_empty() { weighted(i) } else { src[i] };
                        sum = [sum[0] + s[0], sum[1] + s[1], sum[2] + s[2]];
                        count += 1.0;
                    }
                }
                *cell = [sum[0] / count, sum[1] / count, sum[2] / count];
            }
        });
        levels.push((nw, nh, next));
    }
    // Pull: from the coarsest level down, a pixel takes its own average by
    // however much confidence it has and the rest from the level above, read
    // bilinearly between that level's cell centres.
    let normalised = |s: [f32; 3]| {
        if s[2] > 0.0 {
            [s[0] / s[2], s[1] / s[2]]
        } else {
            [0.0, 0.0]
        }
    };
    let top = levels.len() - 1;
    let mut coarse: Vec<[f32; 2]> = levels[top].2.iter().map(|&s| normalised(s)).collect();
    let (mut cw, mut ch) = (levels[top].0, levels[top].1);
    for level in (0..top).rev() {
        let (lw, lh, ref cells) = levels[level];
        let vector = |x: usize, y: usize| {
            let fx = ((x as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, cw as f32 - 1.0);
            let fy = ((y as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, ch as f32 - 1.0);
            let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(cw - 1), (y0 + 1).min(ch - 1));
            let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
            let (c00, c10, c01, c11) = (
                coarse[y0 * cw + x0],
                coarse[y0 * cw + x1],
                coarse[y1 * cw + x0],
                coarse[y1 * cw + x1],
            );
            let up = [
                (c00[0] * (1.0 - tx) + c10[0] * tx) * (1.0 - ty)
                    + (c01[0] * (1.0 - tx) + c11[0] * tx) * ty,
                (c00[1] * (1.0 - tx) + c10[1] * tx) * (1.0 - ty)
                    + (c01[1] * (1.0 - tx) + c11[1] * tx) * ty,
            ];
            let i = y * lw + x;
            let s = if level == 0 { weighted(i) } else { cells[i] };
            let own = normalised(s);
            let c = s[2].min(1.0);
            [
                own[0] * c + up[0] * (1.0 - c),
                own[1] * c + up[1] * (1.0 - c),
            ]
        };
        if level == 0 {
            return rows::field(lw, lh, vector);
        }
        let mut cur = vec![[0.0f32; 2]; lw * lh];
        rows::rows(&mut cur, lw, |y, row| {
            for (x, out) in row.iter_mut().enumerate() {
                *out = vector(x, y);
            }
        });
        coarse = cur;
        (cw, ch) = (lw, lh);
    }
    rows::field(w, h, |_, _| coarse[0])
}

/// Speed (px per frame pair) below which a pixel counts as fully static, and
/// above which it counts as fully moving. Between the two the guard tapers.
const HUD_STATIC_LO: f32 = 0.25;
const HUD_STATIC_HI: f32 = 1.0;
/// Local gradient energy (encoded luma per px) below which a region is too
/// smooth to be an overlay, and above which it is definitely drawn detail.
const HUD_TEX_LO: f32 = 0.02;
const HUD_TEX_HI: f32 = 0.08;

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The HUD/overlay guard (docs/08 §3.1 step 5): per-pixel 0..1, how much this
/// pixel should be left to a plain blend instead of being warped.
///
/// # In plain terms
///
/// A game's health bar, killfeed and minimap are painted on *after* the camera
/// moves — they sit still while the whole world slides underneath them. Flow
/// sees a frame where everything moves except a few sharp rectangles, and the
/// motion of the background inevitably bleeds into them: the classic Twixtor
/// artefact where the HUD smears across the screen during a fast turn.
///
/// The tell is a region that is **not moving** but **is full of detail**. A
/// static patch of sky is smooth; a static patch of *text* is not. So the guard
/// looks for near-zero flow sitting on high local gradient, and where it finds
/// both it hands the pixel to a plain crossfade — which for genuinely static
/// content is the correct picture anyway, since A and B agree there.
///
/// Both tests taper rather than switch, and the result is box-blurred, because
/// a hard boundary between "warped" and "not warped" is itself a visible
/// artefact — the thing FX-19 learned the expensive way on motion blur.
pub fn hud_weights(a: &Gray, f: &FlowField) -> Vec<f32> {
    let (w, h) = (a.w, a.h);
    let n = w * h;
    if f.w != w || f.h != h || f.u.len() != n {
        return vec![0.0; n]; // mismatched: guard nothing, never fault
    }
    let (gx, gy) = sobel(a);
    // "Is there detail *near* this pixel", not "is this pixel itself an edge".
    // A gradient is zero inside every stroke of a letter and only spikes at its
    // rim, so a per-pixel test guards the outlines of a HUD and leaves its
    // insides to be smeared — which is the artefact, not the fix. The 3×3 max
    // spreads each piece of evidence over its neighbourhood first.
    let mut tex = vec![0f32; n];
    for y in 0..h {
        for x in 0..w {
            let mut m = 0f32;
            for oy in -1i32..=1 {
                for ox in -1i32..=1 {
                    let qx = (x as i32 + ox).clamp(0, w as i32 - 1) as usize;
                    let qy = (y as i32 + oy).clamp(0, h as i32 - 1) as usize;
                    let q = qy * w + qx;
                    m = m.max((gx[q] * gx[q] + gy[q] * gy[q]).sqrt());
                }
            }
            tex[y * w + x] = m;
        }
    }
    let mut raw = vec![0f32; n];
    for i in 0..n {
        let speed = (f.u[i] * f.u[i] + f.v[i] * f.v[i]).sqrt();
        let stillness = 1.0 - smoothstep(HUD_STATIC_LO, HUD_STATIC_HI, speed);
        if stillness <= 0.0 {
            continue;
        }
        raw[i] = stillness * smoothstep(HUD_TEX_LO, HUD_TEX_HI, tex[i]);
    }
    // Widen by a pixel and remove the seam, exactly as `confidence` does: an
    // overlay's anti-aliased edge is a gradient the per-pixel test reads
    // differently from its interior.
    let mut out = vec![0f32; n];
    for y in 0..h {
        for x in 0..w {
            let (mut acc, mut cnt) = (0f32, 0f32);
            for oy in -1i32..=1 {
                for ox in -1i32..=1 {
                    let qx = (x as i32 + ox).clamp(0, w as i32 - 1) as usize;
                    let qy = (y as i32 + oy).clamp(0, h as i32 - 1) as usize;
                    acc += raw[qy * w + qx];
                    cnt += 1.0;
                }
            }
            out[y * w + x] = acc / cnt;
        }
    }
    out
}

fn dilate3(mask: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut m = 0u8;
            for oy in -1i32..=1 {
                for ox in -1i32..=1 {
                    let qx = (x as i32 + ox).clamp(0, w as i32 - 1) as usize;
                    let qy = (y as i32 + oy).clamp(0, h as i32 - 1) as usize;
                    m = m.max(mask[qy * w + qx]);
                }
            }
            out[y * w + x] = m;
        }
    }
    out
}

/// How wide one frame's samples are, for the synthesis that warps them.
///
/// The synthesis is already arithmetic in `f32` from end to end — the warp,
/// the occlusion weights, the guard, all of it. The only thing that ever
/// depended on a byte was reading a frame in and writing one out, so this is
/// that, and the synthesis itself is written once.
pub trait Texel {
    const BYTES: usize;
    const FULL: f32;
    /// Channel `c` of pixel `i`, in the units the synthesis works in.
    fn get(buf: &[u8], i: usize, c: usize) -> f32;
    fn put(buf: &mut [u8], i: usize, c: usize, v: f32);
}

/// Eight-bit frames, counted 0..255 — what the synthesis has always carried,
/// down to the rounding and the clamp.
pub struct Bytes;

impl Texel for Bytes {
    const BYTES: usize = 4;
    const FULL: f32 = 255.0;
    fn get(buf: &[u8], i: usize, c: usize) -> f32 {
        buf.get(i * 4 + c).map_or(0.0, |v| f32::from(*v))
    }
    fn put(buf: &mut [u8], i: usize, c: usize, v: f32) {
        if let Some(slot) = buf.get_mut(i * 4 + c) {
            *slot = v.round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Scene-linear float frames (`lumit_media::decode::PixelFormat::LinearF32`), counted
/// in their own units — so nothing rounds and nothing clips at white.
pub struct Floats;

impl Texel for Floats {
    const BYTES: usize = 16;
    const FULL: f32 = 1.0;
    fn get(buf: &[u8], i: usize, c: usize) -> f32 {
        let at = (i * 4 + c) * 4;
        buf.get(at..at + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map_or(0.0, f32::from_le_bytes)
    }
    fn put(buf: &mut [u8], i: usize, c: usize, v: f32) {
        let at = (i * 4 + c) * 4;
        if let Some(slot) = buf.get_mut(at..at + 4) {
            slot.copy_from_slice(&v.to_le_bytes());
        }
    }
}

fn weighed<T: Texel>(buf: &[u8], i: usize) -> [f32; 4] {
    let alpha = T::get(buf, i, 3);
    let k = alpha / T::FULL;
    let [r, g, b] = std::array::from_fn(|c| T::get(buf, i, c) * k);
    [r, g, b, alpha]
}

fn put_weighed<T: Texel>(buf: &mut [u8], i: usize, v: [f32; 4]) {
    let k = v[3] / T::FULL;
    let k = if k < 0.999_999 { k.max(1e-6) } else { 1.0 };
    for (c, v) in v.into_iter().enumerate() {
        T::put(buf, i, c, if c < 3 { v / k } else { v });
    }
}

fn sample_texel<T: Texel>(rgba: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    if w == 0 || h == 0 {
        return [0.0; 4];
    }
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let p = |px: usize, py: usize| weighed::<T>(rgba, py * w + px);
    let (tl, tr, bl, br) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
    std::array::from_fn(|c| {
        let a = tl[c] * (1.0 - fx) + tr[c] * fx;
        let b = bl[c] * (1.0 - fx) + br[c] * fx;
        a * (1.0 - fy) + b * fy
    })
}

pub fn crossfade_as<T: Texel>(a: &[u8], b: &[u8], phi: f32) -> Vec<u8> {
    let n = a.len().min(b.len()) / T::BYTES;
    let mut out = vec![0u8; n * T::BYTES];
    for i in 0..n {
        let (la, lb) = (weighed::<T>(a, i), weighed::<T>(b, i));
        let mixed = std::array::from_fn(|c| la[c] * (1.0 - phi) + lb[c] * phi);
        put_weighed::<T>(&mut out, i, mixed);
    }
    out
}

/// Synthesise the frame at phase `phi` ∈ [0,1] between A and B (impl note §3):
/// backward-warp both endpoints along their flow and blend with occlusion-aware
/// weights. `phi` = 0 returns A, 1 returns B, bit-exactly. `fwd` is flow A→B,
/// `bwd` is B→A, both at the frames' full resolution. Where **both** frames
/// lost sight of a pixel, it falls back to a plain crossfade — the documented
/// graceful degradation. `hud` is an optional per-pixel HUD guard weight
/// (from [`hud_weights`], at the frames' own size).
///
/// The three §3.1 knobs land here. **Occlusion handling** chooses whether a
/// pixel that exists in only one frame takes that frame alone or is weighted
/// from both. **Fallback** chooses what shows where *neither* frame can explain
/// the pixel — a crossfade (soft, ghosted) or the nearer frame (crisp, but it
/// jumps). The **HUD guard** overrides both, per pixel, by mixing the whole
/// synthesised result back toward a plain blend wherever the guard fired.
#[allow(clippy::too_many_arguments)]
pub fn synthesize_with(
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    fwd: &FlowField,
    bwd: &FlowField,
    phi: f32,
    set: &FlowSettings,
    hud: Option<&[f32]>,
) -> Vec<u8> {
    synthesize_with_as::<Bytes>(a, b, w, h, fwd, bwd, phi, set, hud)
}

#[allow(clippy::too_many_arguments)]
pub fn synthesize_with_as<T: Texel>(
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    fwd: &FlowField,
    bwd: &FlowField,
    phi: f32,
    set: &FlowSettings,
    hud: Option<&[f32]>,
) -> Vec<u8> {
    if phi <= 0.0 {
        return a.to_vec();
    }
    if phi >= 1.0 {
        return b.to_vec();
    }
    let n = w * h;
    // Anything inconsistent degrades to a crossfade rather than faulting.
    if fwd.w != w
        || fwd.h != h
        || bwd.w != w
        || bwd.h != h
        || fwd.u.len() != n
        || bwd.u.len() != n
        || a.len() < n * T::BYTES
        || b.len() < n * T::BYTES
        || a.len() != b.len()
    {
        return crossfade_as::<T>(a, b, phi);
    }
    // Occlusion masks (§2): occ_a marks A-pixels with no match in B (content
    // that gets covered); occ_b marks B-pixels with no match in A (content
    // that gets revealed).
    let occ_a = occlusion(fwd, bwd);
    let occ_b = occlusion(bwd, fwd);
    let mut out = vec![0u8; n * T::BYTES];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let (xf, yf) = (x as f32, y as f32);
            // One fixed-point iteration toward the flow *at the destination*
            // (§3): sample the field, step along it, sample again.
            let (f0u, f0v) = (fwd.u[i], fwd.v[i]);
            let f1u = sample_scalar(&fwd.u, w, h, xf - phi * f0u, yf - phi * f0v);
            let f1v = sample_scalar(&fwd.v, w, h, xf - phi * f0u, yf - phi * f0v);
            let (b0u, b0v) = (bwd.u[i], bwd.v[i]);
            let b1u = sample_scalar(&bwd.u, w, h, xf - (1.0 - phi) * b0u, yf - (1.0 - phi) * b0v);
            let b1v = sample_scalar(&bwd.v, w, h, xf - (1.0 - phi) * b0u, yf - (1.0 - phi) * b0v);
            let sa = sample_texel::<T>(a, w, h, xf - phi * f1u, yf - phi * f1v);
            // The backward field points B→A; the forward velocity seen from
            // B's grid is its negation, hence the minus sign here too.
            let sb = sample_texel::<T>(b, w, h, xf - (1.0 - phi) * b1u, yf - (1.0 - phi) * b1v);
            let (oa, ob) = (occ_a[i], occ_b[i]);
            // How much this pixel should be left alone (HUD guard, §3.1 step 5):
            // a static, detailed overlay must not be dragged by the motion of
            // the world sliding underneath it.
            let guard = hud.map_or(0.0, |g| g.get(i).copied().unwrap_or(0.0));
            let (at_a, at_b) = (weighed::<T>(a, i), weighed::<T>(b, i));
            let mixed = std::array::from_fn(|c| {
                let (la, lb) = (at_a[c], at_b[c]);
                let synth = if oa == 1 && ob == 1 {
                    // Neither frame can explain this pixel — revealed
                    // background with no source anywhere (§3 soft failure).
                    match set.fallback {
                        Fallback::Blend => la * (1.0 - phi) + lb * phi,
                        Fallback::Nearest => {
                            if phi < 0.5 {
                                la
                            } else {
                                lb
                            }
                        }
                    }
                } else {
                    // A's warp is trusted unless the content only exists in B
                    // (revealed, occ_b), and vice versa (§3 weights). Under
                    // Blend handling the occlusion terms are dropped, so both
                    // warps contribute by phase alone: ghosting where the mask
                    // was right, but no hole where it was wrong.
                    let (ga, gb) = match set.occlusion {
                        OcclusionMode::VisibleOnly => (1.0 - f32::from(ob), 1.0 - f32::from(oa)),
                        OcclusionMode::Blend => (1.0, 1.0),
                    };
                    let wa = (1.0 - phi) * ga + SYNTH_EPS;
                    let wb = phi * gb + SYNTH_EPS;
                    (wa * sa[c] + wb * sb[c]) / (wa + wb)
                };
                // The guard mixes back toward the unwarped blend. For genuinely
                // static content that *is* the correct picture, since A and B
                // agree there — so a full guard costs nothing but the smear.
                let plain = la * (1.0 - phi) + lb * phi;
                synth * (1.0 - guard) + plain * guard
            });
            put_weighed::<T>(&mut out, i, mixed);
        }
    }
    out
}

/// Luma pair at the settings' working resolution. Returns the pair and whether
/// it was actually reduced (a source too small to divide stays whole, since
/// halving an already-tiny frame starves the pyramid).
fn grays_at<T: Texel>(
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    set: &FlowSettings,
) -> (Gray, Gray, bool) {
    let ga = to_gray_as::<T>(a, w, h);
    let gb = to_gray_as::<T>(b, w, h);
    let (ww, _) = set.working_size(w, h);
    if ww == w {
        return (ga, gb, false);
    }
    // Repeated halving reaches quarter and beyond with the one box filter the
    // WGSL mirrors, rather than needing a second resampler.
    let (mut ra, mut rb) = (ga, gb);
    while ra.w > ww {
        ra = downsample(&ra);
        rb = downsample(&rb);
    }
    (ra, rb, true)
}

/// The luma pair flow is measured on, at the settings' working resolution —
/// the first half of [`FlowEngine::interpolate_at`], exposed so a caller that
/// caches measurements can do the two halves separately.
///
/// Returns `(A, B, reduced)`, `reduced` saying whether the working resolution
/// is below the frames' own.
pub fn flow_grays(
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    set: &FlowSettings,
) -> (Gray, Gray, bool) {
    grays_at::<Bytes>(a, b, w, h, set)
}

/// [`flow_grays`] for scene-linear float frames
/// (`lumit_media::decode::PixelFormat::LinearF32`).
///
/// Motion is measured on brightness, and brightness is brightness at any
/// width — this exists so the read finds the samples where they actually are,
/// not because the measurement wants anything different.
#[must_use]
pub fn flow_grays_f32(
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    set: &FlowSettings,
) -> (Gray, Gray, bool) {
    grays_at::<Floats>(a, b, w, h, set)
}

/// Bring a measured field and its confidence up to `w × h`, for a consumer
/// that wants them at the frame's own size.
///
/// The vectors are scaled by the size ratio — a 3 px displacement measured at
/// half resolution is a 6 px displacement of the full-size picture — while the
/// confidence is a 0..1 weight and is resampled without scaling. Getting that
/// asymmetry wrong is silent: the streaks come out half length, or the taper
/// saturates, and neither looks like a bug in the flow.
pub fn field_to_size(
    f: &FlowField,
    conf: &[f32],
    w: usize,
    h: usize,
) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    if f.w == w && f.h == h {
        return (f.u.clone(), f.v.clone(), conf.to_vec());
    }
    let u = upsample_flow(&f.u, f.w, f.h, w, h);
    let v = upsample_flow(&f.v, f.w, f.h, w, h);
    (u, v, weights_to_size(conf, f.w, f.h, w, h))
}

/// Resample a 0..1 weight plane measured at `sw × sh` up to `w × h`.
///
/// `upsample_flow` applies the scaling flow vectors want (a flow field grows
/// with the image); a weight is the same number at every resolution, so the
/// scale is undone and the result clamped back to 0..1.
fn weights_to_size(g: &[f32], sw: usize, sh: usize, w: usize, h: usize) -> Vec<f32> {
    let scale = w as f32 / sw.max(1) as f32;
    upsample_flow(g, sw, sh, w, h)
        .into_iter()
        .map(|v| (v / scale).clamp(0.0, 1.0))
        .collect()
}

/// The backend-choosing engine callers hold on to: WGSL DIS on a GPU when one
/// is available, the CPU oracle otherwise. A GPU failure mid-flight degrades
/// permanently to CPU for this engine — never a fault: device trouble costs
/// speed, not the frame.
pub struct FlowEngine {
    gpu: Option<gpu::GpuFlow>,
    between: between::Between,
}

mod engine;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub(crate) mod testutil;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod float_synth_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod card_tests;
