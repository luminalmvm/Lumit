//! Joining clips back together across a cut that changed nothing: two clips
//! that meet edge to edge and play straight on through one source, as a cut
//! with nothing done to either piece leaves them.

use super::*;
use lumit_core::anim::{Animation, Property};
use lumit_core::sequence::{placement, Fade};

/// `a` and `b` as one clip, where `b` carries straight on from `a`: the same
/// source, on from the moment `a` stops, nothing fading or dissolving at the
/// join, and alike in everything else, effects keyed on one clock. A
/// multicam clip takes `a`'s angle. `None` otherwise.
#[frb(ignore)]
fn joined(a: &Clip, b: &Clip) -> Option<Clip> {
    if a.place_end() != b.place_start
        || a.source_out != b.source_in
        || a.fade_out != Fade::default()
        || b.fade_in != Fade::default()
        || b.transition.is_some()
    {
        return None;
    }
    let mut joined = a.clone();
    joined.retime = match (&a.retime, &b.retime) {
        (None, None) => None,
        (Some(a_map), Some(b_map)) => Some(joined_map((a, a_map), (b, b_map))?),
        _ => return None,
    };
    joined.source_out = b.source_out;
    joined.place_duration = a.place_duration.checked_add(b.place_duration).ok()?;
    joined.fade_out = b.fade_out;
    joined.edges[1] = b.edges[1].clone();
    // The later piece's keys sit on its own clock, which starts where `a`'s
    // ends.
    let mut later = b.clone();
    later.shift_keys(a.place_duration);
    lumit_core::stabilise::span::rejoin_held(a, &mut later);
    later.retime = joined.retime.clone();
    later.source_in = a.source_in;
    later.place_start = a.place_start;
    later.place_duration = joined.place_duration;
    later.fade_in = a.fade_in;
    later.transition = a.transition.clone();
    later.edges[0] = a.edges[0].clone();
    later.angle = a.angle;
    later.link = a.link;
    later.linked_by_user = a.linked_by_user;
    later.group = a.group;
    lumit_core::edits::identity::adopt_clip(&mut later, &joined);
    (later == joined).then_some(joined)
}

fn joined_map((left, a): (&Clip, &Property), (right, b): (&Clip, &Property)) -> Option<Property> {
    let at = left.place_duration;
    if placement::uses_source_clock(a) || a.extra != b.extra {
        return None;
    }
    let (Animation::Keyframed(before), Animation::Keyframed(after)) = (&a.animation, &b.animation)
    else {
        return (a == b && matches!(a.animation, Animation::Static(_))).then(|| a.clone());
    };
    let (last, first) = (before.last()?, after.first()?);
    let changed = (left.end_speeds()?.1 - right.end_speeds()?.0).abs() > 1e-3;
    if last.time != at || first.time != Rational::ZERO || last.value != first.value || changed {
        return None;
    }
    let mut seam = *last;
    seam.interp_out = first.interp_out;
    let mut rest = Vec::with_capacity(after.len());
    for key in &after[1..] {
        let mut key = *key;
        key.time = key.time.checked_add(at).ok()?;
        rest.push(key);
    }
    let of = |keys: Vec<_>| Property {
        animation: Animation::Keyframed(keys),
        extra: a.extra.clone(),
    };
    let whole = of([&before[..before.len() - 1], &[seam], &rest].concat());
    let plain = of([&before[..before.len() - 1], &rest].concat());
    let spare = before
        .iter()
        .nth_back(1)
        .zip(after.get(1))
        .is_some_and(|(from, to)| {
            let (from, to) = (from.time.to_f64(), at.to_f64() + to.time.to_f64());
            (1..32).all(|i| {
                let t = from + (to - from) * f64::from(i) / 32.0;
                (plain.value_at(t) - whole.value_at(t)).abs() < 1e-9
            })
        });
    Some(if spare { plain } else { whole })
}

impl Edit<'_> {
    /// Join the named clips wherever two of them meet and the later carries
    /// straight on from the earlier. With `linked` the clips linked to them
    /// join too, and a pair whose linked clips cannot join stays apart, so
    /// linked clips stay paired.
    fn join(mut self, clips: &[Uuid], linked: bool) -> Cut {
        let ids = self.chosen(clips, linked)?;
        // Every join between two named clips: its row, and the two.
        let mut seams: Vec<(usize, Uuid, Uuid)> = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            let mut order: Vec<&Clip> = row.clips.iter().collect();
            order.sort_by_key(|c| c.place_start);
            for pair in order.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if ids.contains(&a.id) && ids.contains(&b.id) && joined(a, b).is_some() {
                    seams.push((r, a.id, b.id));
                }
            }
        }
        if linked {
            let link_of = |id: Uuid| {
                self.rows
                    .iter()
                    .flat_map(|row| &row.clips)
                    .find(|c| c.id == id)
                    .and_then(|c| c.link)
            };
            let links: Vec<(usize, Option<Uuid>, Option<Uuid>)> = seams
                .iter()
                .map(|(r, a, b)| (*r, link_of(*a), link_of(*b)))
                .collect();
            // A join stays where every other row holding a clip linked to
            // either side has a join between the same two links.
            seams.retain(|(r, a, b)| {
                let (la, lb) = (link_of(*a), link_of(*b));
                self.rows.iter().enumerate().all(|(rr, row)| {
                    let holds = row
                        .clips
                        .iter()
                        .any(|c| c.link.is_some() && (c.link == la || c.link == lb));
                    rr == *r || !holds || links.contains(&(rr, la, lb))
                })
            });
        }
        if seams.is_empty() {
            return Err(BridgeCutResult::Nothing.into());
        }
        for (r, row) in self.rows.iter_mut().enumerate() {
            if !seams.iter().any(|(sr, _, _)| *sr == r) {
                continue;
            }
            let mut order = std::mem::take(&mut row.clips);
            order.sort_by_key(|c| c.place_start);
            let mut out: Vec<Clip> = Vec::with_capacity(order.len());
            // The id the last clip out ends with, which a join is found by.
            let mut last: Option<Uuid> = None;
            for clip in order {
                let at_seam = last.is_some_and(|l| seams.contains(&(r, l, clip.id)));
                let id = clip.id;
                match out.last_mut() {
                    Some(prev) if at_seam => match joined(prev, &clip) {
                        Some(both) => *prev = both,
                        None => out.push(clip),
                    },
                    _ => out.push(clip),
                }
                last = Some(id);
            }
            row.clips = out.into();
        }
        self.commit()
    }
}

