use super::Tex;
use lumit_gpu::GpuContext;

/// Render one referenced layer alone into the depth input a depth-of-field
/// effect samples (docs/impl/layer-input.md §2). The **one** helper the preview
/// (`GpuViewer`) and export (`Renderer`) paths both call, so the depth pass is
/// byte-identical in the viewport and the file — exactly as
/// `Compositor::motion_blur_average` and the matte "render alone" composite are
/// shared.
///
/// The effect stack runs on the consuming layer's own working raster `(w, h)`
/// (the layer's decoded size, which shrinks under reduced-resolution preview),
/// and the DoF kernel reads the depth at that same pixel grid — so the depth
/// input must be exactly `(w, h)` and aligned with the layer texture. v1 model
/// (documented in docs/08 §3.22): the referenced layer's **source** is
/// resampled to fill `(w, h)` — the depth pass is expected to share the
/// footage's framing (the standard "footage + matching depth pass" workflow),
/// so it is stretched to the working raster and its own transform is not
/// applied. A matte or a depth row is set down by [`place_layer_input`]
/// instead. `linear` is the referenced layer's source in the working linear
/// format, sized `(src_w, src_h)`; each caller uploads/linearises it its own
/// way, as the matte path does, and this helper owns only the resample so it
/// never drifts.
#[allow(clippy::too_many_arguments)]
pub fn render_layer_input(
    compositor: &lumit_gpu::composite::Compositor,
    ctx: &GpuContext,
    w: u32,
    h: u32,
    linear: &Tex,
    premultiplied: bool,
    src_w: f32,
    src_h: f32,
) -> Tex {
    compositor.composite_with_camera(
        ctx,
        w,
        h,
        [0.0, 0.0, 0.0, 0.0],
        &[lumit_gpu::composite::CompositeLayer {
            texture: linear,
            size: (src_w.max(1.0), src_h.max(1.0)),
            position: (0.0, 0.0),
            anchor: (0.0, 0.0),
            scale: (
                w as f32 / src_w.max(1.0) * 100.0,
                h as f32 / src_h.max(1.0) * 100.0,
            ),
            rotation_deg: 0.0,
            // Full opacity: a depth pass is read as a scalar, never dimmed.
            opacity: 100.0,
            matte: None,
            blend: lumit_gpu::composite::Blend::Normal,
            z: 0.0,
            rotation_x_deg: 0.0,
            rotation_y_deg: 0.0,
            three_d: false,
            layer_mask: None,
            pre: None,
            premultiplied,
        }],
        None,
    )
}

pub(crate) fn masked(
    compositor: &lumit_gpu::composite::Compositor,
    ctx: &GpuContext,
    picture: &Tex,
    mask: &Tex,
) -> Tex {
    let (w, h) = (picture.width(), picture.height());
    let layer = lumit_gpu::composite::CompositeLayer {
        texture: picture,
        size: (w as f32, h as f32),
        position: (0.0, 0.0),
        anchor: (0.0, 0.0),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        opacity: 100.0,
        matte: None,
        blend: lumit_gpu::composite::Blend::Normal,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        three_d: false,
        layer_mask: Some(mask),
        pre: None,
        premultiplied: true,
    };
    compositor.composite_with_camera(ctx, w, h, [0.0; 4], &[layer], None)
}

pub use lumit_gpu::fx::points_draw::Part;

