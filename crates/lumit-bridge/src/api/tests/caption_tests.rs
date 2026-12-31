//! Captions made from what a layer says: they land on its words, an edit keeps
//! the words it does not touch, a subtitle file says the same, and each step
//! is one undo.

use super::*;
use crate::api::{
    captions::{
        BridgeCaptionFormat, BridgeCaptionLimits, BridgeCaptionOptions, BridgeSpeakerLabels,
    },
    transcript::{BridgeSpeaker, BridgeTranscript, BridgeWord},
};

fn word(text: &str, from: i64, to: i64) -> BridgeWord {
    BridgeWord {
        text: text.into(),
        start: BridgeRational {
            num: from,
            den: 1000,
        },
        end: BridgeRational { num: to, den: 1000 },
        confidence: 0.9,
        speaker: None,
        paragraph: false,
    }
}

fn texts(layer: &LayerReference) -> Vec<String> {
    let captions = layer.captions().expect("read").expect("a caption layer");
    captions.cues.iter().map(|c| c.text.clone()).collect()
}

fn seconds(at: Option<BridgeRational>) -> f64 {
    let at = at.expect("in the edit");
    at.num as f64 / at.den as f64
}

/// **Captions from a transcript, edited and written out.** A footage layer's
/// words become two captions split at the pause between them, at the moments
/// they are said. Retyping keeps the times of the words it keeps, splitting
/// and joining lose no word, find and replace changes only whole words, the
/// subtitle file says what the layer shows, a split at the playhead splits
/// at the word there, and undo walks every step back.
/// Wrong here is words lost from somebody's captions, or a file that says
/// something else.
#[test]
fn captions_from_a_transcript_edit_and_write_out() {
    let _correction = correction();
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Talk".into(), None).expect("comp");
    let footage = project
        .import_footage("C:/clips/talk.mov".into())
        .expect("imported");
    footage
        .set_transcript(BridgeTranscript {
            language: "en".into(),
            stream: 0,
            model: "test".into(),
            speakers: Vec::new(),
            words: vec![
                word("Hello", 500, 900),
                word("there.", 950, 1400),
                word("How", 3000, 3200),
                word("are", 3250, 3400),
                word("you?", 3450, 3900),
            ],
        })
        .expect("transcribed");
    comp.add_footage_layer(&footage, None, None)
        .expect("placed");
    let source = comp.get_layers().expect("layers").remove(0);
    assert_eq!(source.heard_items().expect("heard").len(), 1);
    let look = comp
        .add_text_layer(None)
        .expect("text")
        .get_text()
        .expect("read")
        .expect("a text layer");

    let options = BridgeCaptionOptions {
        limits: comp.caption_limits_for("en".into()).expect("limits"),
        name: "Captions".into(),
        fillers: false,
    };
    let layer = comp
        .create_captions(source, options, look, None)
        .expect("captions made");
    let made = texts(&layer);
    assert_eq!(made, ["Hello there.", "How are you?"]);
    let first = &layer.captions().unwrap().unwrap().cues[0];
    assert!((seconds(first.start) - 0.5).abs() < 1e-9);
    assert!((seconds(first.words[1].start) - 0.95).abs() < 1e-9);

    layer
        .set_switch(crate::api::layer::BridgeLayerSwitch::Locked, true)
        .expect("locked");
    assert!(matches!(
        layer.set_cue_text(0, "Changed".into()),
        Err(BridgeError::OpError(lumit_core::ops::OpError::LayerLocked))
    ));
    assert_eq!(texts(&layer), made);
    project.undo().expect("unlock");

    layer
        .set_cue_text(0, "Hello there, friend.".into())
        .expect("retyped");
    let retyped = &layer.captions().unwrap().unwrap().cues[0];
    assert_eq!(retyped.text, "Hello there, friend.");
    assert!(
        (seconds(retyped.words[0].start) - 0.5).abs() < 1e-9,
        "a word kept keeps its time"
    );

    let mut limits = layer.captions().unwrap().unwrap().limits;
    limits.words = 1;
    layer.set_caption_limits(limits, true).expect("regrouped");
    assert_eq!(texts(&layer)[0], "Hello there, friend.");
    project.undo().expect("restore groups");
    let change = |at, text: &str, expected: &str| crate::api::cut::transcript::BridgeWordsEdit {
        boundary: None,
        item: footage.clone(),
        at,
        remove: 1,
        expected: Some(vec![expected.into()]),
        texts: vec![text.into()],
        start: None,
        end: None,
    };
    project
        .correct_words(vec![change(0, "HELLO", "Hello"), change(2, "HOW", "How")])
        .expect("corrected");
    assert_eq!(texts(&layer), ["Hello there, friend.", "How are you?"]);
    assert!(project
        .correct_words(vec![change(2, "bad", "How")])
        .is_err());
    project.undo().expect("restore transcript");
    assert_eq!(texts(&layer), ["Hello there, friend.", "How are you?"]);
    assert_eq!(
        footage.transcript().unwrap().unwrap().words[0].text,
        "Hello"
    );

    layer.split_cue(1, 1).expect("split");
    assert_eq!(texts(&layer), ["Hello there, friend.", "How", "are you?"]);
    layer.merge_cues(1, 2).expect("joined");
    assert_eq!(texts(&layer), ["Hello there, friend.", "How are you?"]);
    let changed = layer
        .replace_in_captions("you".into(), "we".into(), false, true)
        .expect("replaced");
    assert_eq!(changed, 1);
    assert_eq!(texts(&layer), ["Hello there, friend.", "How are we?"]);

    let file = std::env::temp_dir().join(format!("lumit-captions-{}.srt", Uuid::now_v7()));
    layer
        .export_captions(
            BridgeCaptionFormat::Srt,
            file.to_string_lossy().into_owned(),
        )
        .expect("written");
    let written = std::fs::read_to_string(&file).expect("read back");
    let _ = std::fs::remove_file(&file);
    assert!(written.contains("00:00:00,500 --> "), "{written}");
    assert!(
        written.contains("Hello there, friend.") && written.contains("How are we?"),
        "{written}"
    );

    // Split at the playhead before the second of two words alike, then take
    // out the two halves in one step.
    layer
        .set_cue_text(1, "the end of the end".into())
        .expect("retyped");
    layer
        .split_cue_at(BridgeRational { num: 352, den: 100 })
        .expect("split at the playhead");
    assert_eq!(
        texts(&layer),
        ["Hello there, friend.", "the end of", "the end"]
    );
    layer.remove_cues(vec![2, 1]).expect("removed");
    assert_eq!(texts(&layer), ["Hello there, friend."]);

    for _ in 0..7 {
        project.undo().expect("undone");
    }
    assert_eq!(texts(&layer), made, "seven undos take seven edits back");
    project.undo().expect("undone");
    assert!(
        layer.captions().is_err(),
        "and one more takes the layer away"
    );
}

