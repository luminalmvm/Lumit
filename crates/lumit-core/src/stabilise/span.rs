use super::analysis::{self, Filed};
use super::path::sigma_frames;
use super::rows::{choice, Reader};
use crate::anim::{remapped, Animation};
use crate::fx::effects::stabilise::{EDGES_DEFAULT, EDGES_FILL, MATCH_NAME, RESULT_NO_MOTION};
use crate::model::{EffectInstance, EffectValue};
use crate::planes::sources::wearing;
use crate::sequence::Clip;
use crate::time::{on_grid, Rational};

const PIECES_FROM: u32 = 2;
const SAME_MOMENT: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Reads {
    #[default]
    Whole,
    Between((f64, f64)),
    Pieces((f64, f64)),
}

#[must_use]
pub fn in_pieces(inst: &EffectInstance) -> bool {
    inst.effect.version >= PIECES_FROM && choice(inst, "frames", 0) != 0
}

#[must_use]
pub fn reads(r: &Reader<'_>) -> Reads {
    let Some(span) = crate::planes::source_span(r.inst, Some(r.layer), r.comp) else {
        return Reads::Whole;
    };
    if !in_pieces(r.inst) {
        return Reads::Between(span);
    }
    let (mut from, mut to) = crate::planes::source_walked(r.inst, r.layer, r.comp).unwrap_or(span);
    if let Some((at, shown)) = held_on(r) {
        if at != 0.0 && shown.is_finite() {
            (from, to) = (from.min(shown), to.max(shown));
        }
    }
    let beside = beside(r);
    Reads::Pieces(((from - beside).max(0.0), to + beside))
}

#[must_use]
pub fn filed_for(r: &Reader<'_>) -> Option<Filed> {
    let asked = std::cell::OnceCell::new();
    analysis::filed_over(r.inst.id, |filed| {
        let a = &filed.analysis;
        let Reads::Pieces((from, to)) = *asked.get_or_init(|| reads(r)) else {
            return (a.first, a.first);
        };
        let rate = super::shown::rate(r.doc, r.layer, a);
        let pick = |t| crate::pixels::frame_pick(t, rate, filed.clip, false, None).0 as i64;
        (pick(from), pick(to))
    })
}

#[must_use]
pub fn runs_out(r: &Reader<'_>, lt: f64) -> bool {
    if !in_pieces(r.inst) {
        return false;
    }
    let Some(filed) = filed_for(r).filter(|f| f.clip > 0) else {
        return false;
    };
    let (from, to) = match reads(r) {
        Reads::Pieces(span) if r.layer.retime.is_none() => span,
        _ => {
            let at = r.layer.source_time_at(lt);
            (at, at)
        }
    };
    let a = &filed.analysis;
    let rate = super::shown::rate(r.doc, r.layer, a);
    let pick = |t| crate::pixels::frame_pick(t, rate, filed.clip, false, None).0 as i64;
    pick(from) < a.first || pick(to) >= a.first + i64::from(a.frames)
}

pub(super) fn held_on(r: &Reader<'_>) -> Option<(f64, f64)> {
    if choice(r.inst, "result", 0) != RESULT_NO_MOTION {
        return None;
    }
    let at = r.float("reference", 0.0, 0.0);
    let raw = r.comp.layers.iter().find(|l| l.id == r.layer.id);
    let shown = match raw.and_then(|l| wearing(l, r.inst.id)) {
        Some(clip) => held_at(clip, at),
        None => r.layer.source_time_at(at),
    };
    Some((at, shown))
}

pub(crate) fn held_at(clip: &Clip, at: f64) -> f64 {
    let ends = clip.speed_ends();
    let past = ends.and_then(|[first, last]| {
        let end = if at < first.time {
            first
        } else {
            Some(last).filter(|l| at > l.time)?
        };
        Some(on_grid(end.source + (at - end.time) * end.speed))
    });
    past.unwrap_or_else(|| clip.source_time(clip.place_start.to_f64() + at))
}

