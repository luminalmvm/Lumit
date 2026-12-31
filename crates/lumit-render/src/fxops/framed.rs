use lumit_core::fx::laid::Laid;

pub(super) fn spread_room(
    def: &dyn lumit_core::fx::registry::EffectDef,
    p: lumit_core::fx::params::Params<'_>,
    w: u32,
    h: u32,
    moved: [u32; 2],
    tiled: [u32; 2],
    laid: Laid,
) -> [u32; 2] {
    let mut entries: Vec<_> = p.iter().collect();
    if moved != [0, 0] || laid.lean() != [0, 0] {
        let [x, y, fw, fh] = frame_of(def.schema(), moved, tiled, (w, h), laid);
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

pub(super) fn slides(def: &dyn lumit_core::fx::registry::EffectDef, flat: bool) -> bool {
    flat || matches!(
        def.schema().match_name,
        "audio_spectrum" | "sprite_flare" | "clone_deformer"
    )
}

pub(super) fn lines_in(
    op: &lumit_core::fx::params::ResolvedFx<'_>,
    flat: bool,
    moved: [u32; 2],
    unroomed: Option<(u32, u32)>,
    (w, h): (u32, u32),
) -> ([u32; 2], bool) {
    let kind = lumit_core::fx::params::ParamId::new("kind");
    let lines = match op.def.schema().match_name {
        "grid" => op.params.choice(kind, 0) == 1,
        name => matches!(name, "scatter" | "emit_from_image"),
    };
    let (before_w, before_h) = unroomed.filter(|_| lines).unwrap_or((w, h));
    let room = [w.saturating_sub(before_w), h.saturating_sub(before_h)];
    let by = [moved[0] + room[0] / 2, moved[1] + room[1] / 2];
    (by, flat || lines)
}

pub(super) fn places_moved(
    def: &dyn lumit_core::fx::registry::EffectDef,
    p: lumit_core::fx::params::Params<'_>,
    by: [u32; 2],
) -> Vec<(
    lumit_core::fx::params::ParamId,
    lumit_core::fx::params::Value,
)> {
    use lumit_core::fx::effects::{
        energy_line::EnergyLine, lens_flare::LensFlare, sprite_flare::SpriteFlare,
    };
    use lumit_core::fx::{params::ParamId, params::Value};
    let schema = def.schema();
    let name = schema.match_name;
    let scale = p.float(ParamId::new("derived.px_scale"), 1.0).max(1e-6);
    let slides: Vec<(ParamId, f32)> = schema
        .place_pairs()
        .filter(|_| name != "clone_deformer")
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
                (Value::Vec4([x, y, gain, size]), _)
                    if name == "sprite_flare" && SpriteFlare::DERIVED_LIGHTS.contains(&id) =>
                {
                    let (x, y) = (x + by[0] as f32 / scale, y + by[1] as f32 / scale);
                    (id, Value::Vec4([x, y, gain, size]))
                }
                (Value::Vec4(line), _)
                    if name == "energy_line" && EnergyLine::DERIVED_SAMPLE_LINE.contains(&id) =>
                {
                    let [x, y] = by.map(|n| n as f32 / scale);
                    let [from_x, from_y, to_x, to_y] = line;
                    let line = [from_x + x, from_y + y, to_x + x, to_y + y];
                    (id, Value::Vec4(line))
                }
                (Value::Colour([x, y, across, down]), _)
                    if name == "lens_flare" && LensFlare::DERIVED_LIGHT_GEOMETRY.contains(&id) =>
                {
                    let (x, y) = (x + by[0] as f32, y + by[1] as f32);
                    (id, Value::Colour([x, y, across, down]))
                }
                _ => (id, value),
            },
        )
        .collect()
}

pub(super) fn frame_of(
    schema: &lumit_core::fx::schema::EffectSchema,
    moved: [u32; 2],
    tiled: [u32; 2],
    (w, h): (u32, u32),
    laid: Laid,
) -> [f32; 4] {
    let by = if matches!(schema.match_name, "linear_wipe" | "card_wipe") {
        laid.inset
    } else if matches!(
        schema.match_name,
        "mesh_warp"
            | "cinematic_bars"
            | "turbiniu"
            | "camera_sensor"
            | "corner_pin"
            | "bezier_warp"
            | "clone_deformer"
            | "energy_line"
            | "scribble"
    ) {
        moved
    } else {
        [
            moved[0].saturating_sub(tiled[0]),
            moved[1].saturating_sub(tiled[1]),
        ]
    };
    within(by, (w, h), laid.lean()).map(|v| v as f32)
}

pub(super) fn within(by: [u32; 2], (w, h): (u32, u32), lean: [i32; 2]) -> [u32; 4] {
    let left = |n: u32, by: u32, lean: i32| {
        (i64::from(n) - i64::from(by) * 2 - i64::from(lean)).max(1) as u32
    };
    [
        by[0],
        by[1],
        left(w, by[0], lean[0]),
        left(h, by[1], lean[1]),
    ]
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
