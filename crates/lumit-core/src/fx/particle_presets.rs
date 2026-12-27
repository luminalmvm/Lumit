pub const PRESETS: &[(&str, &str, &str, &[u8])] = &[
    (
        "Impacts",
        "Blast of sparks",
        include_str!("particle_presets/impacts/blast_of_sparks.lumfx"),
        include_bytes!("particle_presets/impacts/blast_of_sparks.jpg"),
    ),
    (
        "Impacts",
        "Crumble",
        include_str!("particle_presets/impacts/crumble.lumfx"),
        include_bytes!("particle_presets/impacts/crumble.jpg"),
    ),
    (
        "Impacts",
        "Hammer blow",
        include_str!("particle_presets/impacts/hammer_blow.lumfx"),
        include_bytes!("particle_presets/impacts/hammer_blow.jpg"),
    ),
    (
        "Impacts",
        "Overhead sparks",
        include_str!("particle_presets/impacts/overhead_sparks.lumfx"),
        include_bytes!("particle_presets/impacts/overhead_sparks.jpg"),
    ),
    (
        "Impacts",
        "Scrape",
        include_str!("particle_presets/impacts/scrape.lumfx"),
        include_bytes!("particle_presets/impacts/scrape.jpg"),
    ),
    (
        "Impacts",
        "Skipping sparks",
        include_str!("particle_presets/impacts/skipping_sparks.lumfx"),
        include_bytes!("particle_presets/impacts/skipping_sparks.jpg"),
    ),
    (
        "Impacts",
        "Sparks along the ground",
        include_str!("particle_presets/impacts/sparks_along_the_ground.lumfx"),
        include_bytes!("particle_presets/impacts/sparks_along_the_ground.jpg"),
    ),
    (
        "Impacts",
        "Steel on steel",
        include_str!("particle_presets/impacts/steel_on_steel.lumfx"),
        include_bytes!("particle_presets/impacts/steel_on_steel.jpg"),
    ),
    (
        "Party",
        "Falling curtain",
        include_str!("particle_presets/party/falling_curtain.lumfx"),
        include_bytes!("particle_presets/party/falling_curtain.jpg"),
    ),
    (
        "Party",
        "Foil drift",
        include_str!("particle_presets/party/foil_drift.lumfx"),
        include_bytes!("particle_presets/party/foil_drift.jpg"),
    ),
    (
        "Party",
        "Glitter blast",
        include_str!("particle_presets/party/glitter_blast.lumfx"),
        include_bytes!("particle_presets/party/glitter_blast.jpg"),
    ),
    (
        "Party",
        "Paper shower",
        include_str!("particle_presets/party/paper_shower.lumfx"),
        include_bytes!("particle_presets/party/paper_shower.jpg"),
    ),
    (
        "Party",
        "Spark pillars",
        include_str!("particle_presets/party/spark_pillars.lumfx"),
        include_bytes!("particle_presets/party/spark_pillars.jpg"),
    ),
    (
        "Party",
        "Spark row",
        include_str!("particle_presets/party/spark_row.lumfx"),
        include_bytes!("particle_presets/party/spark_row.jpg"),
    ),
    (
        "Party",
        "Spark spray",
        include_str!("particle_presets/party/spark_spray.lumfx"),
        include_bytes!("particle_presets/party/spark_spray.jpg"),
    ),
    (
        "Party",
        "Spitting stick",
        include_str!("particle_presets/party/spitting_stick.lumfx"),
        include_bytes!("particle_presets/party/spitting_stick.jpg"),
    ),
    (
        "Hearth",
        "Falling cinders",
        include_str!("particle_presets/hearth/falling_cinders.lumfx"),
        include_bytes!("particle_presets/hearth/falling_cinders.jpg"),
    ),
    (
        "Hearth",
        "Firebrand",
        include_str!("particle_presets/hearth/firebrand.lumfx"),
        include_bytes!("particle_presets/hearth/firebrand.jpg"),
    ),
    (
        "Hearth",
        "Grey flecks",
        include_str!("particle_presets/hearth/grey_flecks.lumfx"),
        include_bytes!("particle_presets/hearth/grey_flecks.jpg"),
    ),
    (
        "Hearth",
        "Hand flare",
        include_str!("particle_presets/hearth/hand_flare.lumfx"),
        include_bytes!("particle_presets/hearth/hand_flare.jpg"),
    ),
    (
        "Hearth",
        "Rising cinders",
        include_str!("particle_presets/hearth/rising_cinders.lumfx"),
        include_bytes!("particle_presets/hearth/rising_cinders.jpg"),
    ),
    (
        "Arcs",
        "Blown box",
        include_str!("particle_presets/arcs/blown_box.lumfx"),
        include_bytes!("particle_presets/arcs/blown_box.jpg"),
    ),
    (
        "Arcs",
        "Crackling spire",
        include_str!("particle_presets/arcs/crackling_spire.lumfx"),
        include_bytes!("particle_presets/arcs/crackling_spire.jpg"),
    ),
    (
        "Arcs",
        "Fault sparks",
        include_str!("particle_presets/arcs/fault_sparks.lumfx"),
        include_bytes!("particle_presets/arcs/fault_sparks.jpg"),
    ),
    (
        "Arcs",
        "Gap arc",
        include_str!("particle_presets/arcs/gap_arc.lumfx"),
        include_bytes!("particle_presets/arcs/gap_arc.jpg"),
    ),
    (
        "Arcs",
        "Rising arc",
        include_str!("particle_presets/arcs/rising_arc.lumfx"),
        include_bytes!("particle_presets/arcs/rising_arc.jpg"),
    ),
    (
        "Arcs",
        "Sparking wire",
        include_str!("particle_presets/arcs/sparking_wire.lumfx"),
        include_bytes!("particle_presets/arcs/sparking_wire.jpg"),
    ),
    (
        "Workshop",
        "Burn-through",
        include_str!("particle_presets/workshop/burn_through.lumfx"),
        include_bytes!("particle_presets/workshop/burn_through.jpg"),
    ),
    (
        "Workshop",
        "Cutting disc",
        include_str!("particle_presets/workshop/cutting_disc.lumfx"),
        include_bytes!("particle_presets/workshop/cutting_disc.jpg"),
    ),
    (
        "Workshop",
        "Flame cut",
        include_str!("particle_presets/workshop/flame_cut.lumfx"),
        include_bytes!("particle_presets/workshop/flame_cut.jpg"),
    ),
    (
        "Workshop",
        "Ladle splash",
        include_str!("particle_presets/workshop/ladle_splash.lumfx"),
        include_bytes!("particle_presets/workshop/ladle_splash.jpg"),
    ),
    (
        "Workshop",
        "Plasma jet",
        include_str!("particle_presets/workshop/plasma_jet.lumfx"),
        include_bytes!("particle_presets/workshop/plasma_jet.jpg"),
    ),
    (
        "Workshop",
        "Spark fan",
        include_str!("particle_presets/workshop/spark_fan.lumfx"),
        include_bytes!("particle_presets/workshop/spark_fan.jpg"),
    ),
    (
        "Workshop",
        "Weld bead",
        include_str!("particle_presets/workshop/weld_bead.lumfx"),
        include_bytes!("particle_presets/workshop/weld_bead.jpg"),
    ),
    (
        "Workshop",
        "Whirled sparks",
        include_str!("particle_presets/workshop/whirled_sparks.lumfx"),
        include_bytes!("particle_presets/workshop/whirled_sparks.jpg"),
    ),
    (
        "Winter",
        "Driving snow",
        include_str!("particle_presets/winter/driving_snow.lumfx"),
        include_bytes!("particle_presets/winter/driving_snow.jpg"),
    ),
    (
        "Winter",
        "Ice pellets",
        include_str!("particle_presets/winter/ice_pellets.lumfx"),
        include_bytes!("particle_presets/winter/ice_pellets.jpg"),
    ),
    (
        "Winter",
        "Near flakes",
        include_str!("particle_presets/winter/near_flakes.lumfx"),
        include_bytes!("particle_presets/winter/near_flakes.jpg"),
    ),
    (
        "Winter",
        "Snow in a beam",
        include_str!("particle_presets/winter/snow_in_a_beam.lumfx"),
        include_bytes!("particle_presets/winter/snow_in_a_beam.jpg"),
    ),
    (
        "Winter",
        "Soft snow",
        include_str!("particle_presets/winter/soft_snow.lumfx"),
        include_bytes!("particle_presets/winter/soft_snow.jpg"),
    ),
    (
        "Outdoors",
        "Bubble column",
        include_str!("particle_presets/outdoors/bubble_column.lumfx"),
        include_bytes!("particle_presets/outdoors/bubble_column.jpg"),
    ),
    (
        "Outdoors",
        "Floating bubbles",
        include_str!("particle_presets/outdoors/floating_bubbles.lumfx"),
        include_bytes!("particle_presets/outdoors/floating_bubbles.jpg"),
    ),
    (
        "Outdoors",
        "Petal drift",
        include_str!("particle_presets/outdoors/petal_drift.lumfx"),
        include_bytes!("particle_presets/outdoors/petal_drift.jpg"),
    ),
    (
        "Outdoors",
        "Thistledown",
        include_str!("particle_presets/outdoors/thistledown.lumfx"),
        include_bytes!("particle_presets/outdoors/thistledown.jpg"),
    ),
    (
        "Outdoors",
        "Tumbling leaves",
        include_str!("particle_presets/outdoors/tumbling_leaves.lumfx"),
        include_bytes!("particle_presets/outdoors/tumbling_leaves.jpg"),
    ),
    (
        "Glow",
        "Drift apart",
        include_str!("particle_presets/glow/drift_apart.lumfx"),
        include_bytes!("particle_presets/glow/drift_apart.jpg"),
    ),
    (
        "Glow",
        "Drifting sparks",
        include_str!("particle_presets/glow/drifting_sparks.lumfx"),
        include_bytes!("particle_presets/glow/drifting_sparks.jpg"),
    ),
    (
        "Glow",
        "Flame jet",
        include_str!("particle_presets/glow/flame_jet.lumfx"),
        include_bytes!("particle_presets/glow/flame_jet.jpg"),
    ),
    (
        "Glow",
        "Form from light",
        include_str!("particle_presets/glow/form_from_light.lumfx"),
        include_bytes!("particle_presets/glow/form_from_light.jpg"),
    ),
    (
        "Glow",
        "Glyph, amber",
        include_str!("particle_presets/glow/glyph_amber.lumfx"),
        include_bytes!("particle_presets/glow/glyph_amber.jpg"),
    ),
    (
        "Glow",
        "Glyph, blue",
        include_str!("particle_presets/glow/glyph_blue.lumfx"),
        include_bytes!("particle_presets/glow/glyph_blue.jpg"),
    ),
    (
        "Glow",
        "Rush lines",
        include_str!("particle_presets/glow/rush_lines.lumfx"),
        include_bytes!("particle_presets/glow/rush_lines.jpg"),
    ),
    (
        "Glow",
        "Spark ring",
        include_str!("particle_presets/glow/spark_ring.lumfx"),
        include_bytes!("particle_presets/glow/spark_ring.jpg"),
    ),
    (
        "Glow",
        "Sparkle trail",
        include_str!("particle_presets/glow/sparkle_trail.lumfx"),
        include_bytes!("particle_presets/glow/sparkle_trail.jpg"),
    ),
    (
        "Glow",
        "Spinning ring",
        include_str!("particle_presets/glow/spinning_ring.lumfx"),
        include_bytes!("particle_presets/glow/spinning_ring.jpg"),
    ),
    (
        "Glow",
        "Star burst",
        include_str!("particle_presets/glow/star_burst.lumfx"),
        include_bytes!("particle_presets/glow/star_burst.jpg"),
    ),
    (
        "Titles",
        "Blow away",
        include_str!("particle_presets/titles/blow_away.lumfx"),
        include_bytes!("particle_presets/titles/blow_away.jpg"),
    ),
    (
        "Titles",
        "Bubble up",
        include_str!("particle_presets/titles/bubble_up.lumfx"),
        include_bytes!("particle_presets/titles/bubble_up.jpg"),
    ),
    (
        "Titles",
        "Burn to grey",
        include_str!("particle_presets/titles/burn_to_grey.lumfx"),
        include_bytes!("particle_presets/titles/burn_to_grey.jpg"),
    ),
    (
        "Titles",
        "Cinder edge",
        include_str!("particle_presets/titles/cinder_edge.lumfx"),
        include_bytes!("particle_presets/titles/cinder_edge.jpg"),
    ),
    (
        "Titles",
        "Crackle edge",
        include_str!("particle_presets/titles/crackle_edge.lumfx"),
        include_bytes!("particle_presets/titles/crackle_edge.jpg"),
    ),
    (
        "Titles",
        "Glitter coat",
        include_str!("particle_presets/titles/glitter_coat.lumfx"),
        include_bytes!("particle_presets/titles/glitter_coat.jpg"),
    ),
    (
        "Titles",
        "Glowing rim",
        include_str!("particle_presets/titles/glowing_rim.lumfx"),
        include_bytes!("particle_presets/titles/glowing_rim.jpg"),
    ),
    (
        "Titles",
        "Petal scatter",
        include_str!("particle_presets/titles/petal_scatter.lumfx"),
        include_bytes!("particle_presets/titles/petal_scatter.jpg"),
    ),
    (
        "Titles",
        "Pull together",
        include_str!("particle_presets/titles/pull_together.lumfx"),
        include_bytes!("particle_presets/titles/pull_together.jpg"),
    ),
    (
        "Titles",
        "Red hot",
        include_str!("particle_presets/titles/red_hot.lumfx"),
        include_bytes!("particle_presets/titles/red_hot.jpg"),
    ),
    (
        "Titles",
        "Shatter in light",
        include_str!("particle_presets/titles/shatter_in_light.lumfx"),
        include_bytes!("particle_presets/titles/shatter_in_light.jpg"),
    ),
    (
        "Titles",
        "Spark pen",
        include_str!("particle_presets/titles/spark_pen.lumfx"),
        include_bytes!("particle_presets/titles/spark_pen.jpg"),
    ),
    (
        "Party",
        "Confetti pop",
        include_str!("particle_presets/party/confetti_pop.lumfx"),
        include_bytes!("particle_presets/party/confetti_pop.jpg"),
    ),
    (
        "Party",
        "Star confetti",
        include_str!("particle_presets/party/star_confetti.lumfx"),
        include_bytes!("particle_presets/party/star_confetti.jpg"),
    ),
    (
        "Glow",
        "Rune ring",
        include_str!("particle_presets/glow/rune_ring.lumfx"),
        include_bytes!("particle_presets/glow/rune_ring.jpg"),
    ),
    (
        "Glow",
        "Swarm of lights",
        include_str!("particle_presets/glow/swarm_of_lights.lumfx"),
        include_bytes!("particle_presets/glow/swarm_of_lights.jpg"),
    ),
    (
        "Glow",
        "Light echo",
        include_str!("particle_presets/glow/light_echo.lumfx"),
        include_bytes!("particle_presets/glow/light_echo.jpg"),
    ),
    (
        "Glow",
        "Bokeh drift",
        include_str!("particle_presets/glow/bokeh_drift.lumfx"),
        include_bytes!("particle_presets/glow/bokeh_drift.jpg"),
    ),
    (
        "Titles",
        "Ribbon trace",
        include_str!("particle_presets/titles/ribbon_trace.lumfx"),
        include_bytes!("particle_presets/titles/ribbon_trace.jpg"),
    ),
    (
        "Impacts",
        "Sparks on a wall",
        include_str!("particle_presets/impacts/sparks_on_a_wall.lumfx"),
        include_bytes!("particle_presets/impacts/sparks_on_a_wall.jpg"),
    ),
    (
        "Outdoors",
        "Firefly meadow",
        include_str!("particle_presets/outdoors/firefly_meadow.lumfx"),
        include_bytes!("particle_presets/outdoors/firefly_meadow.jpg"),
    ),
    (
        "Outdoors",
        "Close motes",
        include_str!("particle_presets/outdoors/close_motes.lumfx"),
        include_bytes!("particle_presets/outdoors/close_motes.jpg"),
    ),
    (
        "Outdoors",
        "Petal storm",
        include_str!("particle_presets/outdoors/petal_storm.lumfx"),
        include_bytes!("particle_presets/outdoors/petal_storm.jpg"),
    ),
    (
        "Winter",
        "Settling snow",
        include_str!("particle_presets/winter/settling_snow.lumfx"),
        include_bytes!("particle_presets/winter/settling_snow.jpg"),
    ),
    (
        "Hearth",
        "Ember stream",
        include_str!("particle_presets/hearth/ember_stream.lumfx"),
        include_bytes!("particle_presets/hearth/ember_stream.jpg"),
    ),
    (
        "Titles",
        "Spun light",
        include_str!("particle_presets/titles/spun_light.lumfx"),
        include_bytes!("particle_presets/titles/spun_light.jpg"),
    ),
    (
        "Hearth",
        "Ash and sparks",
        include_str!("particle_presets/hearth/ash_and_sparks.lumfx"),
        include_bytes!("particle_presets/hearth/ash_and_sparks.jpg"),
    ),
    (
        "Hearth",
        "Fire pit",
        include_str!("particle_presets/hearth/fire_pit.lumfx"),
        include_bytes!("particle_presets/hearth/fire_pit.jpg"),
    ),
    (
        "Glow",
        "Restoring light",
        include_str!("particle_presets/glow/restoring_light.lumfx"),
        include_bytes!("particle_presets/glow/restoring_light.jpg"),
    ),
    (
        "Impacts",
        "Gunfire streaks",
        include_str!("particle_presets/impacts/gunfire_streaks.lumfx"),
        include_bytes!("particle_presets/impacts/gunfire_streaks.jpg"),
    ),
    (
        "Outdoors",
        "Dust in a shaft of light",
        include_str!("particle_presets/outdoors/dust_in_a_shaft_of_light.lumfx"),
        include_bytes!("particle_presets/outdoors/dust_in_a_shaft_of_light.jpg"),
    ),
    (
        "Winter",
        "Fine rain in a beam",
        include_str!("particle_presets/winter/fine_rain_in_a_beam.lumfx"),
        include_bytes!("particle_presets/winter/fine_rain_in_a_beam.jpg"),
    ),
    (
        "Hearth",
        "Coals tumble",
        include_str!("particle_presets/hearth/coals_tumble.lumfx"),
        include_bytes!("particle_presets/hearth/coals_tumble.jpg"),
    ),
];

