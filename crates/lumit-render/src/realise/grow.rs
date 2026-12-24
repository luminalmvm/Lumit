/// The quad a grown picture needs (docs/08 §3.39).
///
/// **In plain terms.** Tile with Output width or height above 100 % hands back a
/// picture wider than the layer it came from, grown evenly on all four sides.
/// The layer's placement is expressed as a rectangle (`size`) with a pin in it
/// (`anchor`); to draw the wider picture in the same place, the rectangle grows
/// by the same factor and the pin slides to stay over the same pixel. Every
/// layer whose stack grew nothing has a factor of exactly 1, and both functions
/// then return what they were given, to the bit.
pub(super) fn grow_size(natural: (f32, f32), grow: (f32, f32)) -> (f32, f32) {
    (natural.0 * grow.0, natural.1 * grow.1)
}

/// How far the pin slides: half the width the growth added, on each axis.
pub(super) fn grow_offset(natural: (f32, f32), grow: (f32, f32)) -> (f32, f32) {
    (
        natural.0 * (grow.0 - 1.0) * 0.5,
        natural.1 * (grow.1 - 1.0) * 0.5,
    )
}

// In steps of an eighth, so a moving layer keeps its held effects.
pub(super) fn shown_room(
    l: &crate::draw::CompLayerDraw,
    (w, h): (u32, u32),
    [left, top, right, bottom]: [f32; 4],
) -> Option<[u32; 2]> {
    use lumit_gpu::composite::{concat_place, invert_place, place_matrix};
    let (nw, nh) = l.natural_size;
    if l.three_d || !l.lights.is_empty() || !(nw > 0.0 && nh > 0.0) {
        return None;
    }
    let own = (l.position, l.anchor, l.scale, l.rotation_deg, l.pre);
    let blurred = l.mb.iter().map(|s| {
        let pre = s.pre.or(l.pre);
        (s.position, s.anchor, s.scale, s.rotation_deg, pre)
    });
    let mut past = [0.0f32; 2];
    for (position, anchor, scale, turn, pre) in std::iter::once(own).chain(blurred) {
        let place = place_matrix(position, anchor, scale, turn, 0.0, 0.0, 0.0);
        let place = pre.map_or(place, |pre| concat_place(pre, place));
        if [place[0][2], place[1][2], place[0][3], place[1][3]] != [0.0; 4] {
            return None;
        }
        let back = glam::Mat4::from_cols_array_2d(&invert_place(place)?);
        for (x, y) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
            let at = back.transform_point3(glam::vec3(x, y, place[3][2]));
            if !at.is_finite() {
                return None;
            }
            past[0] = past[0].max(-at.x).max(at.x - nw);
            past[1] = past[1].max(-at.y).max(at.y - nh);
        }
    }
    let texels = |past: f32, natural: f32, n: u32| {
        if past <= 0.01 {
            return 0;
        }
        let step = n.div_ceil(8).max(1);
        ((past / natural * n as f32).ceil() as u32)
            .saturating_add(2)
            .div_ceil(step)
            .saturating_mul(step)
    };
    Some([texels(past[0], nw, w), texels(past[1], nh, h)])
}
