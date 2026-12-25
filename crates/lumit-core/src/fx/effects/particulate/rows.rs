use crate::fx::schema::ParamGroup;

const fn physical(
    label: &'static str,
    collapsed: bool,
    params: &'static [&'static str],
) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

pub const STAY_BEHIND: &str = "stay_behind";

pub const PARTICULATE_GROUPS: &[ParamGroup] = &[
    physical("", false, &["in_scene", STAY_BEHIND]),
    physical(
        "Overall",
        false,
        &[
            "overall_amount",
            "overall_launch_speed",
            "overall_life",
            "overall_spread",
            "overall_particle_size",
            "overall_colours",
            "overall_hue",
            "overall_heat",
            "overall_brightness",
        ],
    ),
    physical("Bake", false, &["bake", "cancel"]),
    physical("", false, &["colour_mixing"]),
    physical("", false, &["particle_blend"]),
    physical("", false, &["path_from", "mask_path"]),
    physical(
        "",
        false,
        &[
            "motion_path_layer",
            "hug_surface",
            "path_height",
            "follow_path",
        ],
    ),
    physical("Strands", true, super::rows_strands::ROWS),
    physical(
        "Emitter",
        false,
        &[
            "emitter_shape",
            "emitter_position_x",
            "emitter_position_y",
            "emitter_position_z",
            "emitter_size",
            "ellipse_width",
            "ellipse_height",
            "box_width",
            "box_height",
            "box_depth",
            "box_soft",
            "emitter_depth",
            "emitter_turn",
            "emitter_filled",
            "box_outline",
            "emitter_density",
            "physical_rate",
            "physical_max_particles",
            "emitter_direction",
            "emitter_tilt",
            "launch_spread",
            "fan_depth",
            "particle_speed",
            "particle_speed_jitter",
            "target_x",
            "target_y",
            "target_z",
        ],
    ),
    ParamGroup {
        label: "Grid",
        params: &[
            "grid_columns",
            "grid_rows",
            "grid_planes",
            "grid_spacing_x",
            "grid_spacing_y",
            "grid_spacing_z",
            "grid_full",
        ],
        collapsed: false,
        visible_when: Some(("emitter_shape", &[9])),
        visible_when_lens_elements: None,
    },
    physical(
        "Timing",
        true,
        &[
            "begin_at",
            "duration",
            "warm_up",
            "burst_mode",
            "emit_burst_count",
            "emit_burst_interval",
            "emit_trigger",
        ],
    ),
    physical(
        "Emitter motion",
        true,
        &[
            "emitter_speed_x",
            "emitter_speed_y",
            "emitter_speed_z",
            "emitter_orbit_radius",
            "emitter_orbit_speed",
            "inherit_motion",
        ],
    ),
    physical(
        "Converge",
        false,
        &[
            "converge_on",
            "converge_distance",
            "converge_spiral",
            "converge_orbit_turns",
            "converge_orbit_start",
            "converge_orbit_jitter",
            "converge_orbit_turbulence",
            "converge_sheets",
            "converge_sheet_size",
        ],
    ),
    physical(
        "Pattern",
        true,
        &[
            "ragged_emission",
            "ragged_size",
            "ragged_lines",
            "ragged_drift",
            "speed_fans",
            "speed_fan_count",
        ],
    ),
    physical("Circle and sphere", false, super::rows_shapes::SHAPE_ROWS),
    physical("Shot", false, super::rows_shapes::SHOT_ROWS),
    physical("Arc", false, super::rows_arc::ARC_ROWS),
    physical("Layer emission", false, super::rows_layer::LAYER_ROWS),
    physical(
        "Particle",
        false,
        &[
            "material",
            "particle_life",
            "particle_life_jitter",
            "particle_size",
            "particle_size_jitter",
            "particle_edge",
            "particle_feather",
            "size_at_birth",
            "size_at_death",
            "fade_in_time",
            "fade_out_time",
        ],
    ),
    physical(
        "Grain",
        true,
        &["grain_diameter", "grain_size_power", "grain_density"],
    ),
    physical(
        "Burning",
        true,
        &[
            "burn_length",
            "burn_jitter",
            "burn_out",
            "temperature_jitter",
            "specific_heat",
            "glow_emissivity",
        ],
    ),
    physical(
        "Splitting",
        true,
        &[
            "split_chance",
            "split_branches",
            "branch_speed",
            "split_heat",
            "split_generations",
        ],
    ),
    physical(
        "Shed grains",
        false,
        &[
            "trail_grain_rate",
            "trail_grain_speed",
            "trail_grain_size",
            "trail_grain_inherit",
            "trail_grain_burn",
            "trail_grain_life",
        ],
    ),
    physical(
        "Ribbons",
        false,
        &[
            "ribbon_length",
            "ribbon_seconds",
            "ribbon_duration",
            "ribbon_brightness",
            "ribbon_breadth",
            "ribbon_narrowing",
        ],
    ),
    physical(
        "Patchy fade",
        false,
        &["ragged_fade", "ragged_fade_size", "ragged_fade_start"],
    ),
    physical("", false, &["particle_shape"]),
    physical("Flakes", false, super::rows_flakes::FLAKE_ROWS),
    physical(
        "Sprite",
        false,
        &[
            "sprite_shape",
            "sprite_star_points",
            "sprite_layer",
            "sprite_time",
            "sprite_frame",
        ],
    ),
    physical(
        "Rotation",
        false,
        &["rotation", "rotation_jitter", "spin", "align_to_motion"],
    ),
    physical(
        "Over life",
        true,
        &[
            "size_over_life",
            "opacity_over_life",
            "life_opacity",
            "colour",
            "end_colour",
            "colour_over_life",
        ],
    ),
    physical(
        "Variation",
        true,
        &[
            "size_by",
            "opacity_by",
            "colour_by",
            "speed_min",
            "speed_max",
        ],
    ),
    physical("Trails", true, &["persistence", "zoom", "turn"]),
    physical("Event", false, super::rows_events::EVENT_ROWS),
    physical("Second event", false, super::rows_events::EVENT_2_ROWS),
    physical(
        "Motion",
        false,
        &[
            "weight",
            "motion_gravity",
            "calm_after",
            "early_stir",
            "early_flash",
            "swirl_round_emitter",
        ],
    ),
    physical(
        "Wind",
        false,
        &[
            "breeze_speed",
            "breeze_direction",
            "breeze_tilt",
            "gusts",
            "gust_rate",
            "rising_air",
            "rising_air_width",
        ],
    ),
    physical(
        "Turbulence",
        false,
        &[
            "turbulence",
            "turbulence_size",
            "turbulence_evolve",
            "turbulence_detail",
            "turbulence_curl",
            "turbulence_ramp",
            "turbulence_roughness",
            "turbulence_vertical",
        ],
    ),
    physical(
        "Force",
        false,
        &[
            "force_kind",
            "force_offset_x",
            "force_offset_y",
            "force_offset_z",
            "force_direction",
            "force_tilt",
            "force_strength",
            "force_radius",
            "force_length",
            "force_falloff",
            "force_hold",
            "force_jitter",
            "force_centre",
            "force_draw_in",
            "force_rise",
            "force_swirl_size",
            "force_fan",
        ],
    ),
    physical(
        "Second force",
        false,
        &[
            "force_2_kind",
            "force_2_direction",
            "force_2_tilt",
            "force_2_strength",
            "force_2_falloff",
        ],
    ),
    physical(
        "Third force",
        false,
        &[
            "force_3_kind",
            "force_3_direction",
            "force_3_tilt",
            "force_3_strength",
            "force_3_falloff",
        ],
    ),
    physical("Edges", false, &["physical_edge", "physical_edge_margin"]),
    physical(
        "Flock",
        true,
        &[
            "physical_separation",
            "physical_alignment",
            "physical_cohesion",
            "physical_flock_radius",
        ],
    ),
    physical("Atmosphere", true, super::rows_atmosphere::ATMOSPHERE_ROWS),
    physical("Floor", false, super::rows_floor::FLOOR_ROWS),
    physical("Layers to hit", true, super::rows_hits::HIT_ROWS),
    physical("Reflections", false, super::rows_reflect::REFLECT_ROWS),
    physical("Floor glow", false, super::rows_lit::FLOOR_LIGHT_ROWS),
    physical("Lit particles", true, super::rows_lit::LIT_ROWS),
    physical(
        "Colour and light",
        false,
        &[
            "birth_colour",
            "second_colour",
            "third_colour",
            "death_colour",
            "second_colour_at",
            "third_colour_at",
            "brightness",
            "hot_centre",
            "white_hot",
            "glow",
            "glow_size",
            "own_fade",
        ],
    ),
    physical(
        "Heat",
        true,
        &[
            "temperature",
            "burning_offset",
            "cool_rate",
            "flame_tint",
            "tint_amount",
        ],
    ),
    physical(
        "Twinkle",
        true,
        &[
            "twinkle",
            "twinkle_rate",
            "lit_share",
            "tumble_flash",
            "tumble_rate",
        ],
    ),
    physical(
        "By speed",
        true,
        &[
            "speed_tint_amount",
            "slow_colour",
            "fast_colour",
            "speed_brightness",
            "slow_speed",
            "fast_speed",
        ],
    ),
    physical("Lens", true, super::rows_lens::LENS_ROWS),
    physical(
        "Time and quality",
        true,
        &[
            "simulation_speed",
            "real_time_blur",
            "shutter_offset",
            "blur_quality",
            "step_rate",
            "adaptive_steps",
            "pixels_per_metre",
        ],
    ),
];

