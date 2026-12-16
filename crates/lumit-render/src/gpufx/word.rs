use super::{stamp_box, stamp_sprite, AuxSlot, FxEngine, GpuContext, GpuEffect, Params, Tex};
use std::sync::{Arc, Mutex};

use crate::extrude::{kept, name_of, Kept, Shelf};
use lumit_core::fx::effects::label_drawing::{LabelDrawing, Placed};
use lumit_core::fx::effects::label_points::Tint;
use lumit_core::fx::registry::EffectMetadata;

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

pub(super) enum Layout {
    Labels,
    TypeFill,
}

pub(super) fn sheet(
    placed: &[Placed<'_>],
    [x, y, end_x, end_y]: [i64; 4],
    layout: Layout,
) -> Option<Vec<[f32; 4]>> {
    const LIMIT: usize = 4 * 1024 * 1024;
    let labels = matches!(layout, Layout::Labels);
    let stride = if labels { 5 } else { 3 };
    let columns = usize::try_from(end_x - x).ok()?.div_ceil(64);
    let bands = usize::try_from(end_y - y).ok()?.div_ceil(16);
    let count = columns.checked_mul(bands)?;
    if count == 0 || count >= LIMIT {
        return None;
    }
    let mut records = vec![[0.0; 4]; count + 1];
    records[0] = [x as f32, y as f32, columns as f32, f32::from(labels)];
    let mut offsets = std::collections::HashMap::new();
    let mut tiles = vec![Vec::new(); count];
    let mut indices = 0;
    for label in placed {
        let [left, top, right, bottom] = label.bounds;
        if left >= right
            || top >= bottom
            || right <= x
            || bottom <= y
            || left >= end_x
            || top >= end_y
        {
            continue;
        }
        let lo = (top.max(y) - y) as usize / 16;
        let hi = ((bottom.min(end_y) - y) as usize).div_ceil(16);
        let first = (left.max(x) - x) as usize / 64;
        let last = ((right.min(end_x) - x) as usize).div_ceil(64);
        let d = label.drawing;
        let start = match offsets.entry(std::ptr::from_ref(d)) {
            std::collections::hash_map::Entry::Occupied(e) => *e.get(),
            std::collections::hash_map::Entry::Vacant(e) => {
                if records.len() + d.px.len() > LIMIT {
                    return None;
                }
                let at = records.len();
                records.extend_from_slice(&d.px);
                e.insert(at);
                at
            }
        };
        indices += (hi - lo) * (last - first);
        if records.len() + indices + stride > LIMIT {
            return None;
        }
        for band in lo..hi {
            let at = band * columns;
            for tile in &mut tiles[at + first..at + last] {
                tile.push(records.len());
            }
        }
        records.push(label.bounds.map(|n| n as f32));
        records.push([label.at[0], label.at[1], label.shrink[0], label.shrink[1]]);
        records.push([d.width as f32, d.height as f32, start as f32, 0.0]);
        if labels {
            records.push([label.cos, label.sin, label.anchor[0], label.anchor[1]]);
            records.push(match label.tint {
                None => [0.0; 4],
                Some(Tint::Replace([r, g, b, _])) => [r, g, b, 1.0],
                Some(Tint::Multiply([r, g, b, _])) => [r, g, b, 2.0],
            });
        }
    }
    for (i, row) in tiles.into_iter().enumerate() {
        records[i + 1] = [records.len() as f32, row.len() as f32, 0.0, 0.0];
        records.extend(row.into_iter().map(|r| [r as f32, 0.0, 0.0, 0.0]));
    }
    Some(records)
}

pub(super) struct LabelPoints;
impl GpuEffect for LabelPoints {
    fn match_name(&self) -> &'static str {
        "label_points"
    }
    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &Tex,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> Tex {
        use lumit_core::fx::effects::label_points::LabelPoints as L;
        let inst = L::read(p);
        let px_scale = L::px_scale_of(p);
        let mix = (inst.mix / 100.0).clamp(0.0, 1.0);
        let sched = aux.schedule();
        let (Some(stream), Some(doc), true) = (
            sched.and_then(|c| c.input.first()),
            sched.and_then(|c| c.label.as_deref()),
            mix > 0.0,
        ) else {
            return tex.clone();
        };
        use lumit_core::fx::effects::label_drawing::composite;
        let labels = inst.labels(stream, inst.template(&doc.text), px_scale, L::time_of(p));
        let octave = |scale: f32| -> Option<i32> {
            (scale > 1e-3).then(|| ((scale.log2() * 2.0).ceil() as i32).clamp(-12, 8))
        };
        let octave_size = |k: i32| 2f32.powf(k as f32 / 2.0);
        let mut drawn: std::collections::HashMap<(&str, i32), std::sync::Arc<LabelDrawing>> =
            std::collections::HashMap::new();
        for label in &labels {
            let Some(k) = octave(label.scale) else {
                continue;
            };
            drawn.entry((label.text.as_str(), k)).or_insert_with(|| {
                drawing(doc, px_scale * octave_size(k), 1.0, &label.text, false)
            });
        }
        let anchor = [inst.anchor_along(), inst.anchor_down()];
        let placed: Vec<Placed<'_>> = labels
            .iter()
            .filter_map(|label| {
                let k = octave(label.scale)?;
                let d = drawn.get(&(label.text.as_str(), k))?;
                Placed::new(d, label, octave_size(k), anchor)
            })
            .collect();
        let (mut x0, mut y0, mut x1, mut y1) = (i64::from(w), i64::from(h), 0i64, 0i64);
        for l in &placed {
            x0 = x0.min(l.bounds[0]);
            y0 = y0.min(l.bounds[1]);
            x1 = x1.max(l.bounds[2]);
            y1 = y1.max(l.bounds[3]);
        }
        let (x0, y0) = (x0.max(0), y0.max(0));
        let (x1, y1) = (x1.min(i64::from(w)), y1.min(i64::from(h)));
        if x1 <= x0 || y1 <= y0 {
            return tex.clone();
        }
        let (bw, bh) = (x1 - x0, y1 - y0);
        let bounds = [x0, y0, x1, y1];
        let size = [bw as u32, bh as u32];
        if let Some(sprite) = sheet(&placed, bounds, Layout::Labels)
            .and_then(|table| fx.draw_words(ctx, tex, Default::default(), size, table))
        {
            let out = stamp_sprite(fx, ctx, tex, [w, h], &sprite, bounds, mix);
            ctx.recycle(sprite);
            return out;
        }
        let px = composite(&placed, [x0, y0], [bw, bh]);
        stamp_box(fx, ctx, tex, w, h, &px, bounds, mix)
    }
}

