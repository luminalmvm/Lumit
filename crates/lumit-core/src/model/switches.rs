use super::Switches;

impl Default for Switches {
    fn default() -> Self {
        Self {
            visible: true,
            audible: true,
            locked: false,
            three_d: false,
            collapse: false,
            fx: true,
            solo: false,
            motion_blur: false,
            shy: false,
            guide: false,
            accepts_lights: true,
            solo_safe: false,
            exclude_from_ripple: false,
            effect_room: true,
        }
    }
}