fn captioned(language: &str, words: Vec<BridgeWord>) -> LayerReference {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Talk".into(), None).expect("comp");
    let look = comp
        .add_text_layer(None)
        .expect("text")
        .get_text()
        .expect("read")
        .expect("a text layer");
    let footage = project
        .import_footage("C:/clips/talk.mov".into())
        .expect("imported");
    footage
        .set_transcript(BridgeTranscript {
            language: language.into(),
            stream: 0,
            model: "test".into(),
            speakers: Vec::new(),
            words,
        })
        .expect("transcribed");
    comp.add_footage_layer(&footage, None, None)
        .expect("placed");
    comp.create_captions(
        comp.get_layers().expect("layers").remove(0),
        BridgeCaptionOptions {
            limits: comp.caption_limits_for(language.into()).expect("limits"),
            name: "Captions".into(),
            fillers: false,
        },
        look,
        None,
    )
    .expect("captions made")
}

#[test]
fn german_captions_keep_er_and_um() {
    let layer = captioned(
        "de",
        vec![
            word("Ähm,", 0, 200),
            word("er", 250, 500),
            word("kam", 550, 700),
            word("um", 750, 900),
            word("acht.", 950, 1200),
        ],
    );
    assert_eq!(texts(&layer), ["er kam um acht."]);
}

#[test]
fn a_caption_whose_words_are_all_replaced_with_nothing_goes() {
    let layer = captioned("en", vec![word("Hello.", 0, 500), word("Bye.", 4000, 4300)]);
    layer
        .replace_in_captions("Bye.".into(), String::new(), true, false)
        .expect("replaced");
    assert_eq!(texts(&layer), ["Hello."]);
}

