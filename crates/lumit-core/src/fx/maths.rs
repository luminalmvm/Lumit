const AS_GOOD_AS_WHOLE: f32 = 1.0 / 256.0;

#[must_use]
pub fn whole_and_part(r: f32) -> (f32, f32) {
    let near = (r + 0.5).floor();
    if (r - near).abs() < AS_GOOD_AS_WHOLE {
        return (near, 0.0);
    }
    (r.floor(), r - r.floor())
}

pub(crate) fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The **constant-luminance** hue-rotation matrix for `deg` degrees, row-major
/// (docs/08 §3.17). Rec.709 luma weights keep perceived brightness fixed as the
/// hue turns — the standard SVG `feColorMatrix` hue-rotate — so this is the Hue
/// shift effect's Preserve-luminance mode (on by default). Computed
/// host-side (f64 then cast) so the CPU reference and the WGSL kernel multiply
/// by the identical `f32` coefficients. Exactly the identity at 0°, so the
/// effect's neutral point is bit-exact.
pub fn hue_matrix(deg: f64) -> [f32; 9] {
    if deg % 360.0 == 0.0 {
        return [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    }
    let (s, c) = deg.to_radians().sin_cos();
    // Rec.709 luma; the standard SVG feColorMatrix hue-rotate coefficients.
    let (lr, lg, lb) = (0.2126_f64, 0.7152, 0.0722);
    [
        (lr + c * (1.0 - lr) - s * lr) as f32,
        (lg - c * lg - s * lg) as f32,
        (lb - c * lb + s * (1.0 - lb)) as f32,
        (lr - c * lr + s * 0.143) as f32,
        (lg + c * (1.0 - lg) + s * 0.140) as f32,
        (lb - c * lb - s * 0.283) as f32,
        (lr - c * lr - s * (1.0 - lr)) as f32,
        (lg - c * lg + s * lg) as f32,
        (lb + c * (1.0 - lb) + s * lb) as f32,
    ]
}

/// The **plain-RGB** hue-rotation matrix for `deg` degrees, row-major (docs/08
/// §3.17): a geometric rotation of the RGB vector about the neutral grey
/// axis `(1,1,1)/√3` (Rodrigues' formula). It is *not* luminance-weighted, so it
/// preserves the raw R+G+B sum rather than perceived brightness — a saturated
/// colour may brighten or dim as its hue turns, the plain colour-wheel spin.
/// This is the Hue shift effect's Preserve-luminance-off mode. Computed host-side
/// (f64 then cast) so the CPU reference and the WGSL kernel multiply by identical
/// `f32` coefficients. Exactly the identity at 0°, like [`hue_matrix`], so the
/// neutral point stays bit-exact; every row and column sums to 1, so a neutral
/// grey stays grey.
pub fn hue_matrix_rgb(deg: f64) -> [f32; 9] {
    if deg % 360.0 == 0.0 {
        return [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    }
    let (s, c) = deg.to_radians().sin_cos();
    // Rotation about n = (1,1,1)/√3: R = c·I + (1−c)/3·J + (s/√3)·[n]×,
    // with J the all-ones matrix and [n]× the cross-product (skew) matrix.
    let a = (1.0 - c) / 3.0;
    let b = s / 3.0_f64.sqrt();
    [
        (c + a) as f32,
        (a - b) as f32,
        (a + b) as f32,
        (a + b) as f32,
        (c + a) as f32,
        (a - b) as f32,
        (a - b) as f32,
        (a + b) as f32,
        (c + a) as f32,
    ]
}

/// No shear, for the callers of [`transform_inverse`] that have no Skew control
/// to offer it — the Shake (docs/08 §3.4) being the one in the shipped build.
/// Named rather than spelled `[0.0, 0.0]` at each site so that "this effect does
/// not skew" reads differently from "this effect skews by nothing".
pub const NO_SKEW: [f32; 2] = [0.0, 0.0];

/// The inverse affine of a Transform effect (docs/08 §3.5): the forward map
/// is `p_out = position + R(rotation) · K(skew) · S(scale) · (p_in − anchor)`
/// — the layer transform's own shape — so each output pixel centre `p`
/// samples the input at `q = m·p + o` with `m = S⁻¹·K⁻¹·R⁻¹` (row-major 2×2)
/// and `o = anchor − m·position`. Host-computed so the WGSL kernel never runs
/// its own trigonometry (its `cos`/`sin` are not correctly rounded) and the
/// CPU reference consumes bit-identical numbers. `None` when a scale axis is
/// degenerate (|s| < 1e-6): the image has collapsed to nothing and renders
/// fully transparent — never a division blow-up (docs/14 no-panic rule).
///
/// **The order is After Effects' own**: anchor, scale, skew,
/// rotation, position, which is the order its Transform effect lists the
/// controls in and the order its layer transform composes them. So a skew
/// leans the *scaled* picture and the rotation then turns the leaned one —
/// skewing after rotating would give a different frame, and does in engines
/// that get this wrong.
///
/// `skew` is `[amount, axis_deg]`. The shear is
/// `K = R(axis) · Shx(−tan(amount°)) · R(−axis)`: at the default axis of 0 it
/// is a horizontal shear, positive amounts leaning the top to the right (the
/// italic direction), and the axis turns that lean clockwise on screen, the
/// same sense as the Rotation dial. `K` has determinant 1, so a skew never
/// collapses the picture and adds no degenerate case. **A zero amount skips
/// the multiply entirely**, which is what keeps a stack saved before the pair
/// existed byte-identical: `R(a)·I·R(−a)` is only *approximately* the
/// identity in floating point, and approximately is not byte-identical.
pub fn transform_inverse(
    anchor: [f32; 2],
    position: [f32; 2],
    scale: [f32; 2],
    rotation_deg: f32,
    skew: [f32; 2],
) -> Option<([f32; 4], [f32; 2])> {
    if scale[0].abs() < 1e-6 || scale[1].abs() < 1e-6 {
        return None;
    }
    let rad = (rotation_deg as f64).to_radians();
    let (sin, cos) = (rad.sin() as f32, rad.cos() as f32);
    // R(−rotation), row-major.
    let mut r = [cos, sin, -sin, cos];
    if skew[0] != 0.0 {
        // K⁻¹ = R(a)·Shx(t)·R(−a) with t = tan(amount°), multiplied out in
        // f64: [[1 − t·sa·ca, t·ca²], [−t·sa², 1 + t·sa·ca]].
        let (sa, ca) = (skew[1] as f64).to_radians().sin_cos();
        let t = (skew[0] as f64).to_radians().tan();
        let x = t * sa * ca;
        let k = [1.0 - x, t * ca * ca, -t * sa * sa, 1.0 + x];
        r = [
            (k[0] * r[0] as f64 + k[1] * r[2] as f64) as f32,
            (k[0] * r[1] as f64 + k[1] * r[3] as f64) as f32,
            (k[2] * r[0] as f64 + k[3] * r[2] as f64) as f32,
            (k[2] * r[1] as f64 + k[3] * r[3] as f64) as f32,
        ];
    }
    let m = [
        r[0] / scale[0],
        r[1] / scale[0],
        r[2] / scale[1],
        r[3] / scale[1],
    ];
    let o = [
        anchor[0] - (m[0] * position[0] + m[1] * position[1]),
        anchor[1] - (m[2] * position[0] + m[3] * position[1]),
    ];
    Some((m, o))
}

/// [`transform_inverse`] folded with the degenerate case, as the GPU op
/// ingredients `(m, offset, effective opacity)`: a zero-scale transform
/// maps to an identity matrix with opacity 0 — fully transparent. The CPU
/// reference and both render paths all build from this one function, so
/// every path consumes bit-identical numbers.
pub fn transform_op(
    anchor: [f32; 2],
    position: [f32; 2],
    scale: [f32; 2],
    rotation_deg: f32,
    skew: [f32; 2],
    opacity: f32,
) -> ([f32; 4], [f32; 2], f32) {
    match transform_inverse(anchor, position, scale, rotation_deg, skew) {
        Some((m, o)) => (m, o, opacity),
        None => ([1.0, 0.0, 0.0, 1.0], [0.0, 0.0], 0.0),
    }
}

/// Glow's Rolloff on one channel: values under `1 − rolloff` pass untouched
/// and the rest bend smoothly towards 1, so a very bright halo goes white
/// gradually instead of clipping with a hard edge. Rolloff 0 returns `x`.
/// The WGSL combine pass spells the same arithmetic.
pub fn glow_rolloff(x: f32, rolloff: f32) -> f32 {
    let k = 1.0 - rolloff;
    if rolloff <= 0.0 || x <= k {
        return x;
    }
    k + rolloff * (1.0 - (-(x - k) / rolloff).exp())
}

/// The glow bright pass on one channel (docs/08 §3.3 step 1):
/// `max(0, x − threshold)` with a soft knee — the hinge's onset is weighted
/// by a smoothstep over `threshold ± knee`, so the bloom fades in over the
/// knee width instead of snapping on at the threshold. Knee 0 is the hard
/// subtract. Written with the exact arithmetic order the WGSL kernel uses
/// (§1.6: both paths must agree), and shared with the CPU reference below.
pub fn glow_bright(x: f32, threshold: f32, knee: f32) -> f32 {
    let d = x - threshold;
    if d <= 0.0 {
        return 0.0;
    }
    if knee > 0.0 {
        let t = ((x - (threshold - knee)) / (2.0 * knee)).clamp(0.0, 1.0);
        let w = t * t * (3.0 - 2.0 * t);
        return d * w;
    }
    d
}

pub fn glow_gate(brightest: f32, threshold: f32, knee: f32) -> f32 {
    let from = threshold * (1.0 - knee);
    if brightest >= threshold {
        return 1.0;
    }
    if brightest <= from {
        return 0.0;
    }
    let t = (brightest - from) / (threshold - from);
    t * t * (3.0 - 2.0 * t)
}

/// The SplitMix64 finaliser — the integer mixer behind the shake noise
/// lattice. Chosen for its published avalanche quality and its five-line
/// portability: any future twin (a WGSL noise, an expression binding)
/// can reproduce it exactly.
fn splitmix64(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    x
}

/// The lattice value for one noise channel at integer coordinate `i`:
/// `hash(seed, channel, i)` mapped to [−1, 1] — the §2.4 seeded-stateless
/// shape, a pure function of its inputs with no history.
fn noise_lattice(seed: u32, channel: u32, i: i64) -> f64 {
    let mixed = splitmix64(splitmix64(splitmix64(u64::from(seed)) ^ u64::from(channel)) ^ i as u64);
    // Top 53 bits → [0, 1) exactly representable in f64, then to [−1, 1].
    (mixed >> 11) as f64 * (2.0 / 9_007_199_254_740_992.0) - 1.0
}

/// One octave of seeded 1D value noise: the lattice values at the two
/// surrounding integers, smoothstep-interpolated. C¹-continuous, so the
/// wobble it drives is hop-free; deterministic per §2.4 (same inputs, same
/// output, on every machine and every run).
pub fn value_noise_1d(seed: u32, channel: u32, x: f64) -> f64 {
    let x0 = x.floor();
    let i0 = x0 as i64; // saturating cast: astronomically distant times clamp
    let f = x - x0;
    let t = f * f * (3.0 - 2.0 * f);
    let a = noise_lattice(seed, channel, i0);
    let b = noise_lattice(seed, channel, i0.wrapping_add(1));
    a + (b - a) * t
}

/// The Shake generator (docs/08 §3.4): two octaves of value noise (the
/// sketch's "Normal" fBm — lacunarity 2, gain 0.5, octaves decorrelated by
/// channel offset), normalised so the result stays within [−1, 1]. One
/// independent channel each for x, y, rotation and zoom.
pub fn shake_noise(seed: u32, channel: u32, x: f64) -> f64 {
    (value_noise_1d(seed, channel, x) + 0.5 * value_noise_1d(seed, channel + 4, x * 2.0)) / 1.5
}

/// Shake's Jumpy style: the picture holds a place, then jumps to the next,
/// creeping `drift` of the way there first. Drift 0 is a plain hold, 1 a
/// straight line from place to place with no jump left. Jumps come about once
/// per whole step of `x`, each at a seeded point inside its step, so the holds
/// are uneven the way a hand's are. One octave, since a second would jump twice
/// as often. `centre` is the chance a place is the centre instead. The timing
/// and centre draws (channels 10 and 9) are shared by every axis, so axes on
/// the same frequency jump together. The nudge keeps a jump on the frame it
/// lands on when frame times are not exact in binary.
pub fn shake_jump_noise(seed: u32, channel: u32, x: f64, drift: f64, centre: f64) -> f64 {
    let at = |i: i64| i as f64 + (noise_lattice(seed, 10, i) + 1.0) * 0.5;
    let place = |i: i64| match (noise_lattice(seed, 9, i) + 1.0) * 0.5 < centre {
        true => 0.0,
        false => noise_lattice(seed, channel, i),
    };
    let x = x + 1e-9;
    let k = x.floor() as i64;
    let j = if x >= at(k) { k } else { k.wrapping_sub(1) };
    let (start, end) = (at(j), at(j.wrapping_add(1)));
    let a = place(j);
    a + (place(j.wrapping_add(1)) - a) * drift * ((x - start) / (end - start)).clamp(0.0, 1.0)
}

/// Shake's Twitchy style: how much of the wobble gets through at `t` (local
/// time × Twitch frequency). Each whole step is either moving or still, by a
/// seeded draw against `stillness`, so Stillness is about the share of time
/// spent still. The last quarter of a step eases into the next one, so a
/// burst starts and stops without a hop. Channel 8 is clear of the four axes
/// and their second octaves.
pub fn shake_twitch_gate(seed: u32, t: f64, stillness: f64) -> f64 {
    let t0 = t.floor();
    let i0 = t0 as i64;
    let moving = |i: i64| {
        if (noise_lattice(seed, 8, i) + 1.0) * 0.5 >= stillness {
            1.0
        } else {
            0.0
        }
    };
    let a = moving(i0);
    let f = ((t - t0 - 0.75) * 4.0).clamp(0.0, 1.0);
    a + (moving(i0.wrapping_add(1)) - a) * f * f * (3.0 - 2.0 * f)
}

/// The time-independent configuration of one shake's wobble (docs/08 §3.4):
/// the seed, the per-axis amplitudes (already in raster pixels for x/y and a
/// 0..1 scale-pump for z) and the per-axis frequency multipliers. `at(base)`
/// samples the wobble at a noise base — local time × the master frequency —
/// returning the `(offset_px, rotation_deg, zoom)` ingredients
/// [`shake_affine`] turns into a transform. One sampler serves both the
/// frame-time wobble and the motion-blur sub-frames (T18), so a shake and its
/// own motion blur are drawn from bit-identical numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShakeWobble {
    pub seed: u32,
    /// Master amplitude in raster pixels (% comp diagonal × the preview factor).
    pub amp_px: f32,
    pub x_amp: f32,
    pub y_amp: f32,
    /// Peak rotation wobble in degrees.
    pub rot_amount: f32,
    /// Depth (z) scale-pump magnitude, 0..1.
    pub z_amp: f32,
    pub x_freq: f64,
    pub y_freq: f64,
    /// Frequency multiplier for the twist. 1 is the rate the master
    /// Frequency sets, which is what the twist had before it got a row.
    pub rot_freq: f64,
    pub z_freq: f64,
}

impl ShakeWobble {
    /// The wobble at noise base `base`: `(offset_px, rotation_deg, zoom)`. The
    /// arithmetic order matches the historical inline resolve, so an unchanged
    /// shake stays bit-for-bit itself.
    pub fn at(self, base: f64) -> ([f32; 2], f32, f32) {
        (
            [
                self.amp_px * self.x_amp * shake_noise(self.seed, 0, base * self.x_freq) as f32,
                self.amp_px * self.y_amp * shake_noise(self.seed, 1, base * self.y_freq) as f32,
            ],
            self.rot_amount * shake_noise(self.seed, 2, base * self.rot_freq) as f32,
            1.0 + self.z_amp * shake_noise(self.seed, 3, base * self.z_freq) as f32,
        )
    }
}

/// One sub-frame state of a shake's own motion blur (T18): the wobble
/// sampled at one point in the shutter, in the same `(offset_px, rotation_deg,
/// zoom)` form the frame-time shake carries. The dispatch turns each into an
/// affine through [`shake_affine`] and averages the resamples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShakeSample {
    /// Wobble offset at this sub-frame, raster pixels.
    pub offset_px: [f32; 2],
    pub rotation_deg: f32,
    /// Zoom factor at this sub-frame; 1 = no depth (z) shake.
    pub zoom: f32,
}

