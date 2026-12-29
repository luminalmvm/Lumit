use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::anim::Property;
use crate::expression::{ExpressionContext, OnLayer};
use crate::interpretation::StartTimecode;
use crate::time::FrameRate;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NumberFormat {
    #[default]
    Number,
    Timecode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextNumber {
    #[serde(default = "Property::zero", with = "crate::mask::still_or_keyed")]
    pub value: Property,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub decimals: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub separator: bool,
    #[serde(default, skip_serializing_if = "is_number")]
    pub format: NumberFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<FrameRate>,
}

fn is_number(f: &NumberFormat) -> bool {
    *f == NumberFormat::Number
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

impl TextNumber {
    #[must_use]
    pub fn start(text: &str) -> Self {
        let value = text.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        Self {
            value: Property::fixed(value.unwrap_or(0.0)),
            decimals: 0,
            prefix: String::new(),
            suffix: String::new(),
            separator: false,
            format: NumberFormat::Number,
            rate: None,
        }
    }

    #[must_use]
    pub fn text_in(&self, context: &ExpressionContext) -> String {
        let lt = crate::text::keys::layer_time(context);
        let comp = context.comp.and_then(|id| context.document.comp(id));
        let rate = comp.map_or(FrameRate::FPS_25, |c| c.frame_rate);
        let lt = match comp.and_then(|c| c.motion_blur.drawn) {
            Some(_) if self.format == NumberFormat::Timecode => {
                let frame = (context.comp_time * rate.fps() + 1e-6).floor();
                lt - (context.comp_time - frame / rate.fps()).max(0.0)
            }
            _ => lt,
        };
        let _on = OnLayer::at(Arc::new(context.clone()), lt);
        self.text_at(lt, rate)
    }

    #[must_use]
    pub fn text_at(&self, lt: f64, comp_rate: FrameRate) -> String {
        let v = self.value.value_at(lt);
        let v = if v.is_finite() { v } else { 0.0 };
        if self.format == NumberFormat::Timecode {
            let frame = v.round_ties_even();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let clock = StartTimecode {
                frame: frame.abs() as u64,
                drop_frame: false,
            }
            .text(self.rate.unwrap_or(comp_rate));
            let sign = if frame < 0.0 { "-" } else { "" };
            return format!("{}{sign}{clock}{}", self.prefix, self.suffix);
        }
        let digits = format!("{:.*}", usize::from(self.decimals.min(10)), v.abs());
        let (whole, fraction) = digits.split_once('.').unwrap_or((&digits, ""));
        let mut out = self.prefix.clone();
        if v < 0.0 && digits.bytes().any(|b| matches!(b, b'1'..=b'9')) {
            out.push('-');
        }
        for (i, c) in whole.chars().enumerate() {
            if self.separator && i > 0 && (whole.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        if !fraction.is_empty() {
            out.push('.');
            out.push_str(fraction);
        }
        out.push_str(&self.suffix);
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::anim::{Animation, Keyframe, SideInterp};
    use crate::time::Rational;

    #[test]
    fn a_number_prints_its_sign_places_and_separator() {
        let mut n = TextNumber::start(" 1234567.891 ");
        n.decimals = 2;
        assert_eq!(n.text_at(0.0, FrameRate::FPS_25), "1234567.89");
        n.separator = true;
        n.prefix = "$".into();
        n.suffix = " left".into();
        assert_eq!(n.text_at(0.0, FrameRate::FPS_25), "$1,234,567.89 left");
        n.value = Property::fixed(-0.004);
        assert_eq!(
            n.text_at(0.0, FrameRate::FPS_25),
            "$0.00 left",
            "rounds to zero, no sign"
        );
        n.value = Property::fixed(-1234.4);
        n.decimals = 0;
        assert_eq!(n.text_at(0.0, FrameRate::FPS_25), "$-1,234 left");
        assert_eq!(
            TextNumber::start("words").text_at(0.0, FrameRate::FPS_25),
            "0"
        );

        let key = |t: i64, value: f64| Keyframe {
            time: Rational::new(t, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let counting = TextNumber {
            value: Property {
                animation: Animation::Keyframed(vec![key(0, 0.0), key(10, 1000.0)]),
                extra: serde_json::Map::new(),
            },
            ..TextNumber::start("")
        };
        assert_eq!(
            counting.text_at(5.0, FrameRate::FPS_25),
            "500",
            "halfway between two keys"
        );

        let rate = FrameRate::FPS_25;
        let mut clock = TextNumber {
            format: NumberFormat::Timecode,
            prefix: "TC ".into(),
            ..counting
        };
        clock.value.animation = Animation::Keyframed(vec![key(0, 0.0), key(10, 250.0)]);
        for frame in 0..=250 {
            let time = rate.time_of_frame(frame).unwrap().0.to_f64();
            assert_eq!(
                clock.text_at(time, rate),
                format!("TC 00:00:{:02}:{:02}", frame / 25, frame % 25)
            );
        }
        clock.value = Property::fixed(-1.5);
        assert_eq!(clock.text_at(0.0, FrameRate::FPS_25), "TC -00:00:00:02");
        clock.value = Property::fixed(9000.0);
        clock.rate = FrameRate::new(24, 1).ok();
        assert_eq!(clock.text_at(0.0, FrameRate::FPS_25), "TC 00:06:15:00");
    }
}
