use std::ops::Range;

use super::*;
use crate::{
    captions::cues::CueWord,
    model::{Composition, Document, LayerKind, LinearColour, ProjectItem, TextDocument},
    sequence::Clip,
    time::{CompTime, Duration, FrameRate, Rational},
};

pub(in crate::captions) fn s(ms: i64) -> Rational {
    Rational::new(ms, 1000).unwrap()
}

pub(in crate::captions) fn word(text: &str, from: i64, to: i64) -> CueWord {
    CueWord {
        text: text.into(),
        start: s(from),
        end: s(to),
        speaker: None,
        emphasis: false,
    }
}

pub(in crate::captions) fn layer(name: &str, kind: LayerKind) -> Layer {
    crate::edits::base_layer(
        name.into(),
        kind,
        s(20_000),
        crate::model::TransformGroup::default(),
    )
}

pub(in crate::captions) fn key(sec: i64, value: f64) -> crate::anim::Keyframe {
    crate::anim::Keyframe {
        time: Rational::new(sec, 1).unwrap(),
        value,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    }
}

pub(in crate::captions) fn comp(name: &str, layers: Vec<Layer>) -> Composition {
    Composition {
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
        name: name.into(),
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(s(20_000)),
        background: LinearColour([0.0, 0.0, 0.0, 1.0]),
        work_area: None,
        layers,
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

pub(in crate::captions) fn cue(item: Option<Uuid>, words: Vec<CueWord>) -> Cue {
    Cue {
        start: words[0].start,
        end: words[words.len() - 1].end,
        words,
        breaks: Vec::new(),
        label: None,
        dashes: false,
        item,
        offset: None,
        extra: serde_json::Map::new(),
    }
}

pub(in crate::captions) fn captions(source: Option<Uuid>, cues: Vec<Cue>) -> Captions {
    Captions {
        source,
        cues,
        language: "en".into(),
        limits: Default::default(),
        speakers: Vec::new(),
        extra: serde_json::Map::new(),
    }
}

pub(in crate::captions) fn caption_layer(captions: Captions) -> Layer {
    layer(
        "Captions",
        LayerKind::Text {
            document: TextDocument {
                text: String::new(),
                expression: None,
                keys: None,
                number: None,
                size: 60.0,
                fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
                path: None,
                path_offset: crate::anim::Property::zero(),
                animators: Vec::new(),
                style: Default::default(),
                paragraph: Default::default(),
                captions: Some(Arc::new(captions)),
                extra: serde_json::Map::new(),
            },
        },
    )
}

pub(in crate::captions) fn holding(comps: Vec<Composition>) -> Arc<Document> {
    let mut doc = Document::new();
    doc.items.extend(
        comps
            .into_iter()
            .map(Arc::new)
            .map(ProjectItem::Composition),
    );
    Arc::new(doc)
}

fn context(doc: &Arc<Document>, comp: Uuid, layer: Uuid, t: f64) -> ExpressionContext {
    ExpressionContext {
        document: Arc::clone(doc),
        comp: Some(comp),
        layer: Some(layer),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    }
}

fn look(doc: &Arc<Document>, comp: Uuid, text: Uuid, t: f64) -> (Layer, Arc<Captions>, Shown) {
    let layer = doc
        .comp(comp)
        .unwrap()
        .layers
        .iter()
        .find(|l| l.id == text)
        .unwrap()
        .clone();
    let LayerKind::Text { document } = &layer.kind else {
        panic!()
    };
    let captions = document.captions.clone().unwrap();
    let seen = at(&captions, &context(doc, comp, text, t));
    (layer, captions, seen)
}

fn placed_in(
    doc: &Document,
    held: &Captions,
    comp: &Composition,
    layer: &Layer,
) -> Vec<(f64, f64)> {
    let cues = unlinked(doc, held, comp, layer).unwrap();
    let times = |c: &Cue| (c.start.to_f64(), c.end.to_f64());
    cues.iter().map(times).collect()
}

fn near(got: f64, want: f64) -> bool {
    (got - want).abs() < 1e-3
}

fn edit(item: Uuid) -> (Arc<Document>, Uuid, Uuid) {
    let picture = layer(
        "Talk",
        LayerKind::Sequence {
            clips: vec![
                Clip::new(
                    crate::sequence::ClipSource::Footage(item),
                    s(0),
                    s(5200),
                    s(0),
                    s(5200),
                ),
                Clip::new(
                    crate::sequence::ClipSource::Footage(item),
                    s(5600),
                    s(10_000),
                    s(5200),
                    s(4400),
                ),
            ]
            .into(),
        },
    );
    let cue = Cue {
        start: s(4600),
        end: s(6600),
        words: vec![
            word("So", 4600, 4900),
            word("um", 5300, 5500),
            word("yes", 5600, 5900),
            word("please.", 6000, 6400),
        ],
        breaks: Vec::new(),
        label: None,
        dashes: false,
        item: Some(item),
        offset: None,
        extra: serde_json::Map::new(),
    };
    let captions = Captions {
        source: Some(picture.id),
        cues: vec![cue],
        language: "en".into(),
        limits: Default::default(),
        speakers: Vec::new(),
        extra: serde_json::Map::new(),
    };
    let text = layer(
        "Captions",
        LayerKind::Text {
            document: TextDocument {
                text: String::new(),
                expression: None,
                keys: None,
                number: None,
                size: 60.0,
                fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
                path: None,
                path_offset: crate::anim::Property::zero(),
                animators: Vec::new(),
                style: Default::default(),
                paragraph: Default::default(),
                captions: Some(Arc::new(captions)),
                extra: serde_json::Map::new(),
            },
        },
    );
    let (picture_id, text_id) = (picture.id, text.id);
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
        name: "Edit".into(),
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(s(20_000)),
        background: LinearColour([0.0, 0.0, 0.0, 1.0]),
        work_area: None,
        layers: vec![text, picture],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), picture_id, text_id)
}

