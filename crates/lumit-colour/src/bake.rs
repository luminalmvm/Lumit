//! The bake: turning a resolved chain into one small table both the Viewer and
//! the export sample.
//!
//! In plain terms: a chain of logarithms and matrices is far too slow to run on
//! every pixel of every frame, so it is run **once**, on the processor, over a
//! grid of sample colours, and the answers are kept. That table of answers is
//! the *artefact*, and it comes in two shapes:
//!
//! - **Factorised** — when every step in the chain treats red, green and blue
//!   separately (curves) or is a matrix, the artefact is just those: a sampled
//!   curve, a matrix, another curve if the chain asks for one. Camera input
//!   transforms — a transfer curve then a primaries matrix — are this shape by
//!   construction. The curve is not sampled evenly across 0–1: it is sampled
//!   across the **shaper's own signed range**, so the negatives wide-gamut
//!   working carries and the highlights above 1 land on real samples, densely
//!   near black and sparsely out in the tail. That is what lets one table
//!   answer a question the graphics card can also answer, with the same
//!   arithmetic, off the end of the ordinary range (§5.1, §5.4).
//! - **Shaper + cube** — for everything else. Scene-linear light has no top end,
//!   so it is first squeezed into 0–1 by a **shaper** (a logarithmic squash, so
//!   the dark end gets as many samples as the bright end), and then a 65×65×65
//!   cube holds the answers. The cost is stated honestly in docs/impl/ocio.md
//!   §5.4: what the shaper cannot reach, the cube clamps.
//!
//! Choosing between them is mechanical, not clever: factorise when every step
//! allows it, otherwise bake the cube.

use crate::error::{ColourError, Result};
use crate::matrix::{self, Matrix34};
use crate::op::{Chain, Op};
use crate::sample::{Cube, Curve};

/// Sample count for a factorised curve stage. **Odd on purpose**: the signed
/// shaper puts linear zero at exactly 0.5, so an odd count puts a grid sample
/// there rather than interpolating across it — and black is the one value a
/// display transform must not smear. `16384 + 1`, so WP3's upload wraps it
/// into rows of 1024 with a shift and a mask rather than a division.
pub const CURVE_SAMPLES: usize = 16_385;

/// The shaper a factorised curve stage is sampled through — **not** the
/// config's own `allocation` variables.
///
/// Those state where a *cube's* three axes should sit, and are chosen for a
/// grid of 65 points that has to spend them wisely. A curve has 16385 to spend
/// on one axis, so it can simply cover everything the working format can hold:
/// fp16 tops out at 65504, hence a ceiling of 2^16, and a floor of 2^-8 that
/// still leaves the first stop of black densely sampled. Both signs, so the
/// negatives a wider gamut leaves behind in Rec.709 working (§2.1) are
/// answered rather than clamped.
pub const CURVE_SHAPER: Shaper = Shaper::Lg2 {
    min_log2: -8.0,
    max_log2: 16.0,
    offset: 0.003_906_25,
};

/// Edge length of a baked cube. 65³ × 4 × f32 ≈ 4.4 MiB on the GPU (§5.3).
pub const CUBE_SIZE: usize = 65;

/// The domain a factorised curve stage's table is indexed over: shaper space,
/// signed, so 0.5 is linear zero. See [`Shaper::forward_signed`].
pub const CURVE_DOMAIN: [f32; 2] = [0.0, 1.0];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shaper {
    /// The lg2 allocation: `y = (log2(x + offset) − min) / (max − min)`.
    Lg2 {
        min_log2: f32,
        max_log2: f32,
        offset: f32,
    },
    Uniform {
        min: f32,
        max: f32,
    },
}

impl Shaper {
    /// The default when a config says nothing: `offset = 2⁻⁸`, ceiling `2⁵`,
    /// which covers linear 0 → 32 with log-even grid spacing (§5.1).
    pub const DEFAULT: Shaper = Shaper::Lg2 {
        min_log2: -8.0,
        max_log2: 5.0,
        offset: 0.003_906_25,
    };

