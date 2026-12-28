use super::*;
use crate::mixer::Duck;
use crate::model::{Document, LayerKind};
use crate::sequence::{edit, placement};
use crate::time::{CompTime, Rational};

const TAKE: [&str; 3] = ["take", "take \u{b7} Microphone", "take \u{b7} 3"];

fn recording() -> (Document, Uuid, Uuid) {
    let mut doc = Document::new();
    let (comp, ops) = crate::edits::new_comp_ops(&doc, Default::default(), None);
    for op in ops {
        crate::ops::apply(&mut doc, &op).unwrap();
    }
    let kind = LayerKind::Footage {
        item: Uuid::now_v7(),
    };
    let four = Rational::new(4, 1).unwrap();
    let layer = crate::edits::base_layer("take".into(), kind, four, Default::default());
    let id = layer.id;
    doc.comp_mut(comp).unwrap().layers.push(layer);
    (doc, comp, id)
}

fn change(
    doc: &mut Document,
    id: Uuid,
    row: usize,
    streams: &[&str],
    change: Change,
) -> Result<bool, EditError> {
    let original = doc.comp(id).unwrap();
    let mut comp = original.clone();
    let mut rows = edit::project(&mut comp)?;
    let clips = rows[row]
        .clips
        .iter()
        .map(|clip| clip.id)
        .collect::<Vec<_>>();
    let mut gone = Vec::new();
    let result = change.apply(&comp, &mut rows, &mut gone, &clips, |_| {
        streams.iter().map(|&name| name.into()).collect()
    });
    if matches!(result, Err(EditError::Empty)) {
        return Ok(false);
    }
    result?;
    let plan = edit::Plan {
        comp,
        rows,
        first: vec![],
        carried: vec![],
        gone,
    };
    let Some(op) = plan.batch(original)? else {
        return Ok(false);
    };
    crate::ops::apply(doc, &op).unwrap();
    Ok(true)
}

fn clip(layer: &Layer) -> Clip {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return placement::from_layer(layer).unwrap().unwrap();
    };
    clips[0].clone()
}

#[test]
fn splitting_gives_each_stream_a_row_and_merging_folds_them_back() {
    let streams = TAKE;
    let (mut doc, id, first) = recording();
    let original = &mut doc.comp_mut(id).unwrap().layers[0];
    let offset = CompTime(Rational::new(1, 1).unwrap());
    original.in_point = offset;
    original.start_offset = offset;
    assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
    let comp = doc.comp(id).unwrap();
    let rows: Vec<_> = comp
        .layers
        .iter()
        .map(|layer| {
            assert_eq!(layer.in_point, offset);
            assert_eq!(layer.start_offset, offset);
            (
                layer.name.as_str(),
                layer.audio_only,
                clip(layer).audio_streams.places().to_vec(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("take", false, vec![0]),
            ("take \u{b7} Microphone", true, vec![1]),
            ("take \u{b7} 3", true, vec![2])
        ]
    );
    assert!(!change(&mut doc, id, 1, &streams, Change::Split).unwrap());
    assert!(change(&mut doc, id, 2, &streams, Change::Merge).unwrap());
    let layers = &doc.comp(id).unwrap().layers;
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].id, first);
    assert_eq!(clip(&layers[0]).audio_streams.places(), [0, 1, 2]);
    assert!(!change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
    assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
    assert_eq!(doc.comp(id).unwrap().layers.len(), 3);
}

#[test]
fn a_grouped_recording_keeps_its_sound_in_its_group() {
    let (mut doc, id, take) = recording();
    let comp = doc.comp_mut(id).unwrap();
    let mut below = comp.layers[0].clone();
    below.id = Uuid::now_v7();
    below.kind = LayerKind::Null;
    let last = below.id;
    comp.layers.push(below);
    comp.groups.push(crate::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Take".into(),
        label: 0,
        position: None,
        pass_through: true,
        retime: None,
        members: vec![take],
        effects: Vec::new(),
    });
    assert!(change(&mut doc, id, 0, &TAKE, Change::Split).unwrap());
    let comp = doc.comp(id).unwrap();
    let stack: Vec<_> = comp.layers.iter().map(|layer| layer.id).collect();
    assert_eq!(comp.groups[0].members, stack[..3]);
    assert_eq!((stack.len(), stack[0], stack[3]), (4, take, last));
    for (place, layer) in comp.layers[..3].iter().enumerate() {
        assert_eq!(clip(layer).audio_streams.places(), [place as u32]);
    }
}