impl ShakeSample {
    pub const IDENTITY: Self = Self {
        offset_px: [0.0, 0.0],
        rotation_deg: 0.0,
        zoom: 1.0,
    };
}

/// The most sub-frame samples the shake's own motion blur averages (T18).
/// The Samples row picks the count, 2 up to this; the default of 9 is odd, so
/// its centre sample lands exactly on the frame time. The count and order keep
/// the smear deterministic (docs/14 §3). This is also the uniform array's
/// length in the averaging kernel, so it is a compile-time size everywhere.
pub const SHAKE_MB_SAMPLES: usize = 64;

/// The sub-frame count the shake's own motion blur uses when the Samples row is
/// absent: what every shake made before the row had.
pub const SHAKE_MB_DEFAULT_SAMPLES: usize = 9;

/// The motion-blur shutter's full width in the noise base domain at amount 1
/// (T18). The wobble is a pure function of time, so its motion blur
/// samples it across `± SHAKE_MB_SPAN_BASE · amount / 2` around the frame's
/// base. The window is expressed in **base units** (local time × frequency),
/// not seconds: this keeps the smear frame-rate independent and needs no fps
/// in the frame-rate-agnostic effect resolver. A faster axis (higher frequency
/// multiplier) advances further through its noise over the same window, so it
/// smears more — the shake's own inter-frame movement, scaled by amount.
pub const SHAKE_MB_SPAN_BASE: f64 = 1.0;