    #[must_use]
    pub fn forward(&self, x: f32) -> f32 {
        let y = match *self {
            Shaper::Lg2 {
                min_log2,
                max_log2,
                offset,
            } => {
                let span = max_log2 - min_log2;
                if span == 0.0 {
                    0.0
                } else {
                    ((x + offset).max(f32::MIN_POSITIVE).log2() - min_log2) / span
                }
            }
            Shaper::Uniform { min, max } => {
                let span = max - min;
                if span == 0.0 {
                    0.0
                } else {
                    (x - min) / span
                }
            }
        };
        if y.is_nan() {
            0.0
        } else {
            y.clamp(0.0, 1.0)
        }
    }

    /// The same squeeze, mirrored about zero: `[-2^max, 2^max]` onto `[0, 1]`
    /// with linear zero at exactly 0.5.
    ///
    /// In plain terms: [`Shaper::forward`] throws away everything below zero,
    /// which is fine for a cube's three axes (§5.4 states that cost) but not
    /// for a factorised curve, whose whole reason to exist is answering
    /// honestly off the end of the ordinary range — the negatives a wider
    /// gamut leaves behind in a Rec.709 working space, and the highlights
    /// above 1. Folding the map about zero costs one grid sample and buys the
    /// negative side at the same density as the positive one.
    ///
    /// This is the map the graphics card runs too. It has to be: the tail
    /// cannot be "evaluate the original steps" on one side and a table on the
    /// other, or the Viewer and the export stop agreeing where it matters most
    /// (docs/impl/ocio.md §5.1).
    #[must_use]
    pub fn forward_signed(&self, x: f32) -> f32 {
        if x.is_nan() {
            0.5
        } else if x >= 0.0 {
            0.5 + 0.5 * self.forward(x)
        } else {
            0.5 - 0.5 * self.forward(-x)
        }
    }

    #[must_use]
    pub fn inverse_signed(&self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.5 } else { t.clamp(0.0, 1.0) };
        if t >= 0.5 {
            self.inverse((t - 0.5) * 2.0)
        } else {
            -self.inverse((0.5 - t) * 2.0)
        }
    }

    #[must_use]
    pub fn inverse(&self, y: f32) -> f32 {
        let y = if y.is_nan() { 0.0 } else { y.clamp(0.0, 1.0) };
        match *self {
            Shaper::Lg2 {
                min_log2,
                max_log2,
                offset,
            } => (y * (max_log2 - min_log2) + min_log2).exp2() - offset,
            Shaper::Uniform { min, max } => min + y * (max - min),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Curve(CurveStage),
    Matrix(Matrix34),
}

/// A sampled per-channel curve, indexed through the signed shaper that decided
/// where its samples went.
///
/// The pair is the whole point. Sampling evenly across 0–1 and evaluating the
/// original steps beyond it would be exact on the processor and impossible on
/// the graphics card — the card would have to re-implement every logarithm and
/// power in the chain, and agree with Rust to the last bit. Sampling across
/// the shaper's signed range instead makes the tail a table lookup like
/// everything else, so both sides run the same two lines and preview equals
/// export off the end of the range as well as inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct CurveStage {
    /// Indexed over `[0, 1]` in **shaper space**, not in linear light.
    pub table: Curve,
    pub shaper: Shaper,
}

