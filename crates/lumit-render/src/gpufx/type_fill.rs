use std::sync::Arc;

use lumit_cache::ByteSized;
use lumit_core::fx::effects::label_drawing::LabelDrawing;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::TextDocument;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;
use rayon::prelude::*;

use super::{stamp_box, word_drawing, AuxSlot, GpuEffect, Tex};
use crate::extrude::{name_of, Kept, Shelf};

pub(crate) const WORD_BYTES: usize = 64 << 20;

pub(crate) static WORDS: Shelf<LabelDrawing> = std::sync::Mutex::new(None);

impl ByteSized for Kept<LabelDrawing> {
    fn byte_size(&self) -> usize {
        std::mem::size_of_val(self.0.px.as_slice()) + 64
    }
}

pub(super) struct Look<'a> {
    doc: &'a TextDocument,
    name: Option<blake3::Hasher>,
}

impl<'a> Look<'a> {
    pub(super) fn of(doc: &'a TextDocument) -> Self {
        let name = serde_json::to_vec(doc).ok().map(|json| {
            let mut h = blake3::Hasher::new();
            h.update(b"word/1/");
            h.update(&json);
            h
        });
        Self { doc, name }
    }

    fn word(&self, k: f32, wide: f32, text: &str) -> Arc<LabelDrawing> {
        let make = || word_drawing(self.doc, k, wide, text).trimmed();
        self.kept(b"", (k, wide), text, make)
    }

    pub(super) fn label(&self, k: f32, text: &str) -> Arc<LabelDrawing> {
        let make = || word_drawing(self.doc, k, 1.0, text);
        self.kept(b"label/", (k, 1.0), text, make)
    }

    fn kept(
        &self,
        kind: &[u8],
        (k, wide): (f32, f32),
        text: &str,
        make: impl FnOnce() -> LabelDrawing,
    ) -> Arc<LabelDrawing> {
        let Some(mut name) = self.name.clone() else {
            return Arc::new(make());
        };
        name.update(kind);
        name.update(&k.to_le_bytes());
        name.update(&wide.to_le_bytes());
        name.update(text.as_bytes());
        crate::extrude::kept(&WORDS, WORD_BYTES, name_of(&name), make)
    }
}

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
        use lumit_core::fx::effects::label_drawing::{composite, Placed};
        use lumit_core::fx::effects::type_fill::{Piece, TypeFill as T};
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
        let luminance = inst.region_from == 1;
        let read = move |t: &[f32]| -> f32 {
            match (luminance, t) {
                (true, [r, g, b, ..]) => (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0),
                (false, [_, _, _, a]) => a.clamp(0.0, 1.0),
                _ => 0.0,
            }
        };
        let region = aux
            .layer_inputs()
            .get(1)
            .and_then(Option::as_ref)
            .map(|l| &l.tex)
            .filter(|t| t.width() == w && t.height() == h)
            .and_then(|t| lumit_gpu::fx::common::readback_measured(ctx, t, w, h, read).ok());
        let turned: Option<Vec<f32>> = region.as_ref().filter(|_| down).map(|px| {
            let (w, h) = (w as usize, h as usize);
            (0..w)
                .flat_map(|x| (0..h).map(move |y| px[y * w + x]))
                .collect()
        });
        let laid = turned.as_ref().or(region.as_ref());
        let (span, tall) = (lw as usize, lh as usize);
        const ROWS: usize = 64;
        let nowhere = || vec![[f32::INFINITY, f32::NEG_INFINITY]; span];
        let reach: Vec<Vec<Option<[f32; 2]>>> = if inst.fit_piece {
            bands
                .par_iter()
                .map(|band| {
                    if band[1] - band[0] < 1.0 {
                        return vec![None; span];
                    }
                    let Some(px) = laid else {
                        return vec![Some(*band); span];
                    };
                    let rows = (band[0].max(0.0) as usize)..(band[1].ceil() as usize).min(tall);
                    let scan = |rows: std::ops::Range<usize>| {
                        let mut reached = nowhere();
                        for y in rows {
                            let line = px.get(y * span..(y + 1) * span).unwrap_or(&[]);
                            let (top, low) = (y as f32, y as f32 + 1.0);
                            for ([t, l], v) in reached.iter_mut().zip(line) {
                                let hit = inst.coverage(*v) >= 0.5;
                                *t = if hit { t.min(top) } else { *t };
                                *l = if hit { low } else { *l };
                            }
                        }
                        reached
                    };
                    let parts = rows.clone().into_par_iter().step_by(ROWS);
                    let reached = parts.map(|y| scan(y..(y + ROWS).min(rows.end))).reduce(
                        nowhere,
                        |mut a, b| {
                            for ([t, l], [t2, l2]) in a.iter_mut().zip(b) {
                                (*t, *l) = (t.min(t2), l.max(l2));
                            }
                            a
                        },
                    );
                    reached
                        .into_iter()
                        .map(|r| r[0].is_finite().then_some(r))
                        .collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        let free: Vec<Vec<[f32; 2]>> = bands
            .iter()
            .filter(|_| !inst.fit_piece)
            .map(|band| {
                let y = (((band[0] + band[1]) * 0.5) as u32).min(lh - 1) as usize;
                match laid.and_then(|px| px.get(y * span..(y + 1) * span)) {
                    Some(line) => inst.free_spans(line),
                    None => inst.free_spans(&vec![1.0; span]),
                }
            })
            .collect();
        let row = bands
            .iter()
            .map(|b| b[1] - b[0])
            .fold(0.0f32, f32::max)
            .max(1.0);
        let look = Look::of(doc);
        let sizes: Vec<f32> = words
            .iter()
            .map(|word| {
                let probe = look.word(px_scale, 1.0, word);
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
            .map(|(word, k)| look.word(*k, 1.0, word))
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
            inst.fit_pieces(&reach, &along, lw as f32, px_scale)
        } else {
            inst.pieces(&bands, &free, &along, lw as f32, px_scale)
        };
        if down {
            for piece in &mut pieces {
                let [x0, y0, x1, y1] = piece.rect;
                piece.rect = [y0, x0, y1, x1];
            }
        }
        let step = |piece: &Piece| -> i32 {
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
            wide.entry((piece.word, step(piece)))
                .or_insert_with(|| look.word(*k, 2f32.powf(step(piece) as f32 / 4.0), word));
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
        let mut px = composite(&placed, [0, 0], [i64::from(w), i64::from(h)]);
        if let Some(region) = region
            .as_ref()
            .filter(|_| !inst.fit_piece || inst.clip_to_region)
        {
            let across = w as usize;
            px.par_chunks_mut(across * 4)
                .zip(region.par_chunks(across))
                .for_each(|(line, region)| {
                    for (out, v) in line.chunks_exact_mut(4).zip(region) {
                        let keep = inst.coverage(*v);
                        for c in out.iter_mut() {
                            *c *= keep;
                        }
                    }
                });
        }
        stamp_box(
            fx,
            ctx,
            tex,
            w,
            h,
            &px,
            [0, 0, i64::from(w), i64::from(h)],
            mix,
        )
    }
}
