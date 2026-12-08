use std::f32::consts::TAU;

use crate::oklab::from_linear;
use crate::pixels::srgb_decode;

const NEUTRAL: f32 = 0.04;

const HUES: [(&str, [u8; 3]); 9] = [
    ("Red solid", [255, 0, 0]),
    ("Orange solid", [255, 128, 0]),
    ("Yellow solid", [255, 255, 0]),
    ("Green solid", [0, 160, 0]),
    ("Cyan solid", [0, 255, 255]),
    ("Blue solid", [0, 0, 255]),
    ("Purple solid", [128, 0, 192]),
    ("Pink solid", [255, 128, 192]),
    ("Brown solid", [128, 64, 0]),
];

#[must_use]
pub fn solid_name(linear: [f32; 3]) -> &'static str {
    let [l, a, b] = from_linear(linear);
    if a.hypot(b) < NEUTRAL {
        return match l {
            l if l > 0.85 => "White solid",
            l if l < 0.3 => "Black solid",
            _ => "Grey solid",
        };
    }
    let hue = b.atan2(a);
    let gap = |srgb: [u8; 3]| {
        let [l2, a2, b2] = from_linear(srgb.map(srgb_decode));
        let turn = (b2.atan2(a2) - hue).abs();
        turn.min(TAU - turn) + (l - l2).abs()
    };
    HUES.iter()
        .min_by(|x, y| gap(x.1).total_cmp(&gap(y.1)))
        .map_or("Grey solid", |n| n.0)
}
