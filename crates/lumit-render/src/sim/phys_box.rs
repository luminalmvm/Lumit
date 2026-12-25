use std::sync::Arc;

use lumit_core::fx::effects::particulate::rows::is_scene;
use lumit_core::fx::effects::particulate::systems::part_of;
use lumit_core::fx::effects::particulate::Particulate;
use lumit_core::fx::phys::emit_plan;
use lumit_core::fx::phys::settings::Settings;
use lumit_core::fx::phys::wires::Wires;
use lumit_core::model::Document;
use uuid::Uuid;

use super::Source;

pub(super) fn offset_frames(src: &Source<'_>) -> i64 {
    (src.layer.start_offset.0.to_f64() / src.dt).round() as i64
}

#[must_use]
pub fn corners(doc: &Arc<Document>, comp: Uuid, layer: Uuid, frame: i64) -> Vec<f64> {
    placed(doc, comp, layer, frame)
        .into_iter()
        .flat_map(|(_, b)| b)
        .flatten()
        .map(f64::from)
        .collect()
}

#[must_use]
pub fn owners(doc: &Arc<Document>, comp: Uuid, layer: Uuid, frame: i64) -> Vec<Uuid> {
    placed(doc, comp, layer, frame)
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

fn placed(doc: &Arc<Document>, comp: Uuid, layer: Uuid, frame: i64) -> Vec<(Uuid, [[f32; 3]; 8])> {
    let Some(l) = doc
        .comp(comp)
        .and_then(|c| c.layers.iter().find(|l| l.id == layer))
    else {
        return Vec::new();
    };
    if !l.switches.three_d || !l.switches.fx {
        return Vec::new();
    }
    l.effects
        .iter()
        .filter(|e| is_scene(e) && e.effect.match_name == "particulate")
        .filter_map(|e| Source::find(doc, comp, layer, e.id, lumit_core::fx::drivers::NO_CLONE))
        .flat_map(|src| {
            boxes(&src, frame)
                .into_iter()
                .map(move |b| (src.inst.id, b))
        })
        .collect()
}

fn settled(src: &Source<'_>, frame: i64) -> Option<(Particulate, Settings, f64)> {
    let own = frame - offset_frames(src);
    let lt = own.max(0) as f64 * src.dt;
    let rows = src.inputs(lt)?.rows;
    let s = rows.physical_settings_with(1.0, &super::forces::placed(src, lt));
    let time = super::alive::place(src.inst.id, frame).map_or_else(
        || {
            let fs = emit_plan::timing(src.comp.frame_rate, &s).frame_seconds();
            f64::from(s.shutter_offset) / 360.0 * fs
                + own as f64 * fs * f64::from(s.sim_speed.max(0.0))
        },
        |p| p.time,
    );
    Some((rows, s, time))
}

#[must_use]
pub fn wires(
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
    frame: i64,
) -> Option<(Wires, bool)> {
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)?;
    if !src.layer.switches.fx || !src.inst.enabled || src.inst.effect.match_name != "particulate" {
        return None;
    }
    let (rows, s, time) = settled(&src, frame)?;
    let flat = !src.layer.switches.three_d || !is_scene(src.inst);
    let air = s.atmos_model != 0 && !(part_of(src.inst).is_some() && s.atmos_shared != 0);
    let size = [src.comp.width as f32, src.comp.height as f32];
    Some((
        lumit_core::fx::phys::wires::build(&rows, &s, time, air, flat, size),
        flat,
    ))
}

fn boxes(src: &Source<'_>, frame: i64) -> Vec<[[f32; 3]; 8]> {
    let Some((rows, s, time)) = settled(src, frame) else {
        return Vec::new();
    };
    let ppm = rows.physical_time.pixels_per_metre.max(0.001);
    let place = super::alive::place(src.inst.id, frame);
    let pose = emit_plan::pose(&s, time);
    let r = s.circle_radius;
    let aligned = |[x, y, z]: [f32; 3]| [[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]];
    let across = |a: [f32; 3], k: f32| a.map(|c| c * k);
    let emitter = match s.shape {
        1 => {
            let e1 = emit_plan::perpendicular(pose.axis);
            let e2 = emit_plan::cross(pose.axis, e1);
            Some((pose.pos, [across(e1, r), across(e2, r), [0.0; 3]]))
        }
        2 => Some((pose.pos, aligned(s.box_extent.map(|v| v * 0.5)))),
        3 => Some((pose.pos, aligned([r; 3]))),
        4 => Some((
            [0, 1, 2].map(|k| (pose.pos[k] + pose.end[k]) * 0.5),
            [
                [0, 1, 2].map(|k| (pose.end[k] - pose.pos[k]) * 0.5),
                [0.0; 3],
                [0.0; 3],
            ],
        )),
        _ => None,
    };
    let joined = part_of(src.inst).is_some() && s.atmos_shared != 0;
    let air = (s.atmos_model != 0 && !joined).then(|| {
        let [from, size] = place.and_then(|p| p.air).unwrap_or_else(|| {
            let at = if s.atmos_follow != 0 {
                pose.pos
            } else {
                s.origin
            };
            let size = s.atmos_box.map(f32::abs);
            [
                [0, 1, 2].map(|k| at[k] + s.atmos_shift[k] - size[k] * 0.5),
                size,
            ]
        });
        (
            [0, 1, 2].map(|k| from[k] + size[k] * 0.5),
            aligned(size.map(|v| v * 0.5)),
        )
    });
    let px = |p: [f32; 3]| [p[0] * ppm, -p[1] * ppm, -p[2] * ppm];
    emitter
        .into_iter()
        .chain(air)
        .map(|(c, [a, b, d])| {
            std::array::from_fn(|i| {
                let sign = |bit: usize| if i >> bit & 1 == 0 { -1.0 } else { 1.0 };
                px([0, 1, 2].map(|k| c[k] + a[k] * sign(0) + b[k] * sign(1) + d[k] * sign(2)))
            })
        })
        .collect()
}

#[must_use]
pub fn most_alive(
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
    frame: i64,
) -> Option<u32> {
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)?;
    let (_, s, time) = settled(&src, frame)?;
    let most = u64::try_from(s.most_alive.max(1)).unwrap_or(1);
    let n = super::alive::likely(&src, &s, time).map_or(most, |n| n.clamp(1, most));
    Some(u32::try_from(n).unwrap_or(u32::MAX))
}
