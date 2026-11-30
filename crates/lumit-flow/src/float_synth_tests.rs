use super::*;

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