/// The signed base offsets of `count` motion-blur sub-frames across the shutter
/// (T18), symmetric about 0 so an odd count's centre sample is the frame
/// itself. `amount` is the shutter fraction, clamped to 0..4; `count` is
/// clamped to `2..=SHAKE_MB_SAMPLES`. More samples fill the same window more
/// densely; the ends stay put.
pub fn shake_mb_offsets(amount: f64, count: usize) -> impl Iterator<Item = f64> {
    let window = amount.clamp(0.0, 4.0) * SHAKE_MB_SPAN_BASE;
    let count = count.clamp(2, SHAKE_MB_SAMPLES);
    let last = (count - 1) as f64;
    (0..count).map(move |k| (k as f64 / last - 0.5) * window)
}

pub fn shake_spread_evenly(offsets: &mut [f64], even: f64, pose: impl Fn(f64) -> [f64; 4]) {
    const STEPS: usize = 256;
    let [first, .., last] = *offsets else {
        return;
    };
    let at = |k: usize| first + (last - first) * (k as f64 / STEPS as f64);
    let mut along = [0.0; STEPS + 1];
    let mut was = pose(first);
    for k in 1..=STEPS {
        let now = pose(at(k));
        let moved: f64 = now.iter().zip(was).map(|(a, b)| (a - b).powi(2)).sum();
        along[k] = along[k - 1] + moved.sqrt();
        was = now;
    }
    let total = along[STEPS];
    if !total.is_finite() || total <= 0.0 {
        return;
    }
    let (gaps, mut k) = ((offsets.len() - 1) as f64, 1);
    for (i, offset) in offsets.iter_mut().enumerate() {
        let want = total * i as f64 / gaps;
        while k < STEPS && along[k] < want {
            k += 1;
        }
        let step = along[k] - along[k - 1];
        let part = match step > 0.0 {
            true => ((want - along[k - 1]) / step).clamp(0.0, 1.0),
            false => 0.0,
        };
        let spread = at(k - 1) + (at(k) - at(k - 1)) * part;
        *offset += (spread - *offset) * even;
    }
}

