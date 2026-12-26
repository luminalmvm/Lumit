use super::*;
use crate::time::SourceTime;
use crate::transcript::{Transcript, TranscriptEdit, Word};

fn passage(item: Uuid, at: usize, cursor: Option<u64>) -> Op {
    let time = |t: i64| SourceTime(Rational::new(t, 1).unwrap());
    let from = at as i64;
    let mut rest = Transcript {
        language: String::new(),
        stream: 0,
        words: Vec::new(),
        speakers: Vec::new(),
        model: "model".into(),
        extra: serde_json::Map::new(),
    };
    if let Some(cursor) = cursor {
        rest.extra.insert("resume_sample".into(), cursor.into());
    }
    let words = vec![Word::new(format!("w{at}"), time(from), time(from + 1), 1.)];
    let edit = if at == 0 {
        rest.words = words;
        TranscriptEdit::Set(Some(Arc::new(rest)))
    } else {
        TranscriptEdit::Passage {
            at,
            remove: 0,
            words,
            rest: Box::new(rest),
        }
    };
    Op::EditTranscript {
        item,
        edit: Box::new(edit),
    }
}

/// However many passages a transcription lands in, and whatever is edited
/// between them, it is one step where it began: undo takes the person's own
/// edit first, redo still puts it back, and the next undo takes the lot.
#[test]
fn a_running_transcription_is_one_step_under_the_edits_made_meanwhile() {
    let id = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Footage(FootageItem {
        id,
        name: "Talk.mp4".into(),
        media: MediaRef {
            relative_path: "Talk.mp4".into(),
            absolute_path: String::new(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        colour_space: None,
        sequence: None,
        source_layer: None,
        interpretation: crate::interpretation::Interpretation::default(),
        extra: serde_json::Map::new(),
    }));
    let store = DocumentStore::new(doc);
    let words = |store: &DocumentStore| {
        let doc = store.snapshot();
        doc.transcripts.get(&id).map(|t| t.words.len())
    };
    let notes = |text: &str| Op::SetNotes { notes: text.into() };

    store.commit(passage(id, 0, Some(1))).unwrap();
    store.commit(notes("mine")).unwrap();
    store.commit(passage(id, 1, Some(2))).unwrap();
    assert_eq!((store.applied_steps(), words(&store)), (2, Some(2)));
    assert!(!store.undo_takes_back(store.revision()));

    store.undo().unwrap();
    assert_eq!(store.snapshot().notes, "");
    store.commit(passage(id, 2, Some(3))).unwrap();
    store.redo().unwrap();
    assert_eq!(store.snapshot().notes, "mine");

    store.commit(passage(id, 3, None)).unwrap();
    assert_eq!((store.applied_steps(), words(&store)), (2, Some(4)));
    store.undo().unwrap();
    store.undo().unwrap();
    assert_eq!(words(&store), None);
    store.redo().unwrap();
    assert_eq!(words(&store), Some(4));

    store.commit(passage(id, 4, Some(5))).unwrap();
    assert_eq!(store.applied_steps(), 2, "a finished one is not carried on");
    store.commit_apart(passage(id, 5, Some(6))).unwrap();
    assert_eq!(store.applied_steps(), 3);
    store.commit(passage(id, 6, None)).unwrap();
    assert_eq!(store.applied_steps(), 3);
    store.undo().unwrap();
    assert_eq!(words(&store), Some(5));

    let fixed = |text: &str| Op::EditTranscript {
        item: id,
        edit: Box::new(TranscriptEdit::Words {
            at: 0,
            remove: 1,
            words: vec![Word::new(
                text,
                SourceTime(Rational::ZERO),
                SourceTime(Rational::ONE),
                1.,
            )],
        }),
    };
    let first = |store: &DocumentStore| store.snapshot().transcripts[&id].words[0].text.clone();
    store.commit_apart(passage(id, 5, Some(6))).unwrap();
    store.commit(fixed("mine")).unwrap();
    store.commit(passage(id, 6, Some(7))).unwrap();
    assert_eq!((store.applied_steps(), words(&store)), (4, Some(7)));
    store.undo().unwrap();
    assert_eq!((first(&store).as_str(), words(&store)), ("w0", Some(7)));
    store.undo().unwrap();
    assert_eq!(words(&store), Some(5));
}
