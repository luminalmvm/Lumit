use crate::fx::{
    params::Params,
    presets::EffectPreset,
    presets::PresetValue,
    registry::EffectDef,
    registry::EffectMetadata,
    schema::{EffectSchema, EnabledCond, EnabledWhen},
};
use lumit_fx_macros::Effect;

pub const CINEMATIC_BARS_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "custom_ratio",
        on: "aspect",
        cond: EnabledCond::ChoiceIs(7),
    },
    EnabledWhen {
        param: "colour",
        on: "transparent",
        cond: EnabledCond::BoolIs(false),
    },
];

pub const CINEMATIC_BARS_RATIOS: [f32; 7] = [2.39, 2.35, 2.0, 1.85, 4.0 / 3.0, 1.0, 9.0 / 16.0];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "cinematic_bars",
    label = "Cinematic bars",
    version = 1,
    category = Utility,
    cost = Trivial,
    roi = Exact,
    premultiplied = true,
    enabled_when = CINEMATIC_BARS_ENABLED_WHEN,
)]
pub struct CinematicBars {
    #[choice(
        label = "Aspect ratio",
        options = ["2.39:1", "2.35:1", "2:1", "1.85:1", "4:3", "1:1", "9:16", "Custom"],
        default = 0
    )]
    pub aspect: u32,

    #[slider(
        min = 0.25,
        max = 4.0,
        default = 2.39,
        hard_min = 0.1,
        hard_max = 10.0,
        unit = Raw
    )]
    pub custom_ratio: f32,

    #[bounded(min = 0.0, max = 100.0, default = 100.0, unit = Percent)]
    pub amount: f32,

    #[choice(options = ["Auto", "Horizontal", "Vertical"], default = 0)]
    pub orientation: u32,

    #[slider(
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -100.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub offset: f32,

    #[slider(min = 0.0, max = 500.0, default = 0.0, hard_min = 0.0, unit = Px)]
    pub feather: f32,

    #[colour(default = [0.0, 0.0, 0.0, 1.0], max = 4.0)]
    pub colour: [f32; 4],

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub opacity: f32,

    #[toggle(default = false)]
    pub transparent: bool,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub mix: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CinematicBarsParams {
    pub ratio: f32,
    pub amount: f32,
    pub orientation: u32,
    pub offset: f32,
    pub band: f32,
    pub fill: [f32; 4],
    pub opacity: f32,
    pub mix: f32,
    pub frame: [f32; 4],
}

impl CinematicBars {
    #[must_use]
    pub fn packed(self) -> CinematicBarsParams {
        let ratio = CINEMATIC_BARS_RATIOS
            .get(self.aspect as usize)
            .copied()
            .unwrap_or(self.custom_ratio);
        let opacity = (self.opacity / 100.0).clamp(0.0, 1.0);
        let fill = if self.transparent {
            [0.0; 4]
        } else {
            [
                self.colour[0].max(0.0) * opacity,
                self.colour[1].max(0.0) * opacity,
                self.colour[2].max(0.0) * opacity,
                opacity,
            ]
        };
        CinematicBarsParams {
            ratio: if ratio.is_finite() {
                ratio.clamp(0.1, 10.0)
            } else {
                1.0
            },
            amount: (self.amount / 100.0).clamp(0.0, 1.0),
            orientation: self.orientation.min(2),
            offset: (self.offset / 100.0).clamp(-1.0, 1.0),
            band: self.feather.max(1.0),
            fill,
            opacity,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
            frame: [0.0; 4],
        }
    }

    #[must_use]
    pub fn packed_in(p: Params<'_>) -> CinematicBarsParams {
        CinematicBarsParams {
            frame: crate::fx::schema::frame_rect(p).unwrap_or([0.0; 4]),
            ..Self::read(p).packed()
        }
    }
}

#[must_use]
pub fn cinematic_bars_edges(fw: f32, fh: f32, p: &CinematicBarsParams) -> (bool, f32, f32) {
    let vertical = p.orientation == 2 || (p.orientation == 0 && p.ratio < fw / fh);
    let total = if vertical {
        (fw - fh * p.ratio).max(0.0)
    } else {
        (fh - fw / p.ratio).max(0.0)
    };
    let t = total * p.amount;
    (
        vertical,
        t * 0.5 * (1.0 + p.offset),
        t * 0.5 * (1.0 - p.offset),
    )
}

#[must_use]
pub fn cinematic_bars_cover(c: f32, size: f32, near: f32, far: f32, band: f32) -> f32 {
    let a = ((c - near - 0.5) / band + 1.0).clamp(0.0, 1.0);
    let b = ((size - far - c - 0.5) / band + 1.0).clamp(0.0, 1.0);
    1.0 - a.min(b)
}

pub fn cinematic_bars(rgba: &mut [f32], w: u32, h: u32, p: &CinematicBarsParams) {
    let [fx, fy, fw, fh] = if p.frame[2] > 0.0 {
        p.frame
    } else {
        [0.0, 0.0, w as f32, h as f32]
    };
    let (vertical, near, far) = cinematic_bars_edges(fw, fh, p);
    if near <= 0.0 && far <= 0.0 {
        return;
    }
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let x = (i as u32 % w.max(1)) as f32 + 0.5 - fx;
        let y = (i as u32 / w.max(1)) as f32 + 0.5 - fy;
        if x < 0.0 || y < 0.0 || x > fw || y > fh {
            continue;
        }
        let a = if vertical {
            cinematic_bars_cover(x, fw, near, far, p.band)
        } else {
            cinematic_bars_cover(y, fh, near, far, p.band)
        } * p.mix;
        for (c, f) in px.iter_mut().zip(p.fill) {
            *c = *c * (1.0 - a * p.opacity) + a * f;
        }
    }
}

pub struct CinematicBarsDef;

impl EffectDef for CinematicBarsDef {
    fn schema(&self) -> &'static EffectSchema {
        &<CinematicBars as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [EffectPreset] {
        &[
            EffectPreset {
                name: "Bars in",
                scope: Some(&["amount"]),
                values: &[("amount", PresetValue::KeysOut(&[(0.0, 0.0), (0.5, 100.0)]))],
            },
            EffectPreset {
                name: "Bars out",
                scope: Some(&["amount"]),
                values: &[("amount", PresetValue::KeysOut(&[(0.0, 100.0), (0.5, 0.0)]))],
            },
        ]
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        cinematic_bars(rgba, w, h, &CinematicBars::packed_in(p));
    }
}
