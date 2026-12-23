pub(super) fn spread_room(
    def: &dyn lumit_core::fx::registry::EffectDef,
    p: lumit_core::fx::params::Params<'_>,
    w: u32,
    h: u32,
    moved: [u32; 2],
    tiled: [u32; 2],
) -> [u32; 2] {
    let mut entries: Vec<_> = p.iter().collect();
    if moved != [0, 0] {
        let [x, y, fw, fh] = frame_of(def.schema(), moved, tiled, w, h);
        let frame = [x - moved[0] as f32, y - moved[1] as f32, fw, fh];
        framed_in(&mut entries, frame);
    }
    let p = lumit_core::fx::params::Params::new(&entries);
    let (left, top) = (-(moved[0] as f32), -(moved[1] as f32));
    let picture = [left, top, left + w as f32, top + h as f32];
    let [across, down] = def.spread_px_within(p, picture);
    let texels = |px: f32, n: u32| lumit_core::largest_picture::room(px.ceil() as u32, n);
    [texels(across, w), texels(down, h)]
}

pub(super) fn places_moved(
    schema: &lumit_core::fx::schema::EffectSchema,
    p: lumit_core::fx::params::Params<'_>,
    by: [u32; 2],
) -> Vec<(
    lumit_core::fx::params::ParamId,
    lumit_core::fx::params::Value,
)> {
    use lumit_core::fx::{params::ParamId, params::Value};
    let slides: Vec<(ParamId, f32)> = schema
        .place_pairs()
        .flat_map(|pair| {
            [
                (ParamId::new(pair.x), by[0] as f32),
                (ParamId::new(pair.y), by[1] as f32),
            ]
        })
        .collect();
    p.iter()
        .map(
            |(id, value)| match (value, slides.iter().find(|(place, _)| *place == id)) {
                (Value::Float(v), Some((_, by))) => (id, Value::Float(v + by)),
                _ => (id, value),
            },
        )
        .collect()
}

pub(super) fn frame_of(
    schema: &lumit_core::fx::schema::EffectSchema,
    moved: [u32; 2],
    tiled: [u32; 2],
    w: u32,
    h: u32,
) -> [f32; 4] {
    let by = if matches!(
        schema.match_name,
        "mesh_warp"
            | "cinematic_bars"
            | "turbiniu"
            | "camera_sensor"
            | "corner_pin"
            | "bezier_warp"
    ) {
        moved
    } else {
        [
            moved[0].saturating_sub(tiled[0]),
            moved[1].saturating_sub(tiled[1]),
        ]
    };
    let left = |n: u32, by: u32| n.saturating_sub(by * 2).max(1) as f32;
    [by[0] as f32, by[1] as f32, left(w, by[0]), left(h, by[1])]
}

pub(super) fn framed_in(
    entries: &mut Vec<(
        lumit_core::fx::params::ParamId,
        lumit_core::fx::params::Value,
    )>,
    frame: [f32; 4],
) {
    use lumit_core::fx::{params::Value, schema::FRAME_RECT};
    if entries.iter().all(|(id, _)| *id != FRAME_RECT) {
        entries.push((FRAME_RECT, Value::Vec4(frame)));
    }
}
