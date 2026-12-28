use crate::model::LinearColour;

pub type Shade = [f32; 4];

const DIM: f32 = 0.02;
const FAINT: f32 = 0.1;

pub trait Ink<const N: usize> {
    type Colour: Copy + Sync;

    fn colour(rgb: [f32; 3]) -> Self::Colour;
    fn read(px: &[u8]) -> Shade;
    fn write(px: &mut [u8], shade: Shade);
    fn over(px: &mut [u8], colour: Self::Colour, a: f32);
    fn solid(steps: &Steps) -> &[[u8; N]];
}

pub struct Steps {
    pub shades: Vec<Shade>,
    pub opaque: bool,
    eight: Vec<[u8; 4]>,
    sixteen: Vec<[u8; 8]>,
}

impl Steps {
    #[must_use]
    pub fn new(shades: Vec<Shade>) -> Self {
        Self {
            opaque: shades.iter().all(|s| s[3] >= 1.0),
            eight: solids::<Eight, 4>(&shades),
            sixteen: solids::<Sixteen, 8>(&shades),
            shades,
        }
    }
}

fn solids<I: Ink<N>, const N: usize>(shades: &[Shade]) -> Vec<[u8; N]> {
    let solid = |&[r, g, b, _]: &Shade| {
        let mut px = [0; N];
        I::over(&mut px, I::colour([r, g, b]), 1.0);
        px
    };
    shades.iter().map(solid).collect()
}

pub struct Eight;

pub struct Sixteen;

impl Ink<4> for Eight {
    type Colour = [u8; 3];

    fn colour(rgb: [f32; 3]) -> [u8; 3] {
        rgb.map(|v| (v * 255.0).round() as u8)
    }

    fn read(px: &[u8]) -> Shade {
        std::array::from_fn(|c| f32::from(px[c]) / 255.0)
    }

    fn write(px: &mut [u8], shade: Shade) {
        for (v, s) in px.iter_mut().zip(shade) {
            *v = (s * 255.0).round() as u8;
        }
    }

    fn over(px: &mut [u8], colour: [u8; 3], a: f32) {
        crate::pixels::over(px, colour, a);
    }

    fn solid(steps: &Steps) -> &[[u8; 4]] {
        &steps.eight
    }
}

impl Ink<8> for Sixteen {
    type Colour = [f32; 3];

    fn colour(rgb: [f32; 3]) -> [f32; 3] {
        rgb
    }

    #[inline(always)]
    fn read(px: &[u8]) -> Shade {
        let all = u64::from_le_bytes(px.first_chunk().copied().unwrap_or_default());
        std::array::from_fn(|c| f32::from((all >> (16 * c)) as u16) / 65_535.0)
    }

    #[inline(always)]
    fn write(px: &mut [u8], shade: Shade) {
        let whole = shade.map(|s| crate::pixels::nearest(s * 65_535.0) as u16);
        for (v, s) in px.chunks_exact_mut(2).zip(whole) {
            v.copy_from_slice(&s.to_le_bytes());
        }
    }

    #[inline(always)]
    fn over(px: &mut [u8], [r, g, b]: [f32; 3], a: f32) {
        let a = a.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let under = Self::read(px);
        if a == 1.0 || under[3] == 0.0 {
            return Self::write(px, [r, g, b, a]);
        }
        let rest = under[3] * (1.0 - a);
        let out = a + rest;
        let (top, under) = ([r, g, b, 1.0], [under[0], under[1], under[2], 1.0]);
        let by = [out, out, out, 1.0];
        let mix = |c: usize| (top[c] * a + under[c] * rest) / by[c];
        Self::write(px, std::array::from_fn(mix));
    }

    fn solid(steps: &Steps) -> &[[u8; 8]] {
        &steps.sixteen
    }
}