const MADE_FOR: [f64; 2] = [1920.0, 1080.0];

const PLACES: &[(&str, usize)] = &[
    ("emitter_position_x", 0),
    ("emitter_position_y", 1),
    ("target_x", 0),
    ("target_y", 1),
    ("from_x", 0),
    ("from_y", 1),
    ("to_x", 0),
    ("to_y", 1),
    ("anchor_x", 0),
    ("anchor_y", 1),
    ("position_x", 0),
    ("position_y", 1),
];

#[must_use]
pub fn blur_on(
    text: &str,
    comp: &crate::model::Composition,
    layer: &crate::model::Layer,
    arriving: &[crate::model::EffectInstance],
) -> Vec<crate::ops::Op> {
    use crate::fx::points::stepped::sim::wanted;
    use crate::ops::Op;
    let mut ops = Vec::new();
    if !arriving.iter().any(wanted) || !PRESETS.iter().any(|p| p.2 == text) {
        return ops;
    }
    if !layer.switches.motion_blur {
        ops.push(Op::SetLayerMotionBlur {
            comp: comp.id,
            layer: layer.id,
            motion_blur: true,
        });
    }
    if !comp.motion_blur.enabled {
        ops.push(Op::SetCompMotionBlur {
            comp: comp.id,
            motion_blur: crate::model::MotionBlur {
                enabled: true,
                ..comp.motion_blur
            },
        });
    }
    ops
}