fn shown(doc: &Arc<Document>, text: Uuid, t: f64) -> Shown {
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) => Some(c),
            _ => None,
        })
        .unwrap();
    let layer = comp.layers.iter().find(|l| l.id == text).unwrap();
    let LayerKind::Text { document } = &layer.kind else {
        panic!()
    };
    let context = ExpressionContext {
        document: Arc::clone(doc),
        comp: Some(comp.id),
        layer: Some(text),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    };
    at(document.captions.as_ref().unwrap(), &context)
}

#[test]
fn linked_captions_follow_the_cut() {
    let item = Uuid::now_v7();
    let (doc, _, text) = edit(item);
    for t in [4.7, 5.3] {
        let seen = shown(&doc, text, t);
        assert_eq!(seen.text, "So yes please.", "at {t}");
        let starts: Vec<f64> = seen.words.iter().map(|w| w.start).collect();
        for (got, want) in starts.iter().zip([4.6, 5.2, 5.6]) {
            assert!((got - want).abs() < 1e-6, "at {t}: {starts:?}");
        }
    }
    assert!(
        shown(&doc, text, 3.0).text.is_empty(),
        "nothing before the cue"
    );

    let mut moved = (*doc).clone();
    let ProjectItem::Composition(comp) = &mut moved.items[0] else {
        panic!()
    };
    let comp = Arc::make_mut(comp);
    for layer in &mut comp.layers {
        match &mut layer.kind {
            LayerKind::Sequence { clips } => {
                let first = clips[0].clone();
                clips[0] = Clip::new(first.source, s(0), s(1000), s(0), s(1000));
                let mut rest = Clip::new(first.source, s(2000), s(5200), s(1000), s(3200));
                rest.id = first.id;
                clips.insert(1, rest);
                clips[2].place_start = s(4200);
            }
            LayerKind::Text { .. } => {
                layer.in_point = CompTime(s(2000));
                layer.start_offset = CompTime(s(2000));
            }
            _ => {}
        }
    }
    let moved = Arc::new(moved);
    let before = shown(&doc, text, 4.7);
    let after = shown(&moved, text, 3.7);
    assert_eq!(after.text, before.text);
    for (a, b) in after.words.iter().zip(&before.words) {
        assert!(
            ((a.start + 2.0) - (b.start - 1.0)).abs() < 1e-6,
            "{a:?} against {b:?}"
        );
    }

    let mut gone = (*doc).clone();
    let ProjectItem::Composition(comp) = &mut gone.items[0] else {
        panic!()
    };
    let comp = Arc::make_mut(comp);
    comp.layers
        .retain(|l| matches!(l.kind, LayerKind::Text { .. }));
    assert!(shown(&Arc::new(gone), text, 4.7).text.is_empty());
}

