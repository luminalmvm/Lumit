//! A Gradient row's stops: the colours a ramp passes through between the two
//! colour rows it runs from and to.

use crate::fx::cpu::CURVE_TABLE;
use crate::shape::gradient::{are_middles, held_middle, middles, toward};
use crate::shape::{GradientStop, MAX_GRADIENT_STOPS};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Kept", into = "Kept")]
pub struct ColourRamp {
    pub start: f64,
    pub end: f64,
    pub midpoints: [f64; 2],
    pub stops: Vec<GradientStop>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Kept {
    Stops(Vec<GradientStop>),
    Ramp {
        start: f64,
        end: f64,
        #[serde(default = "middles", skip_serializing_if = "are_middles")]
        midpoints: [f64; 2],
        stops: Vec<GradientStop>,
    },
}

impl From<Kept> for ColourRamp {
    fn from(kept: Kept) -> Self {
        match kept {
            Kept::Stops(stops) => stops.into(),
            Kept::Ramp {
                start,
                end,
                midpoints,
                stops,
            } => Self {
                start,
                end,
                midpoints,
                stops,
            },
        }
    }
}

impl From<ColourRamp> for Kept {
    fn from(ramp: ColourRamp) -> Self {
        if ramp.ends_rest() {
            return Self::Stops(ramp.stops);
        }
        let ColourRamp {
            start,
            end,
            midpoints,
            stops,
        } = ramp;
        Self::Ramp {
            start,
            end,
            midpoints,
            stops,
        }
    }
}

impl From<Vec<GradientStop>> for ColourRamp {
    fn from(stops: Vec<GradientStop>) -> Self {
        Self {
            start: 0.0,
            end: 100.0,
            midpoints: middles(),
            stops,
        }
    }
}

impl ColourRamp {
    #[must_use]
    pub fn ends_rest(&self) -> bool {
        self.start == 0.0 && self.end == 100.0 && are_middles(&self.midpoints)
    }

    #[must_use]
    pub fn is_plain(&self) -> bool {
        self.stops.is_empty() && self.ends_rest()
    }
}

/// A Gradient row's stops at one time, in order along the ramp.
///
/// Fixed-size and `Copy` so it can live in the arena, as a curve does. A
/// stop's place and alpha are kept as 16-bit fractions, so sixteen stops and
/// the ends are one word wider than a curve. Only the first `len` entries mean anything; the rest
/// are zero, so two equal rows compare and hash alike.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColourStops {
    rgb: [[f32; 3]; MAX_GRADIENT_STOPS],
    at_alpha: [[u16; 2]; MAX_GRADIENT_STOPS],
    ends: [u16; 2],
    middles: [u16; MAX_GRADIENT_STOPS + 2],
    len: u32,
}

const _: () = assert!(
    size_of::<ColourStops>()
        <= size_of::<super::params::CurvePoints>() + size_of::<[u16; MAX_GRADIENT_STOPS + 4]>()
);

fn fraction(v: f64) -> u16 {
    let v = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (v * f64::from(u16::MAX)).round() as u16
}

fn unfraction(q: u16) -> f32 {
    f32::from(q) / f32::from(u16::MAX)
}

fn half(q: u16) -> f64 {
    if q == ColourStops::HALF {
        0.5
    } else {
        f64::from(q) / f64::from(u16::MAX)
    }
}

impl ColourStops {
    const EDGES: [u16; 2] = [0, u16::MAX];
    const HALF: u16 = 1 << 15;

    #[must_use]
    pub fn of(ramp: &ColourRamp, t: f64, mixing: u32) -> Self {
        let mut out = Self::sanitised(&ramp.stops, t, mixing);
        if ramp.start.is_finite() && ramp.end.is_finite() {
            out.ends = [fraction(ramp.start / 100.0), fraction(ramp.end / 100.0)];
        }
        let middle = |at: f64| fraction(held_middle(at) / 100.0);
        out.middles[MAX_GRADIENT_STOPS..].copy_from_slice(&ramp.midpoints.map(middle));
        out
    }