fn moment_of(clip: &Clip, source: f64, guess: f64) -> f64 {
    let Some([first, last]) = clip.speed_ends() else {
        return guess;
    };
    if (held_at(clip, guess) - source).abs() < SAME_MOMENT {
        return guess;
    }
    let [before, after] = [first, last].map(|end| end.time + (source - end.source) / end.speed);
    if before < first.time {
        before
    } else if after > last.time {
        after
    } else {
        guess
    }
}

fn reference(inst: &EffectInstance) -> Option<&Animation> {
    match inst.param("reference")? {
        EffectValue::Float(p) if inst.effect.match_name == MATCH_NAME => Some(&p.animation),
        _ => None,
    }
}

fn set_reference(inst: &mut EffectInstance, to: Animation) {
    for row in inst.params.iter_mut().filter(|p| p.id == "reference") {
        if let EffectValue::Float(p) = &mut row.value {
            p.animation = to.clone();
        }
    }
}

const UNSET: Animation = Animation::Static(0.0);

pub(crate) fn shift_reference(effects: &mut [EffectInstance], delta: Rational) {
    for inst in effects {
        let at = reference(inst).filter(|at| **at != UNSET);
        if let Some(moved) = at.and_then(|at| remapped(at, 1.0, delta.to_f64())) {
            set_reference(inst, moved);
        }
    }
}

pub fn keep_held(was: &Clip, now: &mut Clip, from: Rational, speed: Rational) {
    let (from, speed) = (from.to_f64(), speed.to_f64());
    let moved: Vec<_> = was
        .effects
        .iter()
        .map(|inst| match reference(inst)? {
            at if *at == UNSET => None,
            Animation::Static(at) => {
                let guess = (at - from) / speed;
                let kept = moment_of(now, held_at(was, *at), guess);
                Some(Animation::Static(kept))
            }
            keyed => remapped(keyed, 1.0 / speed, -from / speed),
        })
        .collect();
    for (inst, at) in now.effects.iter_mut().zip(moved) {
        if let Some(at) = at {
            set_reference(inst, at);
        }
    }
}

pub fn rejoin_held(whole: &Clip, piece: &mut Clip) {
    let same = |at: f64, own: f64| (held_at(whole, at) - held_at(piece, own)).abs() < SAME_MOMENT;
    let pairs = whole.effects.iter().zip(&piece.effects);
    let moved: Vec<_> = pairs
        .map(|(was, inst)| match (reference(was)?, reference(inst)?) {
            (Animation::Static(at), Animation::Static(own)) if same(*at, *own) => {
                Some(Animation::Static(*at))
            }
            (_, own) if *own == UNSET => None,
            (_, own) => remapped(own, 1.0, whole.place_duration.to_f64()),
        })
        .collect();
    for (inst, at) in piece.effects.iter_mut().zip(moved) {
        if let Some(at) = at {
            set_reference(inst, at);
        }
    }
}

fn beside(r: &Reader<'_>) -> f64 {
    let smoothed = if held_on(r).is_some() {
        0.0
    } else {
        3.0 * sigma_frames(most_smoothness(r).clamp(0.0, 300.0), 1.0)
    };
    let filled = if choice(r.inst, "edges", EDGES_DEFAULT) == EDGES_FILL {
        r.float("fill_from", 0.0, 0.5).clamp(0.0, 10.0)
    } else {
        0.0
    };
    smoothed.max(filled)
}