#[test]
fn a_split_layers_captions_go_on_after_the_cut() {
    let item = Uuid::now_v7();
    let mut head = layer_named("Talk", item);
    let tail_id = Uuid::now_v7();
    let mut tail = head.clone();
    tail.id = tail_id;
    let cut = CompTime(s(2000));
    head.out_point = cut;
    tail.in_point = cut;
    let cues = vec![
        cue(Some(item), vec![word("Before", 500, 1500)]),
        cue(Some(item), vec![word("After", 2500, 3500)]),
    ];
    let words = caption_layer(captions(Some(head.id), cues));
    let mut locked = words.clone();
    locked.id = Uuid::now_v7();
    locked.switches.locked = true;
    let halves = (head.id, tail_id);
    let nest = comp("c", vec![words, locked, tail, head]);
    let comp = nest.id;
    let mut doc = (*holding(vec![nest])).clone();
    for op in crate::captions::follow_split(&doc, &[], comp, halves, cut).unwrap() {
        crate::ops::apply(&mut doc, &op).unwrap();
    }
    let doc = Arc::new(doc);
    let said = |t: f64| -> Vec<String> {
        let layers = &doc.comp(comp).unwrap().layers;
        layers
            .iter()
            .filter(|l| matches!(l.kind, LayerKind::Text { .. }))
            .filter(|l| l.in_point.0.to_f64() <= t && t < l.out_point.0.to_f64())
            .map(|l| shown(&doc, l.id, t).text)
            .collect()
    };
    assert_eq!(said(1.0), ["Before", "Before"]);
    assert_eq!(said(3.0), ["After", "After"]);
}

#[test]
fn captions_on_their_own_clock_show_and_export_in_step() {
    let mut first = cue(
        None,
        vec![word("Hello", 500, 1000), word("there.", 1000, 1500)],
    );
    first.label = Some("Ann:".into());
    first.end = s(2000);
    let mut second = cue(
        None,
        vec![word("Yes.", 2000, 2500), word("No.", 2600, 3500)],
    );
    second.dashes = true;
    second.breaks = vec![1];
    second.offset = Some([0.0, -500.0]);
    let mut text = caption_layer(captions(None, vec![first, second]));
    text.in_point = CompTime(s(1000));
    text.start_offset = CompTime(s(1000));
    let text_id = text.id;
    let subtitles = comp("Subtitles", vec![text]);
    let comp_id = subtitles.id;
    let doc = holding(vec![subtitles]);

    let (layer, held, seen) = look(&doc, comp_id, text_id, 1.6);
    assert_eq!(seen.text, "Ann: Hello there.");
    let chars: Vec<Range<usize>> = seen.words.iter().map(|w| w.chars.clone()).collect();
    assert_eq!(chars, vec![5..10, 11..17]);
    assert_eq!((seen.words[0].start, seen.words[1].start), (0.5, 1.0));
    let later = look(&doc, comp_id, text_id, 3.5).2;
    assert_eq!(later.text, "- Yes.\n- No.");
    assert!(
        look(&doc, comp_id, text_id, 0.9).2.text.is_empty(),
        "nothing before the first"
    );

    let here = context(&doc, comp_id, text_id, 0.0);
    let then = |t: f64| context(&doc, comp_id, text_id, t);
    assert_eq!(moved(&layer, &then(3.5)), (0.0, -500.0));
    assert_eq!(moved(&layer, &then(1.6)), (0.0, 0.0));

    let LayerKind::Text { document } = &layer.kind else {
        panic!()
    };
    let (said, words, _) = spoken(document, Arc::new(then(1.6)));
    assert_eq!((said.as_ref(), words.len()), ("Ann: Hello there.", 2));
    let plain = TextDocument {
        text: "Plain".into(),
        captions: None,
        ..document.clone()
    };
    let (said, words, _) = spoken(&plain, Arc::new(here.clone()));
    assert_eq!((said.as_ref(), words.len()), ("Plain", 0));

    let times: Vec<f64> = (0..20).map(|f| f64::from(f) * 0.25).collect();
    let written = spans(&held, &here, &times, 5.0, &|| false);
    let placed: Vec<(f64, f64)> = written
        .iter()
        .map(|c| (c.start.to_f64(), c.end.to_f64()))
        .collect();
    assert_eq!(placed, vec![(1.5, 3.0), (3.0, 4.5)]);
    assert_eq!(written[0].words[0].start.to_f64(), 1.5);
    assert_eq!(written[0].label.as_deref(), Some("Ann:"));
    assert_eq!(written[1].breaks, vec![1]);

    let subtitles = doc.comp(comp_id).unwrap();
    assert_eq!(unlinked(&doc, &held, subtitles, &layer), None);
}

