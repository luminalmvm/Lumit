use std::io::{Read, Seek};

use lumit_ingress::{Budget, Limits};

use super::{PsdLayer, Reader, Rect, Section, LIMITS};
use crate::MediaError;

#[derive(Debug, Clone, Copy)]
pub(super) struct Mask {
    pub(super) rect: Rect,
    /// What the mask is outside its own rectangle: 0 or 255.
    pub(super) default: u8,
    pub(super) disabled: bool,
    /// Photoshop drew this from the layer's vector mask.
    pub(super) rendered: bool,
    pub(super) own: Softness,
    pub(super) vector: Softness,
    pub(super) channel: i16,
    painted: Option<(Rect, u8, bool)>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Softness {
    pub(super) density: u8,
    pub(super) feather: f64,
}

impl Default for Softness {
    fn default() -> Self {
        Self {
            density: 255,
            feather: 0.0,
        }
    }
}

impl Mask {
    pub(super) fn read<R: Read + Seek>(r: &mut Reader<R>, end: u64) -> Result<Self, MediaError> {
        let rect = r.rect()?;
        let default = r.u8()?;
        let flags = r.u8()?;
        let painted = if r.pos()? + 18 <= end {
            let (flags, default) = (r.u8()?, r.u8()?);
            Some((r.rect()?, default, flags & 0x02 != 0))
        } else {
            None
        };
        let (own, vector) = soft(r, flags, end).unwrap_or_default();
        Ok(Self {
            rect,
            default,
            disabled: flags & 0x02 != 0,
            rendered: flags & 0x08 != 0,
            own,
            vector,
            channel: -2,
            painted,
        })
    }

    pub(super) fn undraw(&mut self, kept: bool) {
        self.rendered = false;
        match self.painted.filter(|_| kept) {
            Some((rect, default, disabled)) => {
                (self.rect, self.default, self.disabled) = (rect, default, disabled);
                self.channel = -3;
            }
            None => self.disabled = true,
        }
    }
}

fn soft<R: Read + Seek>(
    r: &mut Reader<R>,
    flags: u8,
    end: u64,
) -> Result<(Softness, Softness), MediaError> {
    if flags & 0x10 == 0 {
        return Ok(Default::default());
    }
    let params = r.u8()?;
    let mut read = |density: u8, feather: u8| -> Result<Softness, MediaError> {
        Ok(Softness {
            density: if params & density != 0 { r.u8()? } else { 255 },
            feather: if params & feather != 0 {
                f64::from_be_bytes(r.array()?)
            } else {
                0.0
            },
        })
    };
    let both = (read(0x01, 0x02)?, read(0x04, 0x08)?);
    let sound = |s: Softness| (0.0..=1000.0).contains(&s.feather);
    if r.pos()? > end || !sound(both.0) || !sound(both.1) {
        return Ok(Default::default());
    }
    Ok(both)
}

/// A layer's vector mask: an outline that shows the layer inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorMask {
    pub inverted: bool,
    pub paths: Vec<VectorPath>,
    pub density: u8,
    pub feather: f64,
}

impl PsdLayer {
    pub(super) fn floods(&self) -> bool {
        (self.adjustment || self.section == Section::Group) && self.rect.is_empty()
    }

    pub(super) fn bakes_clip(&self) -> bool {
        self.clipped && self.section == Section::Layer
    }
}

impl VectorMask {
    #[must_use]
    pub fn is_soft(&self) -> bool {
        self.density < 255 || self.feather > 0.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorPath {
    /// How it joins those before it, by Photoshop's own number: 0 exclude,
    /// 1 add, 2 subtract, 3 intersect, and -1 is more of the one before.
    pub operation: i16,
    /// Each knot as the handle before it, the point and the handle after it.
    /// A point is `(x, y)` as fractions of the document's width and height,
    /// and may lie outside the document.
    pub knots: Vec<[(f64, f64); 3]>,
}

/// How many knots and subpaths one vector mask may hold. A traced drawing
/// runs to a few thousand.
const MAX_KNOTS: u64 = 1 << 16;

/// The outline in a `vmsk` block ending at `end`, and whether the mask is
/// switched off.
///
/// The block is a list of 26 byte records: what each one is, then what it
/// holds. How many there are is how many fit in the block, and a subpath is
/// the knots that follow its own record, however many it says to expect.
pub(super) fn vector_outline<R: Read + Seek>(
    r: &mut Reader<R>,
    end: u64,
    soft: Option<Softness>,
) -> Result<(VectorMask, bool), MediaError> {
    // A version, then the switches.
    r.u32()?;
    let flags = r.u32()?;
    let mut budget = Budget::new(Limits {
        items: MAX_KNOTS,
        ..LIMITS
    });
    let mut paths: Vec<VectorPath> = Vec::new();
    while r.pos()? + 26 <= end {
        let selector = r.u16()?;
        let body = r.array::<24>()?;
        match selector {
            // A subpath starts, closed or open. Photoshop fills an open one
            // as if it were closed.
            0 | 3 => {
                budget.take_items(1)?;
                paths.push(VectorPath {
                    operation: i16::from_be_bytes([body[2], body[3]]),
                    knots: Vec::new(),
                });
            }
            // A knot: three points, each down then across, as 8.24 fixed
            // point fractions of the document.
            1 | 2 | 4 | 5 => {
                let Some(path) = paths.last_mut() else {
                    continue;
                };
                budget.take_items(1)?;
                let mut words = body.chunks_exact(4).map(|word| {
                    let fixed = i32::from_be_bytes([word[0], word[1], word[2], word[3]]);
                    f64::from(fixed) / f64::from(1 << 24)
                });
                let mut point = || {
                    let (y, x) = (words.next().unwrap_or(0.0), words.next().unwrap_or(0.0));
                    (x, y)
                };
                path.knots.push([point(), point(), point()]);
            }
            // The fill rule, the clipboard's place and the first fill.
            _ => {}
        }
    }
    paths.retain(|path| !path.knots.is_empty());
    let Softness { density, feather } = soft.unwrap_or_default();
    let mask = VectorMask {
        inverted: flags & 0x01 != 0,
        paths,
        density,
        feather,
    };
    Ok((mask, flags & 0x04 != 0))
}