/// A 32-bit avalanche mixer, in the same five-line-portability spirit as
/// [`splitmix64`] above (public-domain "splitmix32" shape: golden-ratio
/// increment, xorshift/multiply/xorshift finalisation) — Glitch's per-block
/// hash (docs/08 §3.12 status note) needs this narrower sibling because the
/// block index is a *per-pixel* quantity the WGSL kernel must hash itself
/// (there are too many blocks to precompute a host-side table into the
/// uniform), and WGSL has no 64-bit integer type to host the real
/// splitmix64 lattice. Both the CPU reference and the kernel run this exact
/// sequence of wrapping u32 ops, so they agree on the integer hash
/// bit-for-bit; Shake's splitmix64/[`value_noise_1d`] are untouched.
pub(super) fn splitmix32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x21f0_aaad);
    x ^= x >> 15;
    x = x.wrapping_mul(0x735a_2d97);
    x ^= x >> 15;
    x
}

/// One Glitch per-block hash channel (docs/08 §3.12 status note): folds
/// `(seed, channel, block x, block y, tick)` through [`splitmix32`] and
/// maps the top 24 bits to `[0, 1)` — exactly representable in f32/f64, so
/// CPU and GPU read the identical value. Discrete and unfiltered on
/// purpose (unlike [`value_noise_1d`]'s smooth interpolation): adjacent
/// blocks are meant to be independent draws, and "tick" is the tick-rate
/// discretisation of local time that gives block glitching its per-frame
/// pop rather than a continuous wobble.
pub fn block_hash01(seed: u32, channel: u32, bx: i32, by: i32, tick: i32) -> f32 {
    (lattice_hash(seed, channel, bx, by, tick) >> 8) as f32 / 16_777_216.0
    // top 24 bits, /2^24 → exact in f32
}

