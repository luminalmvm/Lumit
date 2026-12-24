use super::*;

#[test]
fn a_warped_cut_out_keeps_its_colour_at_its_edge() {
    let floats: Vec<u8> = [
        [1.0f32, 0.5, 0.25, 1.0],
        [0.0; 4],
        [1.0, 0.5, 0.25, 1.0],
        [0.0; 4],
    ]
    .iter()
    .flatten()
    .flat_map(|c| c.to_le_bytes())
    .collect();
    let mut out = [0u8; 16];
    LinearF32::sample_into(&floats, 2, 2, 0.5, 0.5, &mut out);
    assert_eq!(crate::pixels::f32_px(&out, 0), [1.0, 0.5, 0.25, 0.5]);

    let bytes = [200u8, 100, 50, 255, 0, 0, 0, 0].repeat(2);
    let mut out = [0u8; 4];
    Rgba8::sample_into(&bytes, 2, 2, 0.5, 0.5, &mut out);
    assert_eq!(out, [200, 100, 50, 128]);
}
