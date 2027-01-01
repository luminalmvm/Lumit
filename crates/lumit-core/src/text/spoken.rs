use super::selector::{RangeSelector, SelectorBasis, SelectorMode, SelectorShape};
use super::SpokenWord;

/// How far a change has got at `t`, 0 to 1 through it, in this shape.
pub(super) fn curve(shape: SelectorShape, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match shape {
        SelectorShape::Square => f64::from(u8::from(t >= 1.0)),
        SelectorShape::Ramp
        | SelectorShape::RampDown
        | SelectorShape::Triangle
        | SelectorShape::Custom => t,
        SelectorShape::Smooth | SelectorShape::Bell => t * t * (3.0 - 2.0 * t),
        SelectorShape::Round => (1.0 - (1.0 - t) * (1.0 - t)).sqrt(),
        // Overshoots by about a tenth on the way, then settles at one.
        SelectorShape::Bounce => {
            let (k, u) = (1.701_58, t - 1.0);
            1.0 + (k + 1.0) * u * u * u + k * u * u
        }
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub(super) fn caption_weights(
    selector: &RangeSelector,
    text: &str,
    count: usize,
    lt: f64,
    span: super::selector::CaptionSpan,
) -> Vec<f32> {
    let exit = selector.mode == SelectorMode::CaptionOut;
    let frames = f64::from(selector.caption_frames.unwrap_or(30).max(1));
    let t = if exit {
        1. - (span.end - lt) * span.fps / frames
    } else {
        (lt - span.start) * span.fps / frames
    };
    let custom = selector.custom_table();
    let weight = |at: f64| {
        let at = at.clamp(0., 1.);
        if exit && selector.shape == SelectorShape::Bounce {
            return 1. - curve(selector.shape, 1. - at) as f32;
        }
        let eased = match &custom {
            Some(table) => crate::fx::cpu::curve_at(at as f32, table),
            None => curve(selector.shape, at) as f32,
        };
        if exit {
            eased
        } else {
            1. - eased
        }
    };
    let Some(stagger) = selector.caption_stagger.filter(|&s| s > 0) else {
        return vec![weight(t); count];
    };
    let (indices, units) = super::unit_indices(text, selector.basis);
    if units <= 1 {
        return vec![weight(t); count];
    }
    let ranks = selector.stagger_ranks(units);
    let last = ranks.iter().copied().max().unwrap_or(0) as f64;
    let delay = f64::from(stagger.min(100)) / 100. / (last + 1.);
    let active = 1. - last * delay;
    let weights: Vec<_> = ranks
        .into_iter()
        .map(|rank| weight((t - rank as f64 * delay) / active))
        .collect();
    indices
        .into_iter()
        .map(|id| weights.get(id).copied().unwrap_or(0.))
        .collect()
}

fn change(shape: SelectorShape, ease: f64, since: f64) -> f64 {
    if shape == SelectorShape::Square || !(ease > 0.0 && ease.is_finite()) {
        return f64::from(u8::from(since >= 0.0));
    }
    curve(shape, since / ease)
}

/// Each of `count` characters' weight from the spoken words at layer time
/// `lt`. Nothing when there are no words, so the selector reaches no letter.
pub(super) fn weights(
    selector: &RangeSelector,
    count: usize,
    lt: f64,
    spoken: &[SpokenWord],
) -> Vec<f32> {
    if spoken.is_empty() {
        return Vec::new();
    }
    let mut owner: Vec<Option<&SpokenWord>> = vec![None; count];
    for word in spoken {
        for slot in owner
            .get_mut(word.chars.start.min(count)..word.chars.end.min(count))
            .into_iter()
            .flatten()
        {
            *slot = Some(word);
        }
    }
    let letters = selector.basis == SelectorBasis::Characters;
    if !letters {
        // The characters between two words go with the word before.
        let mut before = None;
        for slot in &mut owner {
            match slot {
                Some(_) => before = *slot,
                None => *slot = before,
            }
        }
    }
    let (mode, shape, ease) = (selector.mode, selector.shape, selector.ease);
    let custom = selector.custom_table();
    let said = |moment: f64| {
        if let Some(table) = &custom {
            if ease > 0. && ease.is_finite() {
                #[allow(clippy::cast_possible_truncation)]
                let u = ((lt - moment) / ease).clamp(0., 1.) as f32;
                return f64::from(crate::fx::cpu::curve_at(u, table));
            }
        }
        change(shape, ease, lt - moment)
    };
    owner
        .iter()
        .enumerate()
        .map(|(c, word)| {
            let w = match (word, mode) {
                // A character in no word counts as already said.
                (None, SelectorMode::Said) => 1.0,
                (None, _)
                | (
                    Some(_),
                    SelectorMode::Range | SelectorMode::CaptionIn | SelectorMode::CaptionOut,
                ) => 0.0,
                (Some(word), SelectorMode::Said | SelectorMode::Unsaid) => {
                    let moment = if letters {
                        #[allow(clippy::cast_precision_loss)] // a word is far shorter than 2^52
                        let at = c.saturating_sub(word.chars.start) as f64
                            / word.chars.len().max(1) as f64;
                        word.start + at * (word.end - word.start)
                    } else {
                        word.start
                    };
                    if mode == SelectorMode::Said {
                        said(moment)
                    } else {
                        1.0 - said(moment)
                    }
                }
                (Some(word), SelectorMode::Current) => said(word.start) - said(word.end),
                (Some(word), SelectorMode::Emphasis) => f64::from(u8::from(word.emphasis)),
            };
            #[allow(clippy::cast_possible_truncation)]
            let w = w as f32;
            w
        })
        .collect()
}
