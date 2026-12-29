use super::testutil::*;
use super::*;

fn texture(w: usize, h: usize, dx: f32, dy: f32) -> Gray {
    render(w, h, |x, y| {
        let fx = x - dx;
        let fy = y - dy;
        0.5 + 0.2 * (fx * 0.21).sin() * (fy * 0.17).cos()
            + 0.15 * (fx * 0.11 + fy * 0.13).sin()
            + 0.1 * (fx * 0.37).cos()
    })
}

#[test]
fn recovers_a_known_rotation() {
    let (w, h) = (192, 192);
    let (cx, cy) = (95.5f32, 95.5f32);
    let ang = 4.0f32.to_radians();
    let (sin, cos) = ang.sin_cos();
    let a = render(w, h, |x, y| perlin(x, y, 2));
    // B is A rotated by `ang` about the centre: B(x) = A(R⁻¹(x−c)+c).
    let b = render(w, h, |x, y| {
        let (rx, ry) = (x - cx, y - cy);
        perlin(cx + cos * rx + sin * ry, cy - sin * rx + cos * ry, 2)
    });
    let f = flow_with(&a, &b, &FlowSettings::default());
    // Analytic flow: u(x) = R(x−c) − (x−c).
    let epe = mean_epe(&f, 24, |x, y| {
        let (rx, ry) = (x as f32 - cx, y as f32 - cy);
        (cos * rx - sin * ry - rx, sin * rx + cos * ry - ry)
    });
    assert!(epe < 0.3, "mean endpoint error too high on rotation: {epe}");
}

#[test]
fn a_sliding_square_leaves_no_ghost_at_its_edges() {
    let (w, h) = (384, 288);
    let (sq_x, sq_y, sq) = (96usize, 64usize, 144usize);
    // Diagonal slide: a motion-parallel silhouette edge is aperture-blind
    // (the boundary line itself does not move), so the square must move
    // off-axis for the mask edges to be well-posed everywhere.
    let (dx, dy) = (24usize, 16usize);
    let in_sq =
        |x: usize, y: usize, ox: usize, oy: usize| x >= ox && x < ox + sq && y >= oy && y < oy + sq;
    // Textures with detail at patch scale (real surfaces are not smooth).
    // Two independently-seeded detail lattices so no 8×8 window is flat.
    let busy = |x: f32, y: f32, seed: u32| {
        0.70 * perlin(x, y, seed)
            + 0.15 * detail(x, y, seed)
            + 0.15 * detail(x + 3.5, y + 3.5, seed.wrapping_add(101))
    };
    let scene = |sx: usize, sy: usize| {
        render(w, h, move |x, y| {
            let (xi, yi) = (x as usize, y as usize);
            if in_sq(xi, yi, sq_x + sx, sq_y + sy) {
                // The square carries its own texture, anchored to itself,
                // and sits brighter than the background — a real object
                // has a silhouette the tracker can hold on to. Full
                // contrast: mismatched content must photometrically
                // separate from matched content (σ = 0.08).
                0.35 + 0.65 * busy(x - sx as f32, y - sy as f32, 40)
            } else {
                busy(x, y, 41)
            }
        })
    };
    let to_rgba = |g: Gray| -> Vec<u8> {
        let level = |v: &f32| [(v * 255.0).round().clamp(0.0, 255.0) as u8; 4];
        g.data.iter().flat_map(level).collect()
    };
    let [a, truth, b] = [0, 1, 2].map(|k| to_rgba(scene(k * dx / 2, k * dy / 2)));
    let set = FlowSettings {
        hud_guard: false,
        ..FlowSettings::default()
    };
    let made = FlowEngine::cpu().interpolate_at(&a, &b, w, h, 0.5, &set);
    let (mut sum, mut n) = (0.0f64, 0usize);
    for y in 0..h {
        for x in 0..w {
            let swept = in_sq(x, y, sq_x, sq_y) != in_sq(x, y, sq_x + dx, sq_y + dy);
            if swept {
                let i = (y * w + x) * 4;
                sum += (f64::from(made[i]) - f64::from(truth[i])).abs();
                n += 1;
            }
        }
    }
    let off = sum / n as f64;
    assert!(
        off < 8.0,
        "the swept band is {off} levels from the true frame"
    );
}