#[test]
fn a_caption_timed_to_a_frame_stays_on_it() {
    let layer = captioned("en", vec![word("Hello.", 0, 500)]);
    let frame = |num| BridgeRational { num, den: 30 };
    layer.set_cue_span(0, frame(5), frame(10)).expect("timed");
    let cue = &layer.captions().unwrap().unwrap().cues[0];
    assert_eq!(seconds(cue.start), 5.0 / 30.0);
    assert_eq!(seconds(cue.end), 10.0 / 30.0);
}

#[test]
fn a_caption_cut_short_by_the_edit_keeps_the_words_out_of_sight() {
    let layer = captioned(
        "en",
        vec![
            word("one", 500, 900),
            word("two", 950, 1400),
            word("three", 1450, 1900),
            word("four", 1950, 2400),
        ],
    );
    let read = || layer.captions().unwrap().unwrap();
    let source =
        crate::api::composition::CompositionReference::new(layer.project_id, layer.comp_id)
            .get_layers()
            .expect("layers")
            .into_iter()
            .find(|r| r.id() != layer.id() && !r.get_clips().unwrap_or_default().is_empty())
            .expect("footage");
    let whole = source.get_span().expect("span");
    let at = |num| BridgeRational { num, den: 10 };
    let short = crate::api::layer::BridgeSpan {
        out_point: at(16),
        ..whole
    };
    source.set_span(short).expect("trimmed");
    let end = read().cues[0].end.expect("shown");
    layer.set_cue_span(0, at(6), end).expect("timed");
    source.set_span(whole).expect("let out again");
    let cue = &read().cues[0];
    assert!((seconds(cue.start) - 0.6).abs() < 1e-6);
    assert!((seconds(cue.words[3].start) - 1.95).abs() < 1e-6);
    assert!(seconds(cue.end) >= 2.4);
}

#[test]
fn japanese_captions_keep_their_words_when_replaced() {
    let layer = captioned(
        "ja",
        vec![
            word("今日", 0, 400),
            word("は、", 400, 600),
            word("晴れ。", 1000, 1500),
        ],
    );
    layer
        .replace_in_captions("晴れ".into(), "雨".into(), true, false)
        .expect("replaced");
    let cue = &layer.captions().unwrap().unwrap().cues[0];
    let said: Vec<&str> = cue.words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(said, ["今日", "は、", "雨。"]);
    assert!((seconds(cue.words[1].start) - 0.4).abs() < 1e-9);
}

#[test]
fn captions_follow_a_clip_made_into_a_composition() {
    let (_project, comp, row, _) = cut_row(1);
    row.heard_items()
        .expect("heard")
        .remove(0)
        .set_transcript(BridgeTranscript {
            language: "en".into(),
            stream: 0,
            model: "test".into(),
            speakers: Vec::new(),
            words: vec![word("Good", 1200, 1500), word("day.", 1600, 2000)],
        })
        .expect("transcribed");
    let look = comp
        .add_text_layer(None)
        .expect("text")
        .get_text()
        .expect("read")
        .expect("a text layer");
    let made = || {
        comp.create_captions(
            row.clone(),
            BridgeCaptionOptions {
                limits: comp.caption_limits_for("en".into()).expect("limits"),
                name: "Captions".into(),
                fillers: false,
            },
            look.clone(),
            None,
        )
        .expect("captions made")
    };
    let starts = |layer: &LayerReference| {
        let cues = layer.captions().unwrap().unwrap().cues;
        cues.iter().map(|c| seconds(c.start)).collect::<Vec<_>>()
    };
    let before = made();
    let was = starts(&before);
    assert!((was[0] - 0.2).abs() < 1e-3, "{was:?}");

    let clip = row_clips(&row)[0].id;
    comp.cut_clip_to_composition(clip)
        .expect("cut")
        .expect("a composition");
    assert_eq!(starts(&before), was);
    assert_eq!(starts(&made()), was);
}