#[must_use]
pub fn encoded(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

#[must_use]
pub fn shade(LinearColour([r, g, b, a]): LinearColour) -> Shade {
    [encoded(r), encoded(g), encoded(b), a.clamp(0.0, 1.0)]
}

#[must_use]
pub fn needs_depth(LinearColour([r, g, b, a]): LinearColour, opacity: f32) -> bool {
    let a = a.clamp(0.0, 1.0) * opacity.clamp(0.0, 1.0);
    let most = r.max(g).max(b);
    a > 0.0 && (a < FAINT || (most > 0.0 && most < DIM))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use crate::anim::Property;
    use crate::model::LinearColour;
    use crate::shape::{modifier::ShapeEntry, needs_depth, rasterise_contents_in, ShapeItem};

    #[test]
    fn a_dark_gradient_and_a_dim_colour_keep_more_than_eight_bits() {
        let path = crate::mask::Mask::rectangle(0.0, 0.0, 2048.0, 4.0).path;
        let dim = LinearColour([0.004, 0.004, 0.004, 1.0]);
        let mut item = ShapeItem::filled("Rectangle", path, dim);
        let drawn = |item: &ShapeItem| {
            let art = [ShapeEntry::Item(item.clone())];
            assert!(needs_depth(&art, 0.0));
            let bounds = (0.0, 0.0, 2048.0, 4.0);
            let rgba = rasterise_contents_in(&art, 2048, 4, bounds, 0.0, (false, 0), true);
            rgba[..2048 * 8]
                .chunks_exact(8)
                .map(|px| u16::from_le_bytes([px[0], px[1]]))
                .collect::<Vec<_>>()
        };
        let shown = crate::pixels::srgb_decode(12)..crate::pixels::srgb_decode(13);
        assert!(shown.contains(&0.004), "between two 8-bit steps");
        let flat = f64::from(drawn(&item)[1024]) / 65_535.0;
        assert!((((flat + 0.055) / 1.055).powf(2.4) - 0.004).abs() < 4e-6);

        item.gradient = 1;
        item.gradient_end_x = Property::fixed(2048.0);
        let mut steps = drawn(&item);
        steps.dedup();
        assert!(steps.len() > 1000, "{} steps", steps.len());
    }

    fn a_row_and_its_pixels_agree<I: super::Ink<N>, const N: usize>(item: &ShapeItem) {
        let ramp = item.ramp_at(
            0.0,
            &crate::shape::geometry::Affine::translation(0.0, 0.0),
            (1.0, 1.0),
            (false, 0),
        );
        for opacity in [1.0, 0.6] {
            let colour = crate::shape::colour::at(item.fill_shown().expect("a fill"), 0.0);
            let paint = crate::shape::raster::painter::<I, N>(colour, ramp.as_ref(), None, opacity);
            let row: Vec<u8> = (0..200)
                .map(|x| match x {
                    0..=20 => 0,
                    21..=30 | 150..=170 => (x * 7 % 256) as u8,
                    _ => 255,
                })
                .collect();
            let mut whole = vec![90u8; row.len() * N];
            let mut each = whole.clone();
            paint(&mut whole, 3, 5, &row);
            for (x, px) in each.chunks_exact_mut(N).enumerate() {
                paint(px, 3, 5 + x, &row[x..=x]);
            }
            assert!(whole == each, "gradient {} at {opacity}", item.gradient);
        }
    }

    #[test]
    fn a_row_painted_at_once_matches_its_pixels() {
        let path = crate::mask::Mask::rectangle(0.0, 0.0, 200.0, 4.0).path;
        for alpha in [1.0, 0.5] {
            let colour = LinearColour([0.3, 0.02, 0.9, alpha]);
            let mut item = ShapeItem::filled("Rectangle", path.clone(), colour);
            item.gradient_end_y = Property::fixed(9.0);
            for (gradient, across) in [(0, 170.0), (1, 170.0), (1, 0.0), (2, 170.0), (3, 170.0)] {
                item.gradient = gradient;
                item.gradient_end_x = Property::fixed(across);
                a_row_and_its_pixels_agree::<super::Eight, 4>(&item);
                a_row_and_its_pixels_agree::<super::Sixteen, 8>(&item);
            }
        }
    }
}
