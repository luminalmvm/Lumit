//! A number on a text layer: a keyable value printed as the words, so it
//! counts between its keys.

use serde::{Deserialize, Serialize};

use crate::anim::Property;

/// The number a text layer shows in place of its words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextNumber {
    /// Keyable. A bare number in the file while it is still.
    #[serde(default = "Property::zero", with = "crate::mask::still_or_keyed")]
    pub value: Property,
    /// Places after the point, 0 to 10.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub decimals: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    /// A comma between thousands.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub separator: bool,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

impl TextNumber {
    /// The number made when Number is picked: `text` when it reads as one.
    #[must_use]
    pub fn start(text: &str) -> Self {
        let value = text.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        Self {
            value: Property::fixed(value.unwrap_or(0.0)),
            decimals: 0,
            prefix: String::new(),
            suffix: String::new(),
            separator: false,
        }
    }

    /// The words shown at layer time `lt`.
    #[must_use]
    pub fn text_at(&self, lt: f64) -> String {
        let v = self.value.value_at(lt);
        let v = if v.is_finite() { v } else { 0.0 };
        let digits = format!("{:.*}", usize::from(self.decimals.min(10)), v.abs());
        let (whole, fraction) = digits.split_once('.').unwrap_or((&digits, ""));
        let mut out = self.prefix.clone();
        // A value that rounds to zero has no sign.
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
        assert_eq!(n.text_at(0.0), "1234567.89");
        n.separator = true;
        n.prefix = "$".into();
        n.suffix = " left".into();
        assert_eq!(n.text_at(0.0), "$1,234,567.89 left");
        n.value = Property::fixed(-0.004);
        assert_eq!(n.text_at(0.0), "$0.00 left", "rounds to zero, no sign");
        n.value = Property::fixed(-1234.4);
        n.decimals = 0;
        assert_eq!(n.text_at(0.0), "$-1,234 left");
        assert_eq!(TextNumber::start("words").text_at(0.0), "0");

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
        assert_eq!(counting.text_at(5.0), "500", "halfway between two keys");
    }
}
