use super::*;

impl ColourSpace {
    /// Whether this build can perform the transform **with no project in
    /// hand**. Every built-in space can; a config's space depends on the
    /// project's config, so it is asked about separately — see
    /// [`ExportSpec::check_with_colour`].
    pub fn is_available(&self) -> bool {
        !matches!(self, ColourSpace::Ocio(_))
    }

    #[must_use]
    pub fn ocio_name(&self) -> Option<&str> {
        match self {
            ColourSpace::Ocio(name) => Some(name),
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            ColourSpace::SrgbRec709 => "Rec. 709 (sRGB)".to_owned(),
            ColourSpace::Linear => "Linear".to_owned(),
            ColourSpace::Rec709 => "Rec. 709".to_owned(),
            ColourSpace::Rec2020 => "Rec. 2020".to_owned(),
            ColourSpace::DisplayP3 => "Display P3".to_owned(),
            ColourSpace::Ocio(name) => name.clone(),
        }
    }

    /// The stable name a stored preset and the seam carry. The default space
    /// is the empty string, so a preset written before the family existed
    /// still loads as itself; every other built-in has a short lower-case key
    /// that will not move when its user-facing label is reworded, and an OCIO
    /// space carries its own name from the config.
    pub fn stored_name(&self) -> String {
        match self {
            ColourSpace::SrgbRec709 => String::new(),
            ColourSpace::Linear => "linear".to_owned(),
            ColourSpace::Rec709 => "rec709".to_owned(),
            ColourSpace::Rec2020 => "rec2020".to_owned(),
            ColourSpace::DisplayP3 => "display-p3".to_owned(),
            ColourSpace::Ocio(name) => name.clone(),
        }
    }

    /// The inverse of [`Self::stored_name`]. An unrecognised name is an OCIO
    /// space — which `check` then refuses — rather than a silent fall back to
    /// the default: a file delivered in the wrong space is worse than an
    /// export that did not run.
    pub fn from_stored_name(name: &str) -> Self {
        match name {
            "" => ColourSpace::SrgbRec709,
            "linear" => ColourSpace::Linear,
            "rec709" => ColourSpace::Rec709,
            "rec2020" => ColourSpace::Rec2020,
            "display-p3" => ColourSpace::DisplayP3,
            other => ColourSpace::Ocio(other.to_owned()),
        }
    }

    pub fn tags(&self) -> lumit_media::encode::ColourTags {
        use lumit_media::encode::ColourTags;
        match self {
            ColourSpace::SrgbRec709 => ColourTags::Bt709,
            ColourSpace::Linear => ColourTags::Linear,
            ColourSpace::Rec709 => ColourTags::Bt709,
            ColourSpace::Rec2020 => ColourTags::Bt2020,
            ColourSpace::DisplayP3 => ColourTags::DisplayP3,
            // **Untagged, deliberately** (docs/impl/ocio.md §5.2). A
            // config's name has no reliable primaries or transfer metadata in
            // general — the config author may have composed anything — so a
            // file written through one carries no colour tag rather than a
            // guessed one. A player that finds no tag falls back to its own
            // sensible default; a player that finds a wrong tag confidently
            // shows the wrong colour, which is worse. The known ACES
            // display/view names that correspond exactly to a built-in tag may
            // reuse it one explicit table entry at a time; none does yet.
            ColourSpace::Ocio(_) => ColourTags::Unspecified,
        }
    }

    /// The per-pixel transform the pack stage applies, or `None` when the
    /// frame already *is* this space and nothing should touch it.
    pub fn transform(&self) -> Option<ColourTransform> {
        let (primaries, transfer) = match self {
            // The frame arrives in this space. No arithmetic at all — an
            // identity that ran anyway would still round twice.
            //
            // An OCIO space takes this arm for a different reason and it is the
            // load-bearing one: its transform ran on the graphics card, in the
            // same display blit the Viewer presents through (§5.2). A second
            // transform here would be a second implementation of one transform
            // in the delivery path, which is the exact structure the
            // preview-equals-export promise forbids.
            ColourSpace::SrgbRec709 | ColourSpace::Ocio(_) => return None,
            ColourSpace::Linear => (None, Transfer::Linear),
            ColourSpace::Rec709 => (None, Transfer::Bt709),
            ColourSpace::Rec2020 => (Some(REC2020_PRIMARIES), Transfer::Bt2020),
            ColourSpace::DisplayP3 => (Some(DISPLAY_P3_PRIMARIES), Transfer::Srgb),
        };
        Some(ColourTransform {
            matrix: primaries.map(|p| primaries_change(&REC709_PRIMARIES, &p)),
            transfer,
        })
    }
}

