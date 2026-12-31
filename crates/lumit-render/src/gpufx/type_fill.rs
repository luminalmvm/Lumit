use std::collections::HashMap;
use std::sync::Arc;

use lumit_cache::ByteSized;
use lumit_core::fx::effects::label_drawing::{LabelDrawing, Placed};
use lumit_core::fx::effects::label_points::Tint;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::TextDocument;
use lumit_gpu::fx::words::{WordDraw, WordPicture, WordRegion, WordTint};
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

#[derive(Clone)]
pub(super) struct Word {
    pub(super) drawing: Arc<LabelDrawing>,
    name: Option<u128>,
}

impl Word {
    pub(super) fn picture(&self) -> WordPicture<'_> {
        WordPicture {
            key: self.name,
            px: &self.drawing.px,
            size: [self.drawing.width as u32, self.drawing.height as u32],
        }
    }
}

pub(super) fn word_draw(picture: usize, placed: &Placed<'_>) -> WordDraw {
    WordDraw {
        picture,
        at: placed.at,
        anchor: placed.anchor,
        shrink: placed.shrink,
        turn: [placed.cos, placed.sin],
        tint: match placed.tint {
            None => WordTint::None,
            Some(Tint::Replace([r, g, b, _])) => WordTint::Replace([r, g, b]),
            Some(Tint::Multiply([r, g, b, _])) => WordTint::Multiply([r, g, b]),
        },
        bounds: placed.bounds,
    }
}

impl<'a> Look<'a> {
    pub(super) fn of(doc: &'a TextDocument) -> Self {
        let name = serde_json::to_vec(doc).ok().map(|json| {
            let mut h = blake3::Hasher::new();
            h.update(b"word/1/");
            h.update(&lumit_text::fonts::epoch().to_le_bytes());
            h.update(&json);
            h
        });
        Self { doc, name }
    }

    fn word(&self, k: f32, wide: f32, text: &str) -> Word {
        let make = || word_drawing(self.doc, k, wide, text).trimmed();
        self.kept(b"", (k, wide), text, make)
    }

    pub(super) fn label(&self, k: f32, text: &str) -> Word {
        let make = || word_drawing(self.doc, k, 1.0, text);
        self.kept(b"label/", (k, 1.0), text, make)
    }