    /// No stops: the plain blend from one end to the other.
    pub const EMPTY: Self = Self {
        rgb: [[0.0; 3]; MAX_GRADIENT_STOPS],
        at_alpha: [[0; 2]; MAX_GRADIENT_STOPS],
        ends: Self::EDGES,
        middles: [Self::HALF; MAX_GRADIENT_STOPS + 2],
        len: 0,
    };

    /// `stops` as they read at layer time `t`, as a shape's gradient reads
    /// them: the first sixteen, with any whose place is not a number left
    /// out, then sorted by place. A stop's alpha is its colour's alpha times
    /// its opacity.
    #[must_use]
    pub fn sanitised(stops: &[GradientStop], t: f64, mixing: u32) -> Self {
        let mut read: Vec<(f64, &GradientStop)> = stops
            .iter()
            .take(MAX_GRADIENT_STOPS)
            .map(|s| (s.position.value_at(t), s))
            .filter(|(at, _)| at.is_finite())
            .collect();
        read.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Self::EMPTY;
        for (i, (at, stop)) in read.into_iter().enumerate() {
            let c = crate::shape::colour::mixed_at(&stop.colour, t, mixing).0;
            let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
            out.rgb[i] = [finite(c[0]), finite(c[1]), finite(c[2])];
            let alpha = f64::from(c[3]) * stop.opacity.value_at(t) / 100.0;
            out.at_alpha[i] = [fraction(at / 100.0), fraction(alpha)];
            out.middles[i] = fraction(held_middle(stop.midpoint) / 100.0);
            out.len += 1;
        }
        out
    }

    /// How many stops there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Each stop's place along the ramp, 0..1, and its colour with alpha.
    pub fn stops(&self) -> impl Iterator<Item = (f32, [f32; 4])> + '_ {
        self.rgb
            .iter()
            .zip(self.at_alpha.iter())
            .take(self.len())
            .map(|(c, q)| (unfraction(q[0]), [c[0], c[1], c[2], unfraction(q[1])]))
    }

    /// The length, then the live stops, so padding never feeds a key.
    pub fn feed_hash(&self, feed: &mut dyn FnMut(&[u8])) {
        feed(&self.len.to_le_bytes());
        for (c, q) in self.rgb.iter().zip(self.at_alpha.iter()).take(self.len()) {
            for v in c {
                feed(&v.to_le_bytes());
            }
            feed(&q[0].to_le_bytes());
            feed(&q[1].to_le_bytes());
        }
        if self.ends != Self::EDGES {
            feed(&self.ends[0].to_le_bytes());
            feed(&self.ends[1].to_le_bytes());
        }
        if self.middles != Self::EMPTY.middles {
            for middle in self.middles {
                feed(&middle.to_le_bytes());
            }
        }
    }

    /// The ramp from `from` to `to` through these stops, baked to red, green,
    /// blue and alpha tables of [`CURVE_TABLE`] entries, or nothing when there
    /// are no stops. The ends are opaque, and it mixes in working space with a
    /// shape's gradient's rule: two stops at one place make a hard edge.
    #[must_use]
    pub fn tables(&self, from: [f32; 4], to: [f32; 4], blend: u32) -> Vec<[f32; CURVE_TABLE]> {
        if self.is_empty()
            && self.ends == Self::EDGES
            && self.middles == Self::EMPTY.middles
            && (blend == crate::oklab::RGB || from[..3] == to[..3])
        {
            return Vec::new();
        }
        let [start, end] = self.ends.map(|at| f64::from(unfraction(at)));
        let (between, [to_first, past_end]) = self.middles.split_at(MAX_GRADIENT_STOPS) else {
            return Vec::new();
        };
        let points: Vec<(f32, ([f32; 4], f64))> = crate::shape::gradient::laid(
            [
                (start, ([from[0], from[1], from[2], 1.0], half(*to_first))),
                (end, ([to[0], to[1], to[2], 1.0], half(*past_end))),
            ],
            self.stops()
                .zip(between)
                .map(|((at, c), q)| (f64::from(at), (c, half(*q))))
                .collect(),
            false,
        )
        .into_iter()
        .map(|(at, colour)| (at as f32, colour))
        .collect();
        let mut out = vec![[0.0; CURVE_TABLE]; 4];
        let mut piece = 0;
        for i in 0..CURVE_TABLE {
            let u = i as f32 / (CURVE_TABLE - 1) as f32;
            while piece + 2 < points.len() && u >= points[piece + 1].0 {
                piece += 1;
            }
            let (a_at, (a, middle)) = points[piece];
            let (b_at, (b, _)) = points[piece + 1];
            let span = b_at - a_at;
            let v = if span > 0.0 {
                let v = ((u - a_at) / span).clamp(0.0, 1.0);
                toward(f64::from(v), middle) as f32
            } else {
                1.0
            };
            let [r, g, bl] = crate::oklab::mix([a[0], a[1], a[2]], [b[0], b[1], b[2]], v, blend);
            for (table, c) in out.iter_mut().zip([r, g, bl, a[3] + (b[3] - a[3]) * v]) {
                table[i] = c;
            }
        }
        out
    }
}