#[test]
fn midpoint_beats_a_plain_crossfade_on_textured_motion() {
    let (w, h) = (96, 96);
    let to_rgba = |g: &Gray| -> Vec<u8> {
        let mut f = vec![0u8; w * h * 4];
        for i in 0..w * h {
            let v = (g.data[i] * 255.0).round().clamp(0.0, 255.0) as u8;
            f[i * 4] = v;
            f[i * 4 + 1] = v;
            f[i * 4 + 2] = v;
            f[i * 4 + 3] = 255;
        }
        f
    };
    let a = to_rgba(&texture(w, h, 0.0, 0.0));
    let b = to_rgba(&texture(w, h, 8.0, 0.0));
    let truth = to_rgba(&texture(w, h, 4.0, 0.0));
    let synth = FlowEngine::cpu().interpolate_at(&a, &b, w, h, 0.5, &FlowSettings::default());
    let crossfade: Vec<u8> = a
        .iter()
        .zip(&b)
        .map(|(x, y)| ((u16::from(*x) + u16::from(*y)) / 2) as u8)
        .collect();
    let err = |frame: &[u8]| -> f64 {
        let (mut s, mut n) = (0.0f64, 0usize);
        for y in 16..h - 16 {
            for x in 16..w - 16 {
                let i = (y * w + x) * 4;
                s += (f64::from(frame[i]) - f64::from(truth[i])).abs();
                n += 1;
            }
        }
        s / n as f64
    };
    let (e_synth, e_cross) = (err(&synth), err(&crossfade));
    assert!(
        e_synth < e_cross,
        "flow synth error {e_synth} should beat crossfade {e_cross}"
    );
}

#[test]
fn the_hud_guard_fires_on_static_detail_and_not_on_moving_content() {
    let (w, h) = (128, 96);
    let img = render(w, h, |x, y| {
        if x < 48.0 {
            0.5 + 0.45 * ((x * 1.7).sin() * (y * 1.9).sin()).signum()
        } else {
            0.2 + 0.5 * (x / w as f32)
        }
    });
    let n = w * h;
    let mut f = FlowField {
        w,
        h,
        u: vec![0.0; n],
        v: vec![0.0; n],
        valid: vec![1; n],
    };
    for y in 0..h {
        for x in 0..w {
            if x >= 48 {
                f.u[y * w + x] = 6.0;
            }
        }
    }
    let g = hud_weights(&img, &f);
    let at = |x: usize, y: usize| g[y * w + x];
    assert!(
        at(24, 48) > 0.8,
        "static detailed overlay should be guarded, got {}",
        at(24, 48)
    );
    assert!(
        at(100, 48) < 0.05,
        "moving content must not be guarded, got {}",
        at(100, 48)
    );
}

#[test]
fn the_fallback_knob_chooses_blend_or_nearest_where_both_are_occluded() {
    let (w, h) = (16, 16);
    let n = w * h;
    let a = [0u8, 0, 0, 255].repeat(n);
    let b = [200u8, 200, 200, 255].repeat(n);
    let dead = || FlowField {
        w,
        h,
        u: vec![1000.0; n],
        v: vec![0.0; n],
        valid: vec![1; n],
    };
    let blend = synthesize_with(
        &a,
        &b,
        w,
        h,
        &dead(),
        &dead(),
        0.25,
        &FlowSettings {
            fallback: Fallback::Blend,
            hud_guard: false,
            ..FlowSettings::default()
        },
        None,
    );
    assert_eq!(blend[0], 50, "0.25 of the way from 0 to 200");
    let nearest = synthesize_with(
        &a,
        &b,
        w,
        h,
        &dead(),
        &dead(),
        0.25,
        &FlowSettings {
            fallback: Fallback::Nearest,
            hud_guard: false,
            ..FlowSettings::default()
        },
        None,
    );
    assert_eq!(nearest[0], 0, "nearer frame at phi 0.25 is A");
}

