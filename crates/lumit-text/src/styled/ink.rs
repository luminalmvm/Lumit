use zeno::{Command, Mask, Transform};

/// Lay `colour` over one straight-alpha pixel by `alpha`.
fn over(px: &mut [u8], colour: [u8; 3], alpha: f32) {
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
    let (mask, at) = Mask::new(path)
        .style(style)
        .transform(Some(matrix))
        .render();
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)] // clipped to the raster
    let rect = [
        at.left.clamp(0, w as i32) as u32,
        at.top.clamp(0, h as i32) as u32,
        (i64::from(at.left) + i64::from(at.width)).clamp(0, i64::from(w)) as u32,
        (i64::from(at.top) + i64::from(at.height)).clamp(0, i64::from(h)) as u32,
    ];
    for row in 0..at.height {
        let Some(y) = i64::from(at.top)
            .checked_add(i64::from(row))
            .filter(|y| (0..i64::from(h)).contains(y))
        else {
            continue;
        };
        for col in 0..at.width {
            let x = i64::from(at.left) + i64::from(col);
            if x < 0 || x >= i64::from(w) {
                continue;
            }
            let coverage = mask
                .get((row * at.width + col) as usize)
                .copied()
                .unwrap_or(0);
            if coverage == 0 {
                continue;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let i = (y as usize * w as usize + x as usize) * 4;
            if let Some(px) = rgba.get_mut(i..i + 4) {
                over(
                    px,
                    [colour[0], colour[1], colour[2]],
                    f32::from(coverage) / 255.0 * alpha,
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
