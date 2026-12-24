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
fn a_journal_cut_off_anywhere_in_its_last_line_gives_every_edit_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ops.jsonl");
    let journal = JournalFile::at_path(path.clone());
    let op = Op::RenameItem {
        id: Uuid::now_v7(),
        name: "café 日本".into(),
    };
    for _ in 0..3 {
        journal.append(&op).unwrap();
    }
    let whole = std::fs::read(&path).unwrap();
    let line = whole.len() / 3;
    for cut in line * 2..whole.len() {
        std::fs::write(&path, &whole[..cut]).unwrap();
        let read = journal.read().unwrap().len();
        assert_eq!(
            read,
            if cut + 1 == whole.len() { 3 } else { 2 },
            "cut at {cut}"
        );
        journal.keep_first_edits(read).unwrap();
        journal.append(&op).unwrap();
        assert_eq!(journal.read().unwrap().len(), read + 1, "cut at {cut}");
    }
}

#[test]
fn edits_kept_by_a_restore_stay_under_the_next_edit() {
    let dir = tempfile::tempdir().unwrap();
    let journal = JournalFile::at_path(dir.path().join("ops.jsonl"));
    let op = Op::RenameItem {
        id: Uuid::now_v7(),
        name: "restored".into(),
    };
    journal.append(&op).unwrap();
    journal.mark_closed();
    journal.keep_first_edits(1).unwrap();
    journal.append(&op).unwrap();
    assert_eq!(journal.read().unwrap().len(), 2);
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