// ---------------------------------------------------------------------------
// The built-in colour transforms.
//
// In plain terms: a colour space is two things — which three lights the three
// numbers stand for (the *primaries*, given as CIE 1931 xy chromaticities plus
// a white point), and what curve turns a number into an amount of light (the
// *transfer function*). Converting between two spaces is therefore: undo the
// source curve to get linear light, change the primaries with a 3×3 matrix,
// then apply the destination curve. The matrix is derived from the published
// chromaticities rather than typed out, so there are no transcribed digits to
// get wrong, and `rec709_matrix_matches_the_published_one` checks the
// derivation against BT.709's own printed matrix.
// ---------------------------------------------------------------------------

type Primaries = [[f64; 2]; 4];

/// ITU-R BT.709-6, Table 1. Also IEC 61966-2-1's sRGB primaries — sRGB and
/// Rec.709 share them; only the transfer curve differs.
const REC709_PRIMARIES: Primaries = [
    [0.640, 0.330],
    [0.300, 0.600],
    [0.150, 0.060],
    [0.3127, 0.3290], // D65
];

/// ITU-R BT.2020-2, Table 1.
const REC2020_PRIMARIES: Primaries = [
    [0.708, 0.292],
    [0.170, 0.797],
    [0.131, 0.046],
    [0.3127, 0.3290], // D65
];

/// SMPTE EG 432-1 / RP 431-2 P3 primaries on a D65 white — "Display P3".
const DISPLAY_P3_PRIMARIES: Primaries = [
    [0.680, 0.320],
    [0.265, 0.690],
    [0.150, 0.060],
    [0.3127, 0.3290], // D65
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Transfer {
    Linear,
    /// IEC 61966-2-1 (sRGB).
    Srgb,
    /// ITU-R BT.709-6 §1.2 opto-electronic transfer function.
    Bt709,
    /// ITU-R BT.2020-2, Table 4.
    Bt2020,
}

impl Transfer {
    /// Linear light in 0..1 to an encoded code value in 0..1.
    pub(super) fn encode(self, v: f64) -> f64 {
        let v = v.clamp(0.0, 1.0);
        match self {
            Transfer::Linear => v,
            // IEC 61966-2-1: 12.92*L below the knee, 1.055*L^(1/2.4) — 0.055
            // above it.
            Transfer::Srgb => {
                if v <= 0.003_130_8 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1.0 / 2.4) - 0.055
                }
            }
            // BT.709-6 §1.2: 4.5*L below 0.018, 1.099*L^0.45 — 0.099 above.
            Transfer::Bt709 => {
                if v < 0.018 {
                    4.5 * v
                } else {
                    1.099 * v.powf(0.45) - 0.099
                }
            }
            // BT.2020-2 Table 4: the same shape with the constants carried to
            // the precision the ten- and twelve-bit systems need.
            Transfer::Bt2020 => {
                const A: f64 = 1.099_296_826_809_442;
                const B: f64 = 0.018_053_968_510_807;
                if v < B {
                    4.5 * v
                } else {
                    A * v.powf(0.45) - (A - 1.0)
                }
            }
        }
    }
}

/// Decode one sRGB code value (0..1) to linear light: IEC 61966-2-1's inverse,
/// in `f64`. [`lumit_core::pixels::srgb_decode`] is the `f32`/byte twin; the
/// export wants the wider type because a sixteen-bit frame has far more codes
/// than a byte does.
pub(super) fn srgb_to_linear(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The RGB→XYZ matrix for one set of primaries (SMPTE RP 177-1993 §3.3):
/// scale each primary's chromaticity vector so the three together sum to the
/// white point at Y = 1.
fn rgb_to_xyz(p: &Primaries) -> [[f64; 3]; 3] {
    let dir = |xy: [f64; 2]| [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]];
    let (r, g, b, w) = (dir(p[0]), dir(p[1]), dir(p[2]), dir(p[3]));
    let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let s = mul3(&invert3(&m), w);
    [
        [r[0] * s[0], g[0] * s[1], b[0] * s[2]],
        [r[1] * s[0], g[1] * s[1], b[1] * s[2]],
        [r[2] * s[0], g[2] * s[1], b[2] * s[2]],
    ]
}