/// The integer half of [`block_hash01`]: `(seed, channel, x, y, z)` folded
/// through [`splitmix32`] into one `u32`.
///
/// Named separately because the noise core ([`super::noise`], docs/08 §3.37)
/// wants the raw bits — Perlin picks a gradient by `hash % 12`, which a float in
/// `[0, 1)` can only get back to by multiplying and flooring. Block glitch's
/// hash is *this* function with the top 24 bits taken, unchanged, so the two
/// cannot drift and neither can their WGSL twins.
pub fn lattice_hash(seed: u32, channel: u32, x: i32, y: i32, z: i32) -> u32 {
    let mut h = seed;
    h = splitmix32(h ^ channel);
    h = splitmix32(h ^ (x as u32));
    h = splitmix32(h ^ (y as u32));
    h = splitmix32(h ^ (z as u32));
    h
}

/// Glitch's fixed, unexposed block-glitch update rate (docs/08 §3.12
/// status note): the spec's "time-derived tick" without a listed rate
/// parameter, pinned as an internal constant — fast enough that block
/// glitching reads as chaotic, slow enough that individual pops stay
/// visible instead of blurring into continuous noise.
pub const GLITCH_TICK_HZ: f64 = 8.0;

/// A resolved Shake as the transform-effect ingredients it dispatches as
/// (docs/08 §3.4: a transform-domain effect — perturb a virtual camera,
/// resample once): `(anchor, position, scale, rotation)` for
/// [`transform_op`] / [`cpu::transform`], wobbling about the frame centre.
/// Both the CPU reference and the GPU path build from this one function,
/// so every path consumes bit-identical numbers. The revealed border is the
/// caller's Edges policy (P3), applied by the resample itself — there
/// is no cover-scale any more (FX-11 dropped Auto-scale).
pub fn shake_affine(
    w: u32,
    h: u32,
    offset_px: [f32; 2],
    rotation_deg: f32,
    zoom: f32,
) -> ([f32; 2], [f32; 2], [f32; 2], f32) {
    let centre = [w as f32 * 0.5, h as f32 * 0.5];
    (
        centre,
        [centre[0] + offset_px[0], centre[1] + offset_px[1]],
        [zoom, zoom],
        rotation_deg,
    )
}

