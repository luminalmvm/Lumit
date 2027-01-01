#![allow(clippy::unwrap_used)]

use lumit_core::connections::{allowed, set_known};
use lumit_project::connections::{chosen_before, forget, known, picked, start};
use std::path::Path;

#[test]
fn folders_chosen_before_count_once_and_a_picked_one_needs_no_saved_list() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings");
    std::env::set_var("LUMIT_USER_DIRS", &settings);
    std::fs::write(&settings, "").unwrap();
    let (now, before) = (r"\\now.invalid\exports", r"\\before.invalid\exports");
    picked([now]);
    known();
    assert!(allowed(now));

    std::fs::remove_file(&settings).unwrap();
    start([before]);
    set_known(Default::default());
    start([]);
    assert!(allowed(now) && allowed(before));

    forget("before.invalid").unwrap();
    start([before]);
    assert!(chosen_before(Path::new(before)).is_none());
    assert!(allowed(now) && !allowed(before));
}
