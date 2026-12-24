use super::selector::{Near, RangeSelector, SelectorCombine, SelectorKind, SelectorMode};
use super::{
    axis_tag, is_static_hundred, spoken, unit_indices, GlyphAxes, GlyphXform, SpokenWord,
    TextAnimator, MAX_ANIMATED_AXES,
};

/// How animator weights `acc` from the selectors above and `w` from the next
/// one are put together under that one's mode. `w` is the selector's own
/// weight, not turned over.
fn combine(acc: f32, w: f32, subtract: bool, mode: SelectorCombine) -> f32 {
    if subtract {
        // Down to nothing, not below, unless the weights above were already.
        return (acc - w).max(acc.min(0.0));
    }
    match mode {
        // Up to the whole way, not past it, unless a weight already was.
        SelectorCombine::Add => (acc + w).min(acc.max(w).max(1.0)),
        SelectorCombine::Intersect => acc * w,
        SelectorCombine::Min => acc.min(w),
        SelectorCombine::Max => acc.max(w),
        SelectorCombine::Difference => (acc - w).abs(),
    }
}

/// Each of `text`'s `count` characters' weight from one selector at `lt`,
/// turned over when it is set to Subtract.
fn selector_weights(
    selector: &RangeSelector,
    text: &str,
    count: usize,
    lt: f64,
    spoken: &[SpokenWord],
    near: &Near,
) -> Vec<f32> {
    if selector.mode != SelectorMode::Range {
        return spoken::weights(selector, count, lt, spoken);
    }
    let (units, total) = unit_indices(text, selector.basis);
    let weights = match selector.kind {
        SelectorKind::Range => selector.weights_at(total, lt),
        SelectorKind::Wiggly => selector.wiggly_weights(total, lt),
        SelectorKind::Stagger => selector.stagger_weights(total, lt),
        SelectorKind::Proximity => {
            let mut sums = vec![([0.0f32; 2], 0u32); total];
            for (ch, unit) in units.iter().enumerate() {
                if let (Some(Some(m)), Some(sum)) = (near.middles.get(ch), sums.get_mut(*unit)) {
                    sum.0[0] += m[0];
                    sum.0[1] += m[1];
                    sum.1 += 1;
                }
            }
            #[allow(clippy::cast_precision_loss)]
            let middles: Vec<Option<[f32; 2]>> = sums
                .iter()
                .map(|(s, n)| (*n > 0).then(|| [s[0] / *n as f32, s[1] / *n as f32]))
                .collect();
            selector.proximity_weights(&middles, near.target(selector.target), lt)
        }
    };
    let at = |u: &usize| weights.get(*u).copied().unwrap_or(0.0);
    units.iter().map(at).collect()
}

/// How far each character is reached by `animators[index]`'s selectors, all
/// of them put together, at `lt`, before its Amount. Following another
/// animator reads that one's instead; a chain of follows ends after a few,
/// so two animators following each other reach nothing.
#[allow(clippy::too_many_arguments)]
fn animator_selection(
    animators: &[TextAnimator],
    index: usize,
    text: &str,
    count: usize,
    lt: f64,
    spoken: &[SpokenWord],
    near: &Near,
    depth: u8,
) -> Vec<f32> {
    let animator = &animators[index];
    if let Some(name) = &animator.follow {
        if depth >= 8 {
            return Vec::new();
        }
        let followed = animators
            .iter()
            .enumerate()
            .find(|(i, a)| *i != index && a.name == *name);
        if let Some((other, _)) = followed {
            let at = lt - animator.follow_offset;
            return animator_selection(animators, other, text, count, at, spoken, near, depth + 1);
        }
    }
    let mut out: Vec<f32> = Vec::new();
    for (k, selector) in animator.all_selectors().enumerate() {
        if k == 0 {
            out = selector_weights(selector, text, count, lt, spoken, near);
            continue;
        }
        // The selector's own weight, not turned over. One reaching nothing
        // (spoken words with no words) is all nought.
        let plain = selector.invert.then(|| RangeSelector {
            invert: false,
            ..selector.clone()
        });
        let own = plain.as_ref().unwrap_or(selector);
        let mut w = selector_weights(own, text, count, lt, spoken, near);
        w.resize(count, 0.0);
        if out.is_empty() {
            out = vec![0.0; count];
        }
        for (acc, w) in out.iter_mut().zip(&w) {
            *acc = combine(*acc, *w, selector.invert, selector.combine);
        }
    }
    out
}