impl CurveStage {
    #[must_use]
    pub fn eval(&self, rgb: [f32; 3]) -> [f32; 3] {
        self.table.sample([
            self.shaper.forward_signed(rgb[0]),
            self.shaper.forward_signed(rgb[1]),
            self.shaper.forward_signed(rgb[2]),
        ])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Artefact {
    Factorised { stages: Vec<Stage> },
    ShaperCube { shaper: Shaper, cube: Cube },
}

impl Artefact {
    /// The factorised form as the fixed `curve → matrix → curve` shape the
    /// render passes execute, or `None` for the cube form.
    ///
    /// A chain could in principle factorise into any alternation of curves and
    /// matrices; every real one is at most this. [`bake`] guarantees the shape
    /// by falling back to the cube when a chain would exceed it, so the shader
    /// has three fixed slots rather than a loop over a variable-length list —
    /// and, more to the point, so the choice is made **once**, in the bake,
    /// where the processor and the graphics card both read it.
    #[must_use]
    pub fn fixed_shape(&self) -> Option<(Option<&CurveStage>, Matrix34, Option<&CurveStage>)> {
        let Artefact::Factorised { stages } = self else {
            return None;
        };
        match stages.as_slice() {
            [] => Some((None, matrix::IDENTITY, None)),
            [Stage::Curve(a)] => Some((Some(a), matrix::IDENTITY, None)),
            [Stage::Matrix(m)] => Some((None, *m, None)),
            [Stage::Curve(a), Stage::Matrix(m)] => Some((Some(a), *m, None)),
            [Stage::Matrix(m), Stage::Curve(b)] => Some((None, *m, Some(b))),
            [Stage::Curve(a), Stage::Matrix(m), Stage::Curve(b)] => Some((Some(a), *m, Some(b))),
            _ => None,
        }
    }

    /// The CPU sampler: what the Viewer and the export must both agree with
    /// (docs/08 §1.6's oracle, and this crate's conformance engine).
    #[must_use]
    pub fn eval(&self, rgb: [f32; 3]) -> [f32; 3] {
        match self {
            Artefact::Factorised { stages } => stages.iter().fold(rgb, |c, s| match s {
                Stage::Curve(cs) => cs.eval(c),
                Stage::Matrix(m) => matrix::apply(m, c),
            }),
            Artefact::ShaperCube { shaper, cube } => {
                let shaped = [
                    shaper.forward(rgb[0]),
                    shaper.forward(rgb[1]),
                    shaper.forward(rgb[2]),
                ];
                cube.sample(shaped)
            }
        }
    }
}

pub fn bake(chain: &Chain, shaper: Shaper) -> Result<Artefact> {
    if chain.is_factorable() {
        let factorised = factorise(chain)?;
        // A chain that factorises into more than curve-matrix-curve takes the
        // cube instead: the cube is always available and always correct, and
        // one shape the render passes can execute beats a second shape they
        // would have to loop over.
        if factorised.fixed_shape().is_some() {
            return Ok(factorised);
        }
    }
    bake_cube(chain, table_domain(chain).unwrap_or(shaper))
}

fn table_domain(chain: &Chain) -> Option<Shaper> {
    let Some(Op::Lut3d { cube }) = chain.ops.first() else {
        return None;
    };
    let min = cube.domain_min.into_iter().fold(f32::INFINITY, f32::min);
    let max = cube
        .domain_max
        .into_iter()
        .fold(f32::NEG_INFINITY, f32::max);
    (min < max).then_some(Shaper::Uniform { min, max })
}

pub fn factorise(chain: &Chain) -> Result<Artefact> {
    let mut stages: Vec<Stage> = Vec::new();
    let mut pending: Vec<Op> = Vec::new();

    let flush = |pending: &mut Vec<Op>, stages: &mut Vec<Stage>| -> Result<()> {
        if pending.is_empty() {
            return Ok(());
        }
        let ops = std::mem::take(pending);
        let last = CURVE_SAMPLES - 1;
        let mut data = Vec::with_capacity(CURVE_SAMPLES);
        for i in 0..CURVE_SAMPLES {
            let x = CURVE_SHAPER.inverse_signed(i as f32 / last as f32);
            data.push(ops.iter().fold([x; 3], |c, op| op.eval(c)));
        }
        let table = Curve::new("a baked curve", CURVE_DOMAIN, data)?;
        stages.push(Stage::Curve(CurveStage {
            table,
            shaper: CURVE_SHAPER,
        }));
        Ok(())
    };

    for op in &chain.ops {
        match op {
            Op::Matrix(m) => {
                flush(&mut pending, &mut stages)?;
                match stages.last_mut() {
                    Some(Stage::Matrix(prev)) => *prev = matrix::concat(prev, m),
                    _ => stages.push(Stage::Matrix(*m)),
                }
            }
            other if other.is_channel_independent() => pending.push(other.clone()),
            other => {
                return Err(ColourError::UnsupportedTransform {
                    name: other.name().to_string(),
                })
            }
        }
    }
    flush(&mut pending, &mut stages)?;
    Ok(Artefact::Factorised { stages })
}

pub fn bake_cube(chain: &Chain, shaper: Shaper) -> Result<Artefact> {
    let last = (CUBE_SIZE - 1) as f32;
    let mut data = Vec::with_capacity(CUBE_SIZE * CUBE_SIZE * CUBE_SIZE);
    // Red fastest, as everywhere else in Lumit (docs/impl/lut.md §1).
    for b in 0..CUBE_SIZE {
        let lb = shaper.inverse(b as f32 / last);
        for g in 0..CUBE_SIZE {
            let lg = shaper.inverse(g as f32 / last);
            for r in 0..CUBE_SIZE {
                let lr = shaper.inverse(r as f32 / last);
                data.push(chain.eval([lr, lg, lb]));
            }
        }
    }
    let cube = Cube::new("a baked cube", CUBE_SIZE, [0.0; 3], [1.0; 3], data)?;
    Ok(Artefact::ShaperCube { shaper, cube })
}

/// `vendored/README.md` has the format.
const ARTEFACT_HEADER: &str = "lumit-colour artefact 2";

const CUBE_BYTES: usize = CUBE_SIZE * CUBE_SIZE * CUBE_SIZE * 12;

/// A baked artefact plus where it came from — the provenance docs/impl/ocio.md
/// §4.1 requires of every vendored reference bake (library version, generation
/// script), carried in the file rather than in someone's memory.
#[derive(Debug, Clone, PartialEq)]
pub struct VendoredArtefact {
    pub provenance: Vec<String>,
    pub artefact: Artefact,
}

impl VendoredArtefact {
    pub fn from_bytes(what: &str, file: &[u8]) -> Result<Self> {
        let bad = |reason: String| ColourError::Parse {
            what: what.to_string(),
            reason,
        };
        let mut rest = file;
        let mut line = || {
            let end = rest.iter().position(|b| *b == b'\n')?;
            let text = std::str::from_utf8(rest.get(..end)?).ok()?;
            rest = rest.get(end + 1..)?;
            Some(text)
        };
        if line() != Some(ARTEFACT_HEADER) {
            return Err(bad(format!(
                "expected {ARTEFACT_HEADER:?} on the first line"
            )));
        }
        let mut provenance = Vec::new();
        let mut shaper = None;
        let mut size = None;
        loop {
            let text = line().ok_or_else(|| bad("the file is cut short".to_string()))?;
            if text == "data" {
                break;
            }
            if let Some(note) = text.strip_prefix('#') {
                provenance.push(note.trim().to_string());
                continue;
            }
            let words: Vec<&str> = text.split_whitespace().collect();
            let number = |t: &str| {
                t.parse::<f32>()
                    .map_err(|_| bad(format!("could not read the line {text:?}")))
            };
            match words.as_slice() {
                ["shaper", "lg2", min, max, offset] => {
                    shaper = Some(Shaper::Lg2 {
                        min_log2: number(min)?,
                        max_log2: number(max)?,
                        offset: number(offset)?,
                    });
                }
                ["cube", n] => size = n.parse::<usize>().ok(),
                _ => return Err(bad(format!("could not read the line {text:?}"))),
            }
        }
        let (Some(shaper), Some(CUBE_SIZE)) = (shaper, size) else {
            return Err(bad(format!(
                "the file states no shaper or no {CUBE_SIZE}-point cube"
            )));
        };
        if rest.len() != CUBE_BYTES + 8 {
            return Err(bad(format!(
                "expected {} bytes of samples but found {}",
                CUBE_BYTES + 8,
                rest.len()
            )));
        }
        let (samples, _) = rest.split_at(CUBE_BYTES);
        let (body, sum) = file.split_at(file.len() - 8);
        if checksum(body).to_le_bytes() != sum {
            return Err(bad("the file is damaged".to_string()));
        }
        let cube = Cube::new(
            what,
            CUBE_SIZE,
            [0.0; 3],
            [1.0; 3],
            cube_from_bytes(samples),
        )?;
        Ok(Self {
            provenance,
            artefact: Artefact::ShaperCube { shaper, cube },
        })
    }
}

/// FNV-1a, 64 bit.
pub(crate) fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, b| {
        (sum ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Undoes `encode` in `vendored/bake.py`, bit for bit. The lowest byte of
/// every number comes first: all of red's, then green's, then blue's.
fn cube_from_bytes(bytes: &[u8]) -> Vec<[f32; 3]> {
    let points = CUBE_SIZE * CUBE_SIZE * CUBE_SIZE;
    let mut data = vec![[0.0_f32; 3]; points];
    let mut channel = vec![0_u32; points];
    for c in 0..3 {
        channel.fill(0);
        for (plane, all) in bytes.chunks_exact(points * 3).enumerate() {
            let own = all.iter().skip(c * points);
            for (value, byte) in channel.iter_mut().zip(own) {
                *value |= u32::from(*byte) << (8 * plane);
            }
        }
        // The lowest bit holds the difference's sign.
        for value in &mut channel {
            *value = (*value >> 1) ^ (*value & 1).wrapping_neg();
        }
        for step in [1, CUBE_SIZE, CUBE_SIZE * CUBE_SIZE] {
            for block in channel.chunks_exact_mut(step * CUBE_SIZE) {
                for i in step..block.len() {
                    block[i] = block[i].wrapping_add(block[i - step]);
                }
            }
        }
        // `encode` numbered the bits in the same order as the numbers.
        for (sample, value) in data.iter_mut().zip(&channel) {
            sample[c] = f32::from_bits(if value >> 31 == 1 {
                value & 0x7fff_ffff
            } else {
                !value
            });
        }
    }
    data
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::op::{CdlParams, Direction};

    /// §5.4's factorised bound, which is stated **relative**: the curve is now
    /// sampled across the shaper's whole signed range rather than across 0–1,
    /// so a sample out at 27 is as far from its neighbour, proportionally, as
    /// one at 0.27 — and an absolute bound would be measuring the range, not
    /// the error.
    fn close_relative(a: [f32; 3], b: [f32; 3], tol: f32) -> bool {
        a.iter()
            .zip(b)
            .all(|(x, y)| (x - y).abs() <= tol * y.abs().max(1.0))
    }

    fn srgb_chain() -> Chain {
        Chain::new(vec![
            Op::MonCurve {
                gamma: [2.4; 3],
                offset: [0.055; 3],
                dir: Direction::Forward,
            },
            Op::Matrix([
                1.1, -0.05, -0.05, 0.0, -0.02, 1.03, -0.01, 0.0, 0.0, -0.1, 1.1, 0.0,
            ]),
        ])
    }

    #[test]
    fn the_factorised_bake_still_answers_outside_its_sampled_range() {
        // The seam WP1 left open, closed: outside 0–1 the artefact is still a
        // table lookup, at the same stated bound, so the graphics card can run
        // exactly what the processor runs.
        //
        // A **dense** sweep of the whole signed range rather than a handful of
        // hand-picked points, because four points cannot measure a sampling
        // bound — they can only fail to notice it. And the two stages are
        // measured apart, which is the honest way to read §5.4's number:
        //
        //  - the CURVE's own error is what "≤ 1e-5 relative at 16385 points"
        //    is a statement about, and it holds with room (measured 7.3e-6,
        //    worst around x = 20 where the log grid is coarsest);
        //  - the CHAIN's error is that, amplified by the matrix, which mixes
        //    three independently-wrong channels and whose row gains sum above
        //    one. Measured 1.9e-5 around x = 25 for this matrix. That is not a
        //    second bound on the sampling; it is the first one times a gain,
        //    and a chain with a hotter matrix would show more.
        let curve_only = Chain::new(vec![Op::MonCurve {
            gamma: [2.4; 3],
            offset: [0.055; 3],
            dir: Direction::Forward,
        }]);
        let baked_curve = bake(&curve_only, Shaper::DEFAULT).expect("bakes");
        let chain = srgb_chain();
        let baked = bake(&chain, Shaper::DEFAULT).expect("bakes");
        // ±32 is the default shaper's own reach; beyond it the table clamps by
        // design (§5.4), which is a different claim and not this one.
        for i in -3200..=3200 {
            let x = i as f32 / 100.0;
            let neutral = [x; 3];
            assert!(
                close_relative(baked_curve.eval(neutral), curve_only.eval(neutral), 1e-5),
                "the curve stage at {x}: {:?} vs {:?}",
                baked_curve.eval(neutral),
                curve_only.eval(neutral)
            );
            let c = [x, x * 0.7, x * 0.3];
            assert!(
                close_relative(baked.eval(c), chain.eval(c), 3e-5),
                "the whole chain at {c:?}: {:?} vs {:?}",
                baked.eval(c),
                chain.eval(c)
            );
        }
    }

    #[test]
    fn linear_zero_lands_on_a_grid_sample_rather_than_between_two() {
        assert_eq!(CURVE_SAMPLES % 2, 1);
        assert_eq!(CURVE_SHAPER.forward_signed(0.0), 0.5);
        let index = 0.5 * (CURVE_SAMPLES - 1) as f32;
        assert_eq!(index, index.floor(), "zero must be a grid point");

        let chain = srgb_chain();
        let baked = bake(&chain, Shaper::DEFAULT).expect("bakes");
        assert_eq!(baked.eval([0.0; 3]), chain.eval([0.0; 3]));
    }

    #[test]
    fn a_chain_that_will_not_fit_the_fixed_shape_takes_the_cube_instead() {
        let curve = Op::Exponent {
            exp: [2.0; 3],
            dir: Direction::Forward,
        };
        let m = Op::Matrix([
            1.1, -0.05, -0.05, 0.0, -0.02, 1.03, -0.01, 0.0, 0.0, -0.1, 1.1, 0.0,
        ]);
        let chain = Chain::new(vec![curve.clone(), m.clone(), curve, m]);
        assert!(chain.is_factorable());
        let baked = bake(&chain, Shaper::DEFAULT).expect("bakes");
        assert!(
            matches!(baked, Artefact::ShaperCube { .. }),
            "expected the cube form, got {baked:?}"
        );
        let fitted = bake(&srgb_chain(), Shaper::DEFAULT).expect("bakes");
        let (pre, _, post) = fitted.fixed_shape().expect("fits");
        assert!(pre.is_some() && post.is_none());
    }

    fn mixing_chain() -> Chain {
        Chain::new(vec![Op::Cdl {
            params: CdlParams {
                slope: [1.1, 0.95, 1.02],
                saturation: 1.3,
                clamp: false,
                ..CdlParams::default()
            },
            dir: Direction::Forward,
        }])
    }

    fn view_chain() -> Chain {
        let n = 4096;
        let tone: Vec<[f32; 3]> = (0..n)
            .map(|i| {
                let x = 32.0 * i as f32 / (n - 1) as f32;
                [x / (x + 1.0); 3]
            })
            .collect();
        Chain::new(vec![
            Op::Matrix([
                1.1, -0.08, -0.02, 0.0, -0.05, 1.09, -0.04, 0.0, -0.01, -0.1, 1.11, 0.0,
            ]),
            Op::Lut1d {
                curve: Curve::new("a tone curve", [0.0, 32.0], tone).expect("well-formed"),
                dir: Direction::Forward,
            },
            Op::MonCurve {
                gamma: [2.4; 3],
                offset: [0.055; 3],
                dir: Direction::Inverse,
            },
        ])
    }

    fn worst_error(
        chain: &Chain,
        baked: &Artefact,
        colours: impl Iterator<Item = [f32; 3]>,
    ) -> f32 {
        let mut worst = 0.0_f32;
        for c in colours {
            let (got, want) = (baked.eval(c), chain.eval(c));
            for k in 0..3 {
                worst = worst.max((got[k] - want[k]).abs());
            }
        }
        worst
    }

    #[test]
    fn the_cube_bake_matches_exact_evaluation_in_domain() {
        // §5.4's shaper + cube bound: ≤ 2e-3 on display-encoded output, over
        // scene-linear inputs inside the shaper's domain — neutrals and the
        // ordinary colours a picture is mostly made of.
        let chain = view_chain();
        let baked = bake_cube(&chain, Shaper::DEFAULT).expect("bakes");
        let neutrals = (0..=200).map(|i| {
            let x = 32.0 * i as f32 / 200.0;
            [x, x, x]
        });
        let mild = (0..=200).map(|i| {
            let x = 32.0 * i as f32 / 200.0;
            [x, x * 0.8, x * 0.6]
        });
        // Measured: 1.6e-4 on the neutrals and 2.9e-4 on the mild ramp, an
        // order of magnitude inside the stated bound.
        let worst = worst_error(&chain, &baked, neutrals.chain(mild));
        assert!(worst <= 2e-3, "worst display-encoded error was {worst}");
    }

    #[test]
    fn a_camera_table_keeps_its_own_accuracy() {
        let n = 33;
        let light = |code: usize| (code as f32 / 32.0 * 11.0 - 6.5).exp2();
        let data = (0..n * n * n)
            .map(|i| [light(i % n), light(i / n % n), light(i / n / n)])
            .collect();
        let cube = Cube::new("a camera table", n, [0.0; 3], [1.0; 3], data).expect("well-formed");
        let chain = Chain::new(vec![Op::Lut3d { cube }]);
        let baked = bake(&chain, Shaper::DEFAULT).expect("bakes");
        for i in 0..=400 {
            let x = i as f32 / 400.0;
            let c = [x, x * 0.9, x * 0.8];
            assert!(
                close_relative(baked.eval(c), chain.eval(c), 1e-4),
                "{c:?}: {:?} vs {:?}",
                baked.eval(c),
                chain.eval(c)
            );
        }
    }

    #[test]
    fn baking_twice_gives_the_same_bytes() {
        let chain = mixing_chain();
        let a = bake(&chain, Shaper::DEFAULT).expect("bakes");
        let b = bake(&chain, Shaper::DEFAULT).expect("bakes");
        assert!(a == b, "two bakes of one chain differed");
        let f1 = bake(&srgb_chain(), Shaper::DEFAULT).expect("bakes");
        let f2 = bake(&srgb_chain(), Shaper::DEFAULT).expect("bakes");
        assert!(f1 == f2, "two factorised bakes of one chain differed");
    }

    #[test]
    fn a_damaged_or_old_vendored_file_is_refused() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/vendored/ACES-LMT - ACES 1.3 Reference Gamut Compression.artefact"
        );
        let file = std::fs::read(path).expect("reads");
        let read = |bytes: &[u8]| VendoredArtefact::from_bytes("a table", bytes);
        let refused = |bytes: &[u8]| read(bytes).expect_err("refused").to_string();
        assert!(read(&file).is_ok());

        let data = file.len() - CUBE_BYTES - 8;
        for at in [data, data + CUBE_BYTES / 2, file.len() - 1] {
            let mut hurt = file.clone();
            hurt[at] ^= 1;
            assert!(refused(&hurt).contains("damaged"), "byte {at}");
        }
        let header = std::str::from_utf8(&file[..data]).expect("text");
        let swap = |from: &str, to: &str| {
            assert!(header.contains(from));
            [header.replace(from, to).as_bytes(), &file[data..]].concat()
        };
        assert!(refused(&swap("lg2 -8", "lg2 -7")).contains("damaged"));
        assert!(refused(&swap("lg2 -8", "lg2 x")).contains("shaper lg2 x"));
        assert!(refused(&swap("cube 65", "cube 4000000000")).contains("65-point"));
        assert!(refused(&swap("artefact 2", "artefact 1")).contains("first line"));

        for keep in [0, 10, data - 6, data, data + 100, file.len() - 1] {
            read(&file[..keep]).expect_err("cut short");
        }
        read(&[&file[..], &[0]].concat()).expect_err("too long");
        let text =
            "lumit-colour artefact 1\n# style: x\nshaper lg2 -8 5 0.00390625\ncube 65\n0 0 0\n";
        assert!(refused(text.as_bytes()).contains("first line"));
    }
}