/// The reported artefact: a large low-texture region moving with the frame.
/// Without variational refinement the patches find nothing there, so
/// densification leaves the coarse guess and flags it untrustworthy —
/// occlusion counts that as occluded and synthesis crossfades it, which is
/// the ghosted mush the owner saw. With refinement, smoothness diffuses a
/// sensible field in from the textured edges.
///
/// The scene is deliberately the hostile one: a wide, nearly flat band
/// (smoke/sky) across the middle of an otherwise detailed frame.
#[test]
fn refinement_recovers_motion_in_untextured_regions() {
    let (w, h) = (192, 192);
    let (dx, dy) = (4.0f32, 2.0f32);
    let scene = |ox: f32, oy: f32, grain: u32| {
        render(w, h, move |x, y| {
            let (sx, sy) = (x - ox, y - oy);
            let band = ((sy - 96.0) / 40.0).abs().min(1.0);
            let detail = perlin(sx, sy, 21) + 0.3 * detail(sx, sy, 22);
            let noise = 0.02 * (hash01(x as i32, y as i32, grain) - 0.5);
            0.5 * (1.0 - band) + band * detail + 0.01 * (sx * 0.05).sin() + noise
        })
    };
    let a = scene(0.0, 0.0, 31);
    let b = scene(dx, dy, 32);
    let epe_in_band = |set: &FlowSettings| {
        let f = flow_with(&a, &b, set);
        let (mut sum, mut n) = (0.0f64, 0usize);
        for y in 86..106 {
            for x in 32..160 {
                let i = y * w + x;
                let e = ((f.u[i] - dx).powi(2) + (f.v[i] - dy).powi(2)).sqrt();
                sum += f64::from(e);
                n += 1;
            }
        }
        (sum / n as f64) as f32
    };
    let without = epe_in_band(&FlowSettings {
        refine_iters: 0,
        ..FlowSettings::default()
    });
    let with = epe_in_band(&FlowSettings::default());
    assert!(
        with < 0.5 * without,
        "variational refinement should improve untextured regions: \
         with {with} vs without {without}"
    );
}

#[test]
fn a_flash_is_not_read_as_motion() {
    let (w, h) = (192, 192);
    let (dx, dy) = (7.3f32, -3.9f32);
    let wall = |x: f32, y: f32| 0.6 + 0.12 * perlin(x, y, 4);
    let a = render(w, h, wall);
    let b = render(w, h, |x, y| 1.15 * wall(x - dx, y - dy));
    let f = flow_with(&a, &b, &FlowSettings::default());
    let epe = mean_epe(&f, 24, |_, _| (dx, dy));
    assert!(epe < 0.3, "a brighter frame moved the field: {epe}");
}

/// GPU synthesis agrees with the CPU oracle to within a few 8-bit steps.
///
/// Not bit-equality, on purpose: docs/08 §3.1 pins the contract as
/// "vector-field tolerance, then bit-tolerant synthesis". The GPU path
/// samples the working-resolution field directly where the CPU upsamples it
/// first, which is the whole reason it is fast, and the two orders of
/// bilinear interpolation differ in the last digit rather than in what they
/// mean. What must hold is that they are the same *picture*.
#[test]
fn gpu_synthesis_matches_the_cpu_within_tolerance() {
    let Some(lease) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut on_card = FlowEngine::with_context(&lease);
    assert_eq!(on_card.backend(), "dis-gpu");
    let (w, h) = (128, 96);
    let to_rgba = |g: &Gray| -> Vec<u8> {
        let mut f = vec![0u8; w * h * 4];
        for i in 0..w * h {
            let v = (g.data[i] * 255.0).round().clamp(0.0, 255.0) as u8;
            f[i * 4] = v;
            f[i * 4 + 1] = v.wrapping_add(20);
            f[i * 4 + 2] = v.wrapping_sub(15);
            f[i * 4 + 3] = 255;
        }
        f
    };
    let ga = render(w, h, |x, y| perlin(x, y, 51));
    let gb = render(w, h, |x, y| perlin(x - 4.0, y - 2.0, 51));
    let (a, b) = (to_rgba(&ga), to_rgba(&gb));
    let set = FlowSettings::default();
    // Asked of the card by name: `interpolate_at` would quietly take the
    // processor's answer if a kernel failed to build.
    let pair = on_card
        .pair_of_frames(&a, &b, (w, h), crate::between::Depth::Eight, &set)
        .expect("the card measures the pair");
    let gpu = on_card.paint(&pair, 0.5, &set).expect("the card paints");
    let cpu = FlowEngine::cpu().interpolate_at(&a, &b, w, h, 0.5, &set);
    let (mut worst, mut sum) = (0i32, 0i64);
    for (g, c) in gpu.iter().zip(&cpu) {
        let d = (i32::from(*g) - i32::from(*c)).abs();
        worst = worst.max(d);
        sum += i64::from(d);
    }
    let mean = sum as f64 / cpu.len() as f64;
    assert!(
        mean < 2.0,
        "gpu and cpu synthesis differ by {mean} on average (worst {worst})"
    );
}

