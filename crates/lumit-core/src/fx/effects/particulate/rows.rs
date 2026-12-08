use crate::fx::schema::{EnabledCond, EnabledWhen, ParamGroup};

const fn group(label: &'static str, params: &'static [&'static str]) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

/// The kickers particulate.md §2 lists its controls under, and the ones added
/// since. None starts closed: every one of them holds a control someone
/// reaches for on the first day.
pub const PARTICULATE_GROUPS: &[ParamGroup] = &[
    group("Simulation", &["simulate", "sub_steps", "bake", "cancel"]),
    group(
        "Emitter",
        &[
            "in_scene",
            "shape",
            "position_x",
            "position_y",
            "position_z",
            "width",
            "height",
            "depth",
            "emitter_angle",
            "path_from",
            "mask_path",
            "emitter_layer",
            "density_layer",
            "density_layer_placement",
            "emit_rate",
            "direction",
            "direction_z",
            "spread",
            "spread_z",
            "initial_speed",
            "speed_jitter",
        ],
    ),
    group(
        "Bursts",
        &["burst", "burst_count", "burst_interval", "trigger"],
    ),
    group(
        "Particle",
        &[
            "life",
            "life_jitter",
            "size",
            "size_jitter",
            "size_over_life",
            "opacity_over_life",
            "colour",
            "end_colour",
            "colour_over_life",
            "colour_mixing",
            "rotation",
            "rotation_jitter",
            "spin",
            "align_to_motion",
        ],
    ),
    group(
        "Variation",
        &[
            "size_by",
            "opacity_by",
            "colour_by",
            "speed_min",
            "speed_max",
        ],
    ),
    group(
        "Fields",
        &[
            "field_x",
            "field_y",
            "field_z",
            "field_radius",
            "attractor",
            "vortex",
            "vortex_axis",
            "sphere",
        ],
    ),
    group(
        "Forces",
        &[
            "gravity",
            "wind_x",
            "wind_y",
            "wind_z",
            "drag",
            "turbulence_amount",
            "turbulence_scale",
            "turbulence_speed",
        ],
    ),
    group("Edges", &["edge", "edge_margin"]),
    group(
        "Collide",
        &[
            "collide_with",
            "collide_all",
            "ground",
            "ground_height",
            "on_contact",
            "bounciness",
            "friction",
        ],
    ),
    group(
        "Flock",
        &["separation", "alignment", "cohesion", "flock_radius"],
    ),
    group(
        "Sparks",
        &[
            "sparks",
            "sparks_from",
            "spark_speed",
            "spark_inherit",
            "spark_life",
            "spark_size",
        ],
    ),
    group("Trails", &["persistence", "zoom", "turn"]),
    group(
        "Render",
        &[
            "mode",
            "feather",
            "sprite_shape",
            "sprite_star_points",
            "sprite_layer",
            "sprite_time",
            "sprite_frame",
            "streak_length",
            "particle_blend",
            "max_particles",
        ],
    ),
];

/// Each render mode's own control, live only in that mode.
///
/// Wind's dependence on Drag is deliberately **not** here: a row that means
/// nothing while a *number* beside it is zero is not one of the three shapes
/// [`EnabledCond`] carries, and inventing a fourth for one row would be
/// growing the panel's affordance set into a scripting surface. The Wind rows
/// say it in their descriptions instead, which is where particulate.md §2 puts
/// it.
pub const PARTICULATE_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "feather",
        on: "mode",
        cond: EnabledCond::ChoiceIs(0),
    },
    EnabledWhen {
        param: "sprite_layer",
        on: "mode",
        cond: EnabledCond::ChoiceIs(1),
    },
    // The Sprite layer is read only when Sprite shape is Layer, and Star
    // points only when it is Star.
    EnabledWhen {
        param: "sprite_layer",
        on: "sprite_shape",
        cond: EnabledCond::ChoiceIs(0),
    },
    EnabledWhen {
        param: "sprite_shape",
        on: "mode",
        cond: EnabledCond::ChoiceIs(1),
    },
    EnabledWhen {
        param: "sprite_star_points",
        on: "mode",
        cond: EnabledCond::ChoiceIs(1),
    },
    EnabledWhen {
        param: "sprite_star_points",
        on: "sprite_shape",
        cond: EnabledCond::ChoiceIs(4),
    },
    EnabledWhen {
        param: "sprite_time",
        on: "mode",
        cond: EnabledCond::ChoiceIs(1),
    },
    EnabledWhen {
        param: "sprite_time",
        on: "sprite_shape",
        cond: EnabledCond::ChoiceIs(0),
    },
    EnabledWhen {
        param: "sprite_frame",
        on: "mode",
        cond: EnabledCond::ChoiceIs(1),
    },
    EnabledWhen {
        param: "sprite_frame",
        on: "sprite_shape",
        cond: EnabledCond::ChoiceIs(0),
    },
    EnabledWhen {
        param: "sprite_frame",
        on: "sprite_time",
        cond: EnabledCond::ChoiceIs(6),
    },
    EnabledWhen {
        param: "streak_length",
        on: "mode",
        cond: EnabledCond::ChoiceIs(2),
    },
    EnabledWhen {
        param: "emitter_layer",
        on: "shape",
        cond: EnabledCond::ChoiceIs(9),
    },
    EnabledWhen {
        param: "density_layer",
        on: "shape",
        cond: EnabledCond::ChoiceIsNot(9),
    },
    // The old walk and the kept picture draw on the layer, so they stand aside
    // while the particles are in the scene, unless the card is walking them.
    EnabledWhen {
        param: "collide_with",
        on: "in_scene",
        cond: EnabledCond::Or("simulate", &EnabledCond::BoolIs(false)),
    },
    EnabledWhen {
        param: "separation",
        on: "in_scene",
        cond: EnabledCond::Or("simulate", &EnabledCond::BoolIs(false)),
    },
    EnabledWhen {
        param: "alignment",
        on: "in_scene",
        cond: EnabledCond::Or("simulate", &EnabledCond::BoolIs(false)),
    },
    EnabledWhen {
        param: "cohesion",
        on: "in_scene",
        cond: EnabledCond::Or("simulate", &EnabledCond::BoolIs(false)),
    },
    EnabledWhen {
        param: "sparks",
        on: "in_scene",
        cond: EnabledCond::Or("simulate", &EnabledCond::BoolIs(false)),
    },
    EnabledWhen {
        param: "persistence",
        on: "in_scene",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "persistence",
        on: "simulate",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "density_layer",
        on: "simulate",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "density_layer_placement",
        on: "simulate",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "sub_steps",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "attractor",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "vortex",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "vortex_axis",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "sphere",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "field_x",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "field_y",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "field_z",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "field_radius",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "bake",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "cancel",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "collide_all",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "ground",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "ground_height",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "sparks_from",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "spark_inherit",
        on: "simulate",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "ground_height",
        on: "ground",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "burst_count",
        on: "burst",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "burst_interval",
        on: "burst",
        cond: EnabledCond::ChoiceIs(2),
    },
    EnabledWhen {
        param: "trigger",
        on: "burst",
        cond: EnabledCond::ChoiceIs(3),
    },
    EnabledWhen {
        param: "edge_margin",
        on: "edge",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "mask_path",
        on: "path_from",
        cond: EnabledCond::ChoiceIsNot(1),
    },
    // The old walk reads no pictures, so a collider, a flock or sparks leave
    // births even, and its particles are drawn over the picture one by one. The
    // card draws them together as ever.
    EnabledWhen {
        param: "particle_blend",
        on: "separation",
        cond: EnabledCond::Or("simulate", &EnabledCond::Nought),
    },
    EnabledWhen {
        param: "particle_blend",
        on: "alignment",
        cond: EnabledCond::Or("simulate", &EnabledCond::Nought),
    },
    EnabledWhen {
        param: "particle_blend",
        on: "cohesion",
        cond: EnabledCond::Or("simulate", &EnabledCond::Nought),
    },
    EnabledWhen {
        param: "particle_blend",
        on: "sparks",
        cond: EnabledCond::Or("simulate", &EnabledCond::Nought),
    },
    EnabledWhen {
        param: "particle_blend",
        on: "collide_with",
        cond: EnabledCond::Or("simulate", &EnabledCond::LayerUnset),
    },
    EnabledWhen {
        param: "density_layer",
        on: "separation",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer",
        on: "alignment",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer",
        on: "cohesion",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer",
        on: "sparks",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer_placement",
        on: "separation",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer_placement",
        on: "alignment",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer_placement",
        on: "cohesion",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer_placement",
        on: "sparks",
        cond: EnabledCond::Nought,
    },
    // A kept picture is drawn from the driver walk's stream, which reads no
    // pictures either.
    EnabledWhen {
        param: "particle_blend",
        on: "persistence",
        cond: EnabledCond::Or("simulate", &EnabledCond::Nought),
    },
    EnabledWhen {
        param: "density_layer",
        on: "persistence",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer_placement",
        on: "persistence",
        cond: EnabledCond::Nought,
    },
    EnabledWhen {
        param: "density_layer",
        on: "collide_with",
        cond: EnabledCond::LayerUnset,
    },
    EnabledWhen {
        param: "density_layer_placement",
        on: "collide_with",
        cond: EnabledCond::LayerUnset,
    },
    EnabledWhen {
        param: "on_contact",
        on: "collide_with",
        cond: EnabledCond::Or(
            "ground",
            &EnabledCond::Or("collide_all", &EnabledCond::LayerSet),
        ),
    },
    EnabledWhen {
        param: "bounciness",
        on: "collide_with",
        cond: EnabledCond::Or(
            "ground",
            &EnabledCond::Or("collide_all", &EnabledCond::LayerSet),
        ),
    },
    EnabledWhen {
        param: "friction",
        on: "collide_with",
        cond: EnabledCond::Or(
            "ground",
            &EnabledCond::Or("collide_all", &EnabledCond::LayerSet),
        ),
    },
    EnabledWhen {
        param: "bounciness",
        on: "on_contact",
        cond: EnabledCond::ChoiceIs(0),
    },
    EnabledWhen {
        param: "friction",
        on: "on_contact",
        cond: EnabledCond::ChoiceIsNot(2),
    },
    EnabledWhen {
        param: "friction",
        on: "on_contact",
        cond: EnabledCond::ChoiceIsNot(3),
    },
];

