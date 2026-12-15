use super::{stamp_box, stamp_sprite, word, AuxSlot, FxEngine, GpuContext, GpuEffect, Params, Tex};
use lumit_core::fx::effects::label_drawing::{composite, Placed};
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::type_fill::Region;

pub(super) struct TypeFill;
impl GpuEffect for TypeFill {
    fn match_name(&self) -> &'static str {
        "type_fill"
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
        use lumit_core::fx::effects::type_fill::TypeFill as T;
        let inst = T::read(p);
        let px_scale = T::px_scale_of(p);
        let mix = (inst.mix / 100.0).clamp(0.0, 1.0);
        let words = inst.word_list();
        let Some(doc) = aux.schedule().and_then(|c| c.label.as_deref()) else {
            return tex.clone();
        };
        if words.is_empty() || mix <= 0.0 || w == 0 || h == 0 {
            return tex.clone();
        }
        let down = inst.direction == 1;
        let (lw, lh) = if down { (h, w) } else { (w, h) };
        let bands = inst.row_bands(lh as f32, px_scale);
        let region = aux
            .layer_inputs()
            .get(1)
            .and_then(Option::as_ref)
            .map(|l| &l.tex)
            .filter(|t| t.width() == w && t.height() == h);
        let options = Region {
            threshold: inst.threshold / 100.0,
            invert: inst.invert,
            luminance: inst.region_from == 1,
            vertical: down,
            fit: inst.fit_piece,
            clip: region.is_some() && (!inst.fit_piece || inst.clip_to_region),
        };
        let spans = region.and_then(|t| fx.word_spans(ctx, t, options, &bands));
        let (ow, oh) = (w, h);
        let w = lw;
        let mut reach = Vec::new();
        let mut free = Vec::new();
        let stride = w as usize * 4;
        for (i, band) in bands.iter().enumerate() {
            let row = spans
                .as_ref()
                .and_then(|s| s.get(i * stride..(i + 1) * stride));
            if inst.fit_piece {
                reach.push(match row {
                    Some(samples) => samples
                        .chunks_exact(4)
                        .map(|p| {
                            let end = p[2] + p[3] * 256.0;
                            (end > 0.0).then_some([p[0] + p[1] * 256.0, end])
                        })
                        .collect(),
                    None => vec![(band[1] - band[0] >= 1.0).then_some(*band); w as usize],
                });
            } else {
                let samples: Vec<_> = match row {
                    Some(samples) => samples.chunks_exact(4).map(|p| p[2]).collect(),
                    None => vec![1.0; w as usize],
                };
                free.push(inst.free_spans(&samples));
            }
        }
        let row = bands
            .iter()
            .map(|b| b[1] - b[0])
            .fold(0.0f32, f32::max)
            .max(1.0);
        let sizes: Vec<f32> = words
            .iter()
            .map(|word| {
                let probe = word::drawing(doc, px_scale, 1.0, word, true);
                let across = if down { probe.width } else { probe.height };
                let k = if across > 0 {
                    px_scale * row / across as f32
                } else {
                    px_scale
                };
                k.clamp(0.01, 64.0)
            })
            .collect();
        let drawings: Vec<_> = words
            .iter()
            .zip(&sizes)
            .map(|(word, k)| word::drawing(doc, *k, 1.0, word, true))
            .collect();
        let natural: Vec<f32> = drawings
            .iter()
            .map(|d| d.width as f32 / d.height.max(1) as f32)
            .collect();
        let along: Vec<f32> = if down {
            natural.iter().map(|n| 1.0 / n.max(1e-3)).collect()
        } else {
            natural.clone()
        };
        let mut pieces = if inst.fit_piece {
            inst.fit_pieces(&reach, &along, w as f32, px_scale)
        } else {
            inst.pieces(&bands, &free, &along, w as f32, px_scale)
        };
        if down {
            for piece in &mut pieces {
                let [x0, y0, x1, y1] = piece.rect;
                piece.rect = [y0, x0, y1, x1];
            }
        }
        let (w, h) = (ow, oh);
        let step = |piece: &lumit_core::fx::effects::type_fill::Piece| -> i32 {
            let [x0, y0, x1, y1] = piece.rect;
            let natural = natural.get(piece.word).copied().unwrap_or(1.0).max(1e-3);
            let stretch = ((x1 - x0) / (y1 - y0).max(1e-3) / natural).max(1e-3);
            (stretch.log2() * 4.0).round().clamp(-16.0, 24.0) as i32
        };
        let mut wide: std::collections::HashMap<(usize, i32), _> = std::collections::HashMap::new();
        for piece in &pieces {
            let (Some(word), Some(k)) = (words.get(piece.word), sizes.get(piece.word)) else {
                continue;
            };
            wide.entry((piece.word, step(piece))).or_insert_with(|| {
                word::drawing(doc, *k, 2f32.powf(step(piece) as f32 / 4.0), word, true)
            });
        }
        let placed: Vec<Placed<'_>> = pieces
            .iter()
            .filter_map(|piece| {
                Placed::boxed(wide.get(&(piece.word, step(piece)))?, piece.rect, None).map(|p| {
                    if down {
                        p.clipped_y(piece.clip)
                    } else {
                        p.clipped_x(piece.clip)
                    }
                })
            })
            .collect();
        if placed.is_empty() {
            return tex.clone();
        }
        let bounds = [0, 0, i64::from(w), i64::from(h)];
        if let Some(sprite) = sheet(&placed, h)
            .and_then(|table| fx.draw_words(ctx, region.unwrap_or(tex), options, table))
        {
            let out = stamp_sprite(fx, ctx, tex, [w, h], &sprite, bounds, mix);
            ctx.recycle(sprite);
            return out;
        }
        let mut px = composite(&placed, [0, 0], [i64::from(w), i64::from(h)]);
        if let Some(region) = region
            .filter(|_| options.clip)
            .and_then(|t| lumit_gpu::fx::common::readback_linear_f32(ctx, t, w, h).ok())
        {
            for (out, t) in px.chunks_exact_mut(4).zip(region.chunks_exact(4)) {
                let v = if options.luminance {
                    (0.2126 * t[0] + 0.7152 * t[1] + 0.0722 * t[2]).clamp(0.0, 1.0)
                } else {
                    t[3].clamp(0.0, 1.0)
                };
                let keep = inst.coverage(v);
                for c in out.iter_mut() {
                    *c *= keep;
                }
            }
        }
        stamp_box(fx, ctx, tex, w, h, &px, bounds, mix)
    }
}