/// The linear-mode channel offset vector for an RGB split: `amount_px`
/// along `angle_deg`. Shared by the CPU reference and the GPU op
/// construction so both paths carry the same host-computed sines (WGSL's
/// `cos`/`sin` are not correctly rounded, so the kernel never computes its
/// own).
pub fn rgb_split_offset(amount_px: f32, angle_deg: f32) -> (f32, f32) {
    let rad = angle_deg.to_radians();
    (amount_px * rad.cos(), amount_px * rad.sin())
}

/// The most aperture blades the depth-of-field polygon test carries (docs/08
/// §3.22). Bounds the per-tap loop and the kernel uniform's normal array, and is
/// the hard ceiling on the effect's Blades parameter.
/// `lumit_gpu::fx::dof::MAX_BLADES` mirrors it, held equal by the array types
/// (lumit-core is only a dev-dependency of that crate).
pub const MAX_BLADES: usize = 8;

/// The depth-of-field aperture's geometry (docs/08 §3.22): the outward unit
/// edge normals of a regular `blade_count`-gon turned by `rotation_deg`, and
/// `cos²(π/N)` — the squared ratio of the polygon's apothem to its
/// circumradius, which the inside test scales by.
///
/// Blade `k`'s normal points at `rotation + (k + ½)·(2π/N)`; the half-step puts
/// a normal through the middle of each edge rather than through a vertex, so
/// the polygon is the one inscribed in the circle of the circle-of-confusion
/// radius. That inscription is load-bearing: the kernel scans a `ceil(coc)` box
/// for taps, which only bounds the aperture if the aperture fits inside that
/// circle.
///
/// `blade_count == 0` is Circle — no normals, and `apothem2 = 1.0`, which makes
/// the inside test reduce to the plain `r² ≤ coc²`.
///
/// **Shared, like [`rgb_split_offset`] and [`shake_affine`], because the trig
/// must happen exactly once.** WGSL's `cos`/`sin` are not correctly rounded and
/// carry no guarantee of agreeing with Rust's, so the kernel never computes its
/// own; the CPU oracle and the GPU op both consume what this returns.
pub fn aperture_blades(blade_count: u32, rotation_deg: f32) -> ([[f32; 2]; MAX_BLADES], f32) {
    let mut normals = [[0.0f32; 2]; MAX_BLADES];
    if blade_count == 0 {
        return (normals, 1.0);
    }
    let n = blade_count as f32;
    let step = std::f32::consts::TAU / n;
    let base = rotation_deg.to_radians();
    for (k, slot) in normals.iter_mut().take(blade_count as usize).enumerate() {
        let a = base + (k as f32 + 0.5) * step;
        *slot = [a.cos(), a.sin()];
    }
    let c = (std::f32::consts::PI / n).cos();
    (normals, c * c)
}