#[must_use]
pub fn on_its_layer(inst: &crate::model::EffectInstance) -> bool {
    inst.effect.match_name == "particulate"
        && !matches!(
            inst.param("in_scene"),
            Some(crate::model::EffectValue::Bool(true))
        )
}

#[must_use]
pub fn is_scene(e: &crate::model::EffectInstance) -> bool {
    e.enabled
        && (e.effect.match_name == crate::planes::DEPTH_POINTS
            || e.effect.match_name == "particulate"
                && matches!(
                    e.param("in_scene"),
                    Some(crate::model::EffectValue::Bool(true))
                ))
}

/// The op that gives `layer` in `comp` the effect stack `effects`. An effect
/// arriving that draws in the scene, by any route, puts a 2D layer in 3D in the
/// same step, so its switch, gizmo and views agree with where it draws.
#[must_use]
pub fn set_effects(
    comp: uuid::Uuid,
    layer: &crate::model::Layer,
    effects: Vec<crate::model::EffectInstance>,
) -> crate::ops::Op {
    use crate::ops::Op;
    let before: Vec<_> = layer
        .effects
        .iter()
        .filter(|e| is_scene(e))
        .map(|e| e.id)
        .collect();
    let into_3d = !layer.switches.three_d
        && effects.iter().any(|e| {
            (is_scene(e) && !before.contains(&e.id))
                || (crate::fx::effects::smoke::is_smoke(e)
                    && !layer.effects.iter().any(|b| b.id == e.id))
        });
    let set = Op::SetLayerEffects {
        comp,
        layer: layer.id,
        effects,
    };
    if !into_3d {
        return set;
    }
    let three_d = Op::SetLayerThreeD {
        comp,
        layer: layer.id,
        three_d: true,
    };
    Op::Batch {
        ops: vec![set, three_d],
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::model::{EffectValue, LayerKind};
    use crate::ops::Op;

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
        let mut had = layer.clone();
        had.effects = vec![fx.clone()];
        assert!(matches!(
            super::set_effects(comp, &had, vec![fx]),
            Op::SetLayerEffects { .. }
        ));
    }
}