const ON_ORIGINAL: &str = "composite_on_original";

fn on_camera(e: &crate::model::EffectInstance) -> bool {
    e.effect.match_name == "particulate"
        && matches!(
            e.param("in_scene"),
            Some(crate::model::EffectValue::Bool(true))
        )
}

#[must_use]
pub fn on_its_layer(inst: &crate::model::EffectInstance) -> bool {
    inst.effect.match_name == "particulate" && !on_camera(inst)
}

#[must_use]
pub fn is_scene(e: &crate::model::EffectInstance) -> bool {
    e.enabled
        && (e.effect.match_name == crate::planes::DEPTH_POINTS
            || e.effect.match_name == crate::fx::effects::depth_in_scene::DEPTH_IN_SCENE
            || on_camera(e))
}

fn in_a_box(e: &crate::model::EffectInstance) -> bool {
    crate::fx::effects::smoke::is_smoke(e) || crate::fx::effects::cloud::is_cloud(e)
}

fn holds_3d(layer: &crate::model::Layer, effects: &[crate::model::EffectInstance]) -> bool {
    use crate::model::Material;
    use crate::paint::{is_static_full, is_static_zero};
    let t = &layer.transform;
    let flat = [&t.position_z, &t.rotation_x, &t.rotation_y, &t.anchor_z]
        .into_iter()
        .chain(&t.orientation)
        .all(is_static_zero)
        && is_static_full(&t.scale_z)
        && t.orient.is_off()
        && (*t.material == Material::default() || *t.material == Material::legacy());
    !flat
        || crate::extrude::draws_mesh(layer)
        || effects
            .iter()
            .any(|e| on_camera(e) || is_scene(e) || in_a_box(e))
}

