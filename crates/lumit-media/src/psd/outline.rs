use std::io::{Read, Seek};

use lumit_ingress::{Budget, Limits};

use super::{Reader, Rect, LIMITS};
use crate::MediaError;

#[derive(Debug, Clone, Copy)]
pub(super) struct Mask {
    pub(super) rect: Rect,
    /// What the mask is outside its own rectangle: 0 or 255.
    pub(super) default: u8,
    pub(super) disabled: bool,
    /// Photoshop drew this from the layer's vector mask.
    pub(super) rendered: bool,
}

/// A layer's vector mask: an outline that shows the layer inside it.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorMask {
    pub inverted: bool,
    pub paths: Vec<VectorPath>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorPath {
    /// How it joins the subpaths before it, by Photoshop's own number: 0 is
    /// exclude, 1 is add, 2 is subtract and 3 is intersect.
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
    let mask = VectorMask {
        inverted: flags & 0x01 != 0,
        paths,
    };
    Ok((mask, flags & 0x04 != 0))
}
