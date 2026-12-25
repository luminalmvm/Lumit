use crate::fx::schema::{EnabledCond, EnabledWhen};

const fn shape_is(param: &'static str, shape: u32) -> EnabledWhen {
    EnabledWhen {
        param,
        on: "emitter_shape",
        cond: EnabledCond::ChoiceIs(shape),
    }
}

const fn only(param: &'static str, keep: [u32; 2]) -> [EnabledWhen; 7] {
    let mut out = [shape_is(param, 0); 7];
    let (mut shape, mut at) = (0, 0);
    while shape < 9 {
        if shape != keep[0] && shape != keep[1] {
            out[at] = EnabledWhen {
                cond: EnabledCond::ChoiceIsNot(shape),
                ..shape_is(param, shape)
            };
            at += 1;
        }
        shape += 1;
    }
    out
}

pub(super) const fn or_density(param: &'static str) -> EnabledWhen {
    EnabledWhen {
        cond: EnabledCond::Or("emitter_density", &EnabledCond::ChoiceIs(5)),
        ..shape_is(param, 5)
    }
}

const DEPTH: [EnabledWhen; 7] = only("emitter_depth", [0, 1]);
const TURN: [EnabledWhen; 7] = only("emitter_turn", [1, 2]);
const FILLED: [EnabledWhen; 7] = only("emitter_filled", [1, 3]);
const ONE: &[EnabledWhen] = &[
    shape_is("ellipse_width", 1),
    shape_is("ellipse_height", 1),
    shape_is("box_outline", 2),
    shape_is("path_from", 7),
    shape_is("mask_path", 7),
    shape_is("motion_path_layer", 7),
    EnabledWhen {
        param: "motion_path_layer",
        on: "path_from",
        cond: EnabledCond::ChoiceIs(2),
    },
    shape_is("hug_surface", 7),
    shape_is("path_height", 7),
    EnabledWhen {
        param: "hug_surface",
        on: "path_from",
        cond: EnabledCond::ChoiceIs(2),
    },
    EnabledWhen {
        param: "path_height",
        on: "path_from",
        cond: EnabledCond::ChoiceIs(2),
    },
    EnabledWhen {
        param: "path_height",
        on: "hug_surface",
        cond: EnabledCond::LayerSet,
    },
    shape_is("follow_path", 7),
    shape_is("strand_count", 7),
    EnabledWhen {
        cond: EnabledCond::ChoiceIsNot(5),
        ..shape_is("emitter_density", 5)
    },
];

const PARTS: &[&[EnabledWhen]] = &[
    super::rows_enabled::PARTICULATE_ENABLED_WHEN,
    super::rows_forces::FORCE_WHEN,
    super::rows_events::EVENT_WHEN,
    super::rows_shown::SHOWN,
    super::rows_needs::NEEDS,
    &DEPTH,
    &TURN,
    &FILLED,
    ONE,
];

pub(super) const fn total(parts: &[&[EnabledWhen]]) -> usize {
    let (mut n, mut p) = (0, 0);
    while p < parts.len() {
        n += parts[p].len();
        p += 1;
    }
    n
}

pub(super) const fn join<const N: usize>(parts: &[&[EnabledWhen]]) -> [EnabledWhen; N] {
    let mut out = [shape_is("", 0); N];
    let (mut at, mut p) = (0, 0);
    while p < parts.len() {
        let mut k = 0;
        while k < parts[p].len() {
            out[at] = parts[p][k];
            at += 1;
            k += 1;
        }
        p += 1;
    }
    out
}

pub const PARTICULATE_WHEN: &[EnabledWhen] = &join::<{ total(PARTS) }>(PARTS);
