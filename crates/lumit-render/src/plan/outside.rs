use lumit_core::model::{BlendMode, Composition, Layer};

pub(super) fn faded_out(layer: &Layer, lt: f64) -> bool {
    let opacity = &layer.transform.opacity;
    !layer.switches.motion_blur
        && layer.blend == BlendMode::Normal
        && layer.styles.is_empty()
        && layer.graph.is_empty()
        && !matches!(
            opacity.animation,
            lumit_core::anim::Animation::Expression(_)
        )
        && opacity.value_at(lt) <= 0.0
}

pub(super) fn outside_frame(
    comp: &Composition,
    layer: &Layer,
    lt: f64,
    width: u32,
    height: u32,
) -> bool {
    let tr = &layer.transform;
    if layer.parent.is_some()
        || layer.switches.motion_blur
        || layer.blend != BlendMode::Normal
        || !layer.effects.is_empty()
        || !layer.styles.is_empty()
        || !layer.graph.is_empty()
        || layer.matte.is_some()
        || !layer.masks.is_empty()
        || !layer.paint.is_empty()
        || layer.puppet.is_some()
        || !tr.orient.is_off()
        || [
            &tr.position_x,
            &tr.position_y,
            &tr.anchor_x,
            &tr.anchor_y,
            &tr.scale_x,
            &tr.scale_y,
            &tr.rotation,
            &tr.opacity,
        ]
        .iter()
        .any(|p| matches!(p.animation, lumit_core::anim::Animation::Expression(_)))
    {
        return false;
    }
    let p = tr.placement_at(lt, true, &|v| v.value_at(lt));
    let m = lumit_gpu::composite::place_matrix(
        (p.position.0 as f32, p.position.1 as f32),
        (p.anchor.0 as f32, p.anchor.1 as f32),
        (p.scale.0 as f32, p.scale.1 as f32),
        p.rotation_deg.2 as f32,
        0.0,
        0.0,
        0.0,
    );
    let outside = |i: usize, side: u32| {
        let x = m[0][i] * width as f32;
        let y = m[1][i] * height as f32;
        let origin = m[3][i];
        let slack = 1.0 + 32.0 * f32::EPSILON * (origin.abs() + x.abs() + y.abs());
        origin + x.max(0.0) + y.max(0.0) < -slack
            || origin + x.min(0.0) + y.min(0.0) > side as f32 + slack
    };
    outside(0, comp.width) || outside(1, comp.height)
}
