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
pub(super) fn rgb_to_xyz(p: &Primaries) -> [[f64; 3]; 3] {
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
pub(super) fn primaries_change(from: &Primaries, to: &Primaries) -> [[f64; 3]; 3] {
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

pub(super) fn mul3(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// 3×3 inverse by the adjugate. A primaries matrix is never singular — three
/// distinct chromaticities are linearly independent — so a zero determinant
/// answers the identity rather than dividing by nothing.
pub(super) fn invert3(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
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