#[test]
fn linked_captions_are_heard_through_a_retime_and_a_precomp() {
    let item = Uuid::now_v7();
    let words = vec![word("fast", 4000, 5000), word("talk", 5000, 6000)];

    let mut fast = layer("Fast", LayerKind::Footage { item });
    let mut retime = crate::anim::Property::fixed(0.0);
    retime.animation = crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(10, 20.0)]);
    fast.retime = Some(retime);
    let text = caption_layer(captions(
        Some(fast.id),
        vec![cue(Some(item), words.clone())],
    ));
    let text_id = text.id;
    let sped = comp("Fast", vec![text, fast]);
    let comp_id = sped.id;
    let doc = holding(vec![sped]);
    let (captioned, held, seen) = look(&doc, comp_id, text_id, 2.5);
    assert_eq!(seen.text, "fast talk");
    let times: Vec<(f64, f64)> = seen.words.iter().map(|w| (w.start, w.end)).collect();
    assert!(
        near(times[0].0, 2.0) && near(times[1].0, 2.5) && near(times[1].1, 3.0),
        "{times:?}"
    );
    let cues = unlinked(&doc, &held, doc.comp(comp_id).unwrap(), &captioned).unwrap();
    assert!(cues[0]
        .words
        .iter()
        .zip(&times)
        .all(|(w, (a, b))| near(w.start.to_f64(), *a) && near(w.end.to_f64(), *b)));
    let placed = placed_in(&doc, &held, doc.comp(comp_id).unwrap(), &captioned);
    assert!(
        placed
            .first()
            .is_some_and(|&(a, b)| near(a, 2.0) && near(b, 3.0)),
        "{placed:?}"
    );
    let mut trimmed = doc.comp(comp_id).unwrap().clone();
    trimmed.layers[1].out_point = CompTime(s(2500));
    let placed = placed_in(&doc, &held, &trimmed, &captioned);
    assert!(
        placed
            .first()
            .is_some_and(|&(a, b)| near(a, 2.0) && near(b, 2.5)),
        "{placed:?}"
    );

    let mut slow = layer("Slow", LayerKind::Footage { item });
    let mut retime = crate::anim::Property::fixed(0.0);
    retime.animation = crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(20, 5.0)]);
    slow.retime = Some(retime);
    let long = vec![word("slow", 0, 2000), word("talk", 2000, 4000)];
    let text = caption_layer(captions(Some(slow.id), vec![cue(Some(item), long)]));
    let text_id = text.id;
    let slowed = comp("Slow", vec![text, slow]);
    let slow_id = slowed.id;
    let doc = holding(vec![slowed]);
    assert_eq!(look(&doc, slow_id, text_id, 15.5).2.text, "slow talk");

    let broll = Uuid::now_v7();
    let nested = comp(
        "Nested",
        vec![layer_named("B-roll", broll), layer_named("Talk", item)],
    );
    let mut precomp = layer("Nested", LayerKind::Precomp { comp: nested.id });
    precomp.in_point = CompTime(s(1000));
    precomp.start_offset = CompTime(s(1000));
    let text = caption_layer(captions(Some(precomp.id), vec![cue(Some(item), words)]));
    let text_id = text.id;
    let outer = comp("Outer", vec![text, precomp]);
    let outer_id = outer.id;
    let doc = holding(vec![nested, outer]);
    let (captioned, held, seen) = look(&doc, outer_id, text_id, 5.5);
    assert_eq!(seen.text, "fast talk");
    assert!(near(seen.words[0].start, 5.0), "{:?}", seen.words);
    let outer = doc.comp(outer_id).unwrap();
    let anything = heard_at(&doc, (outer, text_id), &outer.layers[1], 5.5, &|_, _| true);
    assert_eq!(anything.map(|h| h.item), Some(broll));
    let placed = placed_in(&doc, &held, outer, &captioned);
    assert!(
        placed
            .first()
            .is_some_and(|&(a, b)| near(a, 5.0) && near(b, 7.0)),
        "{placed:?}"
    );
}

