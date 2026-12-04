use super::*;

#[test]
fn journal_appends_reads_and_tolerates_torn_tail() {
    let dir = tempfile::tempdir().unwrap();
    let journal = JournalFile::at_path(dir.path().join("ops.jsonl"));
    let mut doc = Document::new();
    let doc0 = doc.clone();

    let item = ProjectItem::Footage(footage("a.mp4"));
    let ops = vec![
        Op::AddItem {
            index: 0,
            item: Box::new(item.clone()),
        },
        Op::RenameItem {
            id: item.id(),
            name: "hero".into(),
        },
    ];
    for op in &ops {
        apply(&mut doc, op).unwrap();
        journal.append(op).unwrap();
    }
    let mut f = OpenOptions::new()
        .append(true)
        .open(dir.path().join("ops.jsonl"))
        .unwrap();
    f.write_all(b"{\"RenameItem\":{\"id\":\"trunc").unwrap();

    let mut replayed = doc0;
    for op in journal.read().unwrap() {
        apply(&mut replayed, &op).unwrap();
    }
    assert_eq!(
        serde_json::to_string(&replayed).unwrap(),
        serde_json::to_string(&doc).unwrap()
    );
    journal.clear().unwrap();
    assert!(journal.read().unwrap().is_empty());
}

#[test]
fn clearing_a_journal_removes_the_folders_it_made() {
    let dir = tempfile::tempdir().unwrap();
    let doc_dir = dir.path().join("a-document");
    let journal = JournalFile::at_path(doc_dir.join("journal").join("ops.jsonl"));
    journal
        .append(&Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Footage(footage("a.mp4"))),
        })
        .unwrap();
    assert!(doc_dir.join("journal").join("ops.jsonl").is_file());

    journal.clear().unwrap();
    assert!(!doc_dir.exists(), "the document's folder went with it");
    assert!(dir.path().is_dir(), "and nothing above that was touched");
}