/// Real footage is not a clean synthetic translation, and validity must
/// survive that.
///
/// The regression this pins: validity changed from "a patch covered me" to
/// "the residual is under an absolute 0.12", and on a fast camera move —
/// where the source is itself motion-blurred, compressed and noisy —
/// almost nothing met that. `confidence` hard-zeros on invalid, so Fast
/// motion blur's streak collapsed and the blur appeared only in scattered
/// patches. A detailed region has a larger residual than a flat one *even
/// when the flow is right*, so the test has to be relative to contrast.
#[test]
fn validity_survives_real_footage_conditions() {
    let (w, h) = (256, 192);
    let (dx, dy) = (24.0f32, 6.0f32);
    // What makes this hard is not the distance, it is that a frame taken
    // during a fast move is *itself* smeared: the shutter was open while
    // the camera turned. So each frame is the scene averaged along its own
    // motion, and the two smears do not line up. Add per-frame grain and a
    // slight exposure change, both of which real capture has.
    let grain = |x: f32, y: f32, seed: u32| detail(x * 3.1, y * 2.7, seed) - 0.5;
    let scene = |x: f32, y: f32| 0.55 * perlin(x, y, 61) + 0.35 * detail(x, y, 62);
    let smeared = move |x: f32, y: f32, ox: f32, oy: f32| {
        let mut acc = 0.0;
        for k in 0..7 {
            let t = k as f32 / 6.0 - 0.5;
            acc += scene(x - ox + t * dx, y - oy + t * dy);
        }
        acc / 7.0
    };
    let a = render(w, h, |x, y| {
        smeared(x, y, 0.0, 0.0) + 0.05 * grain(x, y, 90)
    });
    let b = render(w, h, |x, y| {
        0.97 * smeared(x, y, dx, dy) + 0.05 * grain(x, y, 91)
    });
    let f = flow_with(&a, &b, &FlowSettings::default());
    let valid = f.valid.iter().filter(|&&v| v == 1).count();
    let frac = valid as f32 / (w * h) as f32;
    assert!(
        frac > 0.75,
        "most of a moving, noisy, slightly-dimmer frame must still be \
         explained — got {frac}"
    );

    // And the confidence that rides on it must not collapse: Fast motion
    // blur scales its streak by this, so a mostly-zero field is a mostly
    // unblurred picture (FX-19).
    let (fwd, bwd) = flow_pair_with(&a, &b, &FlowSettings::default());
    let conf = confidence(&fwd, &bwd);
    let mean = conf.iter().sum::<f32>() / conf.len() as f32;
    assert!(
        mean > 0.5,
        "confidence over ordinary moving footage should be mostly high — \
         got {mean}"
    );
}

#[test]
fn tiny_frames_degrade_gracefully() {
    let (w, h) = (6, 6);
    let a = vec![10u8; w * h * 4];
    let b = vec![200u8; w * h * 4];
    let set = FlowSettings::default();
    let f = flow_with(&to_gray(&a, w, h), &to_gray(&b, w, h), &set);
    assert!(f.u.iter().all(|&u| u == 0.0));
    assert!(f.valid.iter().all(|&v| v == 0));
    let mid = FlowEngine::cpu().interpolate_at(&a, &b, w, h, 0.5, &set);
    assert_eq!(mid.len(), w * h * 4);
}

