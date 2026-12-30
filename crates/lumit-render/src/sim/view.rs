use lumit_core::fx::drivers::measure::layer_rect;
use lumit_core::fx::phys::emit_plan::WHOLE_VIEW;
use lumit_core::fx::phys::prepared::View;
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::points::stepped::sim::{fills_room, follows_camera};
use lumit_core::model::Layer;
use lumit_gpu::fx::phys_draw::Pose;

use super::Source;
use crate::gpufx_phys::{flat_camera, seen_camera};

pub(super) fn follow(src: &Source<'_>, lt: f64, frame: [f32; 2], ppm: f32, s: &mut Settings) {
    if s.shape != WHOLE_VIEW {
        return;
    }
    let (seen, size) = through_scene(src, lt, ppm).unwrap_or_else(|| {
        let room = room_round(src, lt, frame);
        let size = [0, 1].map(|k| frame[k].round().max(1.0) as u32 + 2 * room[k]);
        let shift = room.map(|n| n as f32);
        (flat_camera(ppm, size[0], size[1], shift), size)
    });
    let (
        Pose {
            pos,
            right,
            up,
            fwd,
        },
        focal_px,
    ) = seen;
    let view = View {
        pos,
        right,
        up,
        forward: fwd,
        focal_px,
    };
    s.see_through(&view, size.map(|n| n as i32));
}

fn room_round(src: &Source<'_>, lt: f64, [w, h]: [f32; 2]) -> [u32; 2] {
    if !fills_room(src.layer, src.inst) {
        return [0; 2];
    }
    let tc = lt + src.layer.start_offset.0.to_f64();
    let context = src.context(tc);
    let origin = layer_rect(src.doc, src.comp, src.layer, tc, &context)
        .map_or((0.0, 0.0), |[x, y, ..]| (-x as f32, -y as f32));
    crate::build::room::round(
        &src.on_own_clock(),
        src.layer,
        ((w, h), origin),
        (lt, tc),
        &context,
    )
}

fn through_scene(src: &Source<'_>, lt: f64, ppm: f32) -> Option<((Pose, f32), [u32; 2])> {
    if !follows_camera(src.layer, src.inst) {
        return None;
    }
    let tc = lt + src.layer.start_offset.0.to_f64();
    let context = src.context(tc);
    let size = |l: &Layer| {
        let [x0, y0, x1, y1] = layer_rect(src.doc, src.comp, l, tc, &context)?;
        Some(((x1 - x0) as f32, (y1 - y0) as f32))
    };
    let comp = &*src.on_own_clock();
    let place = crate::realise::scene::place_now(src.doc, comp, src.layer, src.inst, tc, &size);
    let (w, h) = (src.comp.width, src.comp.height);
    let pose = crate::track::camera_pose(src.doc, comp, tc);
    let m = (crate::export::camera_mat(w, h, pose) * place)
        .transpose()
        .to_cols_array_2d();
    let (pose, focal_px, ..) = seen_camera([m[0], m[1], m[3]], ppm)?;
    Some(((pose, focal_px), [w, h]))
}
