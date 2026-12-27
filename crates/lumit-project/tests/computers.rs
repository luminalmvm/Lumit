#![allow(clippy::unwrap_used)]

use lumit_core::connections::{allowed, set_known};
use lumit_project::connections::{forget, known, opening, picked};
use std::path::Path;

#[test]
fn opening_a_project_and_picking_files_remember_only_the_chosen_computers() {
    let project = format!("{}.invalid", uuid::Uuid::now_v7());
    let footage = format!("{}.invalid", uuid::Uuid::now_v7());
    let file = format!(r"\\{footage}\clips\sunrise.mov");
    assert!(!allowed(&file));
    assert!(opening(Path::new(&format!(r"\\{project}/work/shot.lum"))).is_some());
    assert!(allowed(&format!(
        r"\\{}\sound\rain.wav",
        project.to_uppercase()
    )));
    assert!(!allowed(&file));
    assert!(picked([file.as_str()]));
    set_known(Default::default());
    assert!(!allowed(&file));
    assert!(known().contains(&project));
    assert!(allowed(&file));
    let uri = format!("file://{footage}/clips/first%20light.mov");
    let decoded = format!("//{footage}/clips/first light.mov");
    assert_eq!(
        lumit_core::connections::target(Path::new(&uri)).as_deref(),
        Some(Path::new(&decoded))
    );
    for bad in [
        format!(r"\\?\GLOBALROOT\Device\Mup\{footage}\clips"),
        format!(r"\\.\C:\..\UNC\{footage}\clips"),
        format!("//{footage}./clips"),
    ] {
        assert!(!allowed(&bad));
    }
    assert!(!allowed(&format!(r"\\{footage}.local/work")));
    forget(&footage.to_uppercase()).unwrap();
    assert!(!allowed(&file));
    assert!(!allowed(&uri));
    assert!(allowed(&format!(r"\\{project}/archive")));
    forget(&project).unwrap();
    assert!(!allowed(&format!(r"\\{project}/archive")));
    let linux = r"\\wsl$\Ubuntu\home\clip.mov";
    picked([linux]);
    assert!(allowed(linux));
    forget("wsl$").unwrap();
    #[cfg(unix)]
    links_wait();
}

#[cfg(unix)]
fn links_wait() {
    let dir = tempfile::tempdir().unwrap();
    let away = r"\\link.invalid\work\film.lum";
    let doc = lumit_core::model::Document::new();
    let film = format!("{}/{away}", dir.path().display());
    lumit_project::save(&doc, Path::new(&film)).unwrap();
    let link = dir.path().join("film.lum");
    let again = dir.path().join("again.lum");
    std::os::unix::fs::symlink(away, &link).unwrap();
    std::os::unix::fs::symlink("film.lum", &again).unwrap();
    for path in [&link, &again] {
        assert!(lumit_project::open(path).is_err(), "{}", path.display());
    }
    picked([away]);
    for path in [&link, &again] {
        assert_eq!(lumit_project::open(path).unwrap().0.id, doc.id);
    }
    forget("link.invalid").unwrap();
}

#[test]
fn connections_keep_waiting_paths_through_edits_saves_packing_and_recovery() {
    use lumit_core::{
        model::{Document, ProjectItem},
        ops::{apply, Op},
        store::DocumentStore,
    };
    use lumit_project::{
        autosave, open, pack::save_packed, rebase_for_save, resolve_all_media, save, JournalFile,
    };
    let root = tempfile::tempdir().unwrap();
    let folder = root.path();
    let project = folder.join("project.lum");
    let original = r"\\?\UNC\WaIt.invalid\Editorial\Day 01\clip.mov";
    let mut doc = Document::new();
    let id = uuid::Uuid::now_v7();
    let item = ProjectItem::Footage(
        serde_json::from_value(serde_json::json!({
            "id":id, "name":"clip.mov", "media": {"relative_path":original}
        }))
        .unwrap(),
    );
    let add = Op::AddItem {
        index: 0,
        item: Box::new(item),
    };
    let mut empty = doc.clone();
    apply(&mut doc, &add).unwrap();
    save(&doc, &project).unwrap();
    let (mut opened, _) = open(&project).unwrap();
    let (_, missing) = resolve_all_media(&mut opened, folder, &[]);
    assert_eq!(missing, ["clip.mov"]);
    let verify = |doc: &Document| {
        let media = doc.packed_ref(id).unwrap();
        assert!(media.on_disk().is_empty());
        assert_eq!(media.relative_path, original);
        assert_eq!(lumit_core::connections::pending(doc)[0].files, [original]);
    };
    verify(&opened);
    let store = DocumentStore::new(opened);
    let rename = Op::RenameItem {
        id,
        name: "Harbour".into(),
    };
    let edited = store.commit(rename.clone()).unwrap();
    verify(&edited);
    save(&rebase_for_save(&edited, folder), &project).unwrap();
    let other = folder.join("copy");
    std::fs::create_dir(&other).unwrap();
    let copy = other.join("copy.lum");
    save(&rebase_for_save(&edited, &other), &copy).unwrap();
    let auto = autosave(&edited, &project, 2).unwrap();
    let packed = folder.join("packed.lum");
    save_packed(&edited, &packed, Some(&project), &[], &mut |_, _| true).unwrap();
    for file in [&project, &copy, &auto, &packed] {
        let (again, _) = open(file).unwrap();
        verify(&again);
        assert_eq!(again.item(id).unwrap().name(), "Harbour");
    }
    verify(&store.undo().unwrap().unwrap());
    let journal = JournalFile::at_path(folder.join("recovery.jsonl"));
    journal.append(&add).unwrap();
    journal.append(&rename).unwrap();
    for op in journal.read().unwrap() {
        apply(&mut empty, &op).unwrap();
    }
    verify(&empty);
    assert_eq!(empty.item(id).unwrap().name(), "Harbour");
}