#[test]
fn an_uncertain_patch_borrows_the_motion_its_neighbourhood_agrees_on() {
    let (w, h) = (48usize, 48usize);
    let n = w * h;
    let mut f = FlowField {
        w,
        h,
        u: vec![8.0; n],
        v: vec![0.0; n],
        valid: vec![1; n],
    };
    let g = FlowField {
        w,
        h,
        u: vec![-8.0; n],
        v: vec![0.0; n],
        valid: vec![1; n],
    };
    for y in 20..26 {
        for x in 20..26 {
            f.u[y * w + x] = -15.0;
            f.v[y * w + x] = 15.0;
            f.valid[y * w + x] = 0;
        }
    }
    let out = borrow_uncertain(&f, &g);
    assert_eq!((out.w, out.h, out.u.len()), (w, h, n));
    let centre = 23 * w + 23;
    assert!(
        (out.u[centre] - 8.0).abs() < 0.5 && out.v[centre].abs() < 0.5,
        "the patch moves with its neighbourhood: ({}, {})",
        out.u[centre],
        out.v[centre]
    );
    assert_eq!(
        out.valid[centre], 1,
        "a borrowed vector is judged on its merits"
    );
    let far = 4 * w + 4;
    assert_eq!(
        (out.u[far], out.v[far]),
        (8.0, 0.0),
        "a confident pixel is untouched"
    );
}

fn gpu_flow_on(ctx: &lumit_gpu::GpuContext) -> Option<gpu::GpuFlow> {
    match gpu::GpuFlow::new(ctx) {
        Ok(g) => Some(g),
        Err(e) => {
            assert_ne!(
                std::env::var("LUMIT_REQUIRE_GPU").as_deref(),
                Ok("1"),
                "{e}"
            );
            eprintln!("skipping: flow pipelines failed: {e}");
            None
        }
    }
}

/// A flow engine on the process's **shared** test device, with the lease
/// held for as long as the engine lives.
///
/// It used to build a device of its own and then drop the `GpuContext`
/// while returning the `GpuFlow` made from it — so the tests here ran
/// several devices at once, in parallel, against one card, and one of them
/// outlived the context it was built on. The lease is what makes "one at a
/// time" true; returning it beside the engine is what makes "for as long as
/// it lives" true.
fn gpu_flow() -> Option<(lumit_gpu::test_support::Lease, gpu::GpuFlow)> {
    let lease = lumit_gpu::test_support::lease()?;
    let flow = gpu_flow_on(&lease)?;
    Some((lease, flow))
}

/// The texture entry point must measure exactly what the CPU-grey entry
/// point measures (docs/08 §3.2).
///
/// It is the same solver either way — the only difference is where the
/// level-0 luma comes from — so the two must agree to float noise. The
/// scene is handed over twice: once as the `Gray` the decode path builds,
/// and once as the scene-linear RGBA texture a composite actually is, which
/// `luma.wgsl` puts back through the sRGB transfer before taking BT.709
/// luma. If that transfer were dropped, the correlation would run on linear
/// numbers and the fields would visibly part company.
#[test]
fn gpu_texture_entry_matches_the_gray_entry() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some(mut g) = gpu_flow_on(&ctx) else {
        return;
    };
    let (w, h) = (192, 160);
    let a = render(w, h, |x, y| perlin(x, y, 1));
    let b = render(w, h, |x, y| perlin(x - 7.3, y - 3.9, 1));

    let decode = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let upload = |g: &Gray| {
        let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("flow-entry-test"),
            size: wgpu::Extent3d {
                width: g.w as u32,
                height: g.h as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut px = vec![0f32; g.w * g.h * 4];
        for (i, &v) in g.data.iter().enumerate() {
            let lin = decode(v);
            px[i * 4] = lin;
            px[i * 4 + 1] = lin;
            px[i * 4 + 2] = lin;
            px[i * 4 + 3] = 1.0;
        }
        ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&px),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(g.w as u32 * 16),
                rows_per_image: Some(g.h as u32),
            },
            wgpu::Extent3d {
                width: g.w as u32,
                height: g.h as u32,
                depth_or_array_layers: 1,
            },
        );
        tex
    };
    let (ta, tb) = (upload(&a), upload(&b));

    let set = FlowSettings::default();
    let (grey_fwd, _) = g.flow_pair_with(&a, &b, &set).expect("grey entry");
    let (tex_fwd, _) = g.flow_pair_textures(&ta, &tb, &set).expect("texture entry");
    assert_eq!(
        (tex_fwd.w, tex_fwd.h),
        (w, h),
        "measured at the working size"
    );
    // A looser bound than the 1e-3 the two *backends* are held to (§6.5),
    // and for a reason that is not slack: those two are given identical
    // numbers, where these two are given the same picture through a
    // decode-and-re-encode round trip whose `pow` is the shader's own
    // approximation. A hundredth of a pixel on a seven-pixel displacement
    // is that round trip; a dropped transfer, a wrong luma weight or a
    // transposed axis lands orders of magnitude past it.
    let diff = mean_abs_diff(&grey_fwd, &tex_fwd);
    assert!(
        diff < 0.01,
        "the texture entry point must measure what the grey one does; \
         mean absolute difference {diff}"
    );

    let (again, _) = g.flow_pair_textures(&ta, &tb, &set).expect("texture entry");
    assert_eq!(tex_fwd.u, again.u, "the same pair measures the same way");
    assert_eq!(tex_fwd.v, again.v);

    let half = FlowSettings {
        divisor: 2,
        ..FlowSettings::default()
    };
    let (small, back) = g.flow_pair_textures(&ta, &tb, &half).expect("half res");
    assert_eq!((small.w, small.h), (w / 2, h / 2));
    let (u, v, c) = onto::field_onto(
        &small,
        &confidence(&small, &back),
        &solver::downsample(&a),
        &a,
    );
    let tex = FlowEngine::with_context(&ctx)
        .field_texture(&ctx, &ta, &tb, &half, -1.0)
        .expect("resident field");
    let pixels = lumit_gpu::ColourEngine::new(&ctx)
        .readback_linear_f32(&ctx, &tex)
        .expect("resident field readback");
    for (i, p) in pixels.chunks_exact(4).enumerate() {
        assert!((p[0] + u[i]).abs() < 0.001, "horizontal motion at {i}");
        assert!((p[1] + v[i]).abs() < 0.001, "vertical motion at {i}");
        assert!((p[2] - c[i]).abs() < 0.001, "confidence at {i}");
    }
}