#[must_use]
pub fn set_three_d(comp: uuid::Uuid, layer: &crate::model::Layer, three_d: bool) -> crate::ops::Op {
    use crate::ops::Op;
    let set = Op::SetLayerThreeD {
        comp,
        layer: layer.id,
        three_d,
    };
    if three_d || !layer.effects.iter().any(on_camera) {
        return set;
    }
    let mut effects = layer.effects.clone();
    for e in effects.iter_mut().filter(|e| on_camera(e)) {
        super::systems::set_bool(e, "in_scene", false);
        flat_again(e);
    }
    Op::Batch {
        ops: vec![
            Op::SetLayerEffects {
                comp,
                layer: layer.id,
                effects,
            },
            set,
        ],
    }
}

const MADE_3D: &str = "made_3d";
const HID_PICTURE: &str = "hid_picture";

pub fn take_extra(
    to: &mut crate::model::EffectInstance,
    mut extra: serde_json::Map<String, serde_json::Value>,
) {
    use crate::fx::effects::stabilise::{DROPPED_FOR_KEY, DROPPED_KEY};
    for key in [
        MADE_3D,
        HID_PICTURE,
        super::systems::PART_OF,
        DROPPED_KEY,
        DROPPED_FOR_KEY,
    ] {
        extra.remove(key);
        extra.extend(to.extra.remove_entry(key));
    }
    to.extra = extra;
}

