use super::*;

/// The CPU reference draw: a feathered disc per particle, over the picture
/// (docs/08 §1.6).
///
/// **In plain terms.** Each particle is stamped as a soft round dab into the
/// buffer, oldest first so newer particles land on top — the same order, and
/// so the same picture, as the instanced quads the GPU draws. `feather` is
/// `0..=1`: at 0 the disc has a hard edge (with the half-pixel ramp any
/// rasteriser needs so it is not jagged), at 1 it fades out from its own
/// centre.
///
/// A dab and not a full-frame pass: a particle covers a few dozen pixels, and
/// visiting two million of them per particle to find that out is the shape a
/// reference implementation cannot afford even as an oracle.
pub fn draw_discs(rgba: &mut [f32], w: u32, h: u32, s: &PointsStream, feather: f32) {
    draw_stream(
        rgba,
        w,
        h,
        s,
        &[],
        &DrawStyle {
            mode: RenderMode::Disc,
            feather,
            streak_seconds: 0.0,
            mix: 1.0,
        },
        None,
    );
}

/// The picture the Sprite mode stamps: the referenced layer's frame, linear
/// premultiplied RGBA, `w × h` (layer-input.md).
#[derive(Debug, Clone, Copy)]
pub struct Sprite<'a> {
    pub rgba: &'a [f32],
    pub w: u32,
    pub h: u32,
}

/// How a sprite sits on its point. The default is what Particulate stamps: a
/// square of the point's size with the whole picture across it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteFit {
    /// The stamp's width and height, as multiples of the point's size.
    pub unit: [f32; 2],
    /// The place on the stamp that sits on the point, 0 to 1 from its top
    /// left corner. The stamp turns about it.
    pub anchor: [f32; 2],
    /// How many times the picture's width and height the stamp is. Above 1
    /// leaves the stamp empty round the picture, below 1 cuts the picture off.
    pub uv: [f32; 2],
    /// Corner radius, px on the stamp of a point whose size is 100.
    pub corner: f32,
}

impl Default for SpriteFit {
    fn default() -> Self {
        Self {
            unit: [1.0; 2],
            anchor: [0.5; 2],
            uv: [1.0; 2],
            corner: 0.0,
        }
    }
}

/// The shortest distance from `p` to the segment `a`–`b`.
///
/// The one shape all three modes share: with `a == b` it is the distance to a
/// point, which is why a disc is a streak of no length and the kernel does not
/// branch between them.
fn seg_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
    let len2 = ex * ex + ey * ey;
    let t = if len2 > 0.0 {
        (((p[0] - a[0]) * ex + (p[1] - a[1]) * ey) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - ex * t).hypot(p[1] - a[1] - ey * t)
}

/// How much of a pixel a capsule covers, `far` from its spine, before the
/// clamp to 0..=1.
///
/// From a radius of 1 px up this is the soft edge every dab has. Under that
/// the edge's half pixel of ramp eats the line: one 1 px wide lying between
/// two pixel rows is half a pixel from both, and drew nothing. So a thin
/// capsule is measured as the share of the pixel its width fills. That puts
/// half its light in each row there and all of it in one row when it lies on
/// a pixel centre, and a line thinner than a pixel carries its share. The two
/// are mixed between 1 px and 2 px wide, so a width can animate across
/// without a jump.
fn capsule_cover(radius: f32, edge: f32, far: f32) -> f32 {
    let soft = (radius - far) / edge;
    if radius >= 1.0 {
        return soft;
    }
    let boxed = (radius + 0.5 - far).clamp(0.0, 1.0).min(2.0 * radius);
    let blend = (2.0 * radius - 1.0).clamp(0.0, 1.0);
    boxed + (soft.clamp(0.0, 1.0) - boxed) * blend
}