fn mean_abs_diff(a: &FlowField, b: &FlowField) -> f32 {
    let n = a.u.len();
    let mut sum = 0f64;
    for i in 0..n {
        sum += f64::from((a.u[i] - b.u[i]).abs()) + f64::from((a.v[i] - b.v[i]).abs());
    }
    (sum / (2 * n) as f64) as f32
}

fn furthest_apart_where_nothing_left_the_frame(a: &FlowField, b: &FlowField) -> f32 {
    let mut worst = 0f32;
    for y in 12..a.h - 12 {
        for i in y * a.w + 12..(y + 1) * a.w - 12 {
            let (du, dv) = ((a.u[i] - b.u[i]).abs(), (a.v[i] - b.v[i]).abs());
            worst = worst.max(du).max(dv);
        }
    }
    worst
}

#[test]
fn gpu_matches_the_cpu_oracle() {
    let Some((_lease, mut g)) = gpu_flow() else {
        return;
    };
    let (w, h) = (192, 160);
    let scenes = [
        (
            render(w, h, |x, y| perlin(x, y, 1)),
            render(w, h, |x, y| perlin(x - 7.3, y - 3.9, 1)),
        ),
        (
            render(w, h, |x, y| perlin(x, y, 2)),
            render(w, h, |x, y| {
                let (rx, ry) = (x - 95.5, y - 79.5);
                let ang = 4.0f32.to_radians();
                perlin(
                    95.5 + ang.cos() * rx + ang.sin() * ry,
                    79.5 - ang.sin() * rx + ang.cos() * ry,
                    2,
                )
            }),
        ),
    ];
    let tuned = FlowSettings {
        iterations: 8,
        smoothness: 80.0,
        min_level_dim: 24,
        refine_iters: 2,
        ..FlowSettings::default()
    };
    for (i, (a, b)) in scenes.iter().enumerate() {
        for set in [FlowSettings::default(), tuned] {
            let (cf, cg) = flow_pair_with(a, b, &set);
            let (gf, gg) = g.flow_pair_with(a, b, &set).unwrap();
            let df = furthest_apart_where_nothing_left_the_frame(&cf, &gf);
            assert!(
                df < 0.01,
                "scene {i} ({:?} iters): fwd CPU/GPU diff {df}",
                set.iterations
            );
            if set.iterations != FlowSettings::default().iterations {
                continue;
            }
            let dg = furthest_apart_where_nothing_left_the_frame(&cg, &gg);
            assert!(dg < 0.01, "scene {i}: bwd CPU/GPU diff {dg}");
            let same_valid = cf
                .valid
                .iter()
                .zip(&gf.valid)
                .filter(|(a, b)| a == b)
                .count();
            assert!(
                same_valid as f64 / cf.valid.len() as f64 > 0.999,
                "scene {i}: validity masks diverge"
            );
        }
    }
}

