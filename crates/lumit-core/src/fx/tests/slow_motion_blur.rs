use super::*;

#[test]
fn motion_blur_softens_a_slow_edge_and_does_not_flicker() {
    let (w, h) = (16u32, 4u32);
    let n = (w * h) as usize;
    let img: Vec<f32> = (0..n * 4)
        .map(|i| {
            if i / 4 % 16 < 8 || i % 4 == 3 {
                1.0
            } else {
                0.0
            }
        })
        .collect();
    let past_the_edge = |flow: f32| {
        let mut out = img.clone();
        cpu::motion_blur(
            &mut out,
            w,
            h,
            &vec![flow; n],
            &vec![0.0; n],
            &vec![1.0; n],
            0.5,
            16,
            1.0,
            MbView::Rendered,
            MbQuality::Normal,
        );
        out[(w + 8) as usize * 4]
    };
    let slow: Vec<f32> = (0..=20).map(|i| past_the_edge(i as f32 * 0.25)).collect();
    assert!(slow[8] > 0.05, "{slow:?}");
    for pair in slow.windows(2) {
        assert!((0.0..0.08).contains(&(pair[1] - pair[0])), "{slow:?}");
    }
}
