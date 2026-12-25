use super::analysis::{self, Filed};
use super::path::sigma_frames;
use super::rows::{choice, Reader};
use crate::anim::Animation;
use crate::fx::effects::stabilise::{EDGES_DEFAULT, EDGES_FILL, RESULT_NO_MOTION};
use crate::model::{EffectInstance, EffectValue};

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
    if let Some(at) = held_on(r).filter(|&at| at != 0.0) {
        let shown = r.layer.source_time_at(at);
        if shown.is_finite() {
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

pub(super) fn held_on(r: &Reader<'_>) -> Option<f64> {
    (choice(r.inst, "result", 0) == RESULT_NO_MOTION).then(|| r.float("reference", 0.0, 0.0))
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
    use crate::fx::effects::stabilise::MATCH_NAME;
    use crate::model::{Composition, Document, Layer, LayerKind, LinearColour};
    use crate::time::{CompTime, Duration, FrameRate, Rational};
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