/// One bilinear tap into a sprite, clamped at the edges.
///
/// Written as four `textureLoad`-shaped reads and three lerps rather than as a
/// sampler call, because the WGSL twin does exactly this: a hardware sampler's
/// filtering precision is the driver's business, and a stamped sprite is
/// compared against this function.
fn sprite_tap(sp: &Sprite<'_>, u: f32, v: f32) -> [f32; 4] {
    let last_x = sp.w.saturating_sub(1) as f32;
    let last_y = sp.h.saturating_sub(1) as f32;
    let x = (u * sp.w as f32 - 0.5).clamp(0.0, last_x);
    let y = (v * sp.h as f32 - 0.5).clamp(0.0, last_y);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let texel = |ix: f32, iy: f32| -> [f32; 4] {
        let ix = (ix.min(last_x) as u32).min(sp.w.saturating_sub(1));
        let iy = (iy.min(last_y) as u32).min(sp.h.saturating_sub(1));
        let d = ((iy * sp.w + ix) * 4) as usize;
        sp.rgba
            .get(d..d + 4)
            .map_or([0.0; 4], |t| [t[0], t[1], t[2], t[3]])
    };
    let (a, b) = (texel(x0, y0), texel(x0 + 1.0, y0));
    let (c, d) = (texel(x0, y0 + 1.0), texel(x0 + 1.0, y0 + 1.0));
    let mut out = [0.0f32; 4];
    for k in 0..4 {
        let top = a[k] + (b[k] - a[k]) * fx;
        let bot = c[k] + (d[k] - c[k]) * fx;
        out[k] = top + (bot - top) * fy;
    }
    out
}

/// The CPU reference draw for all three render modes, over the picture
/// (docs/08 §1.6).
///
/// **In plain terms.** Each particle is stamped into the buffer, oldest first
/// so newer particles land on top — the same order, and so the same picture, as
/// the instanced quads the GPU draws. What is stamped depends on the mode:
///
/// - **Disc**: a soft round dab. `feather` is `0..=1` — at 0 the edge is hard
///   (with the half-pixel ramp any rasteriser needs so it is not jagged), at 1
///   it fades out from its own centre.
/// - **Streak**: the same dab swept along the line from `tails[i]` to the
///   particle's position — a capsule, and exactly the disc when the tail is the
///   head, which is why one distance function serves both.
/// - **Sprite**: the referenced layer's picture in a square of the particle's
///   own size, turned by its rotation and tinted by its colour. **An unset
///   sprite draws discs** — a render mode must always draw something
///   (particulate.md §2).
///
/// A dab and not a full-frame pass: a particle covers a few dozen pixels, and
/// visiting two million of them per particle to find that out is the shape a
/// reference implementation cannot afford even as an oracle.
/// - **Depth**: every particle is put through the stream's own
///   [`Projection`] first — where the composition's camera sees it, and how
///   much smaller or larger for being further off or nearer. On a 2D layer the
///   projection is flat and this is exactly the arithmetic it always was.
pub fn draw_stream(
    rgba: &mut [f32],
    w: u32,
    h: u32,
    s: &PointsStream,
    tails: &[[f32; 3]],
    style: &DrawStyle,
    sprite: Option<Sprite<'_>>,
) {
    draw_stream_fit(rgba, w, h, s, tails, style, sprite, &SpriteFit::default());
}

/// [`draw_stream`], with a say in how a sprite sits on its point. Clone to
/// points' reference draw. `fit` is unread in the other two modes.
#[allow(clippy::too_many_arguments)]
pub fn draw_stream_fit(
    rgba: &mut [f32],
    w: u32,
    h: u32,
    s: &PointsStream,
    tails: &[[f32; 3]],
    style: &DrawStyle,
    sprite: Option<Sprite<'_>>,
    fit: &SpriteFit,
) {
    stamp(rgba, w, h, s, tails, style, sprite, fit, &|dst, src| {
        let keep = 1.0 - src[3];
        for c in 0..4 {
            dst[c] = src[c] + dst[c] * keep;
        }
    });
}

