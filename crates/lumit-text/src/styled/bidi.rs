use unicode_bidi::ParagraphBidiInfo;

use super::shape::{carets, Row, Setting};
use super::wrap::breaks;
use super::Placed;

pub(super) fn lay(
    setting: &Setting<'_, '_>,
    chars: &[char],
    start: usize,
    wrap: Option<(f32, f32)>,
    glyphs: &mut Vec<Placed>,
    rows: &mut Vec<Row>,
) -> bool {
    let text: String = chars.iter().collect();
    let info = ParagraphBidiInfo::new(&text, None);
    if !info.has_rtl() {
        return false;
    }
    let mut bytes = Vec::with_capacity(chars.len() + 1);
    let mut at = 0;
    for ch in chars {
        bytes.push(at);
        at += ch.len_utf8();
    }
    bytes.push(at);
    let base = info.paragraph_level.is_rtl();
    let cuts = match wrap {
        Some((room, first_line)) => {
            let along = along(setting, &info, chars, &bytes);
            breaks(chars, &along, room, first_line, setting.tracking)
        }
        None => Vec::new(),
    };
    let line = Line {
        setting,
        info: &info,
        chars,
        bytes: &bytes,
        base,
    };
    let paragraph_first = rows.len();
    let mut from = 0usize;
    for to in cuts.iter().copied().chain([chars.len()]) {
        let row = line.lay(from, to, start, rows.len(), glyphs);
        rows.push(Row {
            first: rows.len() == paragraph_first,
            last: to == chars.len(),
            ..row
        });
        from = to + 1;
    }
    true
}

fn level_rtl(levels: &[unicode_bidi::Level], byte: Option<&usize>) -> bool {
    byte.and_then(|b| levels.get(*b))
        .is_some_and(|l| l.is_rtl())
}

fn along(
    setting: &Setting<'_, '_>,
    info: &ParagraphBidiInfo<'_>,
    chars: &[char],
    bytes: &[usize],
) -> Vec<f32> {
    let mut out = vec![0.0f32; chars.len() + 1];
    let level = |k: usize| bytes.get(k).and_then(|b| info.levels.get(*b)).copied();
    let mut a = 0usize;
    while a < chars.len() {
        let mut b = a + 1;
        while b < chars.len() && level(b) == level(a) {
            b += 1;
        }
        let run = chars.get(a..b).unwrap_or_default();
        let shaped = setting.shape(run, Some(level_rtl(&info.levels, bytes.get(a))));
        let end = if shaped.backwards { 0.0 } else { shaped.pen };
        let edges = carets(&shaped.spans, run.len(), end, shaped.backwards);
        for k in a..b {
            let width = match (edges.get(k - a), edges.get(k - a + 1)) {
                (Some(x0), Some(x1)) => (x1 - x0).abs(),
                _ => 0.0,
            };
            let before = out.get(k).copied().unwrap_or(0.0);
            if let Some(slot) = out.get_mut(k + 1) {
                *slot = before + width;
            }
        }
        a = b;
    }
    out
}

struct Line<'s, 'a, 'f> {
    setting: &'s Setting<'a, 'f>,
    info: &'s ParagraphBidiInfo<'s>,
    chars: &'s [char],
    bytes: &'s [usize],
    base: bool,
}

impl Line<'_, '_, '_> {
    fn lay(
        &self,
        from: usize,
        to: usize,
        start: usize,
        index: usize,
        glyphs: &mut Vec<Placed>,
    ) -> Row {
        let n = to.saturating_sub(from);
        let mut lead = vec![0.0f32; n];
        let mut trail = vec![0.0f32; n];
        let mut rtl = vec![self.base; n];
        let (levels, runs) = match (self.bytes.get(from), self.bytes.get(to)) {
            (Some(&a), Some(&b)) if a < b => self.info.visual_runs(a..b),
            _ => (Vec::new(), Vec::new()),
        };
        let mut pen = 0.0f32;
        let mut inked = false;
        for run in runs {
            let a = self.bytes.partition_point(|b| *b < run.start);
            let b = self.bytes.partition_point(|b| *b < run.end);
            let Some(slice) = self.chars.get(a..b) else {
                continue;
            };
            let shaped = self
                .setting
                .shape(slice, Some(level_rtl(&levels, Some(&run.start))));
            let end = if shaped.backwards { 0.0 } else { shaped.pen };
            let edges = carets(&shaped.spans, slice.len(), end, shaped.backwards);
            for k in a..b {
                let i = k - from;
                if let (Some(l), Some(t), Some(x0), Some(x1)) = (
                    lead.get_mut(i),
                    trail.get_mut(i),
                    edges.get(k - a),
                    edges.get(k - a + 1),
                ) {
                    *l = pen + x0;
                    *t = pen + x1;
                }
                if let Some(r) = rtl.get_mut(i) {
                    *r = shaped.backwards;
                }
            }
            inked |= !shaped.glyphs.is_empty();
            glyphs.extend(shaped.glyphs.into_iter().map(|g| Placed {
                ch: start + a + g.ch,
                line: index,
                x: g.x + pen,
                ..g
            }));
            pen += shaped.pen;
        }
        let width = if inked {
            (pen - self.setting.tracking).max(0.0)
        } else {
            0.0
        };
        let (near, far) = if self.base {
            (width, 0.0)
        } else {
            (0.0, width)
        };
        let at = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(near);
        let dir = |i: usize| rtl.get(i).copied().unwrap_or(self.base);
        let carets: Vec<f32> = (0..=n)
            .map(|k| {
                if k == n {
                    far
                } else if k > 0 && dir(k - 1) == self.base {
                    at(&trail, k - 1)
                } else if k > 0 || dir(0) == self.base {
                    at(&lead, k)
                } else {
                    near
                }
            })
            .collect();
        let middle = |i: usize| (at(&lead, i) + at(&trail, i)) * 0.5;
        let mut gaps: Vec<f32> = (0..n)
            .filter(|i| self.chars.get(from + i) == Some(&' '))
            .map(middle)
            .collect();
        gaps.sort_by(f32::total_cmp);
        #[allow(clippy::cast_precision_loss)]
        let left_of = |x: f32| gaps.partition_point(|g| *g < x) as f32;
        Row {
            start: start + from,
            width,
            spaces: carets.iter().map(|x| left_of(*x)).collect(),
            letters: (0..n).map(|i| left_of(middle(i))).collect(),
            carets,
            first: false,
            last: false,
        }
    }
}
