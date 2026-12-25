use super::{active_clip, Clip};

const MEET: f64 = 1e-6;

#[must_use]
pub fn carries_on(a: &Clip, b: &Clip) -> bool {
    let end = b.place_start;
    if a.place_end() != end || a.source != b.source || a.angle != b.angle {
        return false;
    }
    match (&a.retime, &b.retime) {
        (None, None) => a.source_out == b.source_in,
        (Some(_), Some(_)) => {
            let at = end.to_f64();
            (a.source_time(at) - b.source_time(at)).abs() < MEET
        }
        _ => false,
    }
}

#[must_use]
pub fn same_shot(clips: &[Clip], a: f64, b: f64) -> bool {
    let (from, to) = (active_clip(clips, a.min(b)), active_clip(clips, a.max(b)));
    let (Some(mut from), Some(to)) = (from, to) else {
        return from.is_none() && to.is_none();
    };
    for _ in clips {
        if from.id == to.id {
            return true;
        }
        let Some(next) = clips.iter().find(|next| carries_on(from, next)) else {
            return false;
        };
        from = next;
    }
    false
}

pub fn through<'a>(ordered: &[&'a Clip], clip: &Clip, worn: &str) -> Vec<&'a Clip> {
    let wears = |c: &Clip| {
        let mut on = c.effects.iter().filter(|e| e.enabled);
        c.fx && on.any(|e| e.effect.match_name == worn)
    };
    let Some(at) = ordered.iter().position(|c| c.id == clip.id) else {
        return Vec::new();
    };
    let joins = |i: usize| match (ordered.get(i), ordered.get(i + 1)) {
        (Some(a), Some(b)) => carries_on(a, b) && wears(a) && wears(b),
        _ => false,
    };
    let first = (0..at).rev().take_while(|i| joins(*i)).last().unwrap_or(at);
    let last = (at..)
        .take_while(|i| joins(*i))
        .last()
        .map_or(at, |i| i + 1);
    ordered[first..=last].to_vec()
}

#[must_use]
pub fn ordered(clips: &[Clip]) -> Vec<&Clip> {
    let mut order: Vec<&Clip> = clips.iter().collect();
    order.sort_by_key(|c| c.place_start);
    order
}