fn flat_again(e: &mut crate::model::EffectInstance) {
    if e.extra.remove(HID_PICTURE).is_some() {
        super::systems::set_bool(e, ON_ORIGINAL, true);
    }
}

fn only_the_camera_changed(
    a: &crate::model::EffectInstance,
    b: &crate::model::EffectInstance,
) -> bool {
    on_camera(a) != on_camera(b)
        && (a.params.iter())
            .filter(|p| p.id != "in_scene")
            .all(|p| b.param(&p.id).is_none_or(|v| *v == p.value))
}

fn hide_or_show_picture(layer: &crate::model::Layer, effects: &mut [crate::model::EffectInstance]) {
    for e in effects {
        let was = layer.effects.iter().find(|b| b.id == e.id);
        if super::systems::part_of(e).is_some()
            || !was.is_some_and(|b| only_the_camera_changed(b, e))
        {
            continue;
        }
        let shown = e.param(ON_ORIGINAL) == Some(&crate::model::EffectValue::Bool(true));
        if !on_camera(e) {
            flat_again(e);
        } else if shown {
            super::systems::set_bool(e, ON_ORIGINAL, false);
            e.extra.insert(HID_PICTURE.into(), true.into());
        }
    }
}

/// The op that gives `layer` in `comp` the effect stack `effects`. An effect
/// arriving that draws in the scene, by any route, puts a 2D layer in 3D in the
/// same step, so its switch, gizmo and views agree with where it draws.
#[must_use]
pub fn set_effects(
    comp: uuid::Uuid,
    layer: &crate::model::Layer,
    mut effects: Vec<crate::model::EffectInstance>,
) -> crate::ops::Op {
    use crate::ops::Op;
    hide_or_show_picture(layer, &mut effects);
    let before: Vec<_> = layer
        .effects
        .iter()
        .filter(|e| is_scene(e))
        .map(|e| e.id)
        .collect();
    let new = |e: &crate::model::EffectInstance| {
        (is_scene(e) && !before.contains(&e.id))
            || (in_a_box(e) && !layer.effects.iter().any(|b| b.id == e.id))
    };
    let into_3d = !layer.switches.three_d && effects.iter().any(new);
    if into_3d {
        for e in effects.iter_mut().filter(|e| new(e)) {
            e.extra.insert(MADE_3D.into(), true.into());
        }
    }
    let left = effects.iter().any(|e| {
        !on_camera(e)
            && (layer.effects.iter())
                .any(|b| b.id == e.id && on_camera(b) && b.extra.contains_key(MADE_3D))
    });
    let out_of_3d = layer.switches.three_d && left && !holds_3d(layer, &effects);
    let set = Op::SetLayerEffects {
        comp,
        layer: layer.id,
        effects,
    };
    if !into_3d && !out_of_3d {
        return set;
    }
    let three_d = Op::SetLayerThreeD {
        comp,
        layer: layer.id,
        three_d: into_3d,
    };
    Op::Batch {
        ops: vec![set, three_d],
    }
}