fn most_smoothness(r: &Reader<'_>) -> f64 {
    if let Some(EffectValue::Float(p)) = r.inst.param("smoothness") {
        if let Animation::Keyframed(keys) = &p.animation {
            return keys.iter().map(|k| k.value).fold(0.0, f64::max);
        }
    }
    r.float("smoothness", 0.0, 50.0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::anim::{Keyframe, Property, SideInterp};
    use crate::fx::builtins::{backfill_builtin_params, instantiate};
    use crate::model::{Composition, Document, Layer, LayerKind, LinearColour};
    use crate::sequence::{Clip, ClipSource};
    use crate::time::{CompTime, Duration, FrameRate};
    use std::sync::Arc;
    use uuid::Uuid;

    fn set(inst: &mut EffectInstance, id: &str, value: EffectValue) {
        inst.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
    }

    fn secs(n: i64) -> CompTime {
        CompTime(Rational::new(n, 1).unwrap())
    }

    fn piece_of_a_clip() -> (Composition, Layer) {
        let mut layer = crate::edits::base_layer(
            "piece".into(),
            LayerKind::Footage { item: Uuid::nil() },
            Rational::new(600, 1).unwrap(),
            Default::default(),
        );
        (layer.in_point, layer.out_point) = (secs(100), secs(104));
        let comp = Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: Uuid::now_v7(),
            name: "c".into(),
            width: 64,
            height: 36,
            frame_rate: FrameRate::new(25, 1).unwrap(),
            duration: Duration(Rational::new(600, 1).unwrap()),
            background: LinearColour([0.0, 0.0, 0.0, 1.0]),
            work_area: None,
            layers: vec![layer.clone()],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        (comp, layer)
    }

    fn clip_of(comp: &mut Composition, layer: &mut Layer, clips: Vec<Clip>) {
        layer.kind = LayerKind::Sequence {
            clips: clips.into(),
        };
        comp.layers = vec![layer.clone()];
    }

    fn secs_of(n: i64) -> Rational {
        Rational::new(n, 1).unwrap()
    }

    fn holding(at: f64) -> Clip {
        let mut inst = instantiate(MATCH_NAME).unwrap();
        set(&mut inst, "result", EffectValue::Choice(RESULT_NO_MOTION));
        let at = EffectValue::Float(Property::fixed(at));
        set(&mut inst, "reference", at);
        let source = ClipSource::Footage(Uuid::nil());
        let [three, four, seven] = [3, 4, 7].map(secs_of);
        let mut clip = Clip::new(source, three, seven, secs_of(100), four);
        clip.effects = vec![inst];
        clip
    }

    fn held(row: &[&Clip]) -> Vec<f64> {
        let (mut comp, mut layer) = piece_of_a_clip();
        let clips = row.iter().map(|c| (*c).clone()).collect();
        clip_of(&mut comp, &mut layer, clips);
        let shown = row.iter().map(|clip| {
            let inst = &clip.effects[0];
            let r = Reader {
                doc: &Arc::new(Document::new()),
                comp: &comp,
                layer: &crate::planes::sources::played(&layer, inst.id),
                inst,
            };
            held_on(&r).unwrap().1
        });
        shown.collect()
    }

    #[test]
    fn a_clip_is_held_on_the_same_picture_when_it_moves_and_when_it_is_cut() {
        let clip = holding(1.5);
        let (left, right) = clip.cut(secs_of(102)).unwrap();
        let moved = clip.slide(secs_of(-1)).unwrap();
        assert_eq!(held(&[&clip]), [4.5]);
        assert_eq!(held(&[&moved]), [4.5]);
        assert_eq!(held(&[&left, &right]), [4.5, 4.5]);
        let (mut comp, mut layer) = piece_of_a_clip();
        clip_of(&mut comp, &mut layer, vec![left, right.clone()]);
        let inst = &right.effects[0];
        let played = crate::planes::sources::played(&layer, inst.id);
        let Reads::Pieces((from, _)) = read_by(&comp, &played, inst) else {
            panic!("a new one reads in pieces");
        };
        assert_eq!(from, 4.5, "the picture it is held on is analysed");

        let mut smooth = clip.clone();
        let result = |inst: &mut EffectInstance, to| set(inst, "result", EffectValue::Choice(to));
        result(&mut smooth.effects[0], 0);
        let mut trimmed = smooth.trim_start(secs_of(101)).unwrap();
        result(&mut trimmed.effects[0], RESULT_NO_MOTION);
        assert_eq!(held(&[&trimmed]), [4.5], "trimmed while it was not read");
    }

    #[test]
    fn a_reference_nobody_set_stays_on_the_first_picture_shown() {
        let clip = holding(0.0);
        assert_eq!(held(&[&clip]), [3.0]);
        let (left, right) = clip.cut(secs_of(102)).unwrap();
        assert_eq!(held(&[&left, &right]), [3.0, 5.0]);
        let trimmed = clip.trim_start(secs_of(101)).unwrap();
        assert_eq!(held(&[&trimmed]), [4.0]);
        assert_eq!(held(&[&clip.extend_start(secs_of(99)).unwrap()]), [2.0]);
        for clip in [left, right, trimmed] {
            assert_eq!(reference(&clip.effects[0]), Some(&UNSET));
        }
    }

    fn played_at(keys: [(i64, f64); 2], sides: [SideInterp; 2]) -> Option<Property> {
        let [first, last] = [0, 1].map(|i| Keyframe {
            time: secs_of(keys[i].0),
            value: keys[i].1,
            interp_in: sides[i],
            interp_out: sides[i],
        });
        Some(Property {
            animation: Animation::Keyframed(vec![first, last]),
            extra: serde_json::Map::new(),
        })
    }

    #[test]
    fn a_clip_with_a_speed_of_its_own_is_held_on_the_same_picture() {
        let eased = |speed| SideInterp::Bezier {
            speed,
            influence: 0.4,
        };
        let straight = [SideInterp::Linear; 2];
        for retime in [
            played_at([(0, 3.0), (4, 5.0)], straight),
            played_at([(0, 7.0), (4, 3.0)], straight),
            played_at([(0, 3.0), (4, 5.0)], [eased(0.2), eased(1.4)]),
        ] {
            for at in [0.5, 1.5, 3.5] {
                let mut clip = holding(at);
                clip.retime = retime.clone();
                let was = held(&[&clip])[0];
                let (left, right) = clip.cut(secs_of(102)).unwrap();
                let late = clip.trim_start(secs_of(103)).unwrap();
                let back = late.extend_start(secs_of(101)).unwrap();
                let early = clip.trim_end(secs_of(101)).unwrap();
                let on = early.extend_end(secs_of(103)).unwrap();
                let mut still = clip.clone();
                still.place_start = secs_of(102);
                still.retime = played_at([(0, 4.0), (2, 4.0)], straight);
                still.keep_held(&clip);
                for now in [&left, &right, &late, &back, &early, &on, &still] {
                    let now = held(&[now])[0];
                    assert!((now - was).abs() < 1e-5, "{now} for {was}, held at {at}");
                }
            }
        }
    }

    #[test]
    fn a_walk_over_every_frame_is_made_again_only_when_the_timing_changes() {
        static WALKS: crate::stabilise::rows::Walks<usize> = crate::stabilise::rows::Walks::new();
        let (_, mut layer) = piece_of_a_clip();
        let made = std::cell::Cell::new(0);
        let read = |layer: &Layer| {
            WALKS.read(Uuid::nil(), layer, [0; 6], || {
                made.set(made.get() + 1);
                made.get()
            })
        };
        assert_eq!([read(&layer), read(&layer)], [1, 1]);
        layer.retime = Some(Property::fixed(3.0));
        assert_eq!([read(&layer), read(&layer)], [2, 2]);
    }

    #[test]
    fn a_clips_pixels_land_where_its_own_transform_puts_them() {
        use crate::sequence::geometry::{PicturePlacement, Sizing};
        use crate::stabilise::{motion::apply, place::layer_to_comp};
        let (mut comp, mut layer) = piece_of_a_clip();
        layer.transform = crate::edits::centred_transform(64.0, 36.0, 64, 36);
        let source = ClipSource::Footage(Uuid::nil());
        let four = secs_of(4);
        let mut clip = Clip::new(source, secs_of(0), four, secs_of(100), four);
        let mut placed = PicturePlacement::new((32.0, 18.0), (64.0, 36.0), Sizing::Fit);
        placed.transform.rotation = Property::fixed(30.0);
        placed.transform.position_x = Property::fixed(40.0);
        clip.placement = Some(Box::new(placed.clone()));
        let id = clip.id;
        let drawn = crate::mask::Mask::rectangle(10.0, 5.0, 20.0, 12.0);
        layer.masks.push(drawn.clone());
        clip_of(&mut comp, &mut layer, vec![clip.clone()]);
        let played = crate::planes::sources::playing(&layer, Some(id));
        let doc = Arc::new(Document::new());
        let to_comp = layer_to_comp(&doc, &comp, &played, 101.0).unwrap();
        let own = &played.masks[0].path.vertices;
        for (own, drawn) in own.iter().zip(&drawn.path.vertices) {
            let at = apply(&to_comp, [own.pos.0, own.pos.1]).unwrap();
            let off = (at[0] - drawn.pos.0).hypot(at[1] - drawn.pos.1);
            assert!(
                off < 1e-6,
                "a row's mask lands {off} from where it is drawn"
            );
        }

        placed.transform.scale_x.animation = Animation::Expression("100".into());
        clip.placement = Some(Box::new(placed));
        clip_of(&mut comp, &mut layer, vec![clip]);
        let played = crate::planes::sources::playing(&layer, Some(id));
        let by_expression = layer_to_comp(&doc, &comp, &played, 101.0).unwrap();
        for p in [[0.0, 0.0], [32.0, 5.0]] {
            let [q, r] = [&to_comp, &by_expression].map(|m| apply(m, p).unwrap());
            assert!((q[0] - r[0]).hypot(q[1] - r[1]) < 1e-6, "{r:?} for {q:?}");
        }
        let ([a, b, c, d], [x, y]) = crate::fx::maths::transform_inverse(
            [16.0, 9.0],
            [40.0, 18.0],
            [2.0, 2.0],
            30.0,
            [0.0; 2],
        )
        .unwrap();
        for p in [[0.0, 0.0], [32.0, 5.0], [7.0, 18.0]] {
            let q = apply(&to_comp, p).unwrap().map(|v| v as f32);
            let back = [a * q[0] + b * q[1] + x, c * q[0] + d * q[1] + y];
            for i in 0..2 {
                assert!(
                    (f64::from(back[i]) - p[i]).abs() < 1e-3,
                    "{back:?} for {p:?}"
                );
            }
        }
    }

    fn read_by(comp: &Composition, layer: &Layer, inst: &EffectInstance) -> Reads {
        reads(&Reader {
            doc: &Arc::new(Document::new()),
            comp,
            layer,
            inst,
        })
    }

    #[test]
    fn a_saved_stabilise_goes_on_reading_what_it_read() {
        let (comp, layer) = piece_of_a_clip();
        let fresh = instantiate(MATCH_NAME).unwrap();
        assert!(matches!(read_by(&comp, &layer, &fresh), Reads::Pieces(_)));

        let mut saved = fresh.clone();
        saved.effect.version = 1;
        set(&mut saved, "frames", EffectValue::Choice(0));
        let mut older = saved.clone();
        older.params.retain(|p| p.id != "frames");
        for mut inst in [saved.clone(), older] {
            backfill_builtin_params(std::slice::from_mut(&mut inst));
            assert_eq!(inst.param("frames"), Some(&EffectValue::Choice(0)));
            assert_eq!(inst.effect.version, 1);
            assert_eq!(read_by(&comp, &layer, &inst), Reads::Whole);
        }

        set(&mut saved, "frames", EffectValue::Choice(1));
        backfill_builtin_params(std::slice::from_mut(&mut saved));
        assert_eq!(
            read_by(&comp, &layer, &saved),
            Reads::Between((100.0, 103.96))
        );
    }

    #[test]
    fn a_new_one_reads_as_far_as_the_smoothing_reaches() {
        let (comp, layer) = piece_of_a_clip();
        let mut inst = instantiate(MATCH_NAME).unwrap();
        let around = |inst: &EffectInstance| match read_by(&comp, &layer, inst) {
            Reads::Pieces((a, b)) => (100.0 - a, b - 103.96),
            other => panic!("{other:?}"),
        };
        let (before, after) = around(&inst);
        assert!((before - after).abs() < 1e-9 && (1.9..2.2).contains(&before));
        set(
            &mut inst,
            "smoothness",
            EffectValue::Float(Property::fixed(100.0)),
        );
        assert!((6.0..6.5).contains(&around(&inst).0));
        set(&mut inst, "result", EffectValue::Choice(RESULT_NO_MOTION));
        assert_eq!(around(&inst).0, 0.0);
        set(
            &mut inst,
            "reference",
            EffectValue::Float(Property::fixed(90.0)),
        );
        assert_eq!(around(&inst).0, 10.0);
    }

    #[test]
    fn a_layer_made_longer_runs_out_of_what_was_followed() {
        use crate::stabilise::analysis::{file, Analysis, Named, Step};
        let (comp, mut layer) = piece_of_a_clip();
        let inst = instantiate(MATCH_NAME).unwrap();
        let (first, frames) = (2400i64, 301u32);
        let analysis = Analysis {
            fps: 25.0,
            rate_scale: 1.0,
            width: 64,
            height: 36,
            scale: 1.0,
            first,
            frames,
            asked: frames,
            steps: vec![Step::STILL; frames as usize - 1],
            runs: Vec::new(),
            readout: [0.0; 2],
        };
        let named = Named {
            points: [1; 32],
            name: [2; 32],
            joined: Vec::new(),
            clip: 15_000,
        };
        file(inst.id, [3; 32], Uuid::nil(), named, analysis);
        let out = |layer: &Layer, lt: f64| {
            runs_out(
                &Reader {
                    doc: &Arc::new(Document::new()),
                    comp: &comp,
                    layer,
                    inst: &inst,
                },
                lt,
            )
        };
        assert!(!out(&layer, 101.0));
        layer.out_point = secs(110);
        assert!(out(&layer, 101.0));
        let mut held = Property::fixed(0.0);
        held.animation = Animation::Keyframed(vec![Keyframe {
            time: Rational::new(100, 1).unwrap(),
            value: 102.0,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        }]);
        layer.retime = Some(held);
        assert!(!out(&layer, 109.0));
        crate::stabilise::analysis::retain(|id| *id != inst.id);
    }

    #[test]
    fn a_retime_that_runs_out_and_back_reads_all_it_shows() {
        let (comp, mut layer) = piece_of_a_clip();
        let key = |t: i64, v: f64| Keyframe {
            time: Rational::new(t, 1).unwrap(),
            value: v,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let mut curve = Property::fixed(0.0);
        curve.animation =
            Animation::Keyframed(vec![key(100, 50.0), key(102, 90.0), key(104, 50.0)]);
        layer.retime = Some(curve);
        let mut inst = instantiate(MATCH_NAME).unwrap();
        set(&mut inst, "result", EffectValue::Choice(RESULT_NO_MOTION));
        let Reads::Pieces((a, b)) = read_by(&comp, &layer, &inst) else {
            panic!("read in pieces");
        };
        assert!(
            (a - 50.0).abs() < 1e-6 && (b - 90.0).abs() < 1e-6,
            "{a} {b}"
        );
    }
}
