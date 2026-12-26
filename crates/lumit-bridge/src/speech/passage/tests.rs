use super::*;
use crate::api::{project::ProjectReference, state::LumitBridgeState};
use lumit_ml::speech::Voice;

const MODEL: &str = "model";

fn begin() -> (ProjectReference, FootageReference, job::Plan) {
    let project = LumitBridgeState::new_project(None).unwrap();
    let path = "C:/clips/talk.mov";
    let footage = project.import_footage(path.into()).unwrap();
    let plan = plan_of(&project, &footage);
    (project, footage, plan)
}

/// What the job would do with the footage as it stands.
fn plan_of(project: &ProjectReference, footage: &FootageReference) -> job::Plan {
    let previous = held(project, footage);
    job::Plan {
        item: footage.id(),
        path: "C:/clips/talk.mov".into(),
        stream: 0,
        seconds: 10.0,
        from: previous.as_deref().and_then(cursor).unwrap_or_default(),
        to: None,
        #[cfg(feature = "media")]
        stamp: None,
        restart: false,
        previous,
        cache: None,
    }
}

fn held(project: &ProjectReference, footage: &FootageReference) -> Option<Arc<Transcript>> {
    let doc = document(project.id).unwrap();
    doc.transcripts.get(&footage.id()).cloned()
}

fn said(project: &ProjectReference, footage: &FootageReference) -> String {
    let words = held(project, footage).map(|t| t.words.clone());
    let words: Vec<_> = words.iter().flatten().map(|w| w.text.as_str()).collect();
    words.join(" ")
}

/// `words` a second each from the second `from` on, cut short there when
/// `until` says where the run had got to.
fn heard(words: &[&str], from: u64, until: Option<u64>) -> Transcript {
    let at = |s: usize| SourceTime(Rational::new((from as usize + s) as i64, 1).unwrap());
    let mut extra = serde_json::Map::new();
    if let Some(second) = until {
        let sample = second * u64::from(RATE);
        extra.insert("resume_sample".into(), sample.into());
    }
    Transcript {
        language: "en".into(),
        stream: 0,
        words: (words.iter().enumerate())
            .map(|(i, text)| Word::new(*text, at(i), at(i + 1), 1.0))
            .collect(),
        speakers: Vec::new(),
        model: MODEL.into(),
        extra,
    }
}

#[test]
fn undoing_a_run_stops_its_passages_and_the_finished_words_still_land() {
    let (project, footage, plan) = begin();
    let cancel = AtomicBool::new(false);
    let voices = voices::Voices::default();
    let mut landing = Landing::new(project.id, &plan, &cancel);
    let one = heard(&["one", "two"], 0, Some(2));
    landing.passage(one, &voices).unwrap();
    super::super::retext(project.id, footage.id(), 0, "won".into()).unwrap();
    let two = heard(&["three"], 2, Some(3));
    landing.passage(two, &voices).unwrap();
    assert_eq!(said(&project, &footage), "won two three");

    project.undo().unwrap();
    project.undo().unwrap();
    assert_eq!(said(&project, &footage), "", "the run is one step");
    let more = heard(&["four"], 3, Some(4));
    landing.passage(more, &voices).unwrap();
    assert_eq!(said(&project, &footage), "");

    let whole = heard(&["one", "two", "three", "four", "five"], 0, None);
    landing.finish(whole).unwrap();
    assert_eq!(said(&project, &footage), "won two three four five");
    assert_eq!(cursor(&held(&project, &footage).unwrap()), None);
}

#[test]
fn a_run_taken_up_again_keeps_its_words_and_its_speakers() {
    let (project, footage, plan) = begin();
    let cancel = AtomicBool::new(false);
    let voice = |x: f32, y: f32| Voice {
        start: 0.0,
        end: 1.0,
        embedding: vec![x, y],
    };
    let mut voices = voices::Voices::default();
    let mut known = Vec::new();
    voices.speakers_for(vec![voice(1.0, 0.0)], "Speaker {n}", &mut known);
    voices.speakers_for(
        vec![voice(1.0, 0.0), voice(0.0, 1.0)],
        "Speaker {n}",
        &mut known,
    );
    assert_eq!(known.len(), 2);
    let mut first = heard(&["one", "two"], 0, Some(2));
    first.words[0].speaker = Some(known[0]);
    first.words[1].speaker = Some(known[1]);
    first.speakers = voices.named(&known);
    Landing::new(project.id, &plan, &cancel)
        .passage(first, &voices)
        .unwrap();

    let plan = plan_of(&project, &footage);
    assert_eq!(plan.from, 2 * u64::from(RATE));
    let mut voices = voices::Voices::default();
    voices.remember(plan.previous.as_ref().unwrap());
    let mut again = Vec::new();
    voices.speakers_for(vec![voice(0.1, 0.99)], "Speaker {n}", &mut again);
    assert_eq!(again, known[1..], "the same voice is the same speaker");
    let mut rest = heard(&["three"], 2, None);
    rest.words[0].speaker = Some(again[0]);
    rest.speakers = voices.named(&again);
    Landing::new(project.id, &plan, &cancel)
        .finish(rest)
        .unwrap();
    let whole = held(&project, &footage).unwrap();
    assert_eq!(said(&project, &footage), "one two three");
    assert_eq!(whole.speakers.len(), 2);
    assert!(whole.extra.is_empty(), "{:?}", whole.extra);
    project.undo().unwrap();
    assert_eq!(said(&project, &footage), "one two", "a run of its own");
}

#[test]
fn words_across_a_join_are_kept() {
    let (project, footage, plan) = begin();
    let cancel = AtomicBool::new(false);
    let voices = voices::Voices::default();
    let mut landing = Landing::new(project.id, &plan, &cancel);
    let ms = |n: i64| SourceTime(Rational::new(n, 1000).unwrap());
    let mut first = heard(&["one", "two"], 0, Some(2));
    first.words[1].end = ms(2100);
    landing.passage(first, &voices).unwrap();
    let mut second = heard(&["three"], 2, Some(3));
    second.words[0].start = ms(2050);
    landing.passage(second, &voices).unwrap();
    assert_eq!(said(&project, &footage), "one two three");
    let whole = held(&project, &footage).unwrap();
    assert_eq!(whole.words[2].start, whole.words[1].end);
}
