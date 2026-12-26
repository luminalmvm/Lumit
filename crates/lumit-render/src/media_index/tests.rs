use super::{load_or_build_index, probe, with_cache_dir, MediaSource};
use crate::decode::{DecodePool, Request};
use lumit_media::index::{build_frame_index, tests_support};
use std::sync::Arc;
use uuid::Uuid;

#[test]
fn a_changed_file_is_not_decoded_from_its_old_index() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let Some(file) = tests_support::fixture(dir.path()) else {
        return Ok(());
    };
    let cache = dir.path().join("media-index");
    let mut index = build_frame_index(&file)?;
    index.entries = index.entries.iter().take(10).copied().collect();
    index.save_to(&cache)?;
    with_cache_dir(&cache, || -> Result<(), Box<dyn std::error::Error>> {
        let original = probe(&file)?;
        let first = load_or_build_index(&file)?;
        assert_eq!(first.frame_count(), 10);
        let mut conformed = MediaSource::file(&file);
        conformed.interpret.loops = 3;
        conformed.interpret.conform_fps = Some((30, 1));
        let again = load_or_build_index(&conformed)?;
        assert!(Arc::ptr_eq(&first.entries, &again.entries));
        assert_eq!(again.frame_count(), 30);
        assert_eq!(
            probe(&conformed)?.duration_seconds,
            original.duration_seconds * 6.0
        );
        assert_eq!(probe(&file)?, original);
        let tone = tests_support::tone(dir.path()).ok_or("tone")?;
        std::fs::copy(tone, &file)?;
        let sound = probe(&file)?;
        assert!(sound.video.is_none());
        assert_eq!(sound.audio.map(|a| a.channels), Some(2));
        let replacement = tests_support::vfr_fixture(dir.path()).ok_or("replacement")?;
        std::fs::copy(replacement, &file)?;
        let frames = build_frame_index(&file)?.frame_count();
        assert!(frames > 40);
        assert_eq!(probe(&file)?, lumit_media::probe::probe(&file)?);
        assert_eq!(load_or_build_index(&file)?.frame_count(), frames);
        let px = DecodePool::new().decode_footage(&Request {
            generation: 0,
            item: Uuid::now_v7(),
            source: MediaSource::file(file.clone()),
            frame: 40,
            target_width: None,
            slate: None,
            channels: None,
        })?;
        assert_eq!(px.frame, 40);
        Ok(())
    })
}