impl CompositionReference {
    /// **Join**: wherever two named clips meet and the later carries
    /// straight on from the earlier, they become one clip, as before a cut
    /// that changed nothing. A multicam clip takes the earlier piece's angle.
    /// With `linked` their linked clips join too. `Nothing` where none can.
    #[frb(sync)]
    pub fn cut_join(&self, clips: Vec<Uuid>, linked: bool) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.join(&clips, linked))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::sequence::geometry::{PicturePlacement, Sizing};

    #[test]
    fn halves_whose_settings_or_place_differ_stay_apart() {
        let r = |n: i64| Rational::new(n, 1).unwrap();
        let mut whole = Clip::new(ClipSource::Comp(Uuid::now_v7()), r(0), r(8), r(0), r(8));
        whole.inputs = lumit_core::fx::builtins::instantiate("glow");
        let (a, mut b) = whole.cut(r(4)).unwrap();
        assert!(joined(&a, &b).is_some());
        b.inputs = lumit_core::fx::builtins::instantiate("curves");
        assert!(joined(&a, &b).is_none());
        let mut picture = Clip::new(ClipSource::Comp(Uuid::now_v7()), r(0), r(8), r(0), r(8));
        picture
            .effects
            .extend(lumit_core::fx::builtins::instantiate("glow"));
        let size = (1920.0, 1080.0);
        let mut placed = PicturePlacement::new(size, size, Sizing::Fit);
        placed.transform.position_x.animation = Animation::Keyframed(
            [(0, 0.0), (8, 800.0)]
                .map(|(at, value)| Keyframe {
                    time: r(at),
                    value,
                    interp_in: SideInterp::Linear,
                    interp_out: SideInterp::Linear,
                })
                .to_vec(),
        );
        picture.placement = Some(Box::new(placed));
        let (a, mut b) = picture.cut(r(4)).unwrap();
        assert_eq!(joined(&a, &b).unwrap().placement, picture.placement);
        let moved = &mut b.placement.as_mut().unwrap().transform.position_y;
        moved.animation = Animation::Static(20.0);
        assert!(joined(&a, &b).is_none());
    }

    #[test]
    fn halves_of_a_retimed_clip_join_and_play_as_before() {
        let r = |n: i64| Rational::new(n, 1).unwrap();
        let source = ClipSource::Footage(Uuid::now_v7());
        let mut fast = Clip::new(source, r(0), r(8), r(0), r(8));
        fast.set_speed(r(2), r(2)).unwrap();
        let mut ramp = Clip::new(source, r(0), r(8), r(0), r(8));
        ramp.set_speed(r(1), r(3)).unwrap();
        for (whole, same) in [(&fast, true), (&ramp, false)] {
            let at = whole.place_duration.checked_div(r(3)).unwrap();
            let (a, mut b) = whole.cut(at).unwrap();
            let again = joined(&a, &b).unwrap();
            assert_eq!(again.ramp_view().is_some(), same);
            for step in 0..=24 {
                let t = whole.place_duration.to_f64() * f64::from(step) / 24.0;
                let (was, now) = (whole.source_time(t), again.source_time(t));
                assert!((was - now).abs() < 1e-6, "{was} became {now} at {t}");
            }
            b.set_speed(r(5), r(5)).unwrap();
            assert!(joined(&a, &b).is_none(), "one half plays faster");
        }
    }

    #[test]
    fn halves_that_were_only_cut_join_whatever_picture_they_are_held_on() {
        use lumit_core::anim::Property;
        use lumit_core::model::EffectValue;
        let r = |n: i64, d: i64| Rational::new(n, d).unwrap();
        let hold = |clip: &mut Clip, at: f64| {
            let rows = &mut clip.effects[0].params;
            let row = rows.iter_mut().find(|p| p.id == "reference").unwrap();
            row.value = EffectValue::Float(Property::fixed(at));
        };
        let source = ClipSource::Footage(Uuid::now_v7());
        let mut whole = Clip::new(source, r(0, 1), r(2, 1), r(0, 1), r(2, 1));
        whole
            .effects
            .extend(lumit_core::fx::builtins::instantiate("stabilise"));
        for held in 0..60 {
            hold(&mut whole, f64::from(held) / 30.0);
            for at in 1..60 {
                let (a, mut b) = whole.cut(r(at, 30)).unwrap();
                let again = joined(&a, &b);
                assert!(again.is_some(), "held at {held}, cut at {at}");
                let was = whole.effects[0].param("reference");
                assert_eq!(again.unwrap().effects[0].param("reference"), was);
                hold(&mut b, 9.0);
                assert!(joined(&a, &b).is_none(), "held elsewhere");
            }
        }
    }
}