#[test]
fn linked_captions_are_heard_through_a_clip_of_a_composition() {
    let (one, two) = (Uuid::now_v7(), Uuid::now_v7());
    let angle = |name: &str, item: Uuid| {
        let clip = Clip::new(
            ClipSource::Footage(item),
            s(1000),
            s(20_000),
            s(0),
            s(19_000),
        );
        layer(
            name,
            LayerKind::Sequence {
                clips: vec![clip].into(),
            },
        )
    };
    let (a, b) = (angle("One", one), angle("Two", two));
    for picked in [Some(b.id), None] {
        let mut inner = comp("Inner", vec![b.clone(), a.clone()]);
        inner.layers[1].switches.audible = false;
        let mut clip = Clip::new(
            ClipSource::Comp(inner.id),
            s(2000),
            s(8000),
            s(10_000),
            s(6000),
        );
        clip.angle = picked;
        let row = layer(
            "Row",
            LayerKind::Sequence {
                clips: vec![clip].into(),
            },
        );
        let said = |item| {
            cue(
                Some(item),
                vec![word("good", 4000, 5000), word("day", 5000, 6000)],
            )
        };
        let text = caption_layer(captions(Some(row.id), vec![said(two), said(one)]));
        let text_id = text.id;
        let outer = comp("Outer", vec![text, row]);
        let outer_id = outer.id;
        let doc = holding(vec![inner, outer]);
        let (captioned, held, seen) = look(&doc, outer_id, text_id, 11.5);
        assert_eq!((seen.text.as_str(), seen.cue), ("good day", Some(0)));
        assert!(near(seen.words[1].start, 12.0), "{:?}", seen.words);
        let placed = placed_in(&doc, &held, doc.comp(outer_id).unwrap(), &captioned);
        assert!(
            placed
                .first()
                .is_some_and(|&(a, b)| near(a, 11.0) && near(b, 13.0)),
            "{placed:?}"
        );
        assert_eq!(placed.len(), 1);
    }
}

#[test]
fn captions_in_a_retimed_group_are_written_when_they_are_seen() {
    let held = captions(
        None,
        vec![cue(
            None,
            vec![word("One", 1000, 1500), word("two", 1500, 2000)],
        )],
    );
    let text = caption_layer(held.clone());
    let id = text.id;
    let mut twice = crate::anim::Property::fixed(0.0);
    twice.animation = crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(5, 10.0)]);
    let mut nest = comp("Main", vec![text]);
    nest.groups.push(crate::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Fast".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(twice),
        members: vec![id],
        effects: Vec::new(),
    });
    let comp = nest.id;
    let doc = holding(vec![nest]);
    let times: Vec<f64> = (0..20).map(|f| f64::from(f) * 0.125).collect();
    let written = spans(&held, &context(&doc, comp, id, 0.0), &times, 2.5, &|| false);
    let times = |start: Rational, end: Rational| (start.to_f64(), end.to_f64());
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(times(written[0].start, written[0].end), (0.5, 1.0));
    let words: Vec<_> = (written[0].words.iter())
        .map(|w| times(w.start, w.end))
        .collect();
    assert_eq!(words, vec![(0.5, 0.75), (0.75, 1.0)]);
}

