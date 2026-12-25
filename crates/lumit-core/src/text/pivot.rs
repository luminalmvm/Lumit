use super::{unit_indices, Near, SelectorBasis};

pub(super) fn offsets(
    text: &str,
    selector: &super::RangeSelector,
    near: &Near,
    [sx, sy, r, k, _]: [f32; 5],
) -> Vec<[f32; 2]> {
    let basis = selector.basis;
    let whole = selector.mode.whole_caption() && selector.caption_stagger.is_none();
    if near.middles.is_empty()
        || (!whole && !matches!(basis, SelectorBasis::Words | SelectorBasis::Lines))
        || (sx == 1. && sy == 1. && r == 0. && k == 0.)
    {
        return Vec::new();
    }
    let (ids, count) = if whole {
        (vec![0; text.chars().count()], 1)
    } else {
        unit_indices(text, basis)
    };
    let mut bounds = vec![[f32::MAX, f32::MAX, f32::MIN, f32::MIN]; count];
    for ((ch, &id), mid) in text.chars().zip(&ids).zip(&near.middles) {
        if ch.is_whitespace() {
            continue;
        }
        if let (Some(b), Some([x, y])) = (bounds.get_mut(id), *mid) {
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    ids.iter()
        .zip(&near.middles)
        .map(|(&id, mid)| match (bounds.get(id), *mid) {
            (Some(b), Some([x, y])) if b[0] <= b[2] => {
                [x - (b[0] + b[2]) * 0.5, y - (b[1] + b[3]) * 0.5]
            }
            _ => [0.; 2],
        })
        .collect()
}

pub(super) fn shift([dx, dy]: [f32; 2], w: f32, [sx, sy, r, k, axis]: [f32; 5]) -> [f32; 2] {
    let mut x = dx * (1. + w * (sx - 1.));
    let mut y = dy * (1. + w * (sy - 1.));
    if k != 0. {
        let (s, c) = axis.to_radians().sin_cos();
        let shear = -(k * w).clamp(-85., 85.).to_radians().tan() * (c * y - s * x);
        x += c * shear;
        y += s * shear;
    }
    let (s, c) = (w * r).to_radians().sin_cos();
    [c * x - s * y - dx, s * x + c * y - dy]
}
