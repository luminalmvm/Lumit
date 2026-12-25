pub const OPTIONS: &[&str] = &[
    "As set",
    "Ember",
    "Ocean",
    "Orchid",
    "Lime",
    "Gold leaf",
    "Moonlight",
    "Rose",
    "Copper",
];

pub const PALETTES: [[[f32; 3]; 4]; 8] = [
    [
        [1.0, 0.92, 0.78],
        [1.0, 0.62, 0.28],
        [0.9, 0.3, 0.08],
        [0.32, 0.06, 0.0],
    ],
    [
        [0.92, 1.0, 1.0],
        [0.35, 0.88, 0.95],
        [0.08, 0.5, 0.82],
        [0.0, 0.14, 0.36],
    ],
    [
        [1.0, 0.92, 0.98],
        [0.97, 0.52, 0.88],
        [0.62, 0.18, 0.8],
        [0.2, 0.02, 0.32],
    ],
    [
        [0.97, 1.0, 0.85],
        [0.75, 1.0, 0.3],
        [0.36, 0.72, 0.08],
        [0.08, 0.26, 0.0],
    ],
    [
        [1.0, 0.99, 0.92],
        [1.0, 0.88, 0.55],
        [0.9, 0.66, 0.26],
        [0.45, 0.28, 0.04],
    ],
    [
        [1.0, 1.0, 1.0],
        [0.88, 0.92, 0.98],
        [0.62, 0.68, 0.8],
        [0.24, 0.26, 0.34],
    ],
    [
        [1.0, 0.95, 0.94],
        [1.0, 0.6, 0.64],
        [0.8, 0.24, 0.36],
        [0.3, 0.0, 0.08],
    ],
    [
        [1.0, 0.9, 0.8],
        [0.95, 0.64, 0.45],
        [0.72, 0.38, 0.22],
        [0.3, 0.12, 0.06],
    ],
];

pub const TINT_AMOUNT: [f32; 8] = [0.0, 0.75, 0.8, 0.8, 0.0, 0.4, 0.0, 0.0];

#[must_use]
pub fn palette(choice: u32) -> Option<&'static [[f32; 3]; 4]> {
    PALETTES.get((choice as usize).checked_sub(1)?)
}

#[must_use]
pub fn tint_amount(choice: u32) -> f32 {
    (choice as usize)
        .checked_sub(1)
        .and_then(|i| TINT_AMOUNT.get(i))
        .copied()
        .unwrap_or(0.0)
}

#[must_use]
pub fn linear(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| {
        let v = f64::from(v);
        (if 0.04045 < v {
            ((v + 0.055) / 1.055).powf(2.4)
        } else {
            v / 12.92
        }) as f32
    })
}

#[must_use]
pub fn luma(c: [f32; 3]) -> f32 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

#[must_use]
pub fn hue(c: [f32; 3], degrees: f64) -> [f32; 3] {
    let t = degrees * std::f64::consts::PI / 180.0;
    let k = (1.0 - t.cos()) / 3.0;
    let q = t.sin() * (1.0f64 / 3.0).sqrt();
    let a = k + t.cos();
    let b = k - q;
    let d = k + q;
    let [r, g, bl] = c.map(f64::from);
    [
        (a * r + b * g + d * bl).max(0.0) as f32,
        (d * r + a * g + b * bl).max(0.0) as f32,
        (b * r + d * g + a * bl).max(0.0) as f32,
    ]
}