/// The wavelength → linear-sRGB basis behind the RGB split's Wavelength
/// mode (docs/08 §3.6): nine taps across the visible spectrum. Tap
/// `i` sits at spectral fraction `t = i/4 − 1`, sampling `position +
/// t·offset` — so the red end (t = −1, 650 nm) lands where the classic
/// mode's R samples and the blue end (t = +1, 450 nm) where its B does,
/// and the two modes disperse in the same direction. Derived offline: CIE
/// 1931 x̄ȳz̄ via the Wyman et al. (2013) multi-lobe Gaussian fits at
/// 650–450 nm in 25 nm steps, through the sRGB D65 matrix, negatives
/// clipped, then each channel's column normalised to sum 1 (within one
/// f32 ULP) so a uniform image passes through unchanged. The CPU reference
/// reads this table directly and the WGSL kernel receives it in its
/// uniform, so both paths consume bit-identical numbers.
/// Normalise a three-tap tint set per CHANNEL so the taps sum to 1 in each of
/// r, g and b (owner T17 retest): wherever the three taps sample the
/// same colour (an aligned, locally uniform region), the tinted sum then
/// reproduces the input exactly — the picker recolours only the misaligned
/// fringes, never the whole picture. A channel whose three tints are all 0
/// stays 0 (that channel is deliberately removed; no divide-by-zero). The
/// default red / green / blue set is already normalised, so the classic split
/// stays bit-exact.
pub fn normalise_tint_columns(mut tints: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    for c in 0..3 {
        let sum = tints[0][c] + tints[1][c] + tints[2][c];
        if sum > 1e-6 {
            for t in &mut tints {
                t[c] /= sum;
            }
        }
    }
    tints
}

