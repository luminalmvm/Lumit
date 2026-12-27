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
    opening(Path::new(&format!("//{project}/work/shot.lum")));
    assert!(allowed(&format!(
        r"\\{}\sound\rain.wav",
        project.to_uppercase()
    )));
    assert!(!allowed(&file));
    assert!(picked([file.as_str()]).unwrap());
    set_known(Default::default());
    assert!(!allowed(&file));
    assert!(known().contains(&project));
    assert!(allowed(&file));
    assert!(!allowed(&format!("//{footage}.local/work")));
    forget(&footage.to_uppercase()).unwrap();
    assert!(!allowed(&file));
    assert!(allowed(&format!("//{project}/archive")));
    forget(&project).unwrap();
    assert!(!allowed(&format!("//{project}/archive")));
}
