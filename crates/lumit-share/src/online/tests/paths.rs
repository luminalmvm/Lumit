use super::*;
use crate::wire::paths::{document, edits, has_folder, other_forms, THEIR_PATHS};

#[test]
fn files_go_by_name_in_edits_kept_online() {
    let key: Key = random().unwrap();
    let seat = Seat::new(Invite::online(key, None), None, "A", 1, None);
    let read = |op: serde_json::Value| {
        let plain = serde_json::to_vec(&serde_json::json!({ "ops": [op] })).unwrap();
        let packed = miniz_oxide::deflate::compress_to_vec(&plain, 6);
        let sealed = seal(&key, &batch_data(4, 1), &packed).unwrap();
        let header = [&5u64.to_le_bytes()[..], &1u32.to_le_bytes(), &[0; 4]];
        entry(&key, &seat, &[&header.concat()[..], &sealed].concat(), 4)
    };
    for path in THEIR_PATHS {
        for edit in edits(path) {
            assert!(!has_folder(&read(edit.clone()).unwrap().ops), "{edit}");
            for other in other_forms(&edit) {
                let read = read(other.clone());
                assert!(!read.is_ok_and(|read| has_folder(&read.ops)), "{other}");
            }
        }
    }
}

#[test]
fn files_go_by_name_in_projects_kept_online() {
    let (a, _) = host(0, quiet());
    let (invite, id) = (a.0.invite(), a.0.access().0);
    let key = *a.0.inner.seal.get().unwrap();
    drop(a);
    let whole = document(THEIR_PATHS[0]);
    let reads = |other: &serde_json::Value| {
        serde_json::from_value::<Document>(other.clone()).is_ok_and(|read| has_folder(&read))
    };
    let lists = other_forms(&whole).into_iter().filter(reads);
    let mut read = 0;
    for document in std::iter::once(whole.clone()).chain(lists) {
        let stored = serde_json::json!({ "document": document, "activity": [], "notes": [] });
        let plain = serde_json::to_vec(&stored).unwrap();
        let packed = miniz_oxide::deflate::compress_to_vec(&plain, 6);
        {
            let mut projects = stand().projects.lock();
            let stored = projects.get_mut(&id).unwrap();
            let seq = stored.snapshot.as_ref().map_or(0, |(seq, _)| *seq);
            let sealed = seal(&key, &snapshot_data(seq), &packed).unwrap();
            stored.snapshot = Some((seq, sealed));
        }
        let (joined, _) = join_as(seat(&invite, "B", VERSION, false)).unwrap();
        assert_eq!(joined.items.len(), 2);
        assert!(!has_folder(&joined), "{document}");
        read += 1;
    }
    assert!(read > 1, "another form reads too");
}