/// The three picker colours sampled as a smooth gradient at offset fraction
/// `t ∈ [-1, +1]` (A1): `tints[0]` at −1, `tints[1]` at 0, `tints[2]`
/// at +1, linearly interpolated between the stops. This gradient replaces the
/// old fixed physical spectral basis, so the three-colour picker now drives the
/// Wavelength dispersion (the owner's choice): the default red / green / blue
/// tints give a red→green→blue fringe.
pub fn tint_gradient(tints: [[f32; 3]; 3], t: f64) -> [f64; 3] {
    let (a, b, f) = if t <= 0.0 {
        (tints[0], tints[1], t + 1.0)
    } else {
        (tints[1], tints[2], t)
    };
    [
        f64::from(a[0]) * (1.0 - f) + f64::from(b[0]) * f,
        f64::from(a[1]) * (1.0 - f) + f64::from(b[1]) * f,
        f64::from(a[2]) * (1.0 - f) + f64::from(b[2]) * f,
    ]
}

/// The largest number of spectral samples the Wavelength dispersion supports
/// (docs/08 §3.6): the GPU uniform carries a fixed-size basis
/// array, so the sample count clamps here — the same bounded-cost shape Motion
/// blur's 64-tap cap uses. High enough that a heavy dispersion reads as a
/// smooth rainbow rather than a few discrete stacked copies.
pub const SPECTRAL_MAX_SAMPLES: i32 = 64;

/// Build `samples` spectral taps for the picker-driven Wavelength dispersion
/// (docs/08 §3.6, A1). Each entry is `[r_weight, g_weight, b_weight, fraction]`:
/// the RGB weight to multiply the tap's sample by, and the offset **fraction**
/// in `[-1, +1]` (−1 = the `tints[0]` end, +1 = the `tints[2]` end). The
/// colour column at each tap is the three-colour picker sampled as a gradient
/// ([`tint_gradient`]), then each colour column is normalised to sum 1 across
/// the taps, so a uniform image still passes through unchanged (the dispersion
/// tints the fringe, never the exposure). More taps simply fill the same
/// `±offset` span more densely, so a large offset disperses smoothly instead
/// of showing a few discrete copies. Computed host-side in f64 then cast, so
/// the CPU reference and the WGSL kernel (which reads the fraction straight
/// from each tap's `w`) consume bit-identical `f32` numbers. `samples` is
/// clamped to `3..=SPECTRAL_MAX_SAMPLES` so the middle stop (`tints[1]`) is
/// always represented.
pub fn spectral_taps(samples: i32, tints: [[f32; 3]; 3]) -> Vec<[f32; 4]> {
    let n = samples.clamp(3, SPECTRAL_MAX_SAMPLES) as usize;
    let mut taps: Vec<[f64; 4]> = Vec::with_capacity(n);
    for i in 0..n {
        let t = -1.0 + 2.0 * i as f64 / (n - 1) as f64;
        let c = tint_gradient(tints, t);
        taps.push([c[0], c[1], c[2], t]);
    }
    for c in 0..3 {
        let sum: f64 = taps.iter().map(|t| t[c]).sum();
        if sum > 0.0 {
            for t in taps.iter_mut() {
                t[c] /= sum;
            }
        }
    }
    taps.iter()
        .map(|t| [t[0] as f32, t[1] as f32, t[2] as f32, t[3] as f32])
        .collect()
}

/// [`spectral_taps`] packed into the fixed-size GPU uniform array plus its
/// active `count` — the kernel loops `0..count`, reading each tap's weight and
/// its offset fraction (the `w` lane). Entries beyond `count` are zero. Shares
/// [`spectral_taps`] with the CPU reference, so both paths consume identical
/// numbers.
pub fn spectral_basis_uniform(
    samples: i32,
    tints: [[f32; 3]; 3],
) -> ([[f32; 4]; SPECTRAL_MAX_SAMPLES as usize], u32) {
    let taps = spectral_taps(samples, tints);
    let mut out = [[0.0f32; 4]; SPECTRAL_MAX_SAMPLES as usize];
    for (dst, src) in out.iter_mut().zip(taps.iter()) {
        *dst = *src;
    }
    (out, taps.len() as u32)
}