#[test]
fn a_detached_picture_is_split_through_its_sound() {
    let streams = TAKE;
    let (mut doc, id, picture) = recording();
    let comp = doc.comp_mut(id).unwrap();
    let mut sound =
        crate::edits::layers::split_precomp_sound(&mut comp.layers[0], "Audio".into()).unwrap();
    comp.layers[0].switches.audible = false;
    sound.audio_gain_db = -6.0;
    comp.layers.push(sound);
    assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
    let layers = &doc.comp(id).unwrap().layers;
    assert_eq!(layers.len(), 4);
    for (index, layer) in layers[1..].iter().enumerate() {
        assert_eq!(layer.audio_gain_db, -6.0);
        assert_eq!(clip(layer).audio_streams.places(), [index as u32]);
    }
    let mic = layers[2].id;
    doc.comp_mut(id).unwrap().layers[2].switches.locked = true;
    assert!(
        matches!(change(&mut doc, id, 0, &streams, Change::Merge), Err(EditError::Locked(key)) if key == mic)
    );
    let layer = &mut doc.comp_mut(id).unwrap().layers[2];
    layer.switches.locked = false;
    layer.audio_gain_db = -9.0;
    assert!(!change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
    let layers = &mut doc.comp_mut(id).unwrap().layers;
    layers[2].audio_gain_db = -6.0;
    layers[0].duck = Some(Duck::behind(mic));
    assert!(!change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
    let layers = &mut doc.comp_mut(id).unwrap().layers;
    layers[0].duck = None;
    let saved = layers[2].kind.clone();
    if let LayerKind::Sequence { clips } = &mut layers[2].kind {
        clips[0].source_out = Rational::new(3, 1).unwrap();
    }
    assert!(!change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
    doc.comp_mut(id).unwrap().layers[2].kind = saved;
    assert!(change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
    let layers = &doc.comp(id).unwrap().layers;
    assert_eq!((layers[0].id, layers[0].switches.audible), (picture, false));
    assert_eq!(clip(&layers[1]).audio_streams.places(), [0, 1, 2]);
    assert_eq!(
        layers
            .iter()
            .filter(|l| matches!(&l.kind, LayerKind::Sequence { clips } if !clips.is_empty()))
            .count(),
        2
    );
}

#[test]
fn a_layer_alone_merges_to_every_stream_of_its_file() {
    let (mut doc, id, _) = recording();
    assert!(!change(&mut doc, id, 0, &TAKE[..1], Change::Merge).unwrap());
    assert!(!change(&mut doc, id, 0, &TAKE[..1], Change::Split).unwrap());
    assert!(change(&mut doc, id, 0, &TAKE[..2], Change::Merge).unwrap());
    let layers = &doc.comp(id).unwrap().layers;
    assert_eq!(clip(&layers[0]).audio_streams.places(), [0, 1]);
}

#[test]
fn coincident_recordings_stay_independent_even_when_moved_together() {
    let streams = [TAKE[0], TAKE[1]];
    for mode in 0..4 {
        let (mut doc, id, _) = recording();
        let comp = doc.comp_mut(id).unwrap();
        let mut independent = comp.layers[0].clone();
        independent.id = Uuid::now_v7();
        independent.audio_only = true;
        independent.audio_streams = AudioStreams::only(1);
        comp.layers.push(independent);
        if mode != 0 {
            let key = Uuid::now_v7();
            for layer in &mut comp.layers {
                let mut part = clip(layer);
                if mode == 2 {
                    part.group = Some(key)
                }
                if mode == 3 {
                    part.link = Some(key);
                    part.linked_by_user = true
                }
                layer.kind = LayerKind::Sequence {
                    clips: vec![part].into(),
                };
                layer.audio_streams = Default::default();
            }
        }
        let before = comp.layers[1].clone();
        assert!(change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
        let layers = &doc.comp(id).unwrap().layers;
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[1], before);
        assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
        assert_eq!(doc.comp(id).unwrap().layers.len(), 3);
        assert!(change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
        assert_eq!(doc.comp(id).unwrap().layers[1], before);
    }
}

#[test]
fn each_half_of_a_cut_recording_keeps_its_own_sounds() {
    let streams = [TAKE[0], TAKE[1]];
    let (mut doc, comp_id, first) = recording();
    let at = |n, d| CompTime(Rational::new(n, d).unwrap());
    let second = Uuid::now_v7();
    {
        let comp = doc.comp_mut(comp_id).unwrap();
        let mut half = comp.layers[0].clone();
        half.id = second;
        half.in_point = at(2, 1);
        comp.layers[0].out_point = at(2, 1);
        comp.layers.push(half);
    }
    let split = |doc: &mut Document, id: Uuid| {
        let layers = &doc.comp(comp_id).unwrap().layers;
        let row = layers.iter().position(|l| l.id == id).unwrap();
        assert!(change(doc, comp_id, row, &streams, Change::Split).unwrap());
    };
    split(&mut doc, first);
    split(&mut doc, second);
    let heard = |doc: &Document| {
        let layers = &doc.comp(comp_id).unwrap().layers;
        let mut clips: Vec<Clip> = layers
            .iter()
            .filter(|l| l.id != first && l.id != second)
            .filter_map(|l| match &l.kind {
                LayerKind::Sequence { clips } => Some(clips.to_vec()),
                _ => None,
            })
            .flatten()
            .collect();
        clips.sort_by_key(|c| c.place_start);
        clips
    };
    let split = heard(&doc);
    assert_eq!(split.len(), 2);
    assert!(split.iter().all(|c| c.link.is_some()));
    assert_ne!(split[0].link, split[1].link);

    let layers = &doc.comp(comp_id).unwrap().layers;
    let row = layers.iter().position(|l| l.id == second).unwrap();
    assert!(change(&mut doc, comp_id, row, &streams, Change::Merge).unwrap());
    assert_eq!(heard(&doc), split[..1]);
}

#[test]
fn a_cut_recording_splits_onto_one_new_track_that_can_be_heard() {
    let (mut doc, id, take) = recording();
    let comp = doc.comp_mut(id).unwrap();
    let whole = clip(&comp.layers[0]);
    let (first, second) = whole.cut(Rational::ONE).unwrap();
    let track = |clips: Vec<Clip>| LayerKind::Sequence {
        clips: clips.into(),
    };
    comp.layers[0].kind = track(vec![first, second]);
    for (name, audible, locked) in [("Muted", false, false), ("Locked", true, true)] {
        let mut spare = comp.layers[0].clone();
        spare.id = Uuid::now_v7();
        spare.name = name.into();
        spare.kind = track(Vec::new());
        spare.audio_only = true;
        spare.switches.audible = audible;
        spare.switches.locked = locked;
        comp.layers.push(spare);
    }
    let before = comp.layers.clone();
    assert!(change(&mut doc, id, 0, &TAKE[..2], Change::Split).unwrap());
    let layers = &doc.comp(id).unwrap().layers;
    assert_eq!(layers.len(), 4);
    assert_eq!(layers[0].id, take);
    assert!(before[1..].iter().all(|spare| layers.contains(spare)));
    let voice = layers.iter().find(|l| l.name == TAKE[1]).unwrap();
    let (LayerKind::Sequence { clips: picture }, LayerKind::Sequence { clips: sound }) =
        (&layers[0].kind, &voice.kind)
    else {
        panic!("not tracks");
    };
    assert_eq!((picture.len(), sound.len()), (2, 2));
    for (picture, sound) in picture.iter().zip(sound) {
        assert!(picture.same_stretch(sound));
        assert_eq!(picture.audio_streams.places(), [0]);
        assert_eq!(sound.audio_streams.places(), [1]);
    }
    assert_ne!(sound[0].link, sound[1].link);
}

#[test]
fn a_stream_that_sounds_different_is_not_folded_in() {
    let (mut doc, id, _) = recording();
    assert!(change(&mut doc, id, 0, &TAKE[..2], Change::Split).unwrap());
    let differ: [fn(&mut Layer); 3] = [
        |track| track.switches.audible = false,
        |track| on_clip(track, |clip| clip.audible = false),
        |track| on_clip(track, |clip| clip.fade_out.seconds = Rational::ONE),
    ];
    for differ in differ {
        let mut changed = doc.clone();
        differ(&mut changed.comp_mut(id).unwrap().layers[1]);
        let before = changed.clone();
        assert!(!change(&mut changed, id, 0, &TAKE[..2], Change::Merge).unwrap());
        assert_eq!(changed, before);
    }
    assert!(change(&mut doc, id, 0, &TAKE[..2], Change::Merge).unwrap());
}

fn on_clip(track: &mut Layer, change: impl FnOnce(&mut Clip)) {
    if let LayerKind::Sequence { clips } = &mut track.kind {
        change(&mut clips[0]);
    }
}