pub fn start_at(effects: &mut [crate::model::EffectInstance], secs: f64) {
    use crate::anim::Animation;
    use crate::model::EffectValue;
    for e in effects
        .iter_mut()
        .filter(|e| e.effect.match_name == "particulate")
    {
        let once = matches!(e.param("burst_mode"), Some(EffectValue::Choice(c))
            if crate::fx::points::Burst::from_code(*c) == crate::fx::points::Burst::Once);
        let timed = e.float_at("begin_at", 0.0).unwrap_or(0.0) != 0.0
            || e.float_at("duration", 0.0).unwrap_or(0.0) > 0.0;
        if once && e.param("begin_at").is_none() {
            crate::fx::builtins::backfill_builtin_params(std::slice::from_mut(e));
        }
        let Some(p) = e.params.iter_mut().find(|p| p.id == "begin_at") else {
            continue;
        };
        if let (true, EffectValue::Float(p)) = (once || timed, &mut p.value) {
            if let Animation::Static(v) = &mut p.animation {
                *v += secs;
            }
        }
    }
}

pub fn fit(
    text: &str,
    effects: &mut [crate::model::EffectInstance],
    comp: (u32, u32),
    (w, h): (u32, u32),
) {
    use crate::model::EffectValue;
    let size = [f64::from(w), f64::from(h)];
    let mut whole = false;
    for e in effects.iter_mut() {
        whole |= e.extra.remove(super::visualisers::WHOLE_FRAME).is_some();
    }
    let tall = f64::from(comp.1) / MADE_FOR[1];
    let k = if whole {
        tall.min(f64::from(comp.0) / MADE_FOR[0])
    } else {
        tall
    };
    let ours = whole || PRESETS.iter().any(|p| p.2 == text);
    if (k == 1.0 && size == MADE_FOR) || k <= 0.0 || !ours {
        return;
    }
    super::builtins::backfill_builtin_params(effects);
    for e in effects {
        let Some(schema) = super::builtins::schema(&e.effect.match_name) else {
            continue;
        };
        for p in &mut e.params {
            let EffectValue::Float(prop) = &mut p.value else {
                continue;
            };
            if !schema
                .params
                .iter()
                .any(|r| r.id == p.id && r.unit.is_spatial())
            {
                continue;
            }
            let offset = PLACES
                .iter()
                .find(|(id, _)| *id == p.id)
                .map_or(0.0, |&(_, axis)| (size[axis] - MADE_FOR[axis] * k) * 0.5);
            if let Some(mapped) = crate::anim::remapped(&prop.animation, k, offset) {
                prop.animation = mapped;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::PRESETS;
    use crate::fx::builtins::{backfill_builtin_params, default_param_value, schema};
    use crate::fx::effects::particulate::Particulate;
    use crate::fx::markers::MarkerContext;
    use crate::fx::params::Params;
    use crate::fx::registry::EffectMetadata;
    use crate::fx::tests::resolve_bag;

    #[test]
    fn every_shipped_particle_preset_opens() {
        let rows = schema("particulate").unwrap().params;
        for (family, name, text, _) in PRESETS {
            let mut preset =
                crate::preset::from_json(text).unwrap_or_else(|e| panic!("{family}/{name}: {e}"));
            assert_eq!(preset.name, *name);
            assert!(!preset.effects.is_empty());
            let head = preset.effects[0].id;
            for e in &preset.effects {
                assert!(e.params.iter().any(|p| p.id == "in_scene"), "{name}");
                let part_of = crate::fx::effects::particulate::systems::part_of(e);
                assert!(part_of.is_none_or(|h| h == head), "{name}");
                for p in &e.params {
                    let row = rows.iter().find(|r| r.id == p.id);
                    let row = row.unwrap_or_else(|| panic!("{name}: no row {}", p.id));
                    let fresh = default_param_value(&row.kind).unwrap();
                    let same = std::mem::discriminant(&fresh) == std::mem::discriminant(&p.value);
                    assert!(same, "{name}: {}", p.id);
                }
            }
            backfill_builtin_params(&mut preset.effects);
            for e in &preset.effects {
                let bag = resolve_bag(
                    std::slice::from_ref(e),
                    0.0,
                    1000.0,
                    1.0,
                    &MarkerContext::NONE,
                );
                let s = Particulate::read(Params::new(&bag)).physical_settings(1.0);
                assert!(s.birth_rate.is_finite() && s.most_alive > 0, "{name}");
            }
        }
    }
}
