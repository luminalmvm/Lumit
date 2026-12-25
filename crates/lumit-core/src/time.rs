//! Rational time, per docs/impl/rational-time.md (binding).
//!
//! Invariants: always normalised (den > 0, gcd(|num|, den) == 1, zero is 0/1);
//! every intermediate multiplication in i128; construction is the only place
//! normalisation happens; no general f64 → Rational conversion.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TimeError {
    #[error("zero denominator")]
    ZeroDenominator,
    #[error("rational overflow")]
    Overflow,
    #[error("value is not finite or not representable on the grid")]
    NotRepresentable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    num: i64,
    den: i64, // > 0 always
}

fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

impl Rational {
    pub const ZERO: Self = Self { num: 0, den: 1 };
    pub const ONE: Self = Self { num: 1, den: 1 };

    /// The flick grid (1/705,600,000 s) — divides every common video and audio rate.
    pub const FLICK_DEN: i64 = 705_600_000;

    pub fn new(num: i64, den: i64) -> Result<Self, TimeError> {
        Self::from_i128(i128::from(num), i128::from(den))
    }

    pub fn from_i128(num: i128, den: i128) -> Result<Self, TimeError> {
        if den == 0 {
            return Err(TimeError::ZeroDenominator);
        }
        let (mut n, mut d) = if den < 0 { (-num, -den) } else { (num, den) };
        if n == 0 {
            return Ok(Self::ZERO);
        }
        let g = gcd_i128(n, d);
        n /= g;
        d /= g;
        match (i64::try_from(n), i64::try_from(d)) {
            (Ok(num), Ok(den)) => Ok(Self { num, den }),
            _ => Err(TimeError::Overflow),
        }
    }