#[test]
fn a_trimmed_caption_in_a_retimed_group_ends_everywhere_at_once() {
    let item = Uuid::now_v7();
    let cases = [(false, false), (true, false), (true, true)];
    for (linked, cut) in cases {
        let what = format!("linked {linked}, clip cut {cut}");
        let mut clip = layer_named("Talk", item);
        let words = vec![word("One", 1000, 1400), word("two", 1500, 2000)];
        let mut said = cue(linked.then_some(item), words);
        if cut {
            clip.out_point = CompTime(s(1250));
        } else {
            said.end = s(1250);
        }
        let held = captions(linked.then_some(clip.id), vec![said]);
        let text = caption_layer(held.clone());
        let id = text.id;
        let mut fast = crate::anim::Property::fixed(0.0);
        fast.animation = crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(5, 10.0)]);
        let mut main = comp("Main", vec![text, clip]);
        main.frame_rate = FrameRate::new(32, 1).unwrap();
        main.groups.push(crate::group::LayerGroup {
            id: Uuid::now_v7(),
            name: "Fast".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime: Some(fast),
            members: main.layers.iter().map(|l| l.id).collect(),
            effects: Vec::new(),
        });
        let main_id = main.id;
        let mut doc = holding(vec![main]);
        let spoken = |text, from, to| {
            let time = |ms| crate::time::SourceTime(s(ms));
            crate::transcript::Word::new(text, time(from), time(to), 1.0)
        };
        let transcript = crate::transcript::Transcript {
            language: "en".into(),
            stream: 0,
            words: vec![spoken("One", 1000, 1400), spoken("two", 1500, 2000)],
            speakers: Vec::new(),
            model: String::new(),
            extra: serde_json::Map::new(),
        };
        let transcripts = &mut Arc::make_mut(&mut doc).transcripts;
        transcripts.insert(item, Arc::new(transcript));
        let main = doc.comp(main_id).unwrap();

        let ends = (0.5, 0.625);
        let times: Vec<f64> = (0..40).map(|f| f64::from(f) / 32.0).collect();
        let written = |doc: &Arc<Document>, held: &Captions| -> Vec<(f64, f64)> {
            let context = context(doc, main_id, id, 0.0);
            spans(held, &context, &times, 1.25, &|| false)
                .iter()
                .map(|c| (c.start.to_f64(), c.end.to_f64()))
                .collect()
        };
        assert_eq!(written(&doc, &held), [ends], "in the file, {what}");
        for &t in &times {
            let drawn = !look(&doc, main_id, id, t * 2.0).2.text.is_empty();
            assert_eq!(drawn, ends.0 <= t && t < ends.1, "drawn at {t}, {what}");
        }
        let (from, to) = interval(&doc, (main, id), &held, 1.1, 0.0).unwrap();
        assert!(near(from, 1.0) && near(to, 1.25), "{from} to {to}, {what}");
        if cut {
            let heard = crate::sequence::spoken::heard(&doc, main);
            let heard: Vec<_> = heard.iter().map(|w| w.end.to_f64()).collect();
            assert_eq!(heard, [ends.1], "in the transcript, {what}");
            continue;
        }
        let mut opened = Document::clone(&doc);
        crate::captions::titles::upgrade(&mut opened);
        let opened = Arc::new(opened);
        let row = &opened.comp(main_id).unwrap().layers[0];
        let LayerKind::Sequence { clips } = &row.kind else {
            panic!("a row of captions, {what}");
        };
        assert_eq!(clips[0].place_end(), s(1250), "on the row, {what}");
        let held = crate::captions::titles::read(&opened, row).unwrap();
        assert_eq!(written(&opened, &held), [ends], "from the row, {what}");
    }
}

#[test]
fn captions_outside_a_retimed_group_follow_the_clip_inside_it() {
    let item = Uuid::now_v7();
    let clip = layer_named("Clip", item);
    let words = vec![word("One", 1000, 1500), word("two", 1500, 2000)];
    let held = captions(Some(clip.id), vec![cue(Some(item), words)]);
    let text = caption_layer(held.clone());
    let (id, source) = (text.id, clip.id);
    let mut fast = crate::anim::Property::fixed(0.0);
    fast.animation = crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(5, 10.0)]);
    let group = |retime| crate::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Fast".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: Some(retime),
        members: vec![source],
        effects: Vec::new(),
    };
    let mut main = comp("Main", vec![text, clip]);
    main.groups.push(group(fast.clone()));
    let main_id = main.id;

    let mut inner = comp("Inner", vec![main.layers[1].clone()]);
    inner.groups.push(group(fast));
    let nested = layer("Nested", LayerKind::Precomp { comp: inner.id });
    let mut around = captions(Some(nested.id), held.cues.clone());
    around.language = "fr".into();
    let around = caption_layer(around);
    let around_id = around.id;
    let outer = comp("Outer", vec![around, nested]);
    let outer_id = outer.id;
    let doc = holding(vec![main, inner, outer]);

    for (comp, text) in [(main_id, id), (outer_id, around_id)] {
        let (layer, held, seen) = look(&doc, comp, text, 0.6);
        assert_eq!(seen.text, "One two");
        let said: Vec<_> = seen.words.iter().map(|w| w.start).collect();
        assert!(near(said[0], 0.5) && near(said[1], 0.75), "{said:?}");
        assert_eq!(look(&doc, comp, text, 1.2).2, Shown::default());
        let placed = placed_in(&doc, &held, doc.comp(comp).unwrap(), &layer);
        let (from, to) = placed[0];
        assert!(near(from, 0.5) && near(to, 1.0), "{placed:?}");
    }
}

