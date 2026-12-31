use super::*;

const GREY: [f32; 4] = [0.3, 0.3, 0.3, 1.0];

#[test]
fn a_matte_brighter_than_white_is_only_opaque() {
    let bright = [4.0, 4.0, 4.0, 1.0];
    for (invert, combine, alpha) in [(false, false, 1.0), (false, true, 1.0), (true, false, 0.0)] {
        let mut px = GREY;
        cpu::set_matte(&mut px, &bright, 0, invert, combine, 1.0);
        assert_eq!(px, GREY.map(|v| v * alpha), "{invert} {combine}");
    }
}

#[test]
fn alpha_from_a_colour_brighter_than_white_is_only_opaque() {
    let mut px = GREY;
    cpu::set_channels(&mut px, &[4.0, 0.0, 0.0, 1.0], [0, 1, 2, 5], 1.0);
    assert_eq!(px, GREY);
}