/// The linear-light matrix taking RGB in `from`'s primaries to RGB in `to`'s:
/// through XYZ and back. Both are D65, so no chromatic adaptation is involved.
fn primaries_change(from: &Primaries, to: &Primaries) -> [[f64; 3]; 3] {
    let a = rgb_to_xyz(from);
    let b = invert3(&rgb_to_xyz(to));
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| b[i][k] * a[k][j]).sum();
        }
    }
    out
}

fn mul3(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// 3×3 inverse by the adjugate. A primaries matrix is never singular — three
/// distinct chromaticities are linearly independent — so a zero determinant
/// answers the identity rather than dividing by nothing.
fn invert3(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let c = |a: usize, b: usize, c2: usize, d: usize| m[a][b] * m[c2][d];
    let a00 = c(1, 1, 2, 2) - c(1, 2, 2, 1);
    let a01 = c(0, 2, 2, 1) - c(0, 1, 2, 2);
    let a02 = c(0, 1, 1, 2) - c(0, 2, 1, 1);
    let det = m[0][0] * a00 + m[1][0] * a01 + m[2][0] * a02;
    if det.abs() < f64::EPSILON {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let a10 = c(1, 2, 2, 0) - c(1, 0, 2, 2);
    let a11 = c(0, 0, 2, 2) - c(0, 2, 2, 0);
    let a12 = c(0, 2, 1, 0) - c(0, 0, 1, 2);
    let a20 = c(1, 0, 2, 1) - c(1, 1, 2, 0);
    let a21 = c(0, 1, 2, 0) - c(0, 0, 2, 1);
    let a22 = c(0, 0, 1, 1) - c(0, 1, 1, 0);
    [
        [a00 / det, a01 / det, a02 / det],
        [a10 / det, a11 / det, a12 / det],
        [a20 / det, a21 / det, a22 / det],
    ]
}

impl ColourTransform {
    /// One straight (un-multiplied) sRGB-encoded RGB triple in 0..1 to the
    /// destination space's encoded values, also in 0..1.
    #[must_use]
    pub fn apply(&self, rgb: [f64; 3]) -> [f64; 3] {
        let lin = [
            srgb_to_linear(rgb[0]),
            srgb_to_linear(rgb[1]),
            srgb_to_linear(rgb[2]),
        ];
        // A wider destination gamut cannot lose a colour; a narrower one can be
        // asked for one it has no mixture of, and the encode clamps — the
        // ordinary out-of-gamut answer for a display-referred file.
        let lin = match &self.matrix {
            Some(m) => mul3(m, lin),
            None => lin,
        };
        [
            self.transfer.encode(lin[0]),
            self.transfer.encode(lin[1]),
            self.transfer.encode(lin[2]),
        ]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// The derived Rec.709 RGB→XYZ matrix against the one BT.709 prints. The
    /// matrices are worked out from the published chromaticities rather than
    /// typed in, so this is the check that the derivation — and therefore
    /// every colour value below — is the standard's and not an invention.
    #[test]
    fn the_derived_primaries_matrices_match_the_published_ones() {
        let close = |got: [[f64; 3]; 3], want: [[f64; 3]; 3], tol: f64, what: &str| {
            for r in 0..3 {
                for c in 0..3 {
                    assert!(
                        (got[r][c] - want[r][c]).abs() < tol,
                        "{what}[{r}][{c}]: {} vs published {}",
                        got[r][c],
                        want[r][c]
                    );
                }
            }
        };
        // ITU-R BT.709-6, §1.4.1 (the four-figure matrix it prints).
        close(
            rgb_to_xyz(&REC709_PRIMARIES),
            [
                [0.4124, 0.3576, 0.1805],
                [0.2126, 0.7152, 0.0722],
                [0.0193, 0.1192, 0.9505],
            ],
            5e-4,
            "Rec.709 RGB→XYZ",
        );
        // ITU-R BT.2020-2.
        close(
            rgb_to_xyz(&REC2020_PRIMARIES),
            [
                [0.6370, 0.1446, 0.1689],
                [0.2627, 0.6780, 0.0593],
                [0.0000, 0.0281, 1.0610],
            ],
            5e-4,
            "Rec.2020 RGB→XYZ",
        );
        // SMPTE EG 432-1 P3-D65, as the ICC "Display P3" profile publishes it.
        close(
            rgb_to_xyz(&DISPLAY_P3_PRIMARIES),
            [
                [0.4866, 0.2657, 0.1982],
                [0.2290, 0.6917, 0.0793],
                [0.0000, 0.0451, 1.0439],
            ],
            5e-4,
            "Display P3 RGB→XYZ",
        );
        // And the composed 709→2020 matrix against ITU-R BT.2087-0's own.
        close(
            primaries_change(&REC709_PRIMARIES, &REC2020_PRIMARIES),
            [
                [0.6274, 0.3293, 0.0433],
                [0.0691, 0.9195, 0.0114],
                [0.0164, 0.0880, 0.8956],
            ],
            5e-4,
            "Rec.709→Rec.2020",
        );
    }

    #[test]
    fn each_colour_space_transforms_known_values() {
        assert!(ColourSpace::SrgbRec709.transform().is_none());
        assert!(ColourSpace::Ocio("x".into()).transform().is_none());

        // sRGB 0.5 is 0.2140 linear (IEC 61966-2-1: ((0.5+0.055)/1.055)^2.4).
        let lin = ColourSpace::Linear.transform().unwrap();
        let out = lin.apply([0.5, 0.5, 0.5]);
        for v in out {
            assert!((v - 0.214_041).abs() < 1e-5, "linear: {v}");
        }
        // The same light through BT.709's OETF: 1.099·0.214041^0.45 − 0.099.
        let r709 = ColourSpace::Rec709.transform().unwrap();
        for v in r709.apply([0.5, 0.5, 0.5]) {
            assert!((v - 0.450_189).abs() < 1e-5, "rec709: {v}");
        }

        // White and black survive every space: the primaries matrices take
        // D65 white to D65 white by construction, which is the whole point of
        // the scaling step in `rgb_to_xyz`.
        for space in BUILT_IN_COLOUR_SPACES {
            let Some(t) = space.transform() else { continue };
            for v in t.apply([1.0, 1.0, 1.0]) {
                assert!((v - 1.0).abs() < 1e-6, "{} moved white", space.label());
            }
            for v in t.apply([0.0, 0.0, 0.0]) {
                assert!(v.abs() < 1e-9, "{} moved black", space.label());
            }
            let g = t.apply([0.5, 0.5, 0.5]);
            assert!(
                (g[0] - g[1]).abs() < 1e-9 && (g[1] - g[2]).abs() < 1e-9,
                "{} tinted a neutral: {g:?}",
                space.label()
            );
        }

        // Saturated Rec.709 red is inside Rec.2020's gamut, so it becomes a
        // *less* saturated 2020 triple — some green and blue appear, and the
        // red drops. (BT.2087's first column: 0.6274, 0.0691, 0.0164.)
        let r2020 = ColourSpace::Rec2020.transform().unwrap();
        let red = r2020.apply([1.0, 0.0, 0.0]);
        assert!(red[0] < 1.0 && red[0] > 0.75, "2020 red: {red:?}");
        assert!(red[1] > 0.0 && red[1] < red[0], "2020 red: {red:?}");
        assert!(red[2] > 0.0 && red[2] < red[1], "2020 red: {red:?}");

        // Display P3 is wider than 709 but narrower than 2020, so the same
        // red lands between the two.
        let p3 = ColourSpace::DisplayP3.transform().unwrap();
        let p3_red = p3.apply([1.0, 0.0, 0.0]);
        assert!(
            p3_red[0] > red[0],
            "P3 is narrower than 2020, so 709 red should stay redder in it: {p3_red:?} vs {red:?}"
        );
        assert!(p3_red[0] < 1.0, "P3 red: {p3_red:?}");

        assert_eq!(r2020.apply([0.3, 0.6, 0.9]), r2020.apply([0.3, 0.6, 0.9]));
    }
}