    fn kept(
        &self,
        kind: &[u8],
        (k, wide): (f32, f32),
        text: &str,
        make: impl FnOnce() -> LabelDrawing,
    ) -> Word {
        let Some(mut name) = self.name.clone() else {
            return Word {
                drawing: Arc::new(make()),
                name: None,
            };
        };
        name.update(kind);
        name.update(&k.to_le_bytes());
        name.update(&wide.to_le_bytes());
        name.update(text.as_bytes());
        let name = name_of(&name);
        Word {
            drawing: crate::extrude::kept(&WORDS, WORD_BYTES, name, make),
            name: Some(name),
        }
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
        let bands = inst.row_bands(lh as f32);
        let region = aux
            .layer_inputs()
            .get(1)
            .and_then(Option::as_ref)
            .map(|l| &l.tex)
            .filter(|t| t.width() == w && t.height() == h)
            .map(|texture| WordRegion {
                texture,
                threshold: inst.threshold / 100.0,
                invert: inst.invert,
                luminance: inst.region_from == 1,
                down,
            });
        let span = lw as usize;
        let reached = region
            .as_ref()
            .and_then(|r| fx.word_reach(ctx, r, &bands, !inst.fit_piece));
        let row_of = |r: usize| reached.as_ref()?.get(r * span..(r + 1) * span);
        let mut reach: Vec<Vec<Option<[f32; 2]>>> = Vec::new();
        let mut free: Vec<Vec<[f32; 2]>> = Vec::new();
        for (r, band) in bands.iter().enumerate() {
            match (inst.fit_piece, row_of(r)) {
                (true, _) if band[1] - band[0] < 1.0 => reach.push(vec![None; span]),
                (true, None) => reach.push(vec![Some(*band); span]),
                (true, Some(row)) => reach.push(
                    row.iter()
                        .map(|&[top, low]| (low > 0).then_some([top as f32, low as f32]))
                        .collect(),
                ),
                (false, None) => free.push(inst.free_spans(&vec![1.0; span])),
                (false, Some(row)) => {
                    let line: Vec<f32> = row.iter().map(|v| f32::from_bits(v[0])).collect();
                    free.push(inst.free_spans(&line));
                }
            }
        }
        let row = bands
            .iter()
            .map(|b| b[1] - b[0])
            .fold(0.0f32, f32::max)
            .max(1.0);
        let look = Look::of(doc);
        let mut seen = HashMap::new();
        let first: Vec<usize> = (words.iter().enumerate())
            .map(|(i, word)| *seen.entry(word.as_str()).or_insert(i))
            .collect();
        let sizes: Vec<f32> = words
            .iter()
            .map(|word| {
                let probe = look.word(px_scale, 1.0, word).drawing;
                let across = if down { probe.width } else { probe.height };
                let k = if across > 0 {
                    px_scale * row / across as f32
                } else {
                    px_scale
                };
                k.clamp(0.01, 64.0)
            })
            .collect();
        let own: Vec<_> = (words.par_iter().zip(&sizes).zip(&first).enumerate())
            .map(|(i, ((word, k), &of))| (i == of).then(|| look.word(*k, 1.0, word).drawing))
            .collect();
        let drawings: Vec<_> = first.iter().filter_map(|&of| own[of].as_ref()).collect();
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
            inst.fit_pieces(&reach, &along, lw as f32)
        } else {
            inst.pieces(&bands, &free, &along, lw as f32)
        };
        if down {
            for piece in &mut pieces {
                let [x0, y0, x1, y1] = piece.rect;
                piece.rect = [y0, x0, y1, x1];
            }
        }
        let most = ctx.device.limits().max_texture_dimension_2d as f32 * 0.95;
        let step = |piece: &Piece| -> i32 {
            let [x0, y0, x1, y1] = piece.rect;
            let natural = natural.get(piece.word).copied().unwrap_or(1.0).max(1e-3);
            let stretch = ((x1 - x0) / (y1 - y0).max(1e-3) / natural).max(1e-3);
            let wide = drawings.get(piece.word).map_or(1, |d| d.width.max(1)) as f32;
            let fits = ((most / wide).log2() * 4.0).floor();
            (stretch.log2() * 4.0).round().min(fits).clamp(-16.0, 24.0) as i32
        };
        let name = |piece: &Piece| Some((*first.get(piece.word)?, step(piece)));
        let mut names: Vec<(usize, i32)> = Vec::new();
        for name in pieces.iter().filter_map(name) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let set: Vec<((usize, i32), Word)> = names
            .into_par_iter()
            .map(|(of, step)| {
                let word = look.word(sizes[of], 2f32.powf(step as f32 / 4.0), &words[of]);
                ((of, step), word)
            })
            .filter(|(_, word)| !word.drawing.px.is_empty())
            .collect();
        let mut draws: Vec<WordDraw> = Vec::new();
        for piece in &pieces {
            let named = name(piece);
            let Some(at) = set.iter().position(|(n, _)| named == Some(*n)) else {
                continue;
            };
            let placed = Placed::boxed(&set[at].1.drawing, piece.rect, None).map(|p| {
                if down {
                    p.clipped_y(piece.clip)
                } else {
                    p.clipped_x(piece.clip)
                }
            });
            draws.extend(placed.map(|p| word_draw(at, &p)));
        }
        let pictures: Vec<_> = set.iter().map(|(_, word)| word.picture()).collect();
        let keep = region
            .as_ref()
            .filter(|_| !inst.fit_piece || inst.clip_to_region);
        match fx.words(ctx, &pictures, &draws, [0, 0], [w, h], keep) {
            Some(drawn) => {
                let whole = [0, 0, i64::from(w), i64::from(h)];
                stamp_box(fx, ctx, tex, w, h, &drawn, whole, mix)
            }
            None => tex.clone(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lumit_core::fx::params::{ParamId, ShortText, Value};
    use lumit_core::fx::points::schedule::PointsSchedule;

    #[test]
    fn a_word_with_nothing_to_draw_leaves_the_others() {
        let Some(gpu) = lumit_gpu::test_support::lease() else {
            lumit_gpu::no_adapter();
            return;
        };
        let doc = serde_json::json!({"text": "", "size": 40.0, "fill": [1.0, 1.0, 1.0, 1.0]});
        let doc: Box<TextDocument> = serde_json::from_value(doc).unwrap();
        let blank = Look::of(&doc).word(1.0, 1.0, "\u{200b}");
        assert!(
            blank.drawing.px.is_empty(),
            "the word has something to draw"
        );
        let schedule = PointsSchedule {
            label: Some(doc),
            ..PointsSchedule::default()
        };
        let aux = AuxSlot::new(
            super::super::AuxData::None,
            None,
            None,
            &[],
            &[],
            Some(&schedule),
            uuid::Uuid::nil(),
            0.0,
        );
        let (w, h) = (320u32, 90u32);
        let clear = vec![0.0; (w * h * 4) as usize];
        let ink = |words: &str| -> f32 {
            let tex = lumit_gpu::fx::common::upload_linear_f32(&gpu, &clear, w, h);
            let set = [
                (ParamId::new("words"), Value::Text(ShortText::new(words))),
                (ParamId::new("rows"), Value::Int(1)),
                (
                    ParamId::new("column_widths"),
                    Value::Text(ShortText::new("1")),
                ),
            ];
            let out = TypeFill.run(gpu.fx(), &gpu, &tex, w, h, Params::new(&set), aux);
            lumit_gpu::fx::common::readback_linear_f32(&gpu, &out, w, h)
                .unwrap()
                .chunks_exact(4)
                .map(|px| px[3])
                .sum()
        };
        assert!(ink("Flood|Grid") > 100.0);
        assert!(
            ink("Flood|\u{200b}|Grid") > 100.0,
            "the blank word took the rest"
        );
    }
}
