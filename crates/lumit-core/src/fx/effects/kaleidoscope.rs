use crate::fx::{
    cpu, params::Params, registry::EffectDef, registry::EffectMetadata, schema::EffectSchema,
};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "kaleidoscope",
    label = "Kaleidoscope",
    version = 1,
    category = Distortion,
    cost = Cheap,
    roi = FullFrame,
    premultiplied = true,
)]
pub struct Kaleidoscope {
    #[counter(min = 1, max = 24, default = 6, hard_min = 1, hard_max = 128, unit = Raw)]
    pub segments: i32,

    #[slider(label = "Centre X", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub centre_x: f32,

    #[slider(label = "Centre Y", min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub centre_y: f32,

    #[dial(default = 0.0, step = 15.0)]
    pub rotation: f32,

    #[dial(label = "Slice angle", default = 0.0, step = 15.0)]
    pub slice_angle: f32,

    #[slider(
        min = 10.0,
        max = 400.0,
        default = 100.0,
        hard_min = 1.0,
        unit = Percent
    )]
    pub scale: f32,

    #[choice(
        label = "Edges",
        options = *crate::fx::builtins::EDGE_OPTIONS,
        default = 2
    )]
    pub edge: u32,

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
pub struct KaleidoscopeParams {
    pub centre: [f32; 2],
    pub step: f32,
    pub turn: f32,
    pub slice: f32,
    pub reach: f32,
    pub edge: u32,
    pub mix: f32,
    pub frame: [f32; 4],
}

impl Kaleidoscope {
    #[must_use]
    pub fn packed_in(self, p: Params<'_>, w: u32, h: u32) -> KaleidoscopeParams {
        KaleidoscopeParams {
            centre: [self.centre_x, self.centre_y],
            step: std::f32::consts::TAU / self.segments.clamp(1, 128) as f32,
            turn: ((self.rotation - 90.0) % 360.0).to_radians(),
            slice: ((self.slice_angle - 90.0) % 360.0).to_radians(),
            reach: 100.0 / self.scale.max(1.0),
            edge: self.edge.min(2),
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
            frame: crate::fx::schema::frame_rect(p).unwrap_or([0.0, 0.0, w as f32, h as f32]),
        }
    }
}

fn fold(v: f32, len: f32) -> f32 {
    let period = 2.0 * len;
    let m = v - (v / period).floor() * period;
    m.min(period - m)
}

fn source(px: f32, py: f32, p: &KaleidoscopeParams) -> [f32; 2] {
    let (dx, dy) = (px - p.centre[0], py - p.centre[1]);
    let r = (dx * dx + dy * dy).sqrt();
    let mut at = p.centre;
    if r > 0.0 {
        let a = dy.atan2(dx) - p.turn;
        let a = (a - (a / p.step + 0.5).floor() * p.step).abs() + p.slice;
        at = [at[0] + a.cos() * r * p.reach, at[1] + a.sin() * r * p.reach];
    }
    if p.edge == 2 {
        let [x, y, w, h] = p.frame;
        at = [x + fold(at[0] - x, w), y + fold(at[1] - y, h)];
    }
    at
}

pub fn kaleidoscope(rgba: &mut [f32], w: u32, h: u32, p: &KaleidoscopeParams) {
    let original = rgba.to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let at = source(x as f32 + 0.5, y as f32 + 0.5, p);
            let v = cpu::spread_tap(at, [p.reach, 0.0], [0.0, p.reach], 16.0, |x, y| {
                cpu::bilinear_edge(&original, w, h, x, y, p.edge)
            });
            for c in 0..4 {
                rgba[i + c] = original[i + c] * (1.0 - p.mix) + v[c] * p.mix;
            }
        }
    }
}

pub struct KaleidoscopeDef;

impl EffectDef for KaleidoscopeDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Kaleidoscope as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        kaleidoscope(rgba, w, h, &Kaleidoscope::read(p).packed_in(p, w, h));
    }
}
