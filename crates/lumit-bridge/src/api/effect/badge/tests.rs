use std::path::Path;
use std::time::{Duration, Instant};

use lumit_core::model::{EffectValue, FileParam};

use super::*;

const TABLE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

fn graded_with(table: &Path) -> EffectInstance {
    let mut lut = lumit_core::fx::builtins::instantiate("lut").unwrap();
    let file = lut.params.iter_mut().find(|p| p.id == "file").unwrap();
    file.value = EffectValue::File(FileParam::single(table.to_string_lossy()));
    lut
}

fn unusable(effect: &EffectInstance) -> bool {
    badge_of(effect).0.as_deref() == Some("file_unusable")
}

#[test]
fn a_table_is_asked_about_every_couple_of_seconds_and_a_change_to_it_is_still_seen() {
    let dir = tempfile::tempdir().unwrap();
    let (leaving, arriving) = (dir.path().join("a.cube"), dir.path().join("b.cube"));
    std::fs::write(&leaving, TABLE).unwrap();
    let (loses, gains) = (graded_with(&leaving), graded_with(&arriving));

    let first = Instant::now();
    assert!(!unusable(&loses) && unusable(&gains));
    std::fs::remove_file(&leaving).unwrap();
    std::fs::write(&arriving, TABLE).unwrap();
    let held = !unusable(&loses) && unusable(&gains);
    assert!(
        held || first.elapsed() >= Duration::from_secs(2),
        "every read asked the disk"
    );

    while !unusable(&loses) || unusable(&gains) {
        assert!(
            first.elapsed() < Duration::from_secs(60),
            "never asked again"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
