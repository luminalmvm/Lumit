use super::*;

#[test]
fn a_cut_out_keeps_its_colour_between_frames() {
    let (w, h) = (32, 32);
    let square = |x0: usize| -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                let lit = (x0..x0 + 12).contains(&(i % w)) && (8..24).contains(&(i / w));
                if lit {
                    [255, 0, 0, 255]
                } else {
                    [0; 4]
                }
            })
            .collect()
    };
    let (a, b) = (square(4), square(12));
    let field = |u: f32| FlowField {
        w,
        h,
        u: vec![u; w * h],
        valid: vec![1; w * h],
        v: vec![0.0; w * h],
    };
    let set = FlowSettings::default();
    let still = field(0.0);
    let moved = (field(7.5), field(-7.5));
    let mut frames = vec![
        crossfade_as::<Bytes>(&a, &b, 0.5),
        synthesize_with(&a, &b, w, h, &still, &still, 0.5, &set, None),
        synthesize_with(&a, &b, w, h, &moved.0, &moved.1, 0.5, &set, None),
    ];
    if let Some(ctx) = lumit_gpu::test_support::lease() {
        let mut engine = FlowEngine::with_context(&ctx);
        frames.push(engine.synthesize_at(&a, &b, w, h, &still, &still, 0.5, &set));
        frames.push(engine.interpolate_at(&a, &b, w, h, 0.5, &set));
    }
    for (n, frame) in frames.iter().enumerate() {
        let seen: Vec<_> = frame.chunks_exact(4).filter(|p| p[3] > 8).collect();
        assert!(!seen.is_empty(), "frame {n} shows it");
        for px in seen {
            assert!(px[0] > 250, "frame {n} darkens it: {px:?}");
        }
    }
}

fn frame(n: usize, v: f32) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..n {
        for c in [v, v, v, 1.0] {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}

fn read(buf: &[u8], i: usize, c: usize) -> f32 {
    Floats::get(buf, i, c)
}

/// A still field at half phase is a plain average of the two frames, and on
/// float frames that average keeps its range: 2.0 and 6.0 give 4.0, not the
/// 1.0 an eight-bit synthesis would have clamped both ends to first.
#[test]
fn float_synthesis_keeps_values_above_white() {
    let (w, h) = (4, 4);
    let n = w * h;
    let a = frame(n, 2.0);
    let b = frame(n, 6.0);
    let still = FlowField {
        w,
        h,
        u: vec![0.0; n],
        valid: vec![1; n],
        v: vec![0.0; n],
    };
    let out = synthesize_with_as::<Floats>(
        &a,
        &b,
        w,
        h,
        &still,
        &still,
        0.5,
        &FlowSettings::default(),
        None,
    );

    assert_eq!(out.len(), n * 16);
    for i in 0..n {
        let got = read(&out, i, 0);
        assert!(
            (got - 4.0).abs() < 1e-5,
            "pixel {i} synthesised as {got}, wanted 4.0"
        );
    }
}
