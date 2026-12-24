use lumit_core::text::GlyphXform;

use crate::{styled, BlockLayout, TextBlock};

#[must_use]
pub fn tracked(
    laid: &BlockLayout,
    block: &TextBlock<'_>,
    xforms: &[GlyphXform],
) -> Option<BlockLayout> {
    use lumit_core::text::TextAlign;
    if xforms.iter().all(|x| x.tracking == 0.0) {
        return None;
    }
    let em = block.size.clamp(1.0, styled::MAX_SIZE) / 1000.0;
    let share = match block.paragraph.align {
        TextAlign::Left => 0.0,
        TextAlign::Centre => 0.5,
        TextAlign::Right => 1.0,
    };
    let mut out = laid.clone();
    for line in &mut out.lines {
        if line.carets.windows(2).any(|c| c[1] < c[0]) {
            continue;
        }
        let letters = line.carets.len().saturating_sub(1);
        let mut pushed = vec![0.0f32; letters + 1];
        let mut total = 0.0;
        for k in 1..letters {
            let gain = xforms.get(line.start + k - 1).map_or(0.0, |x| x.tracking);
            total += if gain.is_finite() { gain * em } else { 0.0 };
            pushed[k] = total;
        }
        pushed[letters] = total;
        for (caret, by) in line.carets.iter_mut().zip(pushed) {
            *caret += by - total * share;
        }
    }
    Some(out)
}