#[cfg(test)]
pub(crate) const PX_ROWS: &[(&str, &str)] = &[
    ("particulate", "emitter_position_x"),
    ("particulate", "emitter_position_y"),
    ("particulate", "emitter_position_z"),
    ("particulate", "emitter_size"),
    ("particulate", "emitter_depth"),
    ("particulate", "particle_speed"),
    ("particulate", "target_x"),
    ("particulate", "target_y"),
    ("particulate", "target_z"),
    ("particulate", "grid_spacing_x"),
    ("particulate", "grid_spacing_y"),
    ("particulate", "grid_spacing_z"),
    ("particulate", "emitter_speed_x"),
    ("particulate", "emitter_speed_y"),
    ("particulate", "emitter_speed_z"),
    ("particulate", "emitter_orbit_radius"),
    ("particulate", "converge_distance"),
    ("particulate", "converge_orbit_turbulence"),
    ("particulate", "converge_sheet_size"),
    ("particulate", "ragged_size"),
    ("particulate", "shot_wobble"),
    ("particulate", "shot_burst_speed"),
    ("particulate", "arc_core_width"),
    ("particulate", "arc_tip_spread"),
    ("particulate", "arc_rise"),
    ("particulate", "arc_drift_x"),
    ("particulate", "arc_drift_y"),
    ("particulate", "arc_drift_z"),
    ("particulate", "arc_opening"),
    ("particulate", "particle_size"),
    ("particulate", "branch_speed"),
    ("particulate", "trail_grain_speed"),
    ("particulate", "ragged_fade_size"),
    ("particulate", "flake_glide"),
    ("particulate", "event_speed"),
    ("particulate", "event_2_speed"),
    ("particulate", "swirl_round_emitter"),
    ("particulate", "breeze_speed"),
    ("particulate", "rising_air"),
    ("particulate", "rising_air_width"),
    ("particulate", "turbulence"),
    ("particulate", "turbulence_size"),
    ("particulate", "force_offset_x"),
    ("particulate", "force_offset_y"),
    ("particulate", "force_offset_z"),
    ("particulate", "force_strength"),
    ("particulate", "force_radius"),
    ("particulate", "force_length"),
    ("particulate", "force_2_strength"),
    ("particulate", "force_3_strength"),
    ("particulate", "physical_flock_radius"),
    ("particulate", "physical_edge_margin"),
    ("particulate", "atmosphere_width"),
    ("particulate", "atmosphere_height"),
    ("particulate", "atmosphere_depth"),
    ("particulate", "atmosphere_offset_x"),
    ("particulate", "atmosphere_offset_y"),
    ("particulate", "atmosphere_offset_z"),
    ("particulate", "atmosphere_churn"),
    ("particulate", "atmosphere_churn_size"),
    ("particulate", "atmosphere_fine_detail_size"),
    ("particulate", "atmosphere_heat_source_size"),
    ("particulate", "atmosphere_blast"),
    ("particulate", "atmosphere_blast_radius"),
    ("particulate", "floor_height"),
    ("particulate", "reflection_falloff"),
    ("particulate", "surface_size"),
    ("particulate", "floor_glow_size"),
    ("particulate", "floor_glow_softness"),
    ("particulate", "beam_width"),
    ("particulate", "beam_lamp"),
    ("particulate", "beam_offset_x"),
    ("particulate", "beam_offset_y"),
    ("particulate", "beam_offset_z"),
    ("particulate", "slow_speed"),
    ("particulate", "fast_speed"),
    ("particulate", "pixels_per_metre"),
    ("force", "strength"),
    ("force", "radius"),
    ("force", "length"),
];

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::model::{EffectValue, LayerKind};
    use crate::ops::Op;

    #[test]
    fn a_new_particulate_starts_flat_but_not_on_a_null() {
        use crate::fx::builtins::{backfill_builtin_params, instantiate, instantiate_for_raster};
        use crate::scene_layer::start_on;
        let mut fresh = instantiate_for_raster("particulate", 1920.0, 1080.0).unwrap();
        assert!(fresh.param("engine").is_none());
        start_on(&LayerKind::Adjustment, &mut fresh);
        assert!(!super::on_camera(&fresh));
        start_on(&LayerKind::Null, &mut fresh);
        assert!(super::on_camera(&fresh));
        let mut saved = instantiate("particulate").unwrap();
        saved.params.retain(|p| p.id != "in_scene");
        backfill_builtin_params(std::slice::from_mut(&mut saved));
        assert!(!super::on_camera(&saved));
    }

    #[test]
    fn the_camera_hides_the_layers_picture_and_a_preset_keeps_its_own() {
        use crate::fx::effects::particulate::systems::set_bool;
        use crate::model::EffectInstance;
        let comp = uuid::Uuid::now_v7();
        let mut layer = crate::edits::base_layer(
            "Clip".into(),
            LayerKind::Adjustment,
            crate::time::Rational::new(1, 1).unwrap(),
            Default::default(),
        );
        layer.effects = vec![crate::fx::builtins::instantiate("particulate").unwrap()];
        let shows =
            |e: &EffectInstance| e.param(super::ON_ORIGINAL) == Some(&EffectValue::Bool(true));
        let given = |op: Op| {
            let ops = match op {
                Op::Batch { ops } => ops,
                one => vec![one],
            };
            ops.into_iter()
                .find_map(|op| match op {
                    Op::SetLayerEffects { effects, .. } => Some(effects),
                    _ => None,
                })
                .expect("the stack is set")
        };
        let after = |layer: &crate::model::Layer, edit: &dyn Fn(&mut EffectInstance)| {
            let mut effects = layer.effects.clone();
            edit(&mut effects[0]);
            given(super::set_effects(comp, layer, effects))
        };

        let on = after(&layer, &|e| set_bool(e, "in_scene", true));
        assert!(!shows(&on[0]), "the picture is hidden");
        let mut in_3d = layer.clone();
        in_3d.effects = on;
        in_3d.switches.three_d = true;
        let shown = after(&in_3d, &|e| set_bool(e, super::ON_ORIGINAL, true));
        assert!(shows(&shown[0]), "it can be shown again");
        assert!(shows(
            &after(&in_3d, &|e| set_bool(e, "in_scene", false))[0]
        ));
        assert!(shows(&given(super::set_three_d(comp, &in_3d, false))[0]));

        let preset = after(&layer, &|e| {
            set_bool(e, "in_scene", true);
            e.params
                .iter_mut()
                .find(|p| p.id == "particle_size")
                .unwrap()
                .value = EffectValue::Float(crate::anim::Property::fixed(3.0));
        });
        assert!(
            shows(&preset[0]),
            "a preset keeps the look it was made with"
        );
    }

    #[test]
    fn in_the_scene_puts_a_2d_layer_in_3d() {
        let layer = crate::edits::base_layer(
            "Particles".into(),
            LayerKind::Null,
            crate::time::Rational::new(1, 1).unwrap(),
            Default::default(),
        );
        let mut fx = crate::fx::builtins::instantiate("particulate").unwrap();
        let comp = uuid::Uuid::now_v7();
        assert!(matches!(
            super::set_effects(comp, &layer, vec![fx.clone()]),
            Op::SetLayerEffects { .. }
        ));
        let on = fx.params.iter_mut().find(|p| p.id == "in_scene").unwrap();
        on.value = EffectValue::Bool(true);
        let Op::Batch { ops } = super::set_effects(comp, &layer, vec![fx.clone()]) else {
            panic!("a 2D layer was left flat");
        };
        assert!(matches!(ops[1], Op::SetLayerThreeD { three_d: true, .. }));
        let Op::SetLayerEffects { effects, .. } = &ops[0] else {
            panic!("no effects");
        };
        let mut had = layer.clone();
        had.effects.clone_from(effects);
        had.switches.three_d = true;
        let mut chosen = had.clone();
        chosen.effects = vec![fx.clone()];
        assert!(matches!(
            super::set_effects(comp, &had, vec![fx.clone()]),
            Op::SetLayerEffects { .. }
        ));
        let mut off = fx.clone();
        off.params
            .iter_mut()
            .find(|p| p.id == "in_scene")
            .unwrap()
            .value = EffectValue::Bool(false);
        let Op::Batch { ops } = super::set_effects(comp, &had, vec![off.clone()]) else {
            panic!("a flat layer was left in 3D");
        };
        assert!(matches!(ops[1], Op::SetLayerThreeD { three_d: false, .. }));
        assert!(matches!(
            super::set_effects(comp, &chosen, vec![off.clone()]),
            Op::SetLayerEffects { .. }
        ));
        let mut turned = had.clone();
        turned.transform.rotation_y = crate::anim::Property::fixed(30.0);
        assert!(matches!(
            super::set_effects(comp, &turned, vec![off]),
            Op::SetLayerEffects { .. }
        ));
        let Op::Batch { ops } = super::set_three_d(comp, &had, false) else {
            panic!("the particles stayed on the camera of a 2D layer");
        };
        let Op::SetLayerEffects { effects, .. } = &ops[0] else {
            panic!("no effects");
        };
        assert!(!super::on_camera(&effects[0]));
    }
}
