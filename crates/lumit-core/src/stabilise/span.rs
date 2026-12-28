use super::analysis::{self, Filed};
use super::path::sigma_frames;
use super::rows::{choice, Reader};
use crate::anim::{remapped, Animation};
use crate::fx::effects::stabilise::{EDGES_DEFAULT, EDGES_FILL, MATCH_NAME, RESULT_NO_MOTION};
use crate::model::{EffectInstance, EffectValue};
use crate::planes::sources::wearing;
use crate::time::Rational;

const PIECES_FROM: u32 = 2;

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
    if !holds(r.inst) {
        return None;
    }
    let at = r.float("reference", 0.0, 0.0);
    let raw = r.comp.layers.iter().find(|l| l.id == r.layer.id);
    let shown = match raw.and_then(|l| wearing(l, r.inst.id)) {
        Some(clip) => clip.source_time(clip.place_start.to_f64() + at),
        None => r.layer.source_time_at(at),
    };
    Some((at, shown))
}

fn holds(inst: &EffectInstance) -> bool {
    choice(inst, "result", 0) == RESULT_NO_MOTION
}

pub(crate) fn shift_reference(effects: &mut [EffectInstance], delta: Rational) {
    let held = |e: &&mut EffectInstance| e.effect.match_name == MATCH_NAME && holds(e);
    let rows = effects.iter_mut().filter(held).flat_map(|e| &mut e.params);
    for row in rows.filter(|p| p.id == "reference") {
        row.for_each_property_mut(|p| {
            if let Some(moved) = remapped(&p.animation, 1.0, delta.to_f64()) {
                p.animation = moved;
            }
        });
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

    #[test]
    fn a_clip_is_held_on_the_same_picture_when_it_moves_and_when_it_is_cut() {
        let (mut comp, mut layer) = piece_of_a_clip();
        let mut inst = instantiate(MATCH_NAME).unwrap();
        set(&mut inst, "result", EffectValue::Choice(RESULT_NO_MOTION));
        let at = EffectValue::Float(Property::fixed(1.5));
        set(&mut inst, "reference", at);
        let source = ClipSource::Footage(Uuid::nil());
        let [three, four, seven] = [3, 4, 7].map(secs_of);
        let mut clip = Clip::new(source, three, seven, secs_of(100), four);
        clip.effects = vec![inst];
        let (left, right) = clip.cut(secs_of(102)).unwrap();
        let moved = clip.slide(secs_of(-1)).unwrap();
        for (row, held) in [
            (vec![clip], 1),
            (vec![moved], 1),
            (vec![left, right.clone()], 2),
        ] {
            clip_of(&mut comp, &mut layer, row.clone());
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
            assert_eq!(shown.collect::<Vec<_>>(), vec![4.5; held]);
        }
        let inst = &right.effects[0];
        let played = crate::planes::sources::played(&layer, inst.id);
        let Reads::Pieces((from, _)) = read_by(&comp, &played, inst) else {
            panic!("a new one reads in pieces");
        };
        assert_eq!(from, 4.5, "the picture it is held on is analysed");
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
        clip.placement = Some(Box::new(placed));
        let id = clip.id;
        clip_of(&mut comp, &mut layer, vec![clip]);
        let played = crate::planes::sources::playing(&layer, Some(id));
        let doc = Arc::new(Document::new());
        let to_comp = layer_to_comp(&doc, &comp, &played, 101.0).unwrap();
        let ([a, b, c, d], [x, y]) = crate::fx::maths::transform_inverse(
            [16.0, 9.0],
            [40.0, 18.0],
            [200.0, 200.0],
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