#[test]
fn a_word_put_right_keeps_its_speaker_and_its_time() {
    let layer = captioned("en", vec![word("Hi.", 0, 300)]);
    let [ann, ben] = [Uuid::now_v7(), Uuid::now_v7()].map(|id| id.to_string());
    let said = |who: &str, text: &str, from, to| BridgeWord {
        speaker: Some(who.into()),
        ..word(text, from, to)
    };
    let comp = CompositionReference {
        project: layer.project_id,
        id: layer.comp_id,
    };
    let source = comp.get_layers().expect("layers").remove(1);
    source.heard_items().expect("heard")[0]
        .set_transcript(BridgeTranscript {
            language: "en".into(),
            stream: 0,
            model: "test".into(),
            speakers: [&ann, &ben]
                .map(|id| BridgeSpeaker {
                    id: id.clone(),
                    name: "Someone".into(),
                })
                .into(),
            words: vec![
                said(&ann, "Hi.", 0, 300),
                said(&ben, "Oh", 400, 500),
                said(&ben, "helo", 900, 1100),
                said(&ben, "you.", 1200, 1400),
            ],
        })
        .expect("transcribed");
    let limits = BridgeCaptionLimits {
        split_on_speaker: false,
        speaker_labels: BridgeSpeakerLabels::Dashes,
        ..comp.caption_limits_for("en".into()).expect("limits")
    };
    let layer = comp
        .create_captions(
            source,
            BridgeCaptionOptions {
                limits,
                name: "Captions".into(),
                fillers: false,
            },
            layer.get_text().expect("read").expect("a text layer"),
            None,
        )
        .expect("captions made");
    assert_eq!(texts(&layer), ["- Hi.\n- Oh helo you."]);

    layer
        .set_cue_text(0, "Hi.\nOh hello you.".into())
        .expect("retyped");
    let hello = &layer.captions().unwrap().unwrap().cues[0].words[2];
    assert!((seconds(hello.start) - 0.9).abs() < 1e-3);
    layer.split_cue(0, 1).expect("split");
    assert_eq!(texts(&layer), ["Hi.", "Oh hello you."]);
    layer.merge_cues(0, 2).expect("joined");
    assert_eq!(texts(&layer), ["- Hi.\n- Oh hello you."]);
}

#[test]
fn a_rebuild_keeps_imported_names_and_raised_captions() {
    let made = captioned("en", vec![word("Hi.", 0, 300)]);
    let comp = CompositionReference {
        project: made.project_id,
        id: made.comp_id,
    };
    let file = std::env::temp_dir().join(format!("lumit-captions-{}.vtt", Uuid::now_v7()));
    std::fs::write(
        &file,
        "WEBVTT\n\n00:01.000 --> 00:02.000\n<v Ann>Good morning.\n\n\
         00:05.000 --> 00:06.000\n<v Ben>Hello.\n",
    )
    .expect("written");
    comp.import_captions(
        file.to_string_lossy().into_owned(),
        "Captions".into(),
        made.get_text().expect("read").expect("a text layer"),
        None,
    )
    .expect("imported");
    let _ = std::fs::remove_file(&file);
    let rows = comp.caption_layers().expect("layers");
    let [ann, ben] = ["Ann: Good morning.", "Ben: Hello."].map(|said| {
        let row = rows.iter().find(|row| texts(row) == [said]);
        (row.expect("a row for each speaker"), said)
    });

    ben.0.set_cue_offset(0, 0.0, -80.0).expect("raised");
    for ((row, said), offset) in [(ann, 0.0), (ben, -80.0)] {
        let limits = row.captions().unwrap().unwrap().limits;
        row.set_caption_limits(limits, true).expect("rebuilt");
        assert_eq!(texts(row), [said]);
        let cues = row.captions().unwrap().unwrap().cues;
        assert_eq!(cues[0].offset_y, offset);
    }
}