#[must_use]
pub(super) fn glyph_xforms_near(
    animators: &[TextAnimator],
    text: &str,
    lt: f64,
    spoken: &[SpokenWord],
    near: &Near,
) -> Vec<GlyphXform> {
    if animators.is_empty() {
        return Vec::new();
    }
    let count = text.chars().count();
    if count == 0 {
        return Vec::new();
    }
    let mut out = vec![GlyphXform::default(); count];
    for index in counting_animators(animators) {
        let animator = &animators[index];
        let mut weights = animator_selection(animators, index, text, count, lt, spoken, near, 0);
        if weights.is_empty() {
            continue;
        }
        // The animator's own Amount scales every letter's weight.
        if !is_static_hundred(&animator.amount) {
            #[allow(clippy::cast_possible_truncation)] // a weight
            let amount = (animator.amount.value_at(lt) / 100.0) as f32;
            let amount = if amount.is_finite() { amount } else { 0.0 };
            for w in &mut weights {
                *w *= amount;
            }
        }
        #[allow(clippy::cast_possible_truncation)] // degrees, px and em/1000, f32 pictures
        let (skew, skew_axis, tracking, blur, char_offset) = (
            animator.skew.value_at(lt) as f32,
            animator.skew_axis.value_at(lt) as f32,
            animator.tracking.value_at(lt) as f32,
            animator.blur.value_at(lt) as f32,
            animator.character_offset.value_at(lt) as f32,
        );
        #[allow(clippy::cast_possible_truncation)]
        let axes: Vec<([u8; 4], f32)> = animator
            .axes
            .iter()
            .filter_map(|a| Some((axis_tag(&a.tag)?, a.value.value_at(lt) as f32)))
            .filter(|(_, v)| v.is_finite())
            .collect();
        #[allow(clippy::cast_possible_truncation)]
        let (px, py, rot, sx, sy, opacity, fr, fg, fb) = (
            animator.position_x.value_at(lt) as f32,
            animator.position_y.value_at(lt) as f32,
            animator.rotation.value_at(lt) as f32,
            animator.scale_x.value_at(lt) as f32 / 100.0,
            animator.scale_y.value_at(lt) as f32 / 100.0,
            animator.opacity.value_at(lt) as f32 / 100.0,
            animator.fill_r.value_at(lt) as f32,
            animator.fill_g.value_at(lt) as f32,
            animator.fill_b.value_at(lt) as f32,
        );
        #[allow(clippy::cast_possible_truncation)]
        let (depth, turn_x, turn_y) = (
            animator.position_z.value_at(lt) as f32,
            animator.rotation_x.value_at(lt) as f32,
            animator.rotation_y.value_at(lt) as f32,
        );
        #[allow(clippy::cast_possible_truncation)]
        let (box_opacity, box_colour) = (
            animator.box_opacity.value_at(lt) as f32 / 100.0,
            [
                animator.box_r.value_at(lt) as f32,
                animator.box_g.value_at(lt) as f32,
                animator.box_b.value_at(lt) as f32,
            ],
        );
        for (x, &w) in out.iter_mut().zip(&weights) {
            if w == 0.0 {
                continue;
            }
            x.position[0] += w * px;
            x.position[1] += w * py;
            x.rotation += w * rot;
            x.depth += w * depth;
            x.turn[0] += w * turn_x;
            x.turn[1] += w * turn_y;
            // A scale of 100 % has to leave the letter alone at every weight,
            // so the weight interpolates from 1 rather than from 0.
            x.scale[0] *= 1.0 + w * (sx - 1.0);
            x.scale[1] *= 1.0 + w * (sy - 1.0);
            x.opacity *= 1.0 + w * (opacity - 1.0);
            x.fill[0] += w * fr;
            x.fill[1] += w * fg;
            x.fill[2] += w * fb;
            x.skew += w * skew;
            if w * skew != 0.0 {
                // The line it slants along is not an amount: the latest wins.
                x.skew_axis = skew_axis;
            }
            x.tracking += w * tracking;
            x.blur += (w * blur).max(0.0);
            x.char_offset += w * char_offset;
            for (tag, value) in &axes {
                x.axes.mix(*tag, *value, w);
            }
            // A later animator's box lies over an earlier one's.
            let a = (w * box_opacity).clamp(0.0, 1.0);
            if a > 0.0 {
                let under = x.plate[3] * (1.0 - a);
                let total = a + under;
                for (c, top) in box_colour.iter().enumerate() {
                    x.plate[c] = (top * a + x.plate[c] * under) / total;
                }
                x.plate[3] = total;
            }
        }
    }
    out
}

/// The animators that count: those switched on, and of those only the
/// soloed ones while any is.
#[must_use]
pub fn counting_animators(animators: &[TextAnimator]) -> Vec<usize> {
    let solo = animators.iter().any(|a| a.enabled && a.solo);
    (0..animators.len())
        .filter(|&i| animators[i].enabled && (!solo || animators[i].solo))
        .collect()
}

impl GlyphAxes {
    /// Move the letter towards `value` on `tag` by `weight`. A ninth axis is
    /// dropped.
    pub fn mix(&mut self, tag: [u8; 4], value: f32, weight: f32) {
        let len = usize::from(self.len);
        let i = match self.tags[..len].iter().position(|t| *t == tag) {
            Some(i) => i,
            None if len < MAX_ANIMATED_AXES => {
                self.tags[len] = tag;
                self.keep[len] = 1.0;
                self.add[len] = 0.0;
                self.len += 1;
                len
            }
            None => return,
        };
        self.keep[i] *= 1.0 - weight;
        self.add[i] = self.add[i] * (1.0 - weight) + weight * value;
    }

    pub fn resolved<'a>(
        &'a self,
        base: &'a dyn Fn([u8; 4]) -> f32,
    ) -> impl Iterator<Item = ([u8; 4], f32)> + 'a {
        (0..usize::from(self.len)).map(move |i| {
            let tag = self.tags[i];
            (tag, self.keep[i] * base(tag) + self.add[i])
        })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}
