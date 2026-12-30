use super::cues::Destinations;
use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::fx::builtins::instantiate;
use crate::fx::drivers::audio_level::SOURCE_CLIP;
use crate::model::{Document, EffectInstance, EffectValue};
use crate::sequence::ownership::Divisions;
use crate::sequence::{shift_from, ClipSource};

fn at(seconds: i64) -> Rational {
    Rational::new(seconds, 1).unwrap()
}

fn clip(start: i64, end: i64) -> Clip {
    let source = ClipSource::Footage(Uuid::now_v7());
    let long = at(end - start);
    Clip::new(source, Rational::ZERO, long, at(start), long)
}

fn track(clips: Vec<Clip>, offset: i64) -> Layer {
    let kind = LayerKind::Sequence {
        clips: clips.into(),
    };
    let mut layer = crate::edits::base_layer("Track".into(), kind, at(30), Default::default());
    layer.start_offset = CompTime(at(offset));
    if let Some((start, end)) = layer.occupied_span() {
        (layer.in_point, layer.out_point) = (start, end);
    }
    layer
}

fn project_of(layers: Vec<Layer>) -> (Document, Uuid) {
    let mut doc = Document::new();
    let (comp, ops) = crate::edits::new_comp_ops(&doc, Default::default(), None);
    for op in ops {
        crate::ops::apply(&mut doc, &op).unwrap();
    }
    doc.comp_mut(comp).unwrap().layers = layers;
    (doc, comp)
}

fn commit(
    doc: &mut Document,
    comp: Uuid,
    change: impl FnOnce(&mut Plan, &mut ripple::Ripple) -> Result<(), EditError>,
) -> Result<(), EditError> {
    let original = doc.comp(comp).unwrap().clone();
    let mut comp = original.clone();
    let rows = project(&mut comp)?;
    let mut plan = Plan {
        comp,
        rows,
        first: Vec::new(),
        carried: Vec::new(),
        gone: Vec::new(),
    };
    let mut ripple = ripple::Ripple::default();
    change(&mut plan, &mut ripple)?;
    let op = plan.batch_with_ripple(&original, ripple)?.unwrap();
    let before = doc.clone();
    let undo = crate::ops::apply(doc, &op).unwrap();
    let mut undone = doc.clone();
    crate::ops::apply(&mut undone, &undo).unwrap();
    assert_eq!(undone, before);
    Ok(())
}

fn fade(from: i64, to: i64) -> Property {
    let key = |time, value| Keyframe {
        time: at(time),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(from, 0.0), key(to, 100.0)]),
        ..Property::zero()
    }
}

#[test]
fn a_rippled_track_takes_its_animation_and_puppet_with_it() {
    let mut layer = track(vec![clip(10, 14)], 0);
    layer.transform.opacity = fade(12, 14);
    layer.puppet = Some(crate::puppet::PuppetBlock::new(at(13)));
    let (mut doc, comp) = project_of(vec![layer]);
    commit(&mut doc, comp, |plan, ripple| {
        let row = &mut plan.rows[0];
        ripple.record(row.id, at(8), at(-5));
        row.clips = shift_from(&row.clips, at(8), at(-5)).unwrap().into();
        Ok(())
    })
    .unwrap();
    let layer = &doc.comp(comp).unwrap().layers[0];
    let span = (CompTime(at(5)), CompTime(at(9)));
    assert_eq!(layer.occupied_span(), Some(span));
    let shown = [7.0, 8.0, 9.0].map(|t| layer.transform.opacity.value_at(t));
    assert_eq!(shown, [0.0, 50.0, 100.0]);
    assert_eq!(layer.puppet.as_ref().unwrap().reference_time, at(8));
}

#[test]
fn a_track_trimmed_by_hand_keeps_its_trim_until_that_end_moves() {
    let mut layer = track(vec![clip(0, 10)], 0);
    (layer.in_point, layer.out_point) = (CompTime(at(2)), CompTime(at(9)));
    let (mut doc, comp) = project_of(vec![layer]);
    let span = |doc: &Document| {
        let layer = &doc.comp(comp).unwrap().layers[0];
        (layer.in_point.0, layer.out_point.0)
    };
    commit(&mut doc, comp, |plan, _| {
        let cut = Divisions::default().split_at(&mut plan.rows, |_, _| Some(at(5)));
        assert_eq!(cut.unwrap().len(), 1);
        Ok(())
    })
    .unwrap();
    assert_eq!(span(&doc), (at(2), at(9)));
    commit(&mut doc, comp, |plan, _| {
        let last = &mut plan.rows[0].clips[1];
        *last = last.extend_end(at(12)).unwrap();
        Ok(())
    })
    .unwrap();
    assert_eq!(span(&doc), (at(2), at(12)));
    commit(&mut doc, comp, |plan, _| {
        plan.rows[0].clips = Vec::new().into();
        Ok(())
    })
    .unwrap();
    assert_eq!(span(&doc), (at(0), at(30)));
}