#[test]
fn a_caption_after_a_files_last_goes_before_the_next_files() {
    let (project, comp, row, first) = audio_row();
    let second = project
        .import_footage("C:/clips/second.wav".into())
        .expect("imported");
    for (footage, text) in [(&first, "one"), (&second, "two")] {
        footage
            .set_transcript(BridgeTranscript {
                language: "en".into(),
                stream: 0,
                model: "test".into(),
                speakers: Vec::new(),
                words: vec![word(text, 500, 900)],
            })
            .expect("transcribed");
    }
    row.add_clip(&second, 150, false).expect("dropped");
    let look = comp.add_text_layer(None).expect("text");
    let options = BridgeCaptionOptions {
        limits: comp.caption_limits_for("en".into()).expect("limits"),
        name: "Captions".into(),
        fillers: false,
    };
    let layer = comp
        .create_captions(row, options, look.get_text().unwrap().unwrap(), None)
        .expect("captions made");
    assert_eq!(texts(&layer), ["one", "two"]);
    let index = layer.add_cue(BridgeRational { num: 2, den: 1 }, "added".into());
    assert_eq!(index.expect("added"), 1);
    assert_eq!(texts(&layer), ["one", "added", "two"]);
}

#[test]
fn a_caption_moved_by_hand_becomes_shapes_where_it_is() {
    use lumit_core::{model::LayerKind, sequence::ClipSource};
    let layer = captioned("en", vec![word("Hello.", 0, 500)]);
    let title = || {
        let LayerKind::Sequence { clips } = layer.item().expect("read").kind else {
            panic!("a row of clips");
        };
        let ClipSource::Comp(id) = clips[0].source else {
            panic!("a caption");
        };
        let project = layer.project_id;
        let layers = CompositionReference { project, id }.get_layers();
        let mut layers = layers.expect("layers").into_iter();
        layers
            .find(|l| matches!(l.get_text(), Ok(Some(_))))
            .expect("the caption's text")
    };
    let corner = || {
        let made = title().create_shapes(2, false).expect("shapes");
        let place = made.item().expect("the shapes").transform;
        let project = crate::api::project::ProjectReference::new(layer.project_id);
        project.undo().expect("undone");
        [
            place.position_x.value_at(0.0) - place.anchor_x.value_at(0.0),
            place.position_y.value_at(0.0) - place.anchor_y.value_at(0.0),
        ]
    };
    lumit_core::text::install_words_box(lumit_text::words_box);
    let measured = || {
        let title = title();
        let doc = title.document().expect("read");
        let comp = doc.comp(title.comp_id).expect("the comp");
        let found = comp.layers.iter().find(|l| l.id == title.layer_id);
        let context = lumit_core::model::comp_context(&doc, comp, 0.2);
        let found = found.expect("the captions");
        lumit_core::fx::drivers::measure::layer_rect(&doc, comp, found, 0.2, &context)
            .expect("the caption's box")
    };
    let ([x, y], still) = (corner(), measured());
    layer.set_cue_offset(0, 100.0, -40.0).expect("moved");
    let ([moved_x, moved_y], moved) = (corner(), measured());
    for (side, by) in [100.0, -40.0, 100.0, -40.0].into_iter().enumerate() {
        assert!(
            (moved[side] - still[side] - by).abs() < 1e-3,
            "{still:?} then {moved:?}"
        );
    }
    assert!((moved_x - x - 100.0).abs() < 1e-6, "{x} then {moved_x}");
    assert!((moved_y - y + 40.0).abs() < 1e-6, "{y} then {moved_y}");
}

#[test]
fn captions_kept_on_a_text_layer_are_still_listed_and_edited() {
    use lumit_core::captions::{Captions, CaptionsEdit};
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let layer = comp.add_text_layer(None).expect("text");
    let cues = lumit_core::captions::srt::read(
        "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n2\n00:00:02,000 --> 00:00:03,000\nAgain\n",
    )
    .expect("captions");
    let captions: Captions =
        serde_json::from_value(serde_json::json!({ "cues": cues })).expect("captions");
    layer
        .commit(Op::EditCaptions {
            comp: comp.id(),
            layer: layer.id(),
            edit: Box::new(CaptionsEdit::Set(Some(std::sync::Arc::new(captions)))),
        })
        .expect("captioned");
    let said = || texts(&layer);
    assert_eq!(comp.caption_layers().expect("layers").len(), 1);
    layer.set_cue_text(0, "Goodbye".into()).expect("typed");
    assert_eq!(said(), ["Goodbye", "Again"]);
    layer.raise_cues(vec![0], true).expect("raised");
    layer.remove_cues(vec![1]).expect("removed");
    assert_eq!(said(), ["Goodbye"]);
    project.undo().expect("undone");
    assert_eq!(said(), ["Goodbye", "Again"]);
}