/// [`render_layer_input`]'s sibling for a picture read as a map: set down on
/// the consuming layer's raster `(w, h)` where the Map placement row says,
/// rather than stretched over it. `size` is the referenced layer's own size
/// and `of` the consuming layer's, both px at comp size. Where the picture
/// does not reach, the map reads `place.ground`.
#[allow(clippy::too_many_arguments)]
pub fn place_layer_input(
    compositor: &lumit_gpu::composite::Compositor,
    ctx: &GpuContext,
    w: u32,
    h: u32,
    linear: &Tex,
    premultiplied: bool,
    size: [f32; 2],
    place: &crate::draw::MapPlace,
    of: (f32, f32),
) -> Option<(Tex, Option<Part>)> {
    let (sw, sh) = (size[0].max(1.0), size[1].max(1.0));
    let (ow, oh) = (of.0.max(1.0), of.1.max(1.0));
    // The consuming layer's pixels onto its raster, which is smaller under a
    // reduced-resolution preview.
    let raster = lumit_gpu::composite::place_matrix(
        (0.0, 0.0),
        (0.0, 0.0),
        (w as f32 / ow * 100.0, h as f32 / oh * 100.0),
        0.0,
        0.0,
        0.0,
        0.0,
    );
    let onto = place.placed.unwrap_or_else(|| {
        lumit_gpu::composite::place_matrix(
            ((ow - sw) * 0.5, (oh - sh) * 0.5),
            (0.0, 0.0),
            (100.0, 100.0),
            0.0,
            0.0,
            0.0,
            0.0,
        )
    });
    let pre = lumit_gpu::composite::concat_place(raster, onto);
    let part = match place.part && place.ground == [0.0; 4] {
        true => covered(pre, (sw, sh), (w, h))?,
        false => None,
    };
    let (pre, w, h) = part.map_or((pre, w, h), |part| {
        let [x, y] = part.at.map(|v| -v as f32);
        let moved = lumit_gpu::composite::place_matrix(
            (x, y),
            (0.0, 0.0),
            (100.0, 100.0),
            0.0,
            0.0,
            0.0,
            0.0,
        );
        let pre = lumit_gpu::composite::concat_place(moved, pre);
        (pre, part.size[0], part.size[1])
    });
    let made = compositor.composite_with_camera(
        ctx,
        w,
        h,
        place.ground,
        &[lumit_gpu::composite::CompositeLayer {
            texture: linear,
            size: (sw, sh),
            position: (0.0, 0.0),
            anchor: (0.0, 0.0),
            scale: (100.0, 100.0),
            rotation_deg: 0.0,
            // Full opacity: a map is read as numbers, never dimmed.
            opacity: 100.0,
            matte: None,
            blend: lumit_gpu::composite::Blend::Normal,
            z: 0.0,
            rotation_x_deg: 0.0,
            rotation_y_deg: 0.0,
            three_d: false,
            layer_mask: None,
            pre: Some(pre),
            premultiplied,
        }],
        None,
    );
    Some((made, part))
}

fn covered(m: [[f32; 4]; 4], size: (f32, f32), (w, h): (u32, u32)) -> Option<Option<Part>> {
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (x, y) in [(0.0, 0.0), (size.0, 0.0), (0.0, size.1), size] {
        let at = |row: usize| m[0][row] * x + m[1][row] * y + m[3][row];
        let depth = at(3);
        if depth.is_nan() || depth <= 1e-6 {
            return Some(None);
        }
        for (axis, v) in [at(0) / depth, at(1) / depth].into_iter().enumerate() {
            if !v.is_finite() {
                return Some(None);
            }
            low[axis] = low[axis].min(v);
            high[axis] = high[axis].max(v);
        }
    }
    let span = |axis: usize, n: u32| {
        let from = (low[axis].floor() - 2.0).clamp(0.0, n as f32) as u32;
        let to = (high[axis].ceil() + 2.0).clamp(0.0, n as f32) as u32;
        (from, to.saturating_sub(from))
    };
    let ((x, pw), (y, ph)) = (span(0, w), span(1, h));
    if pw == 0 || ph == 0 {
        return None;
    }
    let small = u64::from(pw) * u64::from(ph) * 4 <= u64::from(w) * u64::from(h) * 3;
    Some(small.then_some(Part {
        at: [x as i32, y as i32],
        size: [pw, ph],
        of: [w, h],
    }))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::covered;

    fn at(x: f32, y: f32, turn: f32) -> [[f32; 4]; 4] {
        let (by, flat) = ((200.0, 200.0), (0.0, 0.0));
        lumit_gpu::composite::place_matrix((x, y), flat, by, turn, 0.0, 0.0, 0.0)
    }

    #[test]
    fn a_picture_is_cut_to_what_it_covers() {
        let part = |m| covered(m, (20.0, 10.0), (200, 100)).expect("on the raster");
        let near = part(at(50.0, 30.0, 0.0)).expect("a part");
        assert_eq!(
            (near.at, near.size, near.of),
            ([48, 28], [44, 24], [200, 100])
        );
        let edge = part(at(-30.0, 90.0, 0.0)).expect("a part");
        assert_eq!((edge.at, edge.size), ([0, 88], [12, 12]));
        let turned = part(at(100.0, 30.0, 90.0)).expect("a part");
        assert!(turned.at[0] <= 80 && turned.size[0] >= 20 && turned.size[1] >= 40);
        assert!(covered(at(300.0, 0.0, 0.0), (20.0, 10.0), (200, 100)).is_none());
        assert_eq!(
            covered(at(0.0, 0.0, 0.0), (100.0, 50.0), (200, 100)),
            Some(None)
        );
    }
}
