use super::*;

fn row(clip: Clip, audio_only: bool) -> edit::Row {
    edit::Row {
        id: Uuid::now_v7(),
        audio_only,
        locked: false,
        exclude_from_ripple: false,
        audible: true,
        offset: Rational::ZERO,
        clips: vec![clip].into(),
        fresh: None,
        at: 0,
    }
}

#[test]
fn a_duplicate_has_ids_of_its_own() {
    let mut c = clip(Uuid::now_v7(), 0, 4);
    c.effects = vec![instance()];
    let copy = c.duplicate();
    assert_ne!(copy.id, c.id);
    assert_ne!(copy.effects[0].id, c.effects[0].id);
    assert_eq!(copy.place_start, c.place_start);

    let mut cue = clip(Uuid::now_v7(), 0, 4);
    let voice = cue.id;
    let link = Some(Uuid::now_v7());
    cue.link = link;
    c.link = link;
    c.effects[0].params.push(crate::model::EffectParam {
        id: "clip".into(),
        value: crate::model::EffectValue::Clip(Some(voice)),
        seed_keys: None,
        extra: Default::default(),
    });
    let single = c.duplicate();
    assert_eq!(single.effects[0].clip_ref("clip"), Some(voice));
    let mut copies = [c, cue];
    let mut division = ownership::Divisions::default();
    division.duplicate(copies.iter_mut());
    assert_ne!(copies[1].id, voice);
    assert_eq!(copies[0].effects[0].clip_ref("clip"), Some(copies[1].id));
    assert_ne!(copies[0].link, link);
    assert_eq!(copies[0].link, copies[1].link);
    assert_eq!(division.copies[1].source, voice);
    assert_eq!(division.copies[1].copy, copies[1].id);

    let [picture, audio] = copies;
    let untouched = row(clip(Uuid::now_v7(), 0, 4), false);
    let unchanged = untouched.clips.clone();
    let mut rows = [row(picture, false), row(audio, true), untouched];
    for at in [rat(1, 1), rat(3, 1)] {
        let splits = division.split_at(&mut rows, at, |r, _| r < 2).unwrap();
        assert_eq!(splits.len(), 2);
    }
    assert!(rows[2].clips.same_snapshot(&unchanged));
    assert_eq!(rows[0].clips.len(), 3);
    for (picture, audio) in rows[0].clips.iter().zip(&rows[1].clips) {
        assert_eq!(picture.effects[0].clip_ref("clip"), Some(audio.id));
        assert_eq!(picture.link, audio.link);
    }
}