impl Default for ColourStops {
    fn default() -> Self {
        Self::EMPTY
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::anim::Property;
    use crate::model::LinearColour;

    fn stop(at: f64, colour: [f32; 4], opacity: f64) -> GradientStop {
        GradientStop {
            position: Property::fixed(at),
            colour: crate::shape::colour::still(LinearColour(colour)),
            opacity: Property::fixed(opacity),
            midpoint: 50.0,
        }
    }

    /// Stops are read in order of place, a place that is not a number is left
    /// out, and a stop's alpha is its colour's times its opacity.
    #[test]
    fn stops_are_read_in_order_with_their_alpha() {
        assert!(ColourStops::sanitised(&[], 0.0, crate::oklab::RGB).is_empty());
        assert_eq!(ColourStops::default(), ColourStops::EMPTY);
        let read = ColourStops::sanitised(
            &[
                stop(80.0, [0.0, 0.0, 1.0, 1.0], 100.0),
                stop(f64::NAN, [1.0, 1.0, 1.0, 1.0], 100.0),
                stop(20.0, [1.0, f32::NAN, 0.0, 0.5], 50.0),
            ],
            0.0,
            crate::oklab::RGB,
        );
        assert_eq!(read.len(), 2);
        let got: Vec<_> = read.stops().collect();
        assert!((got[0].0 - 0.2).abs() < 1e-4 && (got[1].0 - 0.8).abs() < 1e-4);
        assert_eq!(got[0].1[..3], [1.0, 0.0, 0.0]);
        assert!((got[0].1[3] - 0.25).abs() < 1e-4, "alpha is 0.5 times 50%");
        assert_eq!(got[1].1[..3], [0.0, 0.0, 1.0]);
        // Padding never feeds a key, and a different ramp does.
        let hash = |s: &ColourStops| {
            let mut bytes = Vec::new();
            s.feed_hash(&mut |b| bytes.extend_from_slice(b));
            bytes
        };
        assert_ne!(hash(&read), hash(&ColourStops::EMPTY));
        let one = ColourStops::sanitised(
            &[stop(20.0, [1.0, 0.0, 0.0, 1.0], 100.0)],
            0.0,
            crate::oklab::RGB,
        );
        assert_ne!(hash(&read), hash(&one));
    }

    #[test]
    fn moved_ends_are_kept_beside_a_list_an_older_lumit_reads() {
        use crate::model::{EffectParam, EffectValue};
        let ramp = |start: f64, end: f64| ColourRamp {
            start,
            end,
            midpoints: middles(),
            stops: vec![stop(50.0, [0.0, 1.0, 0.0, 1.0], 100.0)],
        };
        let saved = |ramp: ColourRamp| {
            let param = EffectParam {
                id: "colour_over_life".into(),
                value: EffectValue::Gradient(ramp),
                seed_keys: None,
                extra: serde_json::Map::new(),
            };
            let text = serde_json::to_value(&param).unwrap();
            let back: EffectParam = serde_json::from_value(text.clone()).unwrap();
            assert_eq!(back, param);
            text
        };
        let (still, moved) = (saved(ramp(0.0, 100.0)), saved(ramp(20.0, 80.0)));
        assert_eq!(moved["value"], still["value"]);
        assert!(still.get("gradient_ends").is_none());
        assert_eq!(moved["gradient_ends"], serde_json::json!([20.0, 80.0]));
        let hash = |r: &ColourRamp| {
            let mut bytes = Vec::new();
            ColourStops::of(r, 0.0, crate::oklab::RGB)
                .feed_hash(&mut |b| bytes.extend_from_slice(b));
            bytes
        };
        assert_ne!(hash(&ramp(20.0, 80.0)), hash(&ramp(20.0, 70.0)));
        assert_ne!(hash(&ramp(20.0, 80.0)), hash(&ramp(0.0, 100.0)));

        let mut leaning = ramp(0.0, 100.0);
        leaning.midpoints[0] = 20.0;
        leaning.stops[0].midpoint = 100.0;
        assert_ne!(hash(&leaning), hash(&ramp(0.0, 100.0)));
        let leant = saved(leaning.clone());
        assert!(leant.get("gradient_ends").is_none());
        assert_eq!(leant["gradient_midpoints"], serde_json::json!([20.0, 50.0]));
        let from = [1.0, 0.0, 0.0, 1.0];
        let red = ColourStops::of(&leaning, 0.0, crate::oklab::RGB).tables(
            from,
            [0.0, 0.0, 1.0, 1.0],
            crate::oklab::RGB,
        );
        let last = CURVE_TABLE - 1;
        assert!((red[0][last / 10] - 0.5).abs() < 0.02, "even a fifth along");
        assert!(red[1][last - 1] > 0.99, "green holds to the end");
        assert!(red[2][last] > 0.99);
    }

    /// The baked ramp runs from one end to the other through the stops, with
    /// opaque ends and a hard edge where two stops share a place.
    #[test]
    fn the_ramp_runs_through_its_stops() {
        let from = [1.0, 0.0, 0.0, 0.2];
        let to = [0.0, 0.0, 1.0, 0.2];
        assert!(ColourStops::EMPTY
            .tables(from, to, crate::oklab::RGB)
            .is_empty());
        let mid = ColourStops::sanitised(
            &[stop(50.0, [0.0, 1.0, 0.0, 1.0], 100.0)],
            0.0,
            crate::oklab::RGB,
        );
        let t = mid.tables(from, to, crate::oklab::RGB);
        assert_eq!(t.len(), 4);
        let last = CURVE_TABLE - 1;
        assert_eq!([t[0][0], t[1][0], t[2][0], t[3][0]], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(
            [t[0][last], t[1][last], t[2][last], t[3][last]],
            [0.0, 0.0, 1.0, 1.0]
        );
        let half = last / 2;
        assert!(t[1][half] > 0.99, "green at the stop");
        assert!((t[0][half / 2] - 0.5).abs() < 0.02, "half way to it");
        let hard = ColourStops::sanitised(
            &[
                stop(50.0, [0.0, 1.0, 0.0, 1.0], 100.0),
                stop(50.0, [1.0, 1.0, 0.0, 1.0], 100.0),
            ],
            0.0,
            crate::oklab::RGB,
        );
        let h = hard.tables(from, to, crate::oklab::RGB);
        assert!(h[0][half - 4] < 0.1 && h[0][half + 4] > 0.9, "a hard edge");
    }
}
