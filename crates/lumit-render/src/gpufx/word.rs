use std::sync::{Arc, Mutex};

use crate::extrude::{kept, name_of, Kept, Shelf};
use lumit_core::fx::effects::label_drawing::LabelDrawing;

pub(crate) const WORD_BYTES: usize = 32 << 20;
pub(crate) static WORDS: Shelf<LabelDrawing> = Mutex::new(None);

impl lumit_cache::ByteSized for Kept<LabelDrawing> {
    fn byte_size(&self) -> usize {
        std::mem::size_of::<LabelDrawing>() + self.0.px.capacity() * std::mem::size_of::<[f32; 4]>()
    }
}

pub(super) fn drawing(
    doc: &lumit_core::model::TextDocument,
    k: f32,
    wide: f32,
    text: &str,
    trim: bool,
) -> Arc<LabelDrawing> {
    let mut sized = super::label_document(doc, k);
    sized.style.scale_x *= f64::from(wide);
    let block = lumit_text::TextBlock::of(&sized, text);
    let mut key = blake3::Hasher::new();
    key.update(&lumit_text::fonts::epoch().to_le_bytes());
    key.update(&[u8::from(trim)]);
    key.update(&block.key_bytes());
    kept(&WORDS, WORD_BYTES, name_of(&key), || {
        let r = lumit_text::rasterise(&block, &[]);
        let (w, h) = (r.width as usize, r.height as usize);
        let (mut left, mut top, mut right, mut bottom) = (0, 0, w, h);
        if w == 0 || h == 0 {
            return LabelDrawing::default();
        }
        if trim {
            (left, top, right, bottom) = (w, h, 0, 0);
            for (y, row) in r.rgba.chunks_exact(4 * w).enumerate() {
                let Some(x0) = row.chunks_exact(4).position(|p| p[3] != 0) else {
                    continue;
                };
                let x1 = row.chunks_exact(4).rposition(|p| p[3] != 0).unwrap_or(x0) + 1;
                left = left.min(x0);
                right = right.max(x1);
                top = top.min(y);
                bottom = y + 1;
            }
            if left >= right {
                return LabelDrawing::default();
            }
        }
        let linear: [f32; 256] = std::array::from_fn(|v| lumit_core::pixels::srgb_decode(v as u8));
        let width = right - left;
        let height = bottom - top;
        let mut px = Vec::with_capacity(width * height);
        for row in r.rgba.chunks_exact(4 * w).take(bottom).skip(top) {
            px.extend(row[left * 4..right * 4].chunks_exact(4).map(|p| {
                let a = f32::from(p[3]) / 255.0;
                [
                    linear[p[0] as usize] * a,
                    linear[p[1] as usize] * a,
                    linear[p[2] as usize] * a,
                    a,
                ]
            }));
        }
        LabelDrawing { width, height, px }
    })
}
