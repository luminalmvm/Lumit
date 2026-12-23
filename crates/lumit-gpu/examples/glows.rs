use lumit_gpu::fx::{blur::*, FxEngine};
use std::time::Instant;
fn main() {
    let ctx = lumit_gpu::GpuContext::headless().unwrap();
    if let Some(b) = std::env::var("BITS").ok().and_then(|v| v.parse().ok()) {
        ctx.set_working_bits(b);
    }
    let fx = FxEngine::new(&ctx);
    let (w, h) = (1920u32, 1080u32);
    let mut u = vec![0f32; (w * h) as usize];
    let mut v = u.clone();
    for i in 0..u.len() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        u[i] = if (x / 97 + y / 61) % 3 == 0 { 0.9 } else { 0.1 };
        v[i] = ((x * 7919 + y * 104729) % 251) as f32 / 251.0;
    }
    let field = lumit_gpu::fx::common::upload_flow_field(&ctx, &u, &v, &[], w, h);
    let warm = BlurOp {
        radius_px: 1.0,
        edge: 1,
        mix: 1.0,
    };
    let src = fx.blur(&ctx, &field, w, h, None, &warm);
    let radii: Vec<f32> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    for r in if radii.is_empty() {
        vec![6.0, 20.0, 60.0, 200.0]
    } else {
        radii
    } {
        let sigma = r * 0.5;
        let step = (sigma * 0.25).max(1.0);
        let gs = if step > 1.0 {
            (sigma * sigma - step * step / 6.0).sqrt() / step
        } else {
            sigma
        };
        let grid = |n: u32| ((n as f32 / step).ceil() as u32).max(1);
        let fall: f32 = std::env::var("FALL")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        let shape = if fall > 0.0 {
            let ratio = 1.0 - 1.0 / (1.0 + fall);
            let (mut lambda, mut share) = (r * 0.285_287f32, 1.0f32);
            let total: f32 = (0..5).map(|i| ratio.powi(i)).sum();
            GlowShape::Exponential([0; 5].map(|_| {
                let step = lambda.clamp(1.0, 3840.0);
                let l = (lambda / step).max(1e-3);
                let grid = |n: u32| ((n as f32 / step).ceil() as u32).max(1);
                let o = GlowOctaveOp {
                    step,
                    grid: [grid(w), grid(h)],
                    lambda: l,
                    reach: 16.0 * l,
                    taps: ((16.0 * l).ceil() as i32).min(16),
                    weight: share / total,
                };
                share *= ratio;
                lambda *= 2.0;
                o
            }))
        } else {
            GlowShape::Gaussian(GlowGaussianOp {
                step,
                grid: [grid(w), grid(h)],
                sigma: gs,
                reach: 6.0 * sigma / step,
            })
        };
        let op = GlowOp {
            shape,
            fringe: None,
            threshold: 0.3,
            knee: 0.1,
            intensity: 1.0,
            tint: [1.0; 4],
            mix: 1.0,
            rolloff: 0.0,
            halo_only: false,
        };
        let mut each = Vec::new();
        for _ in 0..7 {
            ctx.device.poll(wgpu::Maintain::Wait);
            let t = Instant::now();
            for _ in 0..8 {
                ctx.begin_frame();
                let out = fx.glow(&ctx, &src, w, h, None, &op);
                ctx.recycle(out);
                ctx.end_frame();
            }
            ctx.device.poll(wgpu::Maintain::Wait);
            each.push(t.elapsed().as_secs_f64() * 1000.0 / 8.0);
        }
        each.sort_by(f64::total_cmp);
        println!("glow {r}: {:.2} ms (fastest {:.2})", each[3], each[0]);
        if let Ok(dir) = std::env::var("DUMP") {
            let out = fx.glow(&ctx, &src, w, h, None, &op);
            let was = ctx.working();
            ctx.set_working_bits(16);
            let out = FxEngine::new(&ctx).blur(
                &ctx,
                &out,
                w,
                h,
                None,
                &BlurOp {
                    radius_px: 0.0,
                    edge: 1,
                    mix: 1.0,
                },
            );
            let px = lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, w, h).unwrap();
            std::fs::write(
                format!("{dir}/{r}.f"),
                px.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>(),
            )
            .unwrap();
        }
    }
}