    #[inline]
    pub fn num(self) -> i64 {
        self.num
    }
    #[inline]
    pub fn den(self) -> i64 {
        self.den
    }
    #[inline]
    pub fn is_negative(self) -> bool {
        self.num < 0
    }
    #[inline]
    pub fn is_zero(self) -> bool {
        self.num == 0
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, TimeError> {
        let num =
            i128::from(self.num) * i128::from(rhs.den) + i128::from(rhs.num) * i128::from(self.den);
        Self::from_i128(num, i128::from(self.den) * i128::from(rhs.den))
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, TimeError> {
        self.checked_add(rhs.checked_neg()?)
    }

    pub fn checked_neg(self) -> Result<Self, TimeError> {
        self.num
            .checked_neg()
            .map(|num| Self { num, den: self.den })
            .ok_or(TimeError::Overflow)
    }

    pub fn checked_mul(self, rhs: Self) -> Result<Self, TimeError> {
        Self::from_i128(
            i128::from(self.num) * i128::from(rhs.num),
            i128::from(self.den) * i128::from(rhs.den),
        )
    }

    pub fn checked_div(self, rhs: Self) -> Result<Self, TimeError> {
        if rhs.num == 0 {
            return Err(TimeError::ZeroDenominator);
        }
        Self::from_i128(
            i128::from(self.num) * i128::from(rhs.den),
            i128::from(self.den) * i128::from(rhs.num),
        )
    }

    /// Evaluation-only conversion (docs/impl/rational-time.md §4).
    #[inline]
    pub fn to_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// The ONLY route from f64 back to rational: quantise onto an explicit grid,
    /// rounding half to even.
    pub fn from_f64_on_grid(x: f64, grid_den: i64) -> Result<Self, TimeError> {
        if grid_den <= 0 {
            return Err(TimeError::ZeroDenominator);
        }
        let scaled = x * grid_den as f64;
        if !scaled.is_finite() || scaled.abs() >= i64::MAX as f64 {
            return Err(TimeError::NotRepresentable);
        }
        let n = round_ties_even(scaled) as i64;
        Self::new(n, grid_den)
    }
}

/// A layer's local time for comp time `t`: `t − start_offset`, taken on the
/// flick grid rather than in f64 (docs/impl/rational-time.md §4). Plain f64
/// subtraction is not exact — `10/30 − 3/30` differs from `7/30` in its last
/// bit — so a moved keyframed layer would sample every animated value a ulp
/// off and earn a different frame key for the same picture. Quantising `t`
/// onto the grid, subtracting exactly and converting once gives bit-identical
/// local time for equal rationals, so cached frames survive a move. Every `t`
/// is quantised, sub-frame shutter samples included (the grid is 1/705 600 000
/// s, far below anything a sample can tell apart, and the same pure function
/// runs on the preview and export paths); only a non-finite or overflowing `t`
/// falls back to the plain subtraction.
#[inline]
pub fn layer_time(t: f64, start_offset: Rational) -> f64 {
    Rational::from_f64_on_grid(t, Rational::FLICK_DEN)
        .and_then(|q| q.checked_sub(start_offset))
        .map_or(t - start_offset.to_f64(), Rational::to_f64)
}

/// The time `frames` frames of `dt` seconds on from `t`, taken on the flick
/// grid as [`layer_time`] is.
///
/// **In plain terms.** A temporal effect reads the frames either side of the
/// one being drawn. Worked out in plain f64, the frame after frame `k` is
/// often one bit short of frame `k + 1`'s own time, and anything that asks
/// "has this layer started yet" or "which clip is this" of it gets the answer
/// for the frame before: on the frame before a cut, the neighbour was the
/// outgoing shot held, and not the incoming one.
#[inline]
pub fn frames_on(t: f64, frames: i32, dt: f64) -> f64 {
    on_grid(t + f64::from(frames) * dt)
}

#[inline]
pub fn on_grid(t: f64) -> f64 {
    layer_time(t, Rational::ZERO)
}

#[must_use]
pub fn ticks(t: f64, rate: f64) -> f64 {
    (t * rate + 1e-6).floor()
}

fn round_ties_even(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && r % 2.0 != 0.0 {
        r - x.signum()
    } else {
        r
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Rational {
    /// Cross-multiply in i128 — never in i64 (docs/impl/rational-time.md §2).
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let lhs = i128::from(self.num) * i128::from(other.den);
        let rhs = i128::from(other.num) * i128::from(self.den);
        lhs.cmp(&rhs)
    }
}

// Serialised as [num, den] per docs/10-FILE-FORMAT.md §1.1; deserialisation
// re-normalises through the constructor so invalid input cannot enter.
impl Serialize for Rational {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (self.num, self.den).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Rational {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (num, den) = <(i64, i64)>::deserialize(d)?;
        Self::new(num, den).map_err(serde::de::Error::custom)
    }
}

/// A span of time, shared across timebases. Non-negativity is by convention,
/// validated at model boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Duration(pub Rational);

macro_rules! timebase {
    ($(#[$doc:meta])* $T:ident) => {
        $(#[$doc])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash,
            Serialize, Deserialize,
        )]
        pub struct $T(pub Rational);

        impl $T {
            pub const ZERO: Self = Self(Rational::ZERO);

            pub fn add_dur(self, d: Duration) -> Result<Self, TimeError> {
                Ok(Self(self.0.checked_add(d.0)?))
            }
            pub fn sub_dur(self, d: Duration) -> Result<Self, TimeError> {
                Ok(Self(self.0.checked_sub(d.0)?))
            }
            pub fn delta(self, earlier: Self) -> Result<Duration, TimeError> {
                Ok(Duration(self.0.checked_sub(earlier.0)?))
            }
        }
    };
}

timebase!(
    /// Seconds within a media file or nested comp, before any retiming.
    SourceTime
);
timebase!(
    /// Seconds from the start of a clip within a Sequence layer.
    ClipTime
);
timebase!(
    /// Seconds from a layer's in point.
    LayerTime
);
timebase!(
    /// Seconds from the start of a composition.
    CompTime
);

/// Rational frame rate, e.g. 60000/1001.
///
/// Read through [`FrameRate::new`], so a file or a peer cannot hand over a
/// rate of nothing, which every frame count then divides by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RateAsWritten")]
pub struct FrameRate {
    num: u32,
    den: u32,
}

#[derive(Deserialize)]
struct RateAsWritten {
    num: u32,
    den: u32,
}

impl TryFrom<RateAsWritten> for FrameRate {
    type Error = TimeError;

    fn try_from(rate: RateAsWritten) -> Result<Self, TimeError> {
        Self::new(rate.num, rate.den)
    }
}

impl FrameRate {
    /// 25 fps, as a value that cannot fail to build.
    ///
    /// [`FrameRate::new`] is fallible because zero is not a rate, which leaves
    /// a caller that simply needs *a* rate — a fallback for a document whose
    /// own rate did not arrive — with nothing to fall back to and no way to
    /// prove `25/1` is valid without an `unwrap` the engine forbids (docs/14
    /// §4). This is that value.
    pub const FPS_25: Self = Self { num: 25, den: 1 };

    pub fn new(num: u32, den: u32) -> Result<Self, TimeError> {
        if num == 0 || den == 0 {
            return Err(TimeError::ZeroDenominator);
        }
        Ok(Self { num, den })
    }

    /// The rate's exact numerator and denominator, e.g. `(30000, 1001)`.
    ///
    /// Needed because a frame rate must cross a boundary as the exact pair, never
    /// as `fps()` — 29.97 is 30000/1001, and a round trip through a float does not
    /// give it back (docs/14 §2, rational time). Before these existed the bridge
    /// read the pair by serialising the whole struct to JSON, which worked only
    /// because the field names happened to match.
    pub fn num(self) -> u32 {
        self.num
    }

    pub fn den(self) -> u32 {
        self.den
    }

    pub fn fps(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// The exact rate behind a decimal frame rate.
    ///
    /// After Effects reports 23.976023976023978 for what is really 24000/1001, and
    /// a project that stored the decimal would drift a frame every twenty minutes.
    /// So a whole rate is recognised first, then an NTSC-family one (the decimal
    /// times 1001/1000 comes out whole), and anything else is kept to a
    /// thousandth — which covers the hand-typed rates AE also allows.
    pub fn from_decimal(fps: f64) -> Option<Self> {
        if !fps.is_finite() || fps <= 0.0 || fps > 10_000.0 {
            return None;
        }
        if (fps - fps.round()).abs() < 1e-9 {
            return Self::new(fps.round() as u32, 1).ok();
        }
        // The tolerance is loose (a thousandth of a frame) because the decimal
        // arrives rounded — a capture may say 29.97 rather than the full
        // 29.970029970029970. It is still far tighter than the gap to any whole
        // rate: 25 × 1.001 misses a whole number by 0.025, twenty-five times over.
        let ntsc = fps * 1.001;
        if (ntsc - ntsc.round()).abs() < 1e-3 && ntsc.round() >= 1.0 {
            return Self::new((ntsc.round() as u32).saturating_mul(1000), 1001).ok();
        }
        Self::new((fps * 1000.0).round() as u32, 1000).ok()
    }

    pub fn typed(fps: f64) -> f64 {
        match Self::from_decimal(fps) {
            Some(rate) if rate.den == 1001 => rate.fps(),
            _ => fps,
        }
    }

    pub fn frame_duration(self) -> Result<Duration, TimeError> {
        Ok(Duration(Rational::new(
            i64::from(self.den),
            i64::from(self.num),
        )?))
    }

    pub fn time_of_frame(self, n: i64) -> Result<CompTime, TimeError> {
        Ok(CompTime(Rational::from_i128(
            i128::from(n) * i128::from(self.den),
            i128::from(self.num),
        )?))
    }

    /// The frame containing time t (floor).
    pub fn frame_at(self, t: CompTime) -> i64 {
        let num = i128::from(t.0.num()) * i128::from(self.num);
        let den = i128::from(t.0.den()) * i128::from(self.den);
        i64::try_from(num.div_euclid(den)).unwrap_or(i64::MAX)
    }

    pub fn frame_from(self, t: CompTime) -> i64 {
        let frame = self.frame_at(t);
        let begun = self.time_of_frame(frame).is_ok_and(|at| at < t);
        frame + i64::from(begun)
    }

    /// The frame **nearest** time t, rather than the one containing it.
    ///
    /// In plain terms: a moment rarely lands exactly on a frame boundary, and
    /// there are two honest answers — the frame it is inside, and the frame it
    /// is closest to. [`Self::frame_at`] gives the first, which is what drawing
    /// a keyframe wants. This gives the second, which is what the **playhead**
    /// wants when the composition's rate changes under it: the moment
    /// it sits at has to be re-expressed on a grid that does not contain it,
    /// and always taking the frame before would drag the playhead earlier every
    /// time the rate was touched.
    ///
    /// `floor(t·rate + ½)`, done in integers, so 29.97's 1001/30000 boundaries
    /// round the way the arithmetic says rather than the way a float lands.
    pub fn nearest_frame_at(self, t: CompTime) -> i64 {
        let num = i128::from(t.0.num()) * i128::from(self.num) * 2
            + i128::from(t.0.den()) * i128::from(self.den);
        let den = i128::from(t.0.den()) * i128::from(self.den) * 2;
        i64::try_from(num.div_euclid(den)).unwrap_or(i64::MAX)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn rat(n: i64, d: i64) -> Rational {
        Rational::new(n, d).unwrap()
    }

    #[test]
    fn a_decimal_rate_is_the_rate_it_was_written_for() {
        let pair = |fps| FrameRate::from_decimal(fps).map(|r| (r.num(), r.den()));
        assert_eq!(pair(23.976), Some((24_000, 1001)));
        assert_eq!(pair(30_000.0 / 1001.0), Some((30_000, 1001)));
        for whole in [1, 25, 30, 999, 1000] {
            assert_eq!(pair(f64::from(whole)), Some((whole, 1)));
        }
    }

    #[test]
    fn normalisation_and_equality() {
        assert_eq!(rat(1, 2), rat(2, 4));
        assert_eq!(rat(-1, 2), rat(1, -2));
        assert_eq!(rat(0, 5), Rational::ZERO);
        assert_eq!(rat(0, -5).den(), 1);
        assert!(Rational::new(1, 0).is_err());
    }

    #[test]
    fn the_nearest_frame_rounds_rather_than_floors() {
        let at_60 = FrameRate::new(60, 1).unwrap();
        let at_24 = FrameRate::new(24, 1).unwrap();
        let one = at_60.time_of_frame(60).unwrap();
        assert_eq!(at_24.nearest_frame_at(one), 24);
        assert_eq!(at_24.nearest_frame_at(at_60.time_of_frame(61).unwrap()), 24);
        assert_eq!(at_24.nearest_frame_at(at_60.time_of_frame(62).unwrap()), 25);
        assert_eq!(at_24.frame_at(at_60.time_of_frame(62).unwrap()), 24);
        let ntsc = FrameRate::new(30000, 1001).unwrap();
        let half = CompTime(rat(1001, 60000));
        assert_eq!(ntsc.nearest_frame_at(half), 1);
        assert_eq!((ntsc.frame_at(half), ntsc.frame_from(half)), (0, 1));
        assert_eq!(ntsc.frame_from(ntsc.time_of_frame(7).unwrap()), 7);
        assert_eq!(at_24.nearest_frame_at(CompTime(rat(-1, 24))), -1);
        assert_eq!(at_24.nearest_frame_at(CompTime(rat(-1, 240))), 0);
    }

    #[test]
    fn overflow_chain_stays_tame() {
        let mut acc = Rational::ZERO;
        let pts = rat(1, 90000);
        let flick = rat(1, Rational::FLICK_DEN);
        for _ in 0..100_000 {
            acc = acc.checked_add(pts).unwrap();
            acc = acc.checked_add(flick).unwrap();
        }
        assert!(acc.den() <= Rational::FLICK_DEN);
    }

    proptest! {
        #[test]
        fn add_sub_round_trip(a in -1_000_000i64..1_000_000, b in 1i64..100_000,
                              c in -1_000_000i64..1_000_000, d in 1i64..100_000) {
            let x = rat(a, b);
            let y = rat(c, d);
            let back = x.checked_add(y).unwrap().checked_sub(y).unwrap();
            prop_assert_eq!(back, x);
        }

        #[test]
        fn canonical_after_every_op(a in -100_000i64..100_000, b in 1i64..10_000,
                                    c in -100_000i64..100_000, d in 1i64..10_000) {
            for r in [rat(a,b).checked_add(rat(c,d)).unwrap(),
                      rat(a,b).checked_mul(rat(c,d)).unwrap()] {
                prop_assert!(r.den() > 0);
                prop_assert_eq!(gcd_i128(r.num().into(), r.den().into()), if r.num()==0 {r.den().into()} else {1});
            }
        }

        #[test]
        fn ordering_matches_f64(a in -100_000i64..100_000, b in 1i64..10_000,
                                c in -100_000i64..100_000, d in 1i64..10_000) {
            let (x, y) = (rat(a,b), rat(c,d));
            if x.to_f64() < y.to_f64() - 1e-9 { prop_assert!(x < y); }
            if x.to_f64() > y.to_f64() + 1e-9 { prop_assert!(x > y); }
        }

        #[test]
        fn grid_round_trips_frames(n in 0i64..1_000_000) {
            let fr = FrameRate::new(60000, 1001).unwrap();
            let t = fr.time_of_frame(n).unwrap();
            let q = Rational::from_f64_on_grid(t.0.to_f64(), Rational::FLICK_DEN).unwrap();
            prop_assert_eq!(fr.frame_at(CompTime(q)), n);
        }
    }

    #[test]
    fn layer_time_is_exact_and_preserves_on_grid_times() {
        let t = rat(10, 30).to_f64();
        assert_ne!(t - rat(3, 30).to_f64(), rat(7, 30).to_f64());
        assert_eq!(layer_time(t, rat(3, 30)), rat(7, 30).to_f64());
        for (num, den) in [
            (24, 1),
            (25, 1),
            (30, 1),
            (50, 1),
            (60, 1),
            (120, 1),
            (24000, 1001),
            (30000, 1001),
            (60000, 1001),
        ] {
            let fr = FrameRate::new(num, den).unwrap();
            for f in 0..20_000 {
                let t = fr.time_of_frame(f).unwrap().0.to_f64();
                assert_eq!(layer_time(t, Rational::ZERO).to_bits(), t.to_bits());
                if den == 1 {
                    let t = f as f64 / fr.fps();
                    assert_eq!(layer_time(t, Rational::ZERO).to_bits(), t.to_bits());
                }
            }
        }
        let fr = FrameRate::new(30000, 1001).unwrap();
        let off = fr.time_of_frame(3).unwrap().0;
        for f in 0..2_000 {
            let before = layer_time(fr.time_of_frame(f).unwrap().0.to_f64(), Rational::ZERO);
            let after = layer_time(fr.time_of_frame(f + 3).unwrap().0.to_f64(), off);
            assert_eq!(before.to_bits(), after.to_bits());
        }
        assert!(layer_time(f64::NAN, rat(1, 2)).is_nan());
    }

    #[test]
    fn a_step_starts_on_the_frame_it_is_due() {
        for (fps, rate) in [(25, 25), (30, 30), (50, 25), (24, 12), (60, 12)] {
            let fr = FrameRate::new(fps, 1).unwrap();
            for frame in 0..20_000i64 {
                let t = fr.time_of_frame(frame).unwrap().0.to_f64();
                let due = frame * i64::from(rate) / i64::from(fps);
                assert_eq!(
                    ticks(t, f64::from(rate)),
                    due as f64,
                    "{fps} {rate} {frame}"
                );
            }
        }
    }
}
