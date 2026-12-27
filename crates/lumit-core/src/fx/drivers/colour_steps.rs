use super::colour_cycle::COLOUR_PORT;
use crate::fx::{
    params::Value, registry::DriverCx, registry::EffectDef, registry::EffectMetadata,
    registry::Signature, schema::EffectSchema, schema::Port, schema::PortType,
};
use lumit_fx_macros::Effect;

pub const MATCH_NAME: &str = "colour_steps";
pub const START: &str = "start";
pub const POSITION: &str = "position";
pub const COLOURS: [&str; 12] = [
    "colour_1",
    "colour_2",
    "colour_3",
    "colour_4",
    "colour_5",
    "colour_6",
    "colour_7",
    "colour_8",
    "colour_9",
    "colour_10",
    "colour_11",
    "colour_12",
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "colour_steps",
    label = "Colour steps",
    version = 1,
    category = Drivers,
    cost = Trivial,
    roi = Exact,
    matte = false,
)]
pub struct ColourSteps {
    #[slider(label = "Position", min = 0.0, max = 12.0, default = 0.0, unit = Raw)]
    pub position: f32,

    #[toggle(label = "Blend", default = false)]
    pub mixes: bool,

    #[colour(label = "Start", default = [1.0, 1.0, 1.0, 1.0])]
    pub start: [f32; 4],

    #[counter(label = "Colours", min = 1, max = 12, default = 3, hard_min = 1, hard_max = 12, unit = Raw)]
    pub count: i32,

    #[colour(label = "Colour 1", default = [1.0, 0.03, 0.05, 1.0])]
    pub colour_1: [f32; 4],

    #[colour(label = "Colour 2", default = [0.02, 0.25, 1.0, 1.0])]
    pub colour_2: [f32; 4],

    #[colour(label = "Colour 3", default = [1.0, 0.7, 0.02, 1.0])]
    pub colour_3: [f32; 4],

    #[colour(label = "Colour 4", default = [0.05, 0.9, 0.15, 1.0])]
    pub colour_4: [f32; 4],

    #[colour(label = "Colour 5", default = [0.6, 0.05, 1.0, 1.0])]
    pub colour_5: [f32; 4],

    #[colour(label = "Colour 6", default = [0.02, 0.85, 0.9, 1.0])]
    pub colour_6: [f32; 4],

    #[colour(label = "Colour 7", default = [1.0, 0.3, 0.02, 1.0])]
    pub colour_7: [f32; 4],

    #[colour(label = "Colour 8", default = [1.0, 0.08, 0.45, 1.0])]
    pub colour_8: [f32; 4],

    #[colour(label = "Colour 9", default = [0.5, 1.0, 0.05, 1.0])]
    pub colour_9: [f32; 4],

    #[colour(label = "Colour 10", default = [0.15, 0.08, 1.0, 1.0])]
    pub colour_10: [f32; 4],

    #[colour(label = "Colour 11", default = [1.0, 1.0, 1.0, 1.0])]
    pub colour_11: [f32; 4],

    #[colour(label = "Colour 12", default = [0.02, 0.02, 0.02, 1.0])]
    pub colour_12: [f32; 4],
}

impl ColourSteps {
    fn listed(&self) -> [[f32; 4]; 13] {
        [
            self.start,
            self.colour_1,
            self.colour_2,
            self.colour_3,
            self.colour_4,
            self.colour_5,
            self.colour_6,
            self.colour_7,
            self.colour_8,
            self.colour_9,
            self.colour_10,
            self.colour_11,
            self.colour_12,
        ]
    }

    #[must_use]
    pub fn at(&self, mixing: u32) -> [f32; 4] {
        let list = self.listed();
        let last = self.count.clamp(1, 12) as usize;
        let pick = |i: usize| list.get(i).copied().unwrap_or(self.start);
        if !self.position.is_finite() {
            return self.start;
        }
        if !self.mixes {
            let turn = f64::from(self.position)
                .floor()
                .rem_euclid((last + 1) as f64);
            return pick(turn as usize);
        }
        let along = self.position.clamp(0.0, 1.0) * last as f32;
        let from = (along.floor() as usize).min(last - 1);
        let k = along - from as f32;
        let ([r, g, b, a], [r2, g2, b2, a2]) = (pick(from), pick(from + 1));
        let [r, g, b] = crate::oklab::mix([r, g, b], [r2, g2, b2], k, mixing);
        [r, g, b, a + (a2 - a) * k]
    }
}

pub struct ColourStepsDef;

impl EffectDef for ColourStepsDef {
    fn schema(&self) -> &'static EffectSchema {
        &<ColourSteps as EffectMetadata>::SCHEMA
    }

    fn is_image_op(&self) -> bool {
        false
    }

    fn signature(&self) -> Signature {
        Signature::Data {
            inputs: &[],
            outputs: &[Port {
                id: COLOUR_PORT,
                label: "Colour",
                ty: PortType::Colour,
                three_d: false,
            }],
        }
    }

    fn eval_driver(&self, cx: &DriverCx<'_>, push: &mut dyn FnMut(&'static str, Value)) {
        let steps = ColourSteps::read(cx.params);
        let mixing = cx.context.document.colour_mixing;
        push(COLOUR_PORT, Value::Colour(steps.at(mixing)));
    }
}
