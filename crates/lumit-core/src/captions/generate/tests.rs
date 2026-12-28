use super::super::show::tests::{caption_layer, captions, comp, cue, layer, s, word};
use super::*;
use crate::sequence::{Clip, ClipSource};
use crate::time::SourceTime;
use crate::transcript::{Transcript, Word as Spoken};
use std::sync::Arc;

const SAID: [(&str, i64); 8] = [
    ("Right", 0),
    ("um", 500),
    ("so", 800),
    ("here", 1300),
    ("we", 1800),
    ("are", 2300),
    ("again", 2800),
    ("friends", 3300),
];

fn clip(item: Uuid, from: i64, to: i64, place: i64) -> Clip {
    let source = ClipSource::Footage(item);
    Clip::new(source, s(from), s(to), s(place), s(to - from))
}

fn talk(speakers: [Uuid; 2], cuts: &[(i64, i64, i64)]) -> (Document, Uuid, Uuid) {
    let item = Uuid::now_v7();
    let words = SAID.iter().enumerate().map(|(i, &(text, at))| Spoken {
        speaker: Some(speakers[i / 4]),
        ..Spoken::new(text, SourceTime(s(at)), SourceTime(s(at + 400)), 0.9)
    });
    let transcript = Transcript {
        language: "en".into(),
        stream: 0,
        words: words.collect(),
        speakers: Vec::new(),
        model: String::new(),
        extra: Default::default(),
    };
    let clips = cuts.iter().map(|&(a, b, at)| clip(item, a, b, at));
    let clips = clips.collect::<Vec<_>>().into();
    let track = layer("Voice", LayerKind::Sequence { clips });
    let comp = comp("Cut", vec![track]);
    let (id, row) = (comp.id, comp.layers[0].id);
    let mut doc = Document::new();
    doc.transcripts.insert(item, Arc::new(transcript));
    doc.items.push(ProjectItem::Composition(Arc::new(comp)));
    (doc, id, row)
}

fn read(c: &Captions) -> Vec<(i64, i64, String)> {
    let ms = |t: Rational| (t.to_f64() * 1000.0).round() as i64;
    let read = c.cues.iter().map(|c| (ms(c.start), ms(c.end), c.text()));
    read.collect()
}

#[test]
fn captions_of_a_cut_hold_what_each_clip_says_when_it_says_it() {
    let one = [Uuid::nil(); 2];
    let (doc, id, row) = talk(one, &[(450, 2250, 10_000), (2250, 3250, 11_800)]);
    let made = |region: Option<(i64, i64)>, fillers, chars_per_line| {
        let mut c = captions(None, Vec::new());
        c.limits.chars_per_line = chars_per_line;
        let region = region.map(|(a, b)| (s(a), s(b)));
        let comp = doc.comp(id).unwrap();
        let rows = BTreeSet::from([row]);
        generate(&doc, comp, rows, BTreeSet::new(), region, fillers, &mut c);
        read(&c)
    };
    let cue = |a, b, text: &str| (a, b, text.to_owned());
    assert_eq!(
        made(None, false, 42),
        [
            cue(10_350, 11_750, "so here we"),
            cue(11_850, 12_850, "are again")
        ]
    );
    assert_eq!(
        made(None, true, 42)[0],
        cue(10_050, 11_750, "um so here we")
    );
    assert_eq!(
        made(Some((10_900, 12_100)), false, 42),
        [cue(10_900, 11_850, "here we"), cue(11_850, 12_850, "are")]
    );
    assert_eq!(
        made(None, false, 7),
        [
            cue(10_350, 11_750, "so\nhere we"),
            cue(11_850, 12_850, "are\nagain")
        ]
    );
}

#[test]
fn two_speakers_share_a_caption_only_when_dashes_tell_them_apart() {
    let (doc, id, row) = talk([Uuid::now_v7(), Uuid::now_v7()], &[(1200, 2800, 0)]);
    let made = |labels| {
        let mut c = captions(None, Vec::new());
        c.limits.speaker_labels = labels;
        let comp = doc.comp(id).unwrap();
        let rows = BTreeSet::from([row]);
        generate(&doc, comp, rows, BTreeSet::new(), None, false, &mut c);
        c.cues.iter().map(Cue::text).collect::<Vec<_>>()
    };
    assert_eq!(made(SpeakerLabels::Off), ["here", "we are"]);
    assert_eq!(made(SpeakerLabels::Dashes), ["- here\n- we are"]);
}

#[test]
fn corrected_captions_in_an_older_project_follow_their_clip() {
    let (mut doc, id, row) = talk([Uuid::nil(); 2], &[(0, 4000, 5000)]);
    let mut saved = captions(None, Vec::new());
    saved.limits.words = 2;
    let comp = doc.comp(id).unwrap();
    let rows = BTreeSet::from([row]);
    generate(&doc, comp, rows, BTreeSet::new(), None, false, &mut saved);
    let texts = |c: &Captions| c.cues.iter().map(Cue::text).collect::<Vec<_>>();
    assert_eq!(
        texts(&saved),
        ["Right so", "here we", "are again", "friends"]
    );
    saved.cues[0].words[1].text = "sew".into();
    saved.cues[0].extra.insert("override".into(), true.into());
    saved.cues[1].words[0].emphasis = true;
    let title = cue(None, vec![word("Chapter one", 1000, 2000)]);
    saved.cues.insert(0, title);
    for (key, value) in [
        ("dialogue_rows", serde_json::json!([row])),
        ("dialogue_clips", serde_json::json!([])),
        ("fillers", false.into()),
    ] {
        saved.extra.insert(key.into(), value);
    }
    let comp = doc.comp_mut(id).unwrap();
    comp.layers.push(caption_layer(saved.clone()));

    let open = |doc: &mut Document| {
        restore(doc);
        let LayerKind::Text { document } = &doc.comp(id).unwrap().layers[1].kind else {
            panic!("not captions");
        };
        document.captions.clone().unwrap()
    };
    let retimed = |doc: &mut Document, change: fn(&mut Clip)| {
        let LayerKind::Sequence { clips } = &mut doc.comp_mut(id).unwrap().layers[0].kind else {
            panic!("not a track");
        };
        change(&mut clips[0]);
    };
    let opened = read(&open(&mut doc));
    assert_eq!(opened, read(&saved));

    retimed(&mut doc, |clip| clip.place_start = s(7000));
    let moved = open(&mut doc);
    let later = opened.iter().enumerate().map(|(i, (a, b, text))| {
        let by = if i == 0 { 0 } else { 2000 };
        (a + by, b + by, text.clone())
    });
    assert_eq!(read(&moved), later.collect::<Vec<_>>());
    let stressed = moved.cues[2].words.iter().map(|w| w.emphasis);
    assert_eq!(stressed.collect::<Vec<_>>(), [true, false]);

    retimed(&mut doc, |clip| *clip = clip.trim_end(s(9700)).unwrap());
    let trimmed = open(&mut doc);
    assert_eq!(
        texts(&trimmed),
        ["Chapter one", "Right sew", "here we", "are"]
    );
    let settled = doc.clone();
    open(&mut doc);
    assert_eq!(doc, settled);
}
