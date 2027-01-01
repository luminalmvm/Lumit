// Holographic foil: the layer as a sheet of embossed rainbow foil under a
// rig of lights fixed to the viewer. Compiled after fx_holo_core.wgsl,
// fx_holo_relief.wgsl, fx_holo_shatter.wgsl, fx_holo_glitter.wgsl and
// fx_holo_sparkle.wgsl.
//
// Per pixel: where the point sits on the tipped sheet, which way the eye and
// each light lie from it, how the relief bends the foil and the varnish there,
// then for each light the grating's orders (up to three, the rainbow), the
// flat metal's mirror and the clear coat's gloss, and the same three for the
// soft studio around. The lights are the three spots (each seen twice where
// thin marks cross the pixel) and up to twelve cells of the panel: at most 18
// lamps. The layer's alpha is the sheet, its colour the print. Seen from
// behind, the sheet is plain satin metal. Output is scene-linear,
// premultiplied by the layer alpha.
//
// The uniform rows are laid out as the tables in
// lumit_core::fx::effects::holographic_foil (pack.rs, surface.rs) say.

struct Params {
    // x: which optional pictures are bound (the F_ bits).
    flags: vec4<u32>,
    b: array<vec4<f32>, 2210>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> p: Params;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var matte: texture_2d<f32>;
@group(0) @binding(4) var height_map: texture_2d<f32>;
@group(0) @binding(5) var foil_mask: texture_2d<f32>;
@group(0) @binding(6) var direction_map: texture_2d<f32>;
@group(0) @binding(7) var pitch_map: texture_2d<f32>;
@group(0) @binding(8) var environment: texture_2d<f32>;
// Halved copies of the layer, each texel the mean of four below it, whose
// alpha a bevel reads blurred. Bound only when the Relief is a bevel.
@group(0) @binding(13) var bevel_mips: texture_2d<f32>;

// The Material this pipeline draws, fixed when it is built.
override MATERIAL: u32 = 0u;

// The whole kernel, or a lean one without wear, the Height, Direction,
// Pitch and Environment maps and the lone flashes of glitter flakes smaller
// than a pixel. Most frames need none of them, and the lean kernel compiles
// in about half the time.
override FULL: bool = true;

// Whether each group of pixels shares its slow light and its scratches.
override SHARES: bool = true;

const F_MATTE: u32 = 1u;
const F_HEIGHT: u32 = 2u;
const F_MASK: u32 = 4u;
const F_DIRECTION: u32 = 8u;
const F_PITCH: u32 = 16u;
const F_ENVIRONMENT: u32 = 32u;
// The maps only the full kernel reads.
const F_FULL: u32 = 58u;

const R_SIZE: u32 = 0u;
const R_T: u32 = 1u;
const R_B: u32 = 2u;
const R_N: u32 = 3u;
const R_GRATING: u32 = 4u;
const R_CENTRE: u32 = 5u;
const R_SPREAD: u32 = 6u;
const R_TINT: u32 = 7u;
const R_OUTPUT: u32 = 8u;
const R_STUDIO_LEVELS: u32 = 9u;
const R_AMBIENT: u32 = 10u;
const R_LIGHTS: u32 = 11u;
const R_SPECTRA: u32 = 27u;
const R_BINS: u32 = 47u;
const R_STUDIO: u32 = 53u;
const R_TERMS: u32 = 65u;
const R_RELIEF: u32 = 192u;
const R_RELIEF_MORE: u32 = 193u;
const R_WAVE_HEAD: u32 = 194u;
const R_BOW: u32 = 195u;
const R_MAPS: u32 = 196u;
const R_SMUDGES: u32 = 197u;
const R_WAVES: u32 = 206u;
const R_PREV_T: u32 = 240u;
const R_PREV_B: u32 = 241u;
const R_PREV_KEY: u32 = 242u;
const R_VORTEX: u32 = 244u;
const R_ETA: u32 = 246u;
const R_ETA_MIRROR: u32 = 258u;
const R_ETA_ENV: u32 = 270u;
const R_FAMILIES: u32 = 273u;
const R_QUALITY: u32 = 275u;
const R_COUNTS: u32 = 278u;
const R_BEVEL: u32 = 279u;

// The studio panels' own edge softness, radians.
const EDGE: f32 = 0.026;
// About the brightest a glint shows after the highlights curve.
const GLINT_WHITE: f32 = 24.0;
// How much of the light on the back of the sheet (the rig's and the
// studio's) its plain satin metal sends back.
const BACK_SATIN: f32 = 0.35;
// Half the fan of a hairline scratch's walls, as a tangent (30 degrees).
const HAIR_FAN: f32 = 0.57735;

fn holo_row(i: u32) -> vec4<f32> {
    return p.b[R_TERMS + i];
}

// The three spots, counted from the uniform so they stay one loop.
fn holo_spots() -> u32 {
    return u32(p.b[R_QUALITY + 1u].y);
}

// Loop counts 4, 9, 2 and 3 from the uniform, so each body is compiled once.
fn holo_four() -> u32 {
    return u32(p.b[R_COUNTS].x);
}

fn holo_nine() -> u32 {
    return u32(p.b[R_COUNTS].y);
}

fn holo_two() -> u32 {
    return u32(p.b[R_COUNTS].z);
}

fn holo_three() -> u32 {
    return u32(p.b[R_COUNTS].w);
}

fn has(bit: u32) -> bool {
    if (!FULL && (bit & F_FULL) != 0u) {
        return false;
    }
    return (p.flags.x & bit) != 0u;
}

// What every light needs of this pixel.
struct Px {
    x: vec3<f32>,
    v: vec3<f32>,
    // The eye's direction in the foil's own x and y.
    vt: vec2<f32>,
    co: f32,
    // The eye's cosine inside the lacquer.
    co_in: f32,
    // The foil's frame, bent by the relief.
    t: vec3<f32>,
    b: vec3<f32>,
    n: vec3<f32>,
    // The varnish's normal.
    nc: vec3<f32>,
    // The groove normal on the sheet, and how far it strays within the pixel.
    g: vec2<f32>,
    sig_th: f32,
    // 1 / pitch here, 1/nm, how far the pitch strays as a share, and where the
    // pitch sits among the three families the renormalisation knows (0 to 2).
    inv_d: f32,
    sig_f: f32,
    fam: f32,
    // Grating coverage.
    w: f32,
    // The pixel's footprint in q with the relief it cannot resolve: xx, xy, yy.
    spx: vec3<f32>,
    // The same for the varnish, which an element's own spread leaves alone.
    cspx: vec3<f32>,
    // Above 0, grooves turned every way (a mean field of flakes).
    ring: f32,
    // A small element among many (a flake): the panel's rainbow as one cell,
    // the studio's in three bins, band colours from the table.
    lite: bool,
    // The varnish's roughness squared, with what the relief adds.
    a2: f32,
    // Gloss left by smudges.
    gloss: f32,
    // Thin marks: their share of the pixel, their spread in q, and what they
    // add to the varnish's roughness squared.
    sc: f32,
    sq: vec3<f32>,
    sa2: f32,
    // How much of each spot's light a display would lose in glints too small
    // to see on their own: 0 keeps it all.
    dim: vec3<f32>,
};

struct Acc {
    // Diffracted orders, the mirror, the coat, light on a printed surface.
    lo: vec3<f32>,
    lz: vec3<f32>,
    lc: vec3<f32>,
    ed: vec3<f32>,
};

fn lacquer() -> f32 {
    return p.b[R_OUTPUT].w;
}

// The renormalisation at the four nodes (430, 510, 590, 670 nm) for this
// pixel's pitch family, from a block of rows laid out family by family with
// `per` rows each, of which `slot` is read.
fn eta_nodes(base: u32, per: u32, slot: u32, fam: f32) -> vec4<f32> {
    let f = clamp(fam, 0.0, 2.0);
    let j = min(u32(f), 1u);
    return mix(p.b[base + per * j + slot], p.b[base + per * (j + 1u) + slot], f - f32(j));
}

// The renormalisation at lam nm, read off the nodes, and its slope as a share
// per nm.
fn eta_at(e: vec4<f32>, lam: f32) -> vec2<f32> {
    let x = (lam - 430.0) / 80.0;
    let rise = e.yzw - e.xyz;
    let v = e.x + dot(rise, clamp(vec3<f32>(x, x - 1.0, x - 2.0), vec3<f32>(0.0), vec3<f32>(1.0)));
    let here = select(select(rise.z, rise.y, x < 2.0), rise.x, x < 1.0);
    return vec2<f32>(v, select(0.0, here / (80.0 * max(v, 1e-3)), x > 0.0 && x < 3.0));
}

// The colour the flat metal mirrors under spectrum `spec`, when the grating
// covers `w` of it and sends J0 squared of its light, renormalised by `eta`,
// to the mirror.
fn mirror_rgb(spec: u32, sn: f32, w: f32, eta: vec4<f32>) -> vec3<f32> {
    let depth = p.b[R_CENTRE].w;
    var mw = vec4<f32>(1.0);
    if (w > 0.0) {
        mw = vec4<f32>(1.0 - w) + w * mirrored(HC_PI * depth * sn) * eta;
    }
    let at = R_SPECTRA + 4u * spec;
    return vec3<f32>(dot(p.b[at + 1u], mw), dot(p.b[at + 2u], mw), dot(p.b[at + 3u], mw));
}

// The grating's orders 1 to 3 for a light whose half-vector sum is q on the
// foil, spread by the covariance s (xx, xy, yy), `weight` as bright. sn is
// n (c_in + c_out) inside the lacquer. Each band is weighed by its efficiency
// and the renormalisation `eta`, and shifted toward where they grow across it.
fn orders(px: Px, q: vec2<f32>, s: vec3<f32>, sn: f32, spec: u32, eta: vec4<f32>,
          weight: f32) -> vec3<f32> {
    if (px.ring > 0.0) {
        return weight * hg_rings(px, q, s, sn, spec, eta);
    }
    let gx = px.g.x;
    let gy = px.g.y;
    let along = vec2<f32>(gx * s.x + gy * s.y, gx * s.y + gy * s.z);
    let s00 = gx * along.x + gy * along.y;
    let s01 = gx * along.y - gy * along.x;
    let s11 = s.x + s.z - s00;
    let qg = dot(q, px.g);
    let qt = gx * q.y - gy * q.x;
    let rho2 = dot(q, q);
    let spread = p.b[R_SPREAD];
    let iso2 = (sn * spread.y) * (sn * spread.y);
    let sgg = max(s00 + iso2 + rho2 * px.sig_f * px.sig_f, 1e-10);
    let stt0 = s11 + iso2 + rho2 * px.sig_th * px.sig_th;
    let d = 1.0 / px.inv_d;
    let phase = HC_PI * p.b[R_CENTRE].w * sn;
    var acc = vec3<f32>(0.0);
    let top = u32(p.b[R_QUALITY].x);
    for (var m = 1u; m <= top; m = m + 1u) {
        let mf = f32(m);
        let dm = d / mf;
        let stt = max(stt0 + mf * spread.x * spread.x, 1e-10);
        let slant = s01 / stt;
        let lam = dm * abs(qg - slant * qt);
        let sig_l = clamp(dm * sqrt(max(sgg - s01 * slant, 1e-10)), 0.5, 512.0);
        if (lam + 3.0 * sig_l < 360.0 || lam - 3.0 * sig_l > 830.0) {
            continue;
        }
        let n1 = exp(-0.5 * qt * qt / stt) * inverseSqrt(HC_TAU * stt);
        if (n1 < 1e-5) {
            continue;
        }
        let raw_ph = phase / max(lam, 1.0);
        let ph = min(raw_ph, 5.5);
        let two = holo_bessels(m, ph);
        let jm = two.x;
        let e = eta_at(eta, lam);
        // How fast ln(efficiency) changes with wavelength, which moves the
        // band's centre by that slope times its variance.
        var slope = e.y;
        if (raw_ph < 5.5) {
            let ratio = two.y / select(jm, 1e-6, abs(jm) < 1e-6);
            slope = slope - 2.0 * (mf - ph * ratio) / max(lam, 1.0);
        }
        let sh = clamp(slope * sig_l, -0.5, 0.5);
        let k = weight * n1 * dm * jm * jm * e.x * exp(0.5 * sh * sh);
        acc = acc + k * band(lam + sh * sig_l, sig_l, spec);
    }
    return acc;
}

fn seen_through(px: Px) -> f32 {
    return 1.0 - holo_fresnel(px.co, 1.5);
}

// n (c_in + c_out) inside the lacquer, for a light lying lt along the foil.
fn inside(px: Px, lt: vec2<f32>) -> f32 {
    let nc = lacquer();
    return nc * (sqrt(max(1.0 - dot(lt, lt) / (nc * nc), 0.0)) + px.co_in);
}

// A spot seen by the pixel: its way, its radius's sine, its cosine (0 is off).
struct Spot {
    l: vec3<f32>,
    sa: f32,
    nl: f32,
};

fn spot_at(px: Px, i: u32) -> Spot {
    var o: Spot;
    let at = R_LIGHTS + 4u * i;
    let lp = p.b[at];
    let dv = lp.xyz - px.x;
    let inv = inverseSqrt(dot(dv, dv));
    o.l = dv * inv;
    o.sa = clamp(p.b[at + 2u].x * inv, 1e-5, 0.999);
    o.nl = select(0.0, max(dot(o.l, px.n), 0.0), lp.w > 0.0);
    return o;
}

fn undimmed(px: Px, i: u32) -> f32 {
    return 1.0 - select(select(px.dim.z, px.dim.y, i == 1u), px.dim.x, i == 0u);
}

fn heading(lt: vec2<f32>) -> vec2<f32> {
    let len = length(lt);
    return select(vec2<f32>(1.0, 0.0), lt / len, len > 1e-6);
}

// One spot's blurred mirror and its gloss, `bright` as radiant. xs and xa widen
// the lobes in q and the varnish's roughness squared.
fn shade(px: Px, i: u32, sp: Spot, bright: f32, xs: vec3<f32>, xa: f32, through: f32,
         acc: ptr<function, Acc>) {
    let l = sp.l;
    let col = p.b[R_LIGHTS + 4u * i + 1u];
    let lt = vec2<f32>(dot(l, px.t), dot(l, px.b));
    let q = lt + px.vt;
    let sn = inside(px, lt);
    let ar = max(sp.sa * sp.nl, 1e-5);
    let soft = p.b[R_SPREAD].y * sn;
    let iso = soft * soft + 1e-10;
    let bl = px.spx + xs + vec3<f32>(iso, 0.0, iso);
    // Past here the mirror's lobe is below 1e-7.
    if (dot(q, q) < sp.sa * sp.sa * (10.3 + 33.0 * (bl.x + bl.z) / (ar * ar))) {
        // In the disc's own units the lamp is the unit disc. A sharp blur
        // leaves its edge; a wide one leaves a Gaussian of the same energy.
        let er = heading(lt);
        let e1 = er / ar;
        let e2 = vec2<f32>(-er.y, er.x) / sp.sa;
        let su = e1.x * e1.x * bl.x + 2.0 * e1.x * e1.y * bl.y + e1.y * e1.y * bl.z;
        let sv = e2.x * e2.x * bl.x + 2.0 * e2.x * e2.y * bl.y + e2.y * e2.y * bl.z;
        let s2 = 0.5 * (su + sv);
        let r = length(vec2<f32>(dot(q, e1), dot(q, e2)));
        let sb = sqrt(s2);
        let vv = 0.25 + s2;
        let lobe = mix(holo_cdf((1.0 - r) / max(sb, 1e-3)), exp(-0.5 * r * r / vv) / (2.0 * vv),
                       smoothstep(0.15, 0.6, sb));
        if (lobe > 1e-7) {
            let tc = (1.0 - holo_fresnel(sp.nl, 1.5)) * through;
            (*acc).lz = (*acc).lz + (bright * tc * lobe)
                * mirror_rgb(u32(col.w), sn, px.w, eta_nodes(R_ETA_MIRROR, 4u, i, px.fam));
        }
    }
    let ncl = dot(px.nc, l);
    if (ncl <= 0.0 || px.gloss <= 0.0) {
        return;
    }
    let ncv = max(dot(px.nc, px.v), 1e-4);
    let r_ang = asin(sp.sa);
    let a2 = px.a2 + xa + 0.25 * r_ang * r_ang;
    let hv = normalize(l + px.v);
    let gloss = holo_ggx(max(dot(px.nc, hv), 0.0), a2) * holo_smith(ncl, ncv, a2)
        * holo_fresnel(dot(hv, l), 1.5);
    (*acc).lc = (*acc).lc + (bright * HC_PI * ar * sp.sa * gloss * px.gloss) * col.xyz;
}

// How much of each spot's light a small element's glint, spread by `iso` in
// q, loses to the highlights curve when the element is smaller than a pixel:
// its peak is the spot's radiance, or less where the spread is wider than the
// spot's disc. The curve sees such glints only averaged, so they are rolled
// off here as a display would show them, and the look holds at any preview
// size. Highlights Off keeps all of the light, for Glow.
fn glint_dim(base: Px, iso: f32) -> vec3<f32> {
    var dim = vec3<f32>(0.0);
    if (u32(p.b[R_OUTPUT].y) == 0u) {
        return dim;
    }
    for (var i = 0u; i < holo_spots(); i = i + 1u) {
        let lp = p.b[R_LIGHTS + 4u * i];
        let dv = lp.xyz - base.x;
        let dist = length(dv);
        let sa = clamp(p.b[R_LIGHTS + 4u * i + 2u].x / dist, 1e-5, 0.999);
        let ar = sa * max(dot(dv / dist, base.n), 0.0);
        let peak = lp.w * min(1.0, 1.0 / (0.5 + 2.0 * iso / max(ar * sa, 1e-10)));
        let d = select(0.0, 1.0 - min(1.0, GLINT_WHITE / max(peak, 1e-6)), lp.w > 0.0);
        if (i == 0u) {
            dim.x = d;
        } else if (i == 1u) {
            dim.y = d;
        } else {
            dim.z = d;
        }
    }
    return dim;
}

// The arcs hairline scratches in the varnish draw round a sphere's
// highlight: their walls fan across the scratch, so one lights wherever it
// runs square to the way from the pixel's mirror point to the light.
fn hairline(h: vec4<f32>, q: vec2<f32>, sn: f32, st: vec3<f32>) -> f32 {
    if (h.z <= 0.0) {
        return 0.0;
    }
    let dir = h.xy;
    let nrm = vec2<f32>(-dir.y, dir.x);
    let sa = 0.02 * sn;
    let vt = sa * sa + dir.x * dir.x * st.x + 2.0 * dir.x * dir.y * st.y + dir.y * dir.y * st.z;
    let vn = nrm.x * nrm.x * st.x + 2.0 * nrm.x * nrm.y * st.y + nrm.y * nrm.y * st.z;
    let qa = dot(q, dir);
    let along = exp(-0.5 * qa * qa / vt) * inverseSqrt(HC_TAU * vt);
    let across = holo_box(dot(q, nrm), sn * HAIR_FAN, sqrt(vn)) / (2.0 * sn * HAIR_FAN);
    return h.z * along * across;
}

fn hairlines(px: Px, hair: ptr<function, HoloHairlines>, l: vec3<f32>, e: f32, s: vec3<f32>,
             rgb: vec3<f32>, acc: ptr<function, Acc>) {
    let hsum = l + px.v;
    let sn = max(dot(px.nc, hsum), 0.05);
    let tc = normalize(px.t - px.nc * dot(px.t, px.nc));
    let bc = cross(px.nc, tc);
    let q = vec2<f32>(dot(hsum, tc), dot(hsum, bc));
    // The walls cut through to the metal, which sends back most of the light.
    let f = 0.85 * (1.0 - holo_fresnel(dot(normalize(hsum), l), 1.5));
    let st = px.spx + s;
    var sum = 0.0;
    for (var k = 0u; k < holo_four(); k = k + 1u) {
        let late = select((*hair).h3, (*hair).h2, k == 2u);
        let h = select(late, select((*hair).h1, (*hair).h0, k == 0u), k < 2u);
        sum = sum + hairline(h, q, sn, st);
    }
    (*acc).lc = (*acc).lc + (e * f * sum) * rgb;
}

// How much of a Gaussian lobe in q, centred on -q0 with covariance s (xx, xy,
// yy) plus iso, falls on the parallelogram whose inverse has columns i0, i1.
fn rect_cover(q0: vec2<f32>, i0: vec2<f32>, i1: vec2<f32>, s: vec3<f32>, iso: f32) -> f32 {
    let ab = -(i0 * q0.x + i1 * q0.y);
    let sxx = s.x + iso;
    let syy = s.z + iso;
    // Rows of the inverse are (i0.x, i1.x) and (i0.y, i1.y).
    let va = i0.x * i0.x * sxx + 2.0 * i0.x * i1.x * s.y + i1.x * i1.x * syy;
    let vb = i0.y * i0.y * sxx + 2.0 * i0.y * i1.y * s.y + i1.y * i1.y * syy;
    // More than about five and a half sigma off it none falls.
    let off = max(abs(ab) - 1.0, vec2<f32>(0.0));
    if (off.x * off.x > 30.0 * va || off.y * off.y > 30.0 * vb) {
        return 0.0;
    }
    return holo_box(ab.x, 1.0, sqrt(va)) * holo_box(ab.y, 1.0, sqrt(vb));
}

// A direction's offset from the light at l, in q per metre of the light's
// own size, `dist` metres away.
fn across(v: vec3<f32>, l: vec3<f32>, dist: f32, px: Px) -> vec2<f32> {
    let o = (v - l * dot(l, v)) / dist;
    return vec2<f32>(dot(o, px.t), dot(o, px.b));
}

fn spot_spread(sp: Spot, lt: vec2<f32>) -> vec3<f32> {
    let er = heading(lt);
    let ar = max(sp.sa * sp.nl, 1e-5);
    return 0.5 * (ar * ar * hr_outer(er) + sp.sa * sp.sa * hr_outer(vec2<f32>(-er.y, er.x)));
}

// The three spots' mirrors and gloss. Thin marks see each a second time.
fn lamps(px: Px, through: f32, wear: bool, hair: ptr<function, HoloHairlines>,
         acc: ptr<function, Acc>) {
    let thin = px.sc > 0.002;
    for (var i = 0u; i < holo_spots(); i = i + 1u) {
        if (p.b[R_LIGHTS + 4u * i].w <= 0.0) {
            continue;
        }
        let sp = spot_at(px, i);
        if (sp.nl <= 0.0) {
            continue;
        }
        let lp = p.b[R_LIGHTS + 4u * i];
        let rgb = p.b[R_LIGHTS + 4u * i + 1u].xyz;
        let a = HC_PI * max(sp.sa * sp.nl, 1e-5) * sp.sa;
        let bright = lp.w * undimmed(px, i);
        (*acc).ed = (*acc).ed + (bright * a) * rgb;
        if (wear) {
            let lt = vec2<f32>(dot(sp.l, px.t), dot(sp.l, px.b));
            hairlines(px, hair, sp.l, lp.w * a, spot_spread(sp, lt), rgb, acc);
        }
        shade(px, i, sp, bright * select(1.0, 1.0 - px.sc, thin), vec3<f32>(0.0), 0.0, through,
              acc);
        if (thin) {
            shade(px, i, sp, bright * px.sc, px.sq, px.sa2, through, acc);
        }
    }
}

// Whether the lights' light on print, dust or a base ink shows anywhere.
fn lights_print() -> bool {
    return has(F_MASK) || p.b[R_OUTPUT].x > 1.5 || MATERIAL == 2u
        || (FULL && p.b[R_RELIEF_MORE].y > 0.0);
}

// Every light's rainbow, for a coverage of 1, and the panel's light on print
// (the last number): the spots, each twice where thin marks cross the pixel,
// then the panel's nu by nw cells. Every `parts`th of them from `part`.
fn rainbows(px: Px, through: f32, part: u32, parts: u32) -> vec4<f32> {
    let twice = select(0u, 1u, px.sc > 0.002);
    if (px.w <= 0.0 && !lights_print()) {
        return vec4<f32>(0.0);
    }
    let at = R_LIGHTS + 12u;
    let lp = p.b[at];
    let side_u = p.b[at + 2u];
    let side_w = p.b[at + 3u];
    let nu = select(max(u32(side_u.w), 1u), 1u, px.lite);
    let nw = select(max(u32(side_w.w), 1u), 1u, px.lite);
    let uh = side_u.xyz / f32(nu);
    let wh = side_w.xyz / f32(nw);
    let ut = vec2<f32>(dot(uh, px.t), dot(uh, px.b));
    let wt = vec2<f32>(dot(wh, px.t), dot(wh, px.b));
    let first = lp.xyz - side_u.xyz - side_w.xyz + uh + wh - px.x;
    let ns = holo_spots() << twice;
    let count = ns + select(0u, nu * nw, lp.w > 0.0);
    var sum = vec4<f32>(0.0);
    for (var k = part; k < count; k = k + parts) {
        var slot = 3u;
        var lt: vec2<f32>;
        var nl: f32;
        var s = px.spx;
        var e: f32;
        if (k < ns) {
            slot = k >> twice;
            if (px.w <= 0.0 || p.b[R_LIGHTS + 4u * slot].w <= 0.0) {
                continue;
            }
            let sp = spot_at(px, slot);
            nl = sp.nl;
            lt = vec2<f32>(dot(sp.l, px.t), dot(sp.l, px.b));
            s = s + spot_spread(sp, lt);
            e = p.b[R_LIGHTS + 4u * slot].w * undimmed(px, slot) * HC_PI
                * max(sp.sa * nl, 1e-5) * sp.sa;
            if (twice == 1u) {
                let marks = (k & 1u) == 1u;
                e = e * select(1.0 - px.sc, px.sc, marks);
                s = s + select(vec3<f32>(0.0), px.sq, marks);
            }
        } else {
            let c = k - ns;
            let i = c / nw;
            let cv = first + uh * (2.0 * f32(i)) + wh * (2.0 * f32(c - i * nw));
            let inv = inverseSqrt(dot(cv, cv));
            let l = cv * inv;
            nl = dot(px.n, l);
            lt = vec2<f32>(dot(l, px.t), dot(l, px.b));
            let du = (ut - lt * dot(l, uh)) * inv;
            let dw = (wt - lt * dot(l, wh)) * inv;
            e = lp.w * 4.0 * abs(du.x * dw.y - du.y * dw.x);
            s = s + px.sc * px.sq + (2.0 / 3.0) * (hr_outer(du) + hr_outer(dw));
            sum.w = sum.w + select(0.0, e, nl > 0.0);
        }
        if (nl <= 0.0 || e <= 0.0 || px.w <= 0.0) {
            continue;
        }
        let weight = e * (1.0 - holo_fresnel(nl, 1.5)) * through;
        let c = orders(px, lt + px.vt, s, inside(px, lt), u32(p.b[R_LIGHTS + 4u * slot + 1u].w),
                       eta_nodes(R_ETA, 4u, slot, px.fam), weight);
        sum = sum + vec4<f32>(c, 0.0);
    }
    return sum;
}

// The panel's mirror and gloss, each as one crisp rectangle. Its rainbow comes
// from rainbows().
fn panel(px: Px, through: f32, acc: ptr<function, Acc>) {
    let at = R_LIGHTS + 12u;
    let lp = p.b[at];
    if (lp.w <= 0.0) {
        return;
    }
    let col = p.b[at + 1u];
    let spec = u32(col.w);
    let uh = p.b[at + 2u];
    let wh = p.b[at + 3u];

    // The mirror and the gloss: each reflection lobe over the panel's outline.
    let dv = lp.xyz - px.x;
    let dist = length(dv);
    let l = dv / dist;
    let nl = dot(px.n, l);
    if (nl > 0.0) {
        let du = across(uh.xyz, l, dist, px);
        let dw = across(wh.xyz, l, dist, px);
        let det = du.x * dw.y - du.y * dw.x;
        if (abs(det) > 1e-9) {
            let lt = vec2<f32>(dot(l, px.t), dot(l, px.b));
            let q0 = lt + px.vt;
            let nc = lacquer();
            let ci = sqrt(max(1.0 - dot(lt, lt) / (nc * nc), 0.0));
            let sn = nc * (ci + px.co_in);
            let soft = p.b[R_SPREAD].y * sn;
            let iso = soft * soft + 1e-10;
            // The inverse of the matrix whose columns are du and dw.
            let i0 = vec2<f32>(dw.y, -du.y) / det;
            let i1 = vec2<f32>(-dw.x, du.x) / det;
            // The mirror, then the coat's lobe (about as wide in q as its
            // roughness), each also as thin marks see it on their own.
            let thin = px.sc > 0.002;
            let snc = dot(px.nc, l + px.v);
            var covers = vec4<f32>(0.0);
            for (var k = 0u; k < holo_four(); k = k + 1u) {
                let marks = (k & 1u) == 1u;
                let coat = k >= 2u;
                if ((marks && !thin) || (coat && px.gloss <= 0.0)) {
                    continue;
                }
                var s = px.spx + select(vec3<f32>(0.0), px.sq, marks);
                var v = iso;
                if (coat) {
                    s = px.cspx;
                    v = 0.5 * select(px.a2, px.a2 + px.sa2, marks) * snc * snc;
                }
                let c = rect_cover(q0, i0, i1, s, v);
                if (k == 0u) {
                    covers.x = c;
                } else if (k == 1u) {
                    covers.y = c;
                } else if (k == 2u) {
                    covers.z = c;
                } else {
                    covers.w = c;
                }
            }
            var cover = covers.x;
            var gloss = covers.z;
            if (thin) {
                cover = mix(cover, covers.y, px.sc);
                gloss = mix(gloss, covers.w, px.sc);
            }
            if (cover > 1e-6) {
                let tc = (1.0 - holo_fresnel(nl, 1.5)) * through;
                let eta = eta_nodes(R_ETA_MIRROR, 4u, 3u, px.fam);
                (*acc).lz = (*acc).lz + (lp.w * tc * cover) * mirror_rgb(spec, sn, px.w, eta);
            }
            if (px.gloss > 0.0) {
                (*acc).lc = (*acc).lc
                    + (lp.w * gloss * px.gloss * holo_fresnel(nl, 1.5)) * col.xyz;
            }
        }
    }
}

// The studio's grey radiance toward d, blurred by sqrt(blur2) radians.
fn studio(d: vec3<f32>, blur2: f32) -> f32 {
    let e = p.b[R_STUDIO_LEVELS].w * smoothstep(-0.15, 0.15, d.z);
    return e + softboxes_far(d, EDGE * EDGE + blur2);
}

fn softboxes(d: vec3<f32>, sg: f32) -> f32 {
    var e = 0.0;
    for (var i = 0u; i < holo_four(); i = i + 1u) {
        let c = p.b[R_STUDIO + 3u * i];
        if (c.w <= 0.0) {
            continue;
        }
        let dc = dot(d, c.xyz);
        if (dc <= 0.05) {
            continue;
        }
        let er = p.b[R_STUDIO + 3u * i + 1u];
        let et = p.b[R_STUDIO + 3u * i + 2u];
        let ax = atan(dot(d, er.xyz) / dc);
        if (abs(ax) > er.w + 5.5 * sg) {
            continue;
        }
        let ay = atan(dot(d, et.xyz) / dc);
        if (abs(ay) > et.w + 5.5 * sg) {
            continue;
        }
        e = e + c.w * holo_box(ax, er.w, sg) * holo_box(ay, et.w, sg);
    }
    return e;
}

// The Environment layer at texel position c, bilinear, held at its edges.
// Its size comes from the caller, as map_luma's does.
fn env_tap(c: vec2<f32>, dims: vec2<i32>) -> vec3<f32> {
    let q = c - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let hi = dims - vec2<i32>(1);
    let a = textureLoad(environment, clamp(i, vec2<i32>(0), hi), 0).rgb;
    let b = textureLoad(environment, clamp(i + vec2<i32>(1, 0), vec2<i32>(0), hi), 0).rgb;
    let cc = textureLoad(environment, clamp(i + vec2<i32>(0, 1), vec2<i32>(0), hi), 0).rgb;
    let d = textureLoad(environment, clamp(i + vec2<i32>(1, 1), vec2<i32>(0), hi), 0).rgb;
    return mix(mix(a, b, f.x), mix(cc, d, f.x), f.y);
}

// What the Environment layer shows toward d, blurred by `blur` radians with
// up to `taps` samples on a disc.
fn env_picture(d: vec3<f32>, blur: f32, taps: u32) -> vec3<f32> {
    let dims = vec2<f32>(textureDimensions(environment));
    let c = (0.5 + 0.5 * vec2<f32>(d.x, -d.y)) * dims;
    let rad = min(0.75 * blur * dims.x, 0.25 * dims.x);
    let one = rad < 0.75 || taps <= 1u;
    let count = select(taps, 1u, one);
    let n = f32(taps - 1u);
    var acc = vec3<f32>(0.0);
    for (var i = 0u; i < count; i = i + 1u) {
        var at = c;
        if (i > 0u) {
            let k = i - 1u;
            let a = 2.39996 * f32(k);
            let r = rad * sqrt((f32(k) + 0.5) / n);
            at = c + r * vec2<f32>(cos(a), sin(a));
        }
        acc = acc + env_tap(at, vec2<i32>(dims));
    }
    if (one) {
        return max(acc, vec3<f32>(0.0));
    }
    return max(acc / f32(taps), vec3<f32>(0.0));
}

// Everything around the sheet toward d: the studio, the Environment layer in
// its place as far as its Amount says.
fn seen_around(d: vec3<f32>, blur2: f32, taps: u32) -> vec3<f32> {
    let st = vec3<f32>(studio(d, blur2));
    if (!has(F_ENVIRONMENT)) {
        return st;
    }
    let amount = p.b[R_MAPS].z;
    return st * max(1.0 - amount, 0.0) + amount * env_picture(d, sqrt(blur2), taps);
}

fn surround(d: vec3<f32>, blur: f32, taps: u32) -> vec3<f32> {
    return seen_around(d, blur * blur, taps);
}

// The studio in the mirror, before the metal's colour.
fn mirror_around(px: Px, tv: f32) -> vec3<f32> {
    let soft = 2.0 * lacquer() * px.co_in * p.b[R_SPREAD].y;
    let wide = px.spx + px.sc * px.sq;
    let co = max(px.co, 0.05);
    let blur2 = (soft * soft + 0.5 * (wide.x + wide.z)) / (co * co);
    return (tv * tv) * seen_around(2.0 * px.co * px.n - px.v, blur2, 9u);
}

fn coat_around(px: Px) -> vec3<f32> {
    if (px.gloss <= 0.0) {
        return vec3<f32>(0.0);
    }
    let ncv = max(dot(px.nc, px.v), 1e-4);
    let a2 = px.a2 + px.sc * px.sa2;
    // The coat's share of the studio: Brian Karis's fit of the
    // environment BRDF ("Physically Based Shading on Mobile", Epic
    // Games, 2014), its published constants.
    let r = sqrt(sqrt(a2)) * vec4<f32>(-1.0, -0.0275, -0.572, 0.022)
        + vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let a004 = min(r.x * r.x, exp2(-9.28 * ncv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return ((0.04 * ab.x + ab.y) * px.gloss)
        * seen_around(2.0 * ncv * px.nc - px.v, 2.0 * a2, 5u);
}

// The studio split into colour by the grating: every bin, or every other on
// Draft and for a small element, from both sides; every `parts`th from `part`.
fn rainbow_around(px: Px, tv: f32, part: u32, parts: u32) -> vec3<f32> {
    var lo = vec3<f32>(0.0);
    let spread = p.b[R_SPREAD];
    let wide = px.spx + px.sc * px.sq;
    let pix = 0.5 * (wide.x + wide.z);
    let eta = eta_nodes(R_ETA_ENV, 1u, 0u, px.fam);
    let phase = HC_PI * p.b[R_CENTRE].w;
    let narrow = (25.0 * px.inv_d) * (25.0 * px.inv_d);
    let step = select(u32(p.b[R_QUALITY].y), 2u, px.lite);
    for (var k = part; k < holo_two() * (6u / step); k = k + parts) {
        let j = (k >> 1u) * step;
        var lam = 425.0 + 50.0 * f32(j);
        var wj = p.b[R_BINS + j].xyz;
        if (px.lite) {
            lam = lam + 25.0;
            wj = wj + p.b[R_BINS + j + 1u].xyz;
        }
        let rho = lam * px.inv_d;
        let across_g = (rho * px.sig_f) * (rho * px.sig_f);
        let along_g = spread.x * spread.x + (rho * px.sig_th) * (rho * px.sig_th);
        let lt = select(-rho, rho, (k & 1u) == 0u) * px.g - px.vt;
        let r2 = dot(lt, lt);
        if (r2 >= 0.995) {
            continue;
        }
        let ci = sqrt(1.0 - r2);
        let d = lt.x * px.t + lt.y * px.b + ci * px.n;
        let sn = inside(px, lt);
        let iso = (sn * spread.y) * (sn * spread.y) + pix;
        let blur2 = max(sqrt((iso + across_g) * (iso + along_g)), narrow) / max(ci, 0.05);
        let j1 = holo_bessels(1u, min(phase * sn / lam, 5.5)).x;
        let gain = (1.0 - holo_fresnel(ci, 1.5)) * j1 * j1 * eta_at(eta, lam).x;
        lo = lo + (gain * dot(seen_around(d, blur2, 4u), HC_LUMA)) * wj;
    }
    return tv * lo;
}

fn qk(x: vec3<f32>, t: vec3<f32>, b: vec3<f32>, eye: vec3<f32>, kp: vec3<f32>) -> vec2<f32> {
    let h = normalize(kp - x) + normalize(eye - x);
    return vec2<f32>(dot(h, t), dot(h, b));
}

// Where the brightest light is, or the eye when there is none.
fn key_light(eye: vec3<f32>) -> vec3<f32> {
    let key = i32(p.b[R_OUTPUT].z);
    if (key >= 0) {
        return p.b[R_LIGHTS + 4u * u32(key)].xyz;
    }
    return eye;
}

// How the way u to a point `dist` metres off turns as x moves: xx, xy, yy.
fn turning(u: vec3<f32>, dist: f32, t: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let f = vec2<f32>(dot(u, t), dot(u, b));
    return (vec3<f32>(1.0, 0.0, 1.0) - hr_outer(f)) / dist;
}

// The pixel footprint in q, from how fast the brightest light's half-vector
// sum moves across one pixel.
fn footprint(x: vec3<f32>, t: vec3<f32>, b: vec3<f32>, eye: vec3<f32>, kp: vec3<f32>,
             snk: f32, px_m: f32) -> vec3<f32> {
    let dk = length(kp - x);
    let de = length(eye - x);
    let m = turning((kp - x) / dk, dk, t, b) + turning((eye - x) / de, de, t, b);
    let fw = (abs(m.xy) + abs(m.yz)) * px_m;
    let cap = 0.09 * snk * snk;
    return vec3<f32>(min(fw.x * fw.x / HC_TAU, cap), 0.0, min(fw.y * fw.y / HC_TAU, cap));
}

// What the shutter sweeps: how far the brightest light's half-vector sum at
// this point of the sheet moved since the pose at the shutter's start, as a
// uniform streak (its variance is a twelfth of its square).
fn shutter(p_mm: vec2<f32>, x: vec3<f32>, t: vec3<f32>, b: vec3<f32>, eye: vec3<f32>,
           kp: vec3<f32>) -> vec3<f32> {
    let pt = p.b[R_PREV_T];
    if (pt.w <= 0.0) {
        return vec3<f32>(0.0);
    }
    let pb = p.b[R_PREV_B].xyz;
    let pk = p.b[R_PREV_KEY];
    let xp = (pt.xyz * p_mm.x + pb * p_mm.y) * 1e-3;
    let kp0 = select(eye, pk.xyz, pk.w > 0.5);
    var dq = qk(x, t, b, eye, kp) - qk(xp, pt.xyz, pb, eye, kp0);
    let len = length(dq);
    if (len > 0.2) {
        dq = dq * (0.2 / len);
    }
    return hr_outer(dq) / 12.0;
}

fn luma_of(c: vec4<f32>) -> f32 {
    return clamp(dot(c.rgb, HC_LUMA), 0.0, 1.0);
}

// A frame tipped by slope s: normal n - s.x t - s.y b, x axis kept as near t
// as it can be.
struct Frame {
    t: vec3<f32>,
    b: vec3<f32>,
    n: vec3<f32>,
};

fn tipped(t: vec3<f32>, b: vec3<f32>, n: vec3<f32>, s: vec2<f32>) -> Frame {
    var f: Frame;
    f.n = normalize(n - s.x * t - s.y * b);
    f.t = normalize(t - f.n * dot(t, f.n));
    f.b = cross(f.n, f.t);
    return f;
}

// The relief at this pixel, the sheet's waves, the varnish's ripple, the
// embossed lines and the bow, as slopes and covariances.
struct Surf {
    // The board (foil and varnish together) and the varnish alone.
    sb: vec2<f32>,
    cb: vec3<f32>,
    sc: vec2<f32>,
    cc: vec3<f32>,
    // Thin marks: share of the pixel and covariance inside them.
    c: f32,
    cs: vec3<f32>,
    varnish: bool,
};

// A Height map texel past the picture's edge: repeated (0), mirrored (1) or
// held at the edge (2).
fn height_texel(i: vec2<i32>, dims: vec2<i32>, wrap: u32) -> f32 {
    var at = ((i % dims) + dims) % dims;
    if (wrap == 1u) {
        let m = ((i % (2 * dims)) + 2 * dims) % (2 * dims);
        at = select(m, 2 * dims - vec2<i32>(1) - m, m >= dims);
    } else if (wrap == 2u) {
        at = clamp(i, vec2<i32>(0), dims - vec2<i32>(1));
    }
    return luma_of(textureLoad(height_map, at, 0));
}

// The Height map's brightness at texel position t, bilinear, its four
// texels read in one loop.
fn height_at(t: vec2<f32>, dims: vec2<i32>, wrap: u32) -> f32 {
    let q = t - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    var h = 0.0;
    for (var k = 0u; k < holo_four(); k = k + 1u) {
        let o = vec2<u32>(k & 1u, k >> 1u);
        let w = select(1.0 - f, f, o == vec2<u32>(1u));
        h = h + w.x * w.y * height_texel(i + vec2<i32>(o), dims, wrap);
    }
    return h;
}

// Tap o's weights in the slope of the 2 by 2 quarter whose first tap is c,
// zero outside it.
fn height_quarter(o: vec2<f32>, c: vec2<f32>) -> vec2<f32> {
    let d = o - c;
    let inside = all(d >= vec2<f32>(0.0)) && all(d <= vec2<f32>(1.0));
    return select(vec2<f32>(0.0), vec2<f32>(2.0 * d.x - 1.0, 1.0 - 2.0 * d.y), inside);
}

// The Height map as relief: a Sobel slope over the pixel, repeated `reps`
// times across the sheet, and the spread of the four quarter slopes as what
// the pixel cannot resolve. Slopes are height per width of the map.
fn height_relief(xy: vec2<i32>, reps: f32, wrap: u32) -> HoloRelief {
    var r: HoloRelief;
    let di = vec2<i32>(textureDimensions(height_map));
    let dims = vec2<f32>(di);
    // Mirrored copies alternate, so the position runs on over the whole sheet;
    // held edges keep each copy to itself.
    let u = (vec2<f32>(xy) + 0.5) / dims * reps;
    let t0 = select(fract(u), u, wrap == 1u) * dims;
    let st = max(reps, 1.0);
    // The nine taps summed one by one into the Sobel slope and the slopes of
    // the four quarters, so the read is compiled once. The picture's y runs
    // down, the sheet's up.
    var sobel = vec2<f32>(0.0);
    var s0 = vec2<f32>(0.0);
    var s1 = vec2<f32>(0.0);
    var s2 = vec2<f32>(0.0);
    var s3 = vec2<f32>(0.0);
    for (var k = 0u; k < holo_nine(); k = k + 1u) {
        let o = vec2<f32>(f32(k % 3u) - 1.0, f32(k / 3u) - 1.0);
        let h = height_at(t0 + st * o, di, wrap);
        sobel = sobel + h * vec2<f32>(o.x * (2.0 - abs(o.y)), -o.y * (2.0 - abs(o.x)));
        s0 = s0 + h * height_quarter(o, vec2<f32>(-1.0, -1.0));
        s1 = s1 + h * height_quarter(o, vec2<f32>(0.0, -1.0));
        s2 = s2 + h * height_quarter(o, vec2<f32>(-1.0, 0.0));
        s3 = s3 + h * height_quarter(o, vec2<f32>(0.0, 0.0));
    }
    let mean = sobel / (8.0 * st);
    let k = 1.0 / (2.0 * st);
    let q0 = s0 * k;
    let q1 = s1 * k;
    let q2 = s2 * k;
    let q3 = s3 * k;
    let cv = hr_outer(q0 - mean) + hr_outer(q1 - mean) + hr_outer(q2 - mean)
        + hr_outer(q3 - mean);
    r.m = mean * dims.x;
    r.cv = 0.25 * cv * dims.x * dims.x;
    return r;
}

// Pixel `at` on the sheet, mm from its middle, y up.
fn sheet_mm(at: vec2<f32>) -> vec2<f32> {
    let size = p.b[R_SIZE];
    return vec2<f32>((at.x + 0.5 - 0.5 * size.x) * size.z, (0.5 * size.y - at.y - 0.5) * size.z);
}

// The least corner of xy's group of 8 by 8 in the relief's tiles, or -1e9
// when a group is too wide for its scratches to be gathered together.
fn relief_corner(xy: vec2<i32>) -> vec2<f32> {
    let rel = p.b[R_RELIEF];
    if (!SHARES || rel.x > 0.5 || rel.y == 0.0 || has(F_HEIGHT)
        || 8.0 * p.b[R_SIZE].z > HR_CELL * rel.z) {
        return vec2<f32>(-1e9);
    }
    let first = (xy / 8) * 8;
    return sheet_mm(vec2<f32>(vec2<i32>(first.x, first.y + 7))) / rel.z;
}

fn gather_relief(group: vec2<u32>, index: u32) {
    let lo = relief_corner(vec2<i32>(8u * group));
    if (lo.x > -1e8) {
        let rel = p.b[R_RELIEF];
        let hi = sheet_mm(vec2<f32>(8u * group + vec2<u32>(7u, 0u))) / rel.z;
        let salt = hr_salt(u32(p.b[R_RELIEF_MORE].z), 0u);
        hr_gather(index, lo, hi, 0.59841342 * p.b[R_SIZE].z / rel.z, salt);
    }
    workgroupBarrier();
}

fn surface(p_mm: vec2<f32>, smm: f32, xy: vec2<i32>) -> Surf {
    var sf: Surf;
    let head = p.b[R_WAVE_HEAD];
    let nb = u32(head.x);
    let ncoat = u32(head.y);
    let n = min(nb + ncoat + u32(head.z), 32u);
    // Filtered a little wider than the pixel, as the relief is.
    let s2 = 2.25 * smm * smm;
    for (var k = 0u; k < n; k = k + 1u) {
        let w = p.b[R_WAVES + k];
        let f = w.xy;
        let arg = HC_TAU * (dot(f, p_mm) + w.w);
        let g = exp(-19.74 * dot(f, f) * s2);
        let amp = HC_TAU * w.z;
        let sl = (g * amp * cos(arg)) * f;
        let cv = 0.5 * (1.0 - g * g) * amp * amp * hr_outer(f);
        let coat = (k >= nb && k < nb + ncoat) || (k >= nb + ncoat && head.w > 0.5);
        if (coat) {
            sf.sc = sf.sc + sl;
            sf.cc = sf.cc + cv;
        } else {
            sf.sb = sf.sb + sl;
            sf.cb = sf.cb + cv;
        }
    }
    // The bow: z = sag (2x / W)^2.
    let bow = p.b[R_BOW];
    if (bow.x != 0.0) {
        if (bow.y < 0.5) {
            sf.sb.x = sf.sb.x + 2.0 * bow.x * p_mm.x / (bow.z * bow.z);
        } else {
            sf.sb.y = sf.sb.y + 2.0 * bow.x * p_mm.y / (bow.w * bow.w);
        }
    }
    let rel = p.b[R_RELIEF];
    let more = p.b[R_RELIEF_MORE];
    var r: HoloRelief;
    if (has(F_HEIGHT)) {
        r = height_relief(xy, more.x, u32(more.w));
    } else if (rel.x < 6.5 && rel.y != 0.0) {
        r = holo_relief(u32(rel.x), p_mm / rel.z, smm / rel.z, u32(more.z), relief_corner(xy));
    }
    let k = rel.y;
    sf.varnish = rel.w > 0.5;
    if (sf.varnish) {
        sf.sc = sf.sc + k * r.m;
        sf.cc = sf.cc + k * k * r.cv;
    } else {
        sf.sb = sf.sb + k * r.m;
        sf.cb = sf.cb + k * k * r.cv;
    }
    sf.c = r.c;
    sf.cs = k * k * r.cs;
    return sf;
}

// The Direction or Pitch map's brightness at texel position c, bilinear,
// held at its edges.
fn map_tap(which: u32, at: vec2<i32>) -> f32 {
    if (which == 0u) {
        return luma_of(textureLoad(direction_map, at, 0));
    }
    return luma_of(textureLoad(pitch_map, at, 0));
}

fn map_dims(which: u32) -> vec2<i32> {
    if (which == 0u) {
        return vec2<i32>(textureDimensions(direction_map));
    }
    return vec2<i32>(textureDimensions(pitch_map));
}

fn map_luma(which: u32, c: vec2<f32>, dims: vec2<i32>) -> f32 {
    let q = c - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let hi = dims - vec2<i32>(1);
    let a = map_tap(which, clamp(i, vec2<i32>(0), hi));
    let b = map_tap(which, clamp(i + vec2<i32>(1, 0), vec2<i32>(0), hi));
    let cc = map_tap(which, clamp(i + vec2<i32>(0, 1), vec2<i32>(0), hi));
    let d = map_tap(which, clamp(i + vec2<i32>(1, 1), vec2<i32>(0), hi));
    return mix(mix(a, b, f.x), mix(cc, d, f.x), f.y);
}

// The Direction map's brightness gradient at c by central differences h
// pixels apart, per pixel, with y up.
fn map_grad(c: vec2<f32>, h: f32, dims: vec2<i32>) -> vec2<f32> {
    // The four reads in one loop: right less left, then up less down.
    var g = vec2<f32>(0.0);
    for (var k = 0u; k < holo_four(); k = k + 1u) {
        let fore = k == 0u || k == 3u;
        let along = select(vec2<f32>(0.0, h), vec2<f32>(h, 0.0), k < 2u);
        let l = map_luma(0u, c + select(-along, along, fore), dims);
        let sgn = select(-1.0, 1.0, fore);
        if (k < 2u) {
            g.x = g.x + sgn * l;
        } else {
            g.y = g.y - sgn * l;
        }
    }
    return g / (2.0 * h);
}

// Grooves along the Direction map's edges: the groove normal follows the
// brightness gradient, and falls back to `fb` where the map is flat. The
// gradient is taken from the map blurred over a small window (most of a
// millimetre, never under one and a half pixels), at nine points across it,
// and the nine are summed as a structure tensor, so a thin stroke gives one
// calm direction across its whole width instead of flipping at its middle.
// Directions add as doubled angles, since a groove and its reverse are the
// same groove; where they disagree the grooves stray, which widens `sig`.
fn edge_grooves(xy: vec2<i32>, px_mm: f32, fb: vec2<f32>, sig: ptr<function, f32>) -> vec2<f32> {
    let c = vec2<f32>(xy) + 0.5;
    let rad = clamp(0.8 / px_mm, 1.5, 40.0);
    let h = 0.5 * rad;
    var j = vec3<f32>(0.0);
    var wsum = 0.0;
    let dims = map_dims(0u);
    for (var k = 0u; k < holo_nine(); k = k + 1u) {
        let o = vec2<f32>(f32(k % 3u) - 1.0, f32(k / 3u) - 1.0);
        let wt = exp(-0.5 * dot(o, o));
        let g = map_grad(c + 0.6 * rad * o, h, dims) / px_mm;
        j = j + wt * hr_outer(g);
        wsum = wsum + wt;
    }
    j = j / wsum;
    let tr = j.x + j.z;
    let dm2 = vec2<f32>(j.x - j.z, 2.0 * j.y);
    let len = length(dm2);
    // A soft hand-over to the fallback, so the edge of a stroke's reach is
    // not a hard step. Where the window's directions disagree (tight turns,
    // crossing strokes) the grooves lean back toward the fallback and stray
    // more, so the colour blurs there instead of hatching.
    let agree = len / max(tr, 1e-12);
    let edge = tr / (tr + 0.1) * smoothstep(0.25, 0.75, agree);
    let dm = select(vec2<f32>(1.0, 0.0), dm2 / max(len, 1e-12), len > 1e-12);
    let dfb = vec2<f32>(fb.x * fb.x - fb.y * fb.y, 2.0 * fb.x * fb.y);
    let d = edge * dm + (1.0 - edge) * dfb;
    let th = 0.5 * atan2(d.y, d.x);
    let stray = (tr / (tr + 0.1)) * (1.0 - agree) * 0.7;
    *sig = sqrt((*sig) * (*sig) + stray * stray);
    return vec2<f32>(cos(th), sin(th));
}

// Where 1 / pitch `inv_d` sits among the renormalisation's three families,
// whose 1 / pitch run downward: 0 at or above the first, 2 at or below the
// last, linear between.
fn family(inv_d: f32) -> f32 {
    let f = p.b[R_FAMILIES];
    if (inv_d >= f.x) {
        return 0.0;
    }
    if (inv_d >= f.y) {
        return (f.x - inv_d) / max(f.x - f.y, 1e-9);
    }
    return min(1.0 + (f.y - inv_d) / max(f.y - f.z, 1e-9), 2.0);
}

// Vortex: one spiral grating about the centre. Its grooves run out from the
// centre there, at 45 degrees at the Swirl radius and round it at the rim, so
// the pitch shrinks toward the middle; coverage bands follow the spiral.
// Writes the groove normal, pitch, strays and the bands' coverage.
fn vortex(p_mm: vec2<f32>, smm: f32, px: ptr<function, Px>, cover: ptr<function, f32>) {
    let v = p.b[R_VORTEX];
    let swirl = v.x;
    let hand = v.y;
    let spin = p.b[R_MAPS].w;
    let cs = vec2<f32>(cos(spin), sin(spin));
    let d0 = p_mm - p.b[R_CENTRE].xy;
    // Turn the point back by Spin, work in the spiral's own frame, then turn
    // the groove normal forward again.
    let dd = vec2<f32>(cs.x * d0.x + cs.y * d0.y, -cs.y * d0.x + cs.x * d0.y);
    let dl = length(dd);
    let r = max(dl, 0.02);
    let rh = select(vec2<f32>(1.0, 0.0), dd / dl, dl > 1e-6);
    let th = vec2<f32>(-rh.y, rh.x);
    let k = hand * swirl / r;
    let gl = normalize(rh + k * th);
    (*px).g = vec2<f32>(cs.x * gl.x - cs.y * gl.y, cs.y * gl.x + cs.x * gl.y);
    (*px).inv_d = (*px).inv_d * sqrt(1.0 + k * k);
    let r2 = r * r;
    let s2 = r2 + swirl * swirl;
    let turn = sqrt(1.0 / r2 + (swirl / s2) * (swirl / s2)) * smm;
    (*px).sig_th = sqrt(3.046e-6 + turn * turn);
    let stretch = swirl * swirl / (r * s2) * smm;
    (*px).sig_f = sqrt(4e-6 + stretch * stretch);
    let bands = v.z;
    if (bands <= 0.0) {
        return;
    }
    let rb = max(swirl, 1.0);
    let per = bands / HC_TAU;
    let xi = per * (atan2(dd.y, dd.x) + hand * r / rb);
    let h = 0.5 * per * sqrt(1.0 / r2 + 1.0 / (rb * rb)) * 2.50662827 * smm;
    var on = step(fract(xi), 0.5);
    if (h >= 1e-4) {
        on = (band_area(xi + h) - band_area(xi - h)) / (2.0 * h);
    }
    *cover = 1.0 - v.w * on;
}

// How much of the bands' first halves lies below x: half a band per whole
// band, plus the part of this one.
fn band_area(x: f32) -> f32 {
    return 0.5 * floor(x) + min(fract(x), 0.5);
}

// The layer's alpha in halved copy `level` (1 is half size), nothing
// outside.
fn bevel_texel(level: u32, c: vec2<i32>, dims: vec2<i32>) -> f32 {
    if (any(c < vec2<i32>(0)) || any(c >= dims)) {
        return 0.0;
    }
    return textureLoad(bevel_mips, c, i32(level) - 1).a;
}

// The cubic B-spline's four weights at t, and their slopes.
fn bevel_spline(t: f32) -> vec4<f32> {
    let u = 1.0 - t;
    let t2 = t * t;
    return vec4<f32>(u * u * u, 3.0 * t2 * t - 6.0 * t2 + 4.0,
                     -3.0 * t2 * t + 3.0 * t2 + 3.0 * t + 1.0, t2 * t) / 6.0;
}

fn bevel_dspline(t: f32) -> vec4<f32> {
    let u = 1.0 - t;
    return vec4<f32>(-u * u, 3.0 * t * t - 4.0 * t, -3.0 * t * t + 2.0 * t + 1.0, t * t) / 2.0;
}

// The alpha at c (pixel units of the layer, which is d0 pixels) read from
// halved copy `level` (dims texels) through a cubic B-spline, so it is smooth
// with no blocks, and its slope per pixel along x and y (y down).
fn bevel_level(level: u32, c0: vec2<f32>, d0: vec2<f32>, dims: vec2<i32>) -> vec3<f32> {
    let k = vec2<f32>(dims) / d0;
    let q = c0 * k - 0.5;
    let i = vec2<i32>(floor(q));
    let f = q - floor(q);
    let wx = bevel_spline(f.x);
    let wy = bevel_spline(f.y);
    let dx = bevel_dspline(f.x);
    let dy = bevel_dspline(f.y);
    var acc = vec3<f32>(0.0);
    for (var y = 0u; y < holo_four(); y = y + 1u) {
        for (var x = 0u; x < holo_four(); x = x + 1u) {
            let a = bevel_texel(level, i + vec2<i32>(i32(x) - 1, i32(y) - 1), dims);
            acc = acc + a * vec3<f32>(wx[x] * wy[y], dx[x] * wy[y] * k.x, wx[x] * dy[y] * k.y);
        }
    }
    return acc;
}

// The inverse of the error function, to within a few parts in a thousand:
// Sergei Winitzki's closed form with a = 0.147 ("A handy approximation for
// the error function and its inverse", 2008).
fn bevel_erfinv(x: f32) -> f32 {
    let w = log(max(1.0 - x * x, 1e-7));
    let t = 4.3307 + 0.5 * w;
    return sign(x) * sqrt(sqrt(t * t - w / 0.147) - t);
}

// Bevel from alpha: the layer's alpha blurred over about half the bevel's
// width (wider with Softness), read between two halved copies, gives how far
// in from the outline each pixel lies and which way the outline runs. The
// wall's profile turns that into a slope, so the sheet is pressed into a
// raised or sunk logo whose shoulders catch the lights. Where a stroke is
// narrower than the wall, the blurred alpha flattens and so does the slope.
// The packer holds the wall to what the halved copies can blur (surface.rs),
// so it is the same share of the sheet at every raster size.
// Returns the slope and the variance of what the pixel cannot resolve.
fn bevel(xy: vec2<i32>) -> vec4<f32> {
    let bv = p.b[R_BEVEL];
    let px_mm = p.b[R_SIZE].z;
    let profile = u32(bv.z);
    let reach = select(1.0, 2.0, profile == 2u);
    let r_px = bv.x * reach / px_mm;
    let sigma = max(0.45 * r_px * (1.0 + bv.w), 0.8);
    let top = max(textureNumLevels(bevel_mips), 1u);
    let lf = clamp(log2(sigma / 0.645), 1.0, f32(top));
    let l0 = u32(floor(lf));
    let l1 = min(l0 + 1u, top);
    let d0 = vec2<f32>(textureDimensions(src));
    let dims0 = vec2<i32>(textureDimensions(bevel_mips, i32(l0) - 1));
    let dims1 = vec2<i32>(textureDimensions(bevel_mips, i32(l1) - 1));
    let c0 = vec2<f32>(xy) + 0.5;
    var v = vec3<f32>(0.0);
    for (var k = 0u; k < holo_two(); k = k + 1u) {
        let hi = k == 1u;
        let wt = select(1.0 - fract(lf), fract(lf), hi);
        v = v + wt * bevel_level(select(l0, l1, hi), c0, d0, select(dims0, dims1, hi));
    }
    let u = clamp(2.0 * v.x - 1.0, 0.0, 0.9999);
    if (u <= 0.0) {
        return vec4<f32>(0.0);
    }
    // How far in, in blur widths, then as a share of the wall.
    let z = 1.41421356 * bevel_erfinv(u);
    let t = z * sigma / r_px;
    var wall = 0.0;
    if (t < 1.0) {
        if (profile == 1u) {
            // A flat slope with rounded ends a fifth of the wall long.
            wall = 1.25 * clamp(min(t, 1.0 - t) / 0.2, 0.0, 1.0);
        } else if (profile == 2u) {
            // A cushion: steepest at the outline, level at its top.
            wall = 2.0 * (1.0 - t);
        } else {
            wall = 1.5707963 * sin(HC_PI * t);
        }
    }
    if (profile == 3u) {
        wall = -wall;
    }
    // The blurred alpha's slope divided by a straight edge's, so the
    // direction is the outline's and a thin stroke's middle stays level.
    let edge = exp(-0.5 * z * z) * 0.39894228 / sigma;
    let dir = vec2<f32>(v.y, -v.z) / max(edge, 1e-4);
    let s = (bv.y / (bv.x * reach)) * wall * dir;
    let spread = 0.5 * length(s) / max(r_px, 1.0);
    return vec4<f32>(s, spread * spread, 0.0);
}

// The light that changes slowly across the sheet: every rainbow, for a coverage
// of 1, the studio in the mirror and in the coat, the panel's light on print.
struct Slow {
    lo: vec3<f32>,
    lz: vec3<f32>,
    lc: vec3<f32>,
    ed: f32,
};

// One of `parts` shares of the slow light of px.
fn slow_light(px: Px, through: f32, part: u32, parts: u32) -> Slow {
    var s: Slow;
    let own = rainbows(px, through, part, parts);
    s.lo = own.xyz;
    s.ed = own.w;
    if (px.w > 0.0) {
        s.lo = s.lo + rainbow_around(px, through, part, parts);
    }
    if (part == 0u) {
        s.lz = mirror_around(px, through);
    }
    if (part + 1u == parts) {
        s.lc = coat_around(px);
    }
    return s;
}

// Every light on the element px describes; `held` is its slow light if `calm`.
fn lit(px: Px, wear: bool, hair: ptr<function, HoloHairlines>, calm: bool, held: Slow) -> Acc {
    var acc: Acc;
    acc.lo = vec3<f32>(0.0);
    acc.lz = vec3<f32>(0.0);
    acc.lc = vec3<f32>(0.0);
    acc.ed = vec3<f32>(0.0);
    let through = seen_through(px);
    lamps(px, through, wear, hair, &acc);
    panel(px, through, &acc);
    var slow = held;
    if (!calm) {
        slow = slow_light(px, through, 0u, 1u);
    }
    let metal = mirror_rgb(0u, 2.0 * lacquer() * px.co_in, px.w,
                           eta_nodes(R_ETA_ENV, 1u, 0u, px.fam));
    acc.lo = acc.lo + px.w * slow.lo;
    acc.lz = acc.lz + slow.lz * metal;
    acc.lc = acc.lc + slow.lc;
    acc.ed = acc.ed + slow.ed * p.b[R_LIGHTS + 13u].xyz;
    return acc;
}

// A point of the tipped sheet with everything its lights need, and what wear
// leaves there.
struct Sheet {
    px: Px,
    p_mm: vec2<f32>,
    smm: f32,
    // The sheet's own frame, before any relief.
    t: vec3<f32>,
    b: vec3<f32>,
    n: vec3<f32>,
    wear: f32,
    mottle: f32,
    dust: f32,
    hair: HoloHairlines,
};

// The sheet at pixel `at`: where it sits, the eye, the footprint, the relief's
// frames, the varnish and the wear. The grating is left for the caller. bev
// adds a slope and its unresolved variance to the board (a bevel).
fn sheet_at(at: vec2<f32>, bev: vec4<f32>) -> Sheet {
    var sh: Sheet;
    let size = p.b[R_SIZE];
    let px_mm = size.z;
    let smm = 0.39894228 * px_mm;
    let p_mm = sheet_mm(at);
    let t = p.b[R_T].xyz;
    let b = p.b[R_B].xyz;
    let n = p.b[R_N].xyz;
    let x = (t * p_mm.x + b * p_mm.y) * 1e-3;
    let eye = vec3<f32>(0.0, 0.0, size.w);
    let v = normalize(eye - x);
    let kp = key_light(eye);
    var snk = 2.0;
    if (i32(p.b[R_OUTPUT].z) >= 0) {
        snk = max(dot(n, normalize(kp - x) + v), 0.25);
    }

    // The relief bends the whole board, or only the varnish, whose slope
    // the foil sees turned back by refraction.
    var sf = surface(p_mm, smm, vec2<i32>(at));
    sf.sb = sf.sb + bev.xy;
    sf.cb = sf.cb + vec3<f32>(bev.z, 0.0, bev.z);
    let foil = tipped(t, b, n, sf.sb - sf.sc / snk);
    let coat = tipped(t, b, n, sf.sb + sf.sc);

    var px: Px;
    px.x = x;
    px.v = v;
    px.t = foil.t;
    px.b = foil.b;
    px.n = foil.n;
    px.nc = coat.n;
    px.vt = vec2<f32>(dot(v, px.t), dot(v, px.b));
    px.co = max(dot(v, px.n), 1e-4);
    let nc = lacquer();
    px.co_in = sqrt(max(1.0 - dot(px.vt, px.vt) / (nc * nc), 0.0));
    px.spx = footprint(x, t, b, eye, kp, snk, px_mm * 1e-3) + shutter(p_mm, x, t, b, eye, kp)
        + snk * snk * sf.cb + sf.cc;
    px.sc = sf.c;
    px.sq = select(snk * snk, 1.0, sf.varnish) * sf.cs;
    px.sa2 = sf.cs.x + sf.cs.z;

    // Wear: smudges dull the gloss, hairlines and dust mark the varnish, the
    // grating's efficiency drifts in slow patches.
    let more = p.b[R_RELIEF_MORE];
    let wear = select(0.0, more.y, FULL);
    let seed = u32(more.z);
    var alpha = p.b[R_T].w;
    px.gloss = 1.0;
    sh.mottle = 1.0;
    sh.dust = 0.0;
    if (wear > 0.0) {
        var smudge = 0.0;
        for (var k = 0u; k < 3u; k = k + 1u) {
            let a = p.b[R_SMUDGES + 2u * k];
            let c = p.b[R_SMUDGES + 2u * k + 1u];
            let d = p_mm - a.xy;
            let qd = a.z * d.x * d.x + 2.0 * a.w * d.x * d.y + c.x * d.y * d.y;
            smudge = max(smudge, exp(-0.5 * qd));
        }
        alpha = alpha + 0.3 * wear * smudge;
        px.gloss = 1.0 - 0.35 * wear * smudge;
        // The oil film scatters what the foil sends back, too.
        let haze = 0.05 * wear * smudge;
        px.spx = px.spx + vec3<f32>(haze * haze, 0.0, haze * haze);
        // Patchy foil: slow noise over 5 to 20 mm.
        let salt = hr_pcg3(vec3<u32>(seed, 13u, 577u)).x;
        var m = 0.0;
        for (var k = 0u; k < holo_two(); k = k + 1u) {
            let n = hr_noise(p_mm / select(6.0, 14.0, k == 0u), salt + k).x;
            m = m + select(0.5, 1.0, k == 0u) * n;
        }
        sh.mottle = 1.0 + 0.5 * wear * clamp(1.6 * m, -1.0, 1.0);
        sh.hair = holo_hairlines(p_mm, smm, 0.6 * wear, seed);
        sh.dust = holo_dust(p_mm, smm, 0.3 * wear, seed);
    }
    px.a2 = alpha * alpha + sf.cb.x + sf.cb.z + sf.cc.x + sf.cc.z;
    sh.px = px;
    sh.p_mm = p_mm;
    sh.smm = smm;
    sh.t = t;
    sh.b = b;
    sh.n = n;
    sh.wear = wear;
    return sh;
}

// The light a printed or dusty surface facing n sends back: the lights' and
// the studio's, or the Environment layer's in its place. On the sheet's back
// (`back`) the lights' and the studio's light from that side, as packed.
fn diffuse_light(acc: Acc, n: vec3<f32>, back: bool) -> vec3<f32> {
    var ambient = vec3<f32>(select(p.b[R_AMBIENT].x, p.b[R_AMBIENT].z, back));
    if (has(F_ENVIRONMENT)) {
        let amount = min(p.b[R_MAPS].z, 1.0);
        ambient = ambient * (1.0 - amount) + amount * HC_PI * env_picture(n, 1.2, 9u);
    }
    let lights = select(acc.ed, vec3<f32>(p.b[R_AMBIENT].w), back);
    return (lights + ambient) / HC_PI;
}

// Exposure, back into gamut, the highlights, then premultiplied by the
// layer's alpha and mixed with the input s.
fn finish(c0: vec3<f32>, s: vec4<f32>) -> vec4<f32> {
    var c = holo_gamut(c0 * p.b[R_B].w);
    let highlights = u32(p.b[R_OUTPUT].y);
    if (highlights == 1u) {
        c = holo_neutral(c);
    } else if (highlights == 2u) {
        c = holo_agx(c);
    }
    c = clamp(select(c, vec3<f32>(0.0), c != c), vec3<f32>(0.0), vec3<f32>(60000.0));
    let result = vec4<f32>(c * s.a, s.a);
    return mix(s, result, p.b[R_N].w);
}

// The grating at pixel xy of the sheet `sh`: writes its direction, pitch,
// strays and coverage into sh's px and returns what scales the coverage.
fn grate(sh: ptr<function, Sheet>, xy: vec2<i32>) -> f32 {
    var px = (*sh).px;
    let p_mm = (*sh).p_mm;
    let px_mm = p.b[R_SIZE].z;
    let grating = p.b[R_GRATING];
    let maps = p.b[R_MAPS];
    var g = grating.xy;
    var sig_th = p.b[R_SPREAD].z;
    px.sig_f = p.b[R_SPREAD].w;
    px.inv_d = p.b[R_CENTRE].z;
    if (has(F_PITCH)) {
        let lp = map_luma(1u, vec2<f32>(xy) + 0.5, map_dims(1u));
        px.inv_d = 1.0 / mix(1.0 / px.inv_d, 1.0 / maps.y, lp);
    }
    var cover = 1.0;
    let pattern = u32(grating.z);
    if (MATERIAL == 4u) {
        vortex(p_mm, (*sh).smm, &px, &cover);
        g = px.g;
        sig_th = px.sig_th;
    } else if (pattern != 0u) {
        let r = p_mm - p.b[R_CENTRE].xy;
        let rl = length(r);
        let u = select(vec2<f32>(1.0, 0.0), r / rl, rl >= 0.05);
        g = select(vec2<f32>(-u.y, u.x), u, pattern != 2u || rl < 0.05);
        let s_px = px_mm * 0.39894228 / max(rl, 0.5);
        sig_th = sqrt(sig_th * sig_th + s_px * s_px);
        if (pattern == 3u && has(F_DIRECTION)) {
            if (maps.x < 0.5) {
                let a = map_luma(0u, vec2<f32>(xy) + 0.5, map_dims(0u)) * HC_PI + maps.w;
                g = vec2<f32>(sin(a), -cos(a));
            } else {
                g = edge_grooves(xy, px_mm, g, &sig_th);
            }
        }
    }
    px.g = g;
    px.sig_th = sig_th;
    px.fam = family(px.inv_d);
    var wk = (*sh).mottle * cover;
    if (has(F_MATTE)) {
        wk = wk * luma_of(textureLoad(matte, xy, 0));
    }
    px.w = clamp(grating.w * wk, 0.0, 1.0);
    px.cspx = px.spx;
    (*sh).px = px;
    return wk;
}

// The slow light is worked out at 4 by 4 points of each calm group of pixels,
// and each pixel reads it off the cubic through them. The points' shares, then
// their rows at each pixel's x; `restless` is set where a cubic would not do.
var<workgroup> slow_a: array<vec4<f32>, 64>;
var<workgroup> slow_b: array<vec2<f32>, 64>;
var<workgroup> rows_a: array<vec4<f32>, 32>;
var<workgroup> rows_b: array<vec2<f32>, 32>;
var<workgroup> seen: atomic<u32>;
var<workgroup> restless: atomic<u32>;

// The cubic's inner points (Gauss and Lobatto's), then each point's share at t.
const SLOW_MID: f32 = 0.4472136;

fn slow_weights(t: f32) -> vec4<f32> {
    let e = (t * t - 0.2) / 1.6;
    let m = (t * t - 1.0) / (1.6 * SLOW_MID);
    return vec4<f32>(e * (1.0 - t), m * (t - SLOW_MID), -m * (t + SLOW_MID), e * (t + 1.0));
}

// Whether a cubic across a group follows the sheet, missing only ripple too low to show.
fn calm_sheet(group: vec2<u32>) -> bool {
    if (FULL && (p.b[R_RELIEF_MORE].y > 0.0 || p.b[R_BEVEL].x > 0.0
                 || (p.flags.x & F_FULL) != 0u)) {
        return false;
    }
    let rel = p.b[R_RELIEF];
    if (rel.y != 0.0 && rel.x < 6.5) {
        let marks = atomicLoad(&hr_near[0]) | atomicLoad(&hr_near[1]);
        if (relief_corner(vec2<i32>(8u * group)).x < -1e8 || marks != 0u) {
            return false;
        }
    }
    let head = p.b[R_WAVE_HEAD];
    let px_mm = p.b[R_SIZE].z;
    var miss = 0.0;
    for (var k = 0u; k < min(u32(head.x + head.y + head.z), 32u); k = k + 1u) {
        let wave = p.b[R_WAVES + k];
        let turn = 3.5 * HC_TAU * length(wave.xy) * px_mm;
        if (turn > 1.3) {
            return false;
        }
        if (turn > 0.44) {
            miss = miss + turn * turn * turn * turn * turn * wave.z;
        }
    }
    return miss < 0.01 * px_mm;
}

fn calm_element(sh: Sheet) -> Px {
    var px = sh.px;
    if (MATERIAL == 2u) {
        px = hg_field(px);
    } else if (MATERIAL == 3u) {
        px = hp_field(px, hg_key(px).y);
    }
    return px;
}

fn slow_line(at: u32, step: u32, w: vec4<f32>) -> array<vec4<f32>, 2> {
    var out: array<vec4<f32>, 2>;
    for (var part = 0u; part < 64u; part = part + 16u) {
        let i = part + at;
        out[0] = out[0] + w.x * slow_a[i] + w.y * slow_a[i + step] + w.z * slow_a[i + 2u * step]
            + w.w * slow_a[i + 3u * step];
        let b = w.x * slow_b[i] + w.y * slow_b[i + step] + w.z * slow_b[i + 2u * step]
            + w.w * slow_b[i + 3u * step];
        out[1] = out[1] + vec4<f32>(b, 0.0, 0.0);
    }
    return out;
}

// Works out a group's slow light and returns whether its pixels may read it.
fn hold_slow(group: vec2<u32>, index: u32) -> bool {
    let calm = atomicLoad(&seen) != 0u && calm_sheet(group);
    if (calm) {
        let node = vec2<u32>(index & 3u, (index >> 2u) & 3u);
        let t = select(vec2<f32>(-1.0), vec2<f32>(1.0), node > vec2<u32>(1u))
            * select(vec2<f32>(SLOW_MID), vec2<f32>(1.0), node % 3u == vec2<u32>(0u));
        var sh = sheet_at(vec2<f32>(8u * group) + 3.5 + 3.5 * t, vec4<f32>(0.0));
        let drop_ = grate(&sh, vec2<i32>(8u * group));
        var px = calm_element(sh);
        px.w = select(0.0, 1.0, p.b[R_GRATING].w > 0.0);
        let s = slow_light(px, seen_through(px), index >> 4u, 4u);
        slow_a[index] = vec4<f32>(s.lo, s.lz.x);
        slow_b[index] = vec2<f32>(s.lc.x, s.ed);
    }
    workgroupBarrier();
    if (calm) {
        if (index < 32u) {
            let row = slow_line(index / 8u * 4u, 1u,
                                slow_weights((f32(index & 7u) - 3.5) / 3.5));
            rows_a[index] = row[0];
            rows_b[index] = row[1].xy;
        } else if (index < 40u) {
            // The cubic's own share along each line, next to the line's mean.
            let k = index - 32u;
            let at = select(k - 4u, 4u * k, k < 4u);
            let step = select(4u, 1u, k < 4u);
            let bend = slow_line(at, step, vec4<f32>(-0.15625, 0.34938562, -0.34938562, 0.15625));
            let mean = slow_line(at, step, vec4<f32>(0.25));
            let most = max(mean[0].x, max(mean[0].y, mean[0].z));
            if (any(abs(bend[0].xyz) > vec3<f32>(SLOW_BEND * most + SLOW_FAINT))
                || abs(bend[0].w) > SLOW_BEND * mean[0].w + SLOW_FAINT
                || any(abs(bend[1]) > SLOW_BEND * mean[1] + SLOW_FAINT)) {
                atomicStore(&restless, 1u);
            }
        }
    }
    workgroupBarrier();
    return calm && atomicLoad(&restless) == 0u;
}

const SLOW_BEND: f32 = 0.01;
const SLOW_FAINT: f32 = 1e-4;

fn held_slow(index: u32) -> Slow {
    let x = index & 7u;
    let w = slow_weights((f32(index >> 3u) - 3.5) / 3.5);
    let a = w.x * rows_a[x] + w.y * rows_a[x + 8u] + w.z * rows_a[x + 16u] + w.w * rows_a[x + 24u];
    let b = w.x * rows_b[x] + w.y * rows_b[x + 8u] + w.z * rows_b[x + 16u] + w.w * rows_b[x + 24u];
    return Slow(a.xyz, vec3<f32>(a.w), vec3<f32>(b.x), b.y);
}

@compute @workgroup_size(8, 8)
fn holographic_foil(@builtin(global_invocation_id) here: vec3<u32>,
                    @builtin(workgroup_id) block: vec3<u32>,
                    @builtin(local_invocation_index) index: u32) {
    let gid = here + vec3<u32>(0u, p.flags.y * 8u, 0u);
    let group = block + vec3<u32>(0u, p.flags.y, 0u);
    if (SHARES) {
        if (index == 0u) {
            atomicStore(&seen, 0u);
            atomicStore(&restless, 0u);
        }
        hr_clear(index);
    }
    let dims = textureDimensions(src);
    let xy = vec2<i32>(gid.xy);
    let inside = all(gid.xy < dims);
    var s = vec4<f32>(0.0);
    if (inside) {
        s = textureLoad(src, xy, 0);
    }
    var calm = false;
    if (SHARES) {
        if (s.a > 0.0) {
            atomicStore(&seen, 1u);
        }
        gather_relief(group.xy, index);
        calm = hold_slow(group.xy, index);
    }
    if (!inside) {
        return;
    }
    let mix_amt = p.b[R_N].w;
    if (s.a <= 0.0) {
        textureStore(dst, xy, s * (1.0 - mix_amt));
        return;
    }
    var held: Slow;
    if (calm) {
        held = held_slow(index);
    }
    let straight = s.rgb / s.a;
    // The bevel; the pass leaves its row empty when a Height map takes the
    // relief's place.
    var bev = vec4<f32>(0.0);
    if (FULL && p.b[R_BEVEL].x > 0.0) {
        bev = bevel(xy);
    }
    var sh = sheet_at(vec2<f32>(xy), bev);
    let wk = grate(&sh, xy);
    let px = sh.px;
    let p_mm = sh.p_mm;
    let smm = sh.smm;
    let wear = sh.wear;
    let material = MATERIAL;
    var acc: Acc;
    var hair = sh.hair;
    if (material == 1u) {
        acc = holo_shatter(p_mm, smm, px, wk, wear > 0.0, &hair);
    } else if (material == 2u) {
        acc = holo_glitter(p_mm, smm, px, wear > 0.0, &hair, calm, held);
    } else if (material == 3u) {
        acc = holo_sparkle(p_mm, smm, px, wear > 0.0, &hair, calm, held);
    } else {
        acc = lit(px, wear > 0.0, &hair, calm, held);
    }

    // The print over the foil: white underprint W, ink T2 over bare foil, and
    // the colour printed on white.
    let mode = u32(p.b[R_OUTPUT].x);
    let ink = clamp(straight, vec3<f32>(0.0), vec3<f32>(1.0));
    var bare = 1.0;
    if (has(F_MASK)) {
        bare = luma_of(textureLoad(foil_mask, xy, 0));
    }
    var t2 = vec3<f32>(1.0);
    var on_white = vec3<f32>(0.85);
    if (mode == 0u) {
        t2 = ink;
        on_white = 0.85 * ink;
    } else if (mode == 2u) {
        on_white = ink;
        if (!has(F_MASK)) {
            bare = dot(ink, HC_LUMA);
        }
    }
    let white = 1.0 - bare;
    // The eye on the sheet's back sees plain satin metal, no grating.
    let back = dot(sh.n, px.v) <= 0.0;
    let diffuse = diffuse_light(acc, select(px.n, -sh.n, back), back);
    var c = acc.lc + white * on_white * diffuse + (1.0 - white) * t2 * (acc.lz + acc.lo);
    if (sh.dust > 0.0) {
        let grazing = 1.0 - px.co;
        c = mix(c, 0.4 * diffuse * (1.0 + 3.0 * grazing * grazing), sh.dust);
    }
    // The back: plain satin metal under the rig and the studio, with no
    // grating, so a sheet turned past edge-on never goes black.
    if (back) {
        c = BACK_SATIN * diffuse;
    }
    textureStore(dst, xy, finish(c, s));
}
