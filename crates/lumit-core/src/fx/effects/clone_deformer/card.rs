use super::laid::Laid;
use super::{
    outline_bounds, BooleanShape, CloneDeformer, Reads, ShapeCopy, DEFORM_ALIGN, DEFORM_BOOLEAN,
    MODE_VECTOR,
};
use std::borrow::Cow;

#[derive(Default)]
pub struct OnCard<'a> {
    pub vector: bool,
    pub shift: Option<[f32; 2]>,
    pub edge: Option<Vec<Laid<'a>>>,
    pub finished: bool,
    pub other_edge: Option<Vec<Laid<'a>>>,
}

pub(super) fn copies_at(copies: &[ShapeCopy], offset: [f32; 2]) -> Vec<Laid<'_>> {
    copies
        .iter()
        .map(|c| Laid {
            contours: Cow::Borrowed(&c.contours[..]),
            offset,
            opacity: c.opacity,
        })
        .collect()
}

impl CloneDeformer {
    #[must_use]
    pub fn on_card<'a>(
        self,
        (w, h): (u32, u32),
        k: f32,
        grow: [f32; 2],
        reads: &Reads<'a>,
        cuts: bool,
    ) -> OnCard<'a> {
        let vector = self.mode == MODE_VECTOR;
        let mut out = OnCard {
            vector,
            ..OnCard::default()
        };
        if !vector {
            return out;
        }
        let copies = reads.copies;
        if self.deformer == DEFORM_ALIGN {
            if let Some(copies) = copies {
                let bounds = outline_bounds(copies.iter().flat_map(|c| &c.contours), k);
                let shift = bounds.map_or([0.0; 2], |b| {
                    let [x0, y0, x1, y1] = b;
                    let moved = [x0 + grow[0], y0 + grow[1], x1 + grow[0], y1 + grow[1]];
                    self.align_shift(moved, grow)
                });
                out.shift = Some(shift);
                let at = if shift == [0.0; 2] {
                    grow
                } else {
                    [shift[0] + grow[0], shift[1] + grow[1]]
                };
                out.edge = Some(copies_at(copies, at));
                out.finished = true;
            }
        } else if let Some(copies) = copies {
            out.edge = Some(copies_at(copies, grow));
        }
        let boolean = self.deformer == DEFORM_BOOLEAN;
        if let Some(result) = reads.result.filter(|_| !boolean || cuts) {
            out.edge = Some(vec![Laid {
                contours: Cow::Borrowed(result),
                offset: grow,
                opacity: 1.0,
            }]);
            out.finished = true;
            return out;
        }
        if boolean && cuts {
            out.other_edge = reads
                .boolean
                .and_then(|shape: &BooleanShape| self.boolean_laid(shape, w, h, k, grow));
        }
        out
    }
}
