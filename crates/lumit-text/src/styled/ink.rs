use lumit_core::model::LinearColour;
use lumit_core::pixels::srgb_decode;
use lumit_core::shape::ink::Eight;
use lumit_core::shape::letters::Contours;
use zeno::{Command, Mask, Transform};

const WIDEST_MASK: f32 = 16_000.0;

pub(super) fn over(px: &mut [u8], colour: [u8; 3], alpha: f32) {
    let under = f32::from(px[3]) / 255.0;
    let out = alpha + under * (1.0 - alpha);
    if out <= 0.0 {
        return;
    }
    for (c, top) in colour.iter().enumerate() {
        let mixed = (f32::from(*top) * alpha + f32::from(px[c]) * under * (1.0 - alpha)) / out;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            px[c] = mixed.round().clamp(0.0, 255.0) as u8;
        }
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        px[3] = (out * 255.0).round().clamp(0.0, 255.0) as u8;
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(super) fn paint<'s>(
    rgba: &mut [u8],
    (w, h): (u32, u32),
    path: &[Command],
    matrix: Transform,
    style: impl Into<zeno::Style<'s>>,
    colour: [u8; 4],
    opacity: f32,
) -> Option<[u32; 4]> {
    let alpha = f32::from(colour[3]) / 255.0 * opacity.clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return None;
    }
    let style = style.into();
    let bounds = zeno::bounds(path, style, Some(matrix));
    let within = |v: f32, most: u32| (v as i64).clamp(0, i64::from(most)) as u32;
    let rect = [
        within(bounds.min.x.floor(), w),
        within(bounds.min.y.floor(), h),
        within(bounds.max.x.ceil(), w),
        within(bounds.max.y.ceil(), h),
    ];
    let [x0, y0, x1, y1] = rect;
    if x0 >= x1 || y0 >= y1 {
        return Some(rect);
    }
    if bounds.width().max(bounds.height()) > WIDEST_MASK {
        let mut shaped = Vec::new();
        zeno::apply(path, style, Some(matrix), &mut shaped);
        let mut contours = Contours::new((w, h));
        super::window::collect(&mut contours, &shaped);
        let [r, g, b] = [colour[0], colour[1], colour[2]].map(srgb_decode);
        contours.lay::<Eight, 4>(rgba, LinearColour([r, g, b, 1.0]), alpha);
        return Some(rect);
    }
    let (mask, _) = Mask::new(path)
        .style(style)
        .transform(Some(matrix))
        .offset((-(x0 as f32), -(y0 as f32)))
        .size(x1 - x0, y1 - y0)
        .render();
    for (y, coverages) in (y0 as usize..).zip(mask.chunks_exact((x1 - x0) as usize)) {
        let from = (y * w as usize + x0 as usize) * 4;
        let Some(row) = rgba.get_mut(from..) else {
            break;
        };
        for (px, coverage) in row.chunks_exact_mut(4).zip(coverages) {
            if *coverage > 0 {
                over(
                    px,
                    [colour[0], colour[1], colour[2]],
                    f32::from(*coverage) / 255.0 * alpha,
                );
            }
        }
    }
    Some(rect)
}

pub(super) fn lay_whole(
    onto: &mut [u8],
    whole: &mut [u8],
    w: u32,
    [x0, y0, x1, y1]: [u32; 4],
    alpha: f32,
) {
    for y in y0 as usize..y1 as usize {
        let row = (y * w as usize + x0 as usize) * 4..(y * w as usize + x1 as usize) * 4;
        let (Some(to), Some(from)) = (onto.get_mut(row.clone()), whole.get_mut(row)) else {
            continue;
        };
        for (px, ink) in to.chunks_exact_mut(4).zip(from.chunks_exact_mut(4)) {
            if ink[3] > 0 {
                over(
                    px,
                    [ink[0], ink[1], ink[2]],
                    f32::from(ink[3]) / 255.0 * alpha,
                );
                ink.fill(0);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod large_tests;