fn sheet(placed: &[Placed<'_>], h: u32) -> Option<Vec<[f32; 4]>> {
    const LIMIT: usize = 4 * 1024 * 1024;
    let count = h.div_ceil(16) as usize;
    let mut records = vec![[0.0; 4]; count];
    let mut offsets = std::collections::HashMap::new();
    let mut rows = vec![Vec::new(); count];
    let mut indices = 0;
    for label in placed {
        let [left, top, right, bottom] = label.bounds;
        let lo = top.max(0) as usize / 16;
        let hi = (bottom.clamp(0, i64::from(h)) as usize).div_ceil(16);
        if left >= right || top >= bottom || lo >= hi {
            continue;
        }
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
        indices += hi - lo;
        if records.len() + indices + 3 > LIMIT {
            return None;
        }
        for row in &mut rows[lo..hi] {
            row.push(records.len());
        }
        records.push(label.bounds.map(|n| n as f32));
        records.push([label.at[0], label.at[1], label.shrink[0], label.shrink[1]]);
        records.push([d.width as f32, d.height as f32, start as f32, 0.0]);
    }
    for (i, row) in rows.into_iter().enumerate() {
        records[i] = [records.len() as f32, row.len() as f32, 0.0, 0.0];
        records.extend(row.into_iter().map(|r| [r as f32, 0.0, 0.0, 0.0]));
    }
    Some(records)
}
