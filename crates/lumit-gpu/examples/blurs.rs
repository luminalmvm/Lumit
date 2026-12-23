use lumit_gpu::fx::{blur::BlurOp, FxEngine};
use std::time::Instant;
fn main() {
    let ctx = lumit_gpu::GpuContext::headless().unwrap();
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
    let ramp: Vec<f32> = (0..w * h)
        .map(|i| 0.3 + 0.7 * (i % w) as f32 / w as f32)
        .collect();
    let ramp = lumit_gpu::fx::common::upload_flow_field(&ctx, &ramp, &ramp, &[], w, h);
    let matte = std::env::var("MATTE").is_ok().then_some(&ramp);
    let radii: Vec<f32> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    for r in if radii.is_empty() {
        vec![4.0, 15.0, 30.0, 60.0, 120.0, 240.0, 480.0]
    } else {
        radii
    } {
        let op = BlurOp {
            radius_px: r,
            edge: 1,
            mix: 1.0,
        };
        let mut each = Vec::new();
        for _ in 0..7 {
            ctx.device.poll(wgpu::Maintain::Wait);
            let t = Instant::now();
            for _ in 0..8 {
                ctx.begin_frame();
                let out = fx.blur(&ctx, &src, w, h, matte, &op);
                ctx.recycle(out);
                ctx.end_frame();
            }
            ctx.device.poll(wgpu::Maintain::Wait);
            each.push(t.elapsed().as_secs_f64() * 1000.0 / 8.0);
        }
        each.sort_by(f64::total_cmp);
        println!("radius {r}: {:.2} ms (fastest {:.2})", each[3], each[0]);
        if let Ok(dir) = std::env::var("DUMP") {
            let out = fx.blur(&ctx, &src, w, h, matte, &op);
            let px = lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, w, h).unwrap();
            std::fs::write(
                format!("{dir}/{r}.f"),
                px.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>(),
            )
            .unwrap();
        }
    }
}
