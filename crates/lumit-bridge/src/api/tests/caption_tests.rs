//! Captions made from what a layer says: they land on its words, an edit keeps
//! the words it does not touch, a subtitle file says the same, and each step
//! is one undo.

use super::*;
use crate::api::{
    captions::{BridgeCaptionFormat, BridgeCaptionOptions},
    transcript::{BridgeTranscript, BridgeWord},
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
        .create_captions(source, options, look)
        .expect("captions made");
    let made = texts(&layer);
    assert_eq!(made, ["Hello there.", "How are you?"]);
    let first = &layer.captions().unwrap().unwrap().cues[0];
    assert!((seconds(first.start) - 0.5).abs() < 1e-9);
    assert!((seconds(first.words[1].start) - 0.95).abs() < 1e-9);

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