#[test]
fn engine_interpolates_on_any_backend() {
    let mut eng = FlowEngine::new_auto();
    eprintln!("engine backend: {}", eng.backend());
    let (w, h) = (96, 96);
    let a = vec![40u8; w * h * 4];
    let b = vec![200u8; w * h * 4];
    let set = FlowSettings::default();
    assert_eq!(eng.interpolate_at(&a, &b, w, h, 0.0, &set), a);
    assert_eq!(eng.interpolate_at(&a, &b, w, h, 1.0, &set), b);
    let mid = eng.interpolate_at(&a, &b, w, h, 0.5, &set);
    assert_eq!(mid.len(), w * h * 4);
    let mut cpu = FlowEngine::cpu();
    assert_eq!(cpu.backend(), "dis-cpu");
    assert_eq!(cpu.interpolate_at(&a, &b, w, h, 0.5, &set).len(), mid.len());
}

#[test]
fn unchecked_rounds_measure_what_checked_ones_do() {
    use lumit_gpu::own_shader::OwnShaders;
    let Some((lease, mut free)) = gpu_flow() else {
        return;
    };
    let mut checked = gpu::GpuFlow::build_with(&lease, wgpu::Device::own_shader);
    let set = FlowSettings {
        refine_iters: 2,
        ..FlowSettings::default()
    };
    let bits = |f: &FlowField| -> Vec<u32> {
        let sides = f.u.iter().chain(&f.v).map(|n| n.to_bits());
        sides.chain(f.valid.iter().map(|v| u32::from(*v))).collect()
    };
    let sizes = [
        (1, 1),
        (1, 70),
        (8, 8),
        (8, 211),
        (211, 9),
        (31, 33),
        (65, 47),
        (129, 97),
    ];
    for (w, h) in sizes {
        let a = render(w, h, |x, y| perlin(x, y, 3));
        let pairs = [
            render(w, h, |x, y| perlin(x - 3.4, y + 2.6, 3)),
            render(w, h, |x, y| perlin(x - 60.0, y + 45.0, 3)),
            render(w, h, |x, y| perlin(x * 9.0, y * 7.0, 8)),
            render(w, h, |x, y| ((x as u32 / 3 + y as u32 / 2) % 2) as f32),
        ];
        for (i, b) in pairs.iter().enumerate() {
            for (from, to) in [(&a, b), (b, &a)] {
                let (f, g) = free.flow_pair_with(from, to, &set).unwrap();
                let (cf, cg) = checked.flow_pair_with(from, to, &set).unwrap();
                assert!(bits(&f) == bits(&cf), "{w}x{h}, pair {i}, forwards");
                assert!(bits(&g) == bits(&cg), "{w}x{h}, pair {i}, backwards");
            }
        }
        let mut wild = a.clone();
        for (i, v) in wild.data.iter_mut().enumerate() {
            *v = [f32::NAN, 1e30, f32::INFINITY, -1e30, *v][i % 5];
        }
        free.flow_pair_with(&a, &wild, &set).unwrap();
        free.flow_pair_with(&wild, &a, &set).unwrap();
        let (f, _) = free.flow_pair_with(&a, &pairs[0], &set).unwrap();
        let (cf, _) = checked.flow_pair_with(&a, &pairs[0], &set).unwrap();
        assert!(bits(&f) == bits(&cf), "{w}x{h}, after the wild pair");
    }
    let (small, large) = (texture(40, 40, 0.0, 0.0), texture(48, 40, 0.0, 0.0));
    assert!(matches!(
        free.flow_pair_with(&small, &large, &set),
        Err(gpu::FlowError::DimensionMismatch)
    ));
}