fn listener(track: Uuid, voice: Uuid) -> EffectInstance {
    let mut effect = instantiate("audio_level").unwrap();
    for param in &mut effect.params {
        match param.id.as_str() {
            "source" => param.value = EffectValue::Choice(SOURCE_CLIP),
            "audio" => param.value = EffectValue::Layer(Some(track)),
            "clip" => param.value = EffectValue::Clip(Some(voice)),
            _ => {}
        }
    }
    effect
}

fn heard(effect: &EffectInstance) -> (Uuid, Uuid) {
    let heard = effect.layer_ref("audio").zip(effect.clip_ref("clip"));
    heard.unwrap()
}

#[test]
fn what_listens_to_a_voice_follows_it_through_a_cut_and_a_move() {
    let sound = |clips| Layer {
        audio_only: true,
        ..track(clips, 0)
    };
    let voice = clip(0, 10);
    let whole = voice.id;
    let (voice, spare) = (sound(vec![voice]), sound(Vec::new()));
    let (first, second) = (voice.id, spare.id);
    let mut title = clip(2, 4);
    title.effects.push(listener(first, whole));
    let mut late = track(vec![clip(6, 9)], 0);
    late.effects.push(listener(first, whole));
    let (mut doc, comp) = project_of(vec![track(vec![title], 0), late, voice, spare]);
    let clips = |doc: &Document, layer: usize| {
        let layer = &doc.comp(comp).unwrap().layers[layer];
        Row::of(layer).unwrap().unwrap().clips
    };
    let hears = |doc: &Document| {
        let late = &doc.comp(comp).unwrap().layers[1];
        (heard(&clips(doc, 0)[0].effects[0]), heard(&late.effects[0]))
    };
    let cut = |plan: &mut Plan, _: &mut ripple::Ripple| {
        let mut divisions = Divisions::default();
        divisions.split_at(&mut plan.rows, |row, _| (row == 2).then(|| at(5)));
        divisions.connect(&plan.comp, &mut plan.rows, &mut plan.first)
    };

    let mut locked = doc.clone();
    let layer = &mut locked.comp_mut(comp).unwrap().layers[1];
    layer.switches.locked = true;
    let key = layer.id;
    let refused = commit(&mut locked, comp, cut);
    assert!(matches!(refused, Err(EditError::Locked(id)) if id == key));

    commit(&mut doc, comp, cut).unwrap();
    let halves = clips(&doc, 2);
    let (left, right) = (halves[0].id, halves[1].id);
    assert_eq!(hears(&doc), ((first, left), (first, right)));

    commit(&mut doc, comp, |plan, _| {
        let mut lifted = [(3, plan.rows[2].clips.remove(1))];
        let routes = Destinations::place(&plan.rows, &mut lifted);
        routes.follow_existing(&plan.comp, &mut plan.rows, &mut plan.first)?;
        plan.rows[3].clips.extend(lifted.map(|(_, clip)| clip));
        Ok(())
    })
    .unwrap();
    assert_eq!(hears(&doc), ((first, left), (second, right)));
}

#[test]
fn a_row_emptied_of_clips_lets_go_of_the_layers_that_followed_it() {
    let row = track(vec![clip(0, 4)], 0);
    let gone = row.id;
    let mut child = track(vec![clip(0, 4)], 0);
    child.parent = Some(gone);
    child.switches.locked = true;
    let (mut doc, comp) = project_of(vec![row, child]);
    commit(&mut doc, comp, |plan, _| {
        plan.rows.retain(|row| row.id != gone);
        plan.gone.push(gone);
        Ok(())
    })
    .unwrap();
    let [child] = &doc.comp(comp).unwrap().layers[..] else {
        panic!("the row is gone and its follower is not")
    };
    assert_eq!(child.parent, None);
    assert!(child.switches.locked);
}
