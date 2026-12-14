use super::rows_motion::PhysicalMotion;
use crate::fx::phys::panel::PanelForce;
use crate::fx::schema::{EnabledCond, EnabledWhen};

pub const KINDS: &[&str] = &[
    "None",
    "Pull",
    "Push",
    "Vortex",
    "Turbulence",
    "Wind",
    "Slow",
    "Kill",
    "Smoke ring",
    "Funnel",
];

impl PhysicalMotion {
    #[must_use]
    pub fn beside(&self, first: PanelForce, k: f32) -> [PanelForce; 3] {
        let more = |kind, direction, tilt, strength: f32, falloff| PanelForce {
            kind,
            direction,
            tilt,
            strength: strength * k,
            falloff,
            ..first
        };
        [
            first,
            more(
                self.force_2_kind,
                self.force_2_direction,
                self.force_2_tilt,
                self.force_2_strength,
                self.force_2_falloff,
            ),
            more(
                self.force_3_kind,
                self.force_3_direction,
                self.force_3_tilt,
                self.force_3_strength,
                self.force_3_falloff,
            ),
        ]
    }
}

const fn on_any(param: &'static str, on: &'static str) -> EnabledWhen {
    EnabledWhen {
        param,
        on,
        cond: EnabledCond::ChoiceIsNot(0),
    }
}

pub const FORCE_WHEN: &[EnabledWhen] = &[
    on_any("force_2_direction", "force_2_kind"),
    on_any("force_2_tilt", "force_2_kind"),
    on_any("force_2_strength", "force_2_kind"),
    on_any("force_2_falloff", "force_2_kind"),
    on_any("force_3_direction", "force_3_kind"),
    on_any("force_3_tilt", "force_3_kind"),
    on_any("force_3_strength", "force_3_kind"),
    on_any("force_3_falloff", "force_3_kind"),
];