/// [`draw_stream`], with the particles combining with each other by layer
/// blend mode `blend`, an index into
/// [`BlendMode::ALL`](crate::model::BlendMode::ALL), before they go over the
/// picture together. Normal is [`draw_stream`] exactly.
#[allow(clippy::too_many_arguments)]
pub fn draw_stream_blended(
    rgba: &mut [f32],
    w: u32,
    h: u32,
    s: &PointsStream,
    tails: &[[f32; 3]],
    style: &DrawStyle,
    sprite: Option<Sprite<'_>>,
    blend: u32,
) {
    let fit = SpriteFit::default();
    draw_stream_fit_blended(rgba, w, h, s, tails, style, sprite, &fit, blend);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_stream_fit_blended(
    rgba: &mut [f32],
    w: u32,
    h: u32,
    s: &PointsStream,
    tails: &[[f32; 3]],
    style: &DrawStyle,
    sprite: Option<Sprite<'_>>,
    fit: &SpriteFit,
    blend: u32,
) {
    if blend == 0 {
        draw_stream_fit(rgba, w, h, s, tails, style, sprite, fit);
        return;
    }
    let mut layer = vec![0.0f32; rgba.len()];
    stamp(
        &mut layer,
        w,
        h,
        s,
        tails,
        style,
        sprite,
        fit,
        &|dst, src| {
            let b = [dst[0], dst[1], dst[2], dst[3]];
            dst.copy_from_slice(&blend_over(blend, b, src));
        },
    );
    for (d, l) in rgba.chunks_exact_mut(4).zip(layer.chunks_exact(4)) {
        let keep = 1.0 - l[3];
        for c in 0..4 {
            d[c] = l[c] + d[c] * keep;
        }
    }
}

/// `s` laid on `b`, both premultiplied, by layer blend mode `mode`: the W3C
/// compositing formula around the layer menu's own colour blend. Where
/// either is clear the other shows as it is, so a particle on its own looks
/// like itself whatever the mode.
#[must_use]
pub fn blend_over(mode: u32, b: [f32; 4], s: [f32; 4]) -> [f32; 4] {
    let straight = |c: [f32; 4]| {
        if c[3] > 0.0 {
            [c[0] / c[3], c[1] / c[3], c[2] / c[3], 1.0]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        }
    };
    let (sa, ba) = (s[3], b[3]);
    let mixed = crate::fx::cpu::blend_pixel(mode, straight(b), straight(s));
    let mut o = [0.0f32; 4];
    for c in 0..3 {
        o[c] = s[c] * (1.0 - ba) + b[c] * (1.0 - sa) + sa * ba * mixed[c];
    }
    o[3] = sa + ba - sa * ba;
    o
}

#[allow(clippy::too_many_arguments)]
fn stamp(
    rgba: &mut [f32],
    w: u32,
    h: u32,
    s: &PointsStream,
    tails: &[[f32; 3]],
    style: &DrawStyle,
    sprite: Option<Sprite<'_>>,
    fit: &SpriteFit,
    combine: &dyn Fn(&mut [f32], [f32; 4]),
) {
    let feather = style.feather.clamp(0.0, 1.0);
    let mix = style.mix.clamp(0.0, 1.0);
    // Sprite with nothing to stamp falls back to the disc, here and in the
    // kernel, rather than the effect going quietly no-op.
    let sprite = sprite.filter(|sp| {
        style.mode == RenderMode::Sprite && sp.w > 0 && sp.h > 0 && !sp.rgba.is_empty()
    });
    for i in 0..s.len() {
        let (Some(&head3), Some(&size), Some(&colour)) =
            (s.position.get(i), s.size.get(i), s.colour.get(i))
        else {
            continue;
        };
        // Through the camera, if there is one. `depth` is nought for a particle
        // at or behind the camera's plane, which makes the radius nought and
        // draws nothing — the degenerate case degrades (docs/14 §4).
        let (head, depth) = s.projection.apply(head3);
        let size = size * depth;
        let radius = size * 0.5;
        if radius <= 0.0 || colour[3] <= 0.0 || mix <= 0.0 {
            continue;
        }
        // The host Mix, folded into the source's coverage. For a premultiplied
        // `over` that is the dissolve exactly, so no second pass runs.
        let src = [
            colour[0] * mix,
            colour[1] * mix,
            colour[2] * mix,
            colour[3] * mix,
        ];
        // The tail is a position like any other, so it goes through the same
        // camera: a streak that runs towards the lens really does run towards
        // the lens.
        let tail = tails.get(i).map_or(head, |t| s.projection.apply(*t).0);
        let (rot_s, rot_c) = s.rotation.get(i).copied().unwrap_or(0.0).sin_cos();
        let stretch = s.stretch_of(i);
        let oval = (stretch != [1.0; 2] && tail == head).then_some(stretch);
        let widest = stretch[0].max(stretch[1]);
        let far = |k: usize| size * stretch[k] * fit.unit[k] * (0.5 + (fit.anchor[k] - 0.5).abs());
        let reach = if sprite.is_some() {
            far(0).hypot(far(1))
        } else if oval.is_some() {
            radius * widest
        } else {
            radius
        };
        let lo_x = head[0].min(tail[0]) - reach;
        let hi_x = head[0].max(tail[0]) + reach;
        let lo_y = head[1].min(tail[1]) - reach;
        let hi_y = head[1].max(tail[1]) + reach;
        let x0 = (lo_x.floor().max(0.0) as u32).min(w);
        let x1 = ((hi_x.ceil().max(0.0) as u32).saturating_add(1)).min(w);
        let y0 = (lo_y.floor().max(0.0) as u32).min(h);
        let y1 = ((hi_y.ceil().max(0.0) as u32).saturating_add(1)).min(h);
        // Half a pixel of ramp even at no feather: an edge that lands between
        // two pixel centres has to be shared between them or the disc crawls.
        let edge = (feather * radius).max(0.5);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let contrib = match &sprite {
                    Some(sp) => {
                        let (dx, dy) = (p[0] - head[0], p[1] - head[1]);
                        let lx = dx * rot_c + dy * rot_s;
                        let ly = -dx * rot_s + dy * rot_c;
                        let (u, v) = (
                            lx / (size * stretch[0] * fit.unit[0]) + 0.5 + (fit.anchor[0] - 0.5),
                            ly / (size * stretch[1] * fit.unit[1]) + 0.5 + (fit.anchor[1] - 0.5),
                        );
                        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                            continue;
                        }
                        // Rounded corners, measured on the stamp of a point
                        // whose size is 100 so they turn and scale with it.
                        let mut cover = 1.0;
                        if fit.corner > 0.0 {
                            let b = [50.0 * fit.unit[0], 50.0 * fit.unit[1]];
                            let r = fit.corner.min(b[0]).min(b[1]);
                            let d = [
                                (u - 0.5).abs() * 100.0 * fit.unit[0] - (b[0] - r),
                                (v - 0.5).abs() * 100.0 * fit.unit[1] - (b[1] - r),
                            ];
                            if d[0] > 0.0 && d[1] > 0.0 {
                                let px = size * stretch[0].min(stretch[1]) / 100.0;
                                cover = ((r - d[0].hypot(d[1])) * px + 0.5).clamp(0.0, 1.0);
                            }
                        }
                        let (tu, tv) = (
                            u + (u - 0.5) * (fit.uv[0] - 1.0),
                            v + (v - 0.5) * (fit.uv[1] - 1.0),
                        );
                        if !(0.0..=1.0).contains(&tu) || !(0.0..=1.0).contains(&tv) {
                            continue;
                        }
                        let t = sprite_tap(sp, tu, tv);
                        [
                            t[0] * src[0] * cover,
                            t[1] * src[1] * cover,
                            t[2] * src[2] * cover,
                            t[3] * src[3] * cover,
                        ]
                    }
                    None => {
                        let cov = match oval {
                            Some(st) => {
                                let (dx, dy) = (p[0] - head[0], p[1] - head[1]);
                                let lx = (dx * rot_c + dy * rot_s) / st[0];
                                let ly = (-dx * rot_s + dy * rot_c) / st[1];
                                (radius - lx.hypot(ly)) * st[0].min(st[1]) / edge
                            }
                            None if tail == head => (radius - seg_distance(p, tail, head)) / edge,
                            None => capsule_cover(radius, edge, seg_distance(p, tail, head)),
                        }
                        .clamp(0.0, 1.0);
                        if cov <= 0.0 {
                            continue;
                        }
                        [src[0] * cov, src[1] * cov, src[2] * cov, src[3] * cov]
                    }
                };
                if contrib[3] <= 0.0 && contrib[0] <= 0.0 && contrib[1] <= 0.0 && contrib[2] <= 0.0
                {
                    continue;
                }
                let d = ((y * w + x) * 4) as usize;
                let Some(dst) = rgba.get_mut(d..d + 4) else {
                    continue;
                };
                combine(dst, contrib);
            }
        }
    }
}