#[test]
fn overlapping_words_across_tiles_match_the_placed_labels() -> Result<(), Box<dyn std::error::Error>>
{
    use lumit_core::fx::effects::{label_drawing::composite, label_points::Label};
    use lumit_gpu::fx::common::{readback_linear_f32, upload_linear_f32};
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return Ok(());
    };
    let drawing = LabelDrawing {
        width: 5,
        height: 3,
        px: (0..15)
            .map(|i| [0.125, 0.25, i as f32 / 32.0, 0.5])
            .collect(),
    };
    let label = Label {
        text: String::new(),
        at: [72.25, 30.75],
        scale: 3.0,
        rotation: 30.0,
        tint: Some(Tint::Replace([1.0, 0.0, 0.5, 1.0])),
    };
    let placed = [
        Placed::boxed(&drawing, [5.0, 17.0, 76.0, 42.0], None).ok_or("boxed")?,
        Placed::new(&drawing, &label, 1.0, [0.5, 0.5]).ok_or("turned")?,
        Placed::boxed(
            &drawing,
            [69.0, 27.0, 78.0, 37.0],
            Some(Tint::Multiply([0.75, 0.0, 1.0, 1.0])),
        )
        .ok_or("tinted")?,
    ];
    let table = sheet(&placed, [8, 15, 85, 49], Layout::Labels).ok_or("sheet")?;
    let source = upload_linear_f32(&ctx, &[0.0; 4], 1, 1);
    let tex = ctx
        .fx()
        .draw_words(&ctx, &source, Default::default(), [77, 34], table)
        .ok_or("words")?;
    let out = readback_linear_f32(&ctx, &tex, 77, 34)?;
    let expected = composite(&placed, [8, 15], [77, 34]);
    assert_eq!(out.len(), expected.len());
    for (a, b) in out.iter().zip(expected) {
        assert!((a - b).abs() <= 0.0005, "{a} vs {b}");
    }
    Ok(())
}
