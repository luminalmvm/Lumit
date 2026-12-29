use crate::fx::phys::material::{DUST, LIGHT, WISP};
use crate::fx::schema::{EnabledCond, EnabledWhen};

const SET: EnabledCond = EnabledCond::NotNought;
const ON: EnabledCond = EnabledCond::BoolIs(true);
const STRIKE: EnabledCond = EnabledCond::ChoiceIs(2);

const fn when(param: &'static str, on: &'static str, cond: EnabledCond) -> EnabledWhen {
    EnabledWhen { param, on, cond }
}

pub const NEEDS: &[EnabledWhen] = &[
    when("zoom", "persistence", SET),
    when("turn", "persistence", SET),
    when("zoom", "in_scene", EnabledCond::BoolIs(false)),
    when("turn", "in_scene", EnabledCond::BoolIs(false)),
    when(super::rows::STAY_BEHIND, "in_scene", ON),
    when("lit_share", "twinkle", SET),
    when("glow_size", "glow", SET),
    when("early_stir", "calm_after", SET),
    when("early_flash", "calm_after", SET),
    when("emit_threshold", "layer_reads", EnabledCond::ChoiceIsNot(0)),
    when("emit_contrast", "layer_reads", EnabledCond::ChoiceIsNot(0)),
    when("grey_spread", "particle_shape", EnabledCond::ChoiceIs(1)),
    when("sheen", "material", EnabledCond::ChoiceIs(4)),
    when("sheen_focus", "material", EnabledCond::ChoiceIs(4)),
    when("layer_glow", "floor_glow", SET),
    when("slow_speed", "speed_tint_amount", SET),
    when("fast_speed", "speed_tint_amount", SET),
    when("flame_tint", "tint_amount", SET),
    when("arc_branching", "arc", STRIKE),
    when("arc_restrikes", "arc", STRIKE),
    when("arc_lead_in", "arc", STRIKE),
    when("arc_glow_after", "arc", STRIKE),
    when("arc_mains_hum", "arc", EnabledCond::ChoiceIs(1)),
    when("arc_variation", "arc", EnabledCond::ChoiceIs(3)),
    when("arc_sub_branches", "arc", EnabledCond::ChoiceIsNot(1)),
    when("shatter", "material", EnabledCond::ChoiceIsNot(LIGHT)),
    when("shatter", "material", EnabledCond::ChoiceIsNot(WISP)),
    when("shatter", "material", EnabledCond::ChoiceIsNot(DUST)),
    when("fragments", "material", EnabledCond::ChoiceIsNot(LIGHT)),
    when("fragments", "material", EnabledCond::ChoiceIsNot(WISP)),
    when("fragments", "material", EnabledCond::ChoiceIsNot(DUST)),
    when("surface", "floor_on", ON),
    when("puddles", "floor_on", ON),
    when("surface_size", "floor_on", ON),
    when("surface_sets", "floor_on", ON),
    when("invert_surface", "floor_on", ON),
    when("surface_black", "floor_on", ON),
    when("surface_white", "floor_on", ON),
    when("surface_in_floor_glow", "floor_on", ON),
];
