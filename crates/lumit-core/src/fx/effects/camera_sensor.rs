use crate::fx::{
    effects::temperature::Temperature,
    optics::sensor::{self, Sensor, GREY, REFERENCE_ISO},
    params::{ParamId, Params, Value},
    registry::{EffectDef, EffectMetadata, ResolveCx},
    schema::EffectSchema,
};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "camera_sensor",
    label = "Camera sensor",
    version = 1,
    category = Stylise,
    cost = Moderate,
    roi = FullFrame,
    seeded = true,
)]
pub struct CameraSensor {
    #[choice(
        options = [
            "Large cinema",
            "Large cinema, new",
            "Compact cinema",
            "Full-frame mirrorless",
            "Phone",
            "Action camera",
            "Early digital",
            "Webcam",
        ],
        default = 0
    )]
    pub body: u32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub amount: f32,

    #[slider(min = -4.0, max = 4.0, default = 0.0, hard_min = -16.0, hard_max = 16.0, unit = Raw)]
    pub exposure: f32,

    #[slider(
        min = -150.0,
        max = 150.0,
        default = 0.0,
        hard_min = -200.0,
        hard_max = 200.0,
        unit = Raw
    )]
    pub temperature: f32,

    #[slider(
        min = -150.0,
        max = 150.0,
        default = 0.0,
        hard_min = -200.0,
        hard_max = 200.0,
        unit = Raw
    )]
    pub tint: f32,

    #[slider(
        label = "ISO",
        min = 100.0,
        max = 12800.0,
        default = 800.0,
        hard_min = 25.0,
        hard_max = 102400.0,
        unit = Raw
    )]
    pub iso: f32,

    #[choice(options = ["The body's", "Off", "Custom"], default = 0)]
    pub clip: u32,

    #[slider(min = 1.0, max = 12.0, default = 6.0, hard_min = 0.0, hard_max = 20.0, unit = Raw)]
    pub headroom: f32,

    #[slider(
        label = "Hue path",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub hue_path: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub purity: f32,

    #[slider(min = 0.0, max = 200.0, default = 100.0, hard_min = 0.0, unit = Percent)]
    pub noise: f32,

    #[slider(min = 0.5, max = 8.0, default = 1.0, hard_min = 0.25, unit = Px)]
    pub noise_size: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub chroma_noise: f32,

    #[slider(min = 0.5, max = 8.0, default = 2.0, hard_min = 0.25, unit = Px)]
    pub chroma_size: f32,

    #[slider(
        label = "Low-pass",
        min = 0.0,
        max = 200.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub low_pass: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub debayer: f32,

    #[choice(
        label = "Debayer model",
        options = ["The body's", "Gradient corrected", "Bilinear", "Nearest"],
        default = 0
    )]
    pub debayer_model: u32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub dust: f32,

    #[toggle(label = "Ignore camera lens", default = false)]
    pub ignore_camera: bool,

    #[slider(
        label = "F-stop",
        min = 1.0,
        max = 22.0,
        default = 5.6,
        hard_min = 0.5,
        hard_max = 64.0,
        unit = Raw
    )]
    pub fstop: f32,

    #[toggle(default = true)]
    pub animate: bool,

    #[seed]
    pub seed: u32,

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

impl CameraSensor {
    pub const DERIVED_TICK: ParamId = ParamId::new("derived.tick");

    pub fn packed(self, tick: i32, w: u32, h: u32) -> Sensor {
        let body = sensor::body(self.body);
        let (wb, _) = Temperature {
            temperature: self.temperature,
            tint: self.tint,
            mix: 100.0,
        }
        .packed();
        let gain = self.exposure.clamp(-16.0, 16.0).exp2();
        let headroom = match self.clip {
            0 => Some(body.headroom),
            2 => Some(self.headroom.clamp(0.0, 20.0)),
            _ => None,
        };
        let character = self.amount.clamp(0.0, 100.0) / 100.0;
        let k = self.noise.max(0.0) / 100.0 * character;
        let iso = self.iso.clamp(25.0, 102_400.0) / REFERENCE_ISO;
        let (dust, dust_depth) = sensor::dust(
            self.seed,
            self.dust.clamp(0.0, 100.0) / 100.0 * character,
            self.fstop,
            w,
            h,
        );
        Sensor {
            gains: wb.map(|g| g * gain),
            clip: headroom.map_or(f32::MAX, |h| GREY * h.exp2()),
            hue_path: (self.hue_path / 100.0).clamp(0.0, 1.0),
            purity: (self.purity / 100.0).clamp(0.0, 1.0),
            shot: body.shot * iso * k * k,
            read: body.read * iso * iso * k * k,
            chroma: (self.chroma_noise / 100.0).clamp(0.0, 1.0),
            inv_size: 1.0 / self.noise_size.max(0.25),
            inv_chroma_size: 1.0 / self.chroma_size.max(0.25),
            seed: self.seed,
            tick: if self.animate { tick } else { 0 },
            low_pass: (body.low_pass * self.low_pass.max(0.0) / 100.0 * character).min(1.0),
            dust,
            dust_depth,
            origin: [0, 0],
            debayer: (self.debayer / 100.0).clamp(0.0, 1.0) * character,
            model: self
                .debayer_model
                .checked_sub(1)
                .unwrap_or(body.model)
                .min(2),
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }

    pub fn packed_in(p: Params<'_>, w: u32, h: u32) -> Sensor {
        let [x, y, w, h] =
            crate::fx::schema::frame_rect(p).unwrap_or([0.0, 0.0, w as f32, h as f32]);
        let mut sensor = Self::read(p).packed(p.int(Self::DERIVED_TICK, 0), w as u32, h as u32);
        for spot in &mut sensor.dust {
            spot[0] += x;
            spot[1] += y;
        }
        sensor.origin = [x.round() as i32, y.round() as i32];
        sensor
    }
}

pub struct CameraSensorDef;

impl EffectDef for CameraSensorDef {
    fn follows_lens(
        &self,
        _: &crate::model::EffectInstance,
    ) -> &'static [(&'static str, crate::fx::optics::state::LensRole)] {
        use crate::fx::optics::state::LensRole as R;
        &[("fstop", R::FStop)]
    }

    fn schema(&self) -> &'static EffectSchema {
        &<CameraSensor as EffectMetadata>::SCHEMA
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        push(
            CameraSensor::DERIVED_TICK,
            Value::Int((cx.lt * 1000.0).round() as i32),
        );
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        sensor::apply_cpu(rgba, w, h, &CameraSensor::packed_in(p, w, h));
    }
}