fn layer_named(name: &str, item: Uuid) -> Layer {
    layer(name, LayerKind::Footage { item })
}

fn roll(seed: &mut u64, below: i64) -> i64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    (*seed >> 33) as i64 % below
}

fn rolled_clips(seed: &mut u64, sources: &[ClipSource], angles: &[Option<Uuid>]) -> Vec<Clip> {
    let mut at = 0;
    let mut clips = Vec::new();
    for _ in 0..6 {
        let source = sources[roll(seed, sources.len() as i64) as usize];
        let (from, length) = (roll(seed, 8_000), 500 + roll(seed, 3_000));
        let mut clip = Clip::new(source, s(from), s(from + length), s(at), s(length));
        if matches!(source, ClipSource::Comp(_)) {
            clip.angle = angles[roll(seed, angles.len() as i64) as usize];
        }
        if roll(seed, 6) == 0 {
            let start = from as f64 / 1000.0;
            let mut fast = crate::anim::Property::fixed(0.0);
            fast.animation =
                crate::anim::Animation::Keyframed(vec![key(0, start), key(4, start + 7.0)]);
            clip.retime = Some(fast);
        }
        at += length - roll(seed, 400);
        clips.push(clip);
    }
    clips
}

#[test]
fn an_index_changes_no_caption_of_a_cut() {
    let mut seed = 11;
    let mut said = 0;
    for round in 0..40 {
        let items = [Uuid::from_u128(1), Uuid::from_u128(2)];
        let footage = items.map(ClipSource::Footage);
        let mut cameras = vec![layer_named("Wide", items[0])];
        for _ in 0..2 {
            let mut clips = rolled_clips(&mut seed, &footage, &[]);
            if round % 4 != 0 {
                clips.retain(|c| c.retime.is_none());
            }
            cameras.push(layer(
                "Angle",
                LayerKind::Sequence {
                    clips: clips.into(),
                },
            ));
        }
        let mut angles: Vec<Option<Uuid>> = cameras.iter().map(|l| Some(l.id)).collect();
        angles.push(None);
        let inner = comp("Cameras", cameras);
        let sources = [ClipSource::Comp(inner.id), footage[0], footage[1]];
        let clips = rolled_clips(&mut seed, &sources, &angles);
        let row = layer(
            "Row",
            LayerKind::Sequence {
                clips: clips.into(),
            },
        );
        let cues = (0..12).map(|_| {
            let (at, long) = (roll(&mut seed, 10_000), 300 + roll(&mut seed, 2_000));
            let words = (0..3).map(|k| word("so", at + k * long / 3, at + (k + 1) * long / 3));
            let item = items[roll(&mut seed, 2) as usize];
            let mut said = cue(Some(item), words.collect());
            said.start = s(at + roll(&mut seed, long / 2));
            said.end = s(at + long - roll(&mut seed, long / 2));
            said
        });
        let held = captions(Some(row.id), cues.collect());
        let cut = comp("Cut", vec![row.clone()]);
        let source = made_from(&held, Some(&cut), None);
        let doc = holding(vec![inner]);

        let index = Index::new(&held);
        for step in 0..90 {
            let t = f64::from(step) * 0.17;
            let plain = said_at(&doc, &held, source.as_ref(), t, 0.0, None);
            let found = said_at(&doc, &held, source.as_ref(), t, 0.0, Some(&index));
            assert_eq!(found, plain, "round {round} at {t}");
            said += usize::from(plain.cue.is_some());
        }
    }
    assert_ne!(said, 0);
}
