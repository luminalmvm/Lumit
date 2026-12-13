use super::*;

#[test]
fn a_brokered_scan_offers_the_effects_without_opening_a_module_here() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let vendor = root.path().join("vendor").join("suite");
    std::fs::create_dir_all(&vendor).expect("vendor directory");
    if a_module_in(&vendor).is_none() {
        return skipped("a_brokered_scan_offers_the_effects_without_opening_a_module_here");
    }
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker"));
    let outcome = scan_brokered(
        &[root.path().to_path_buf()],
        &nothing_disabled(),
        Some(&exe),
    );

    let names: Vec<&str> = outcome
        .found
        .iter()
        .map(|plugin| plugin.match_name.as_str())
        .collect();
    assert!(
        names.contains(&"clap:com.lumit.aplug.testplug.gain"),
        "the gain effect should be offered: {names:?}"
    );
    assert!(
        !names.iter().any(|name| name.contains("instrument")),
        "an instrument is not an effect: {names:?}"
    );
    assert!(
        outcome
            .skipped
            .iter()
            .any(|line| line.contains("instrument") && line.contains("no audio input")),
        "and its refusal is one calm line: {:?}",
        outcome.skipped
    );
}

#[test]
fn rescan_moves_processing_and_editor_together_and_releases_old_modules(
) -> Result<(), Box<dyn std::error::Error>> {
    use lumit_aplug::catalogue::{current, publish};
    let first = tempfile::tempdir()?;
    let Some(_) = a_module_in(first.path()) else {
        skipped("rescan_moves_processing_and_editor_together_and_releases_old_modules");
        return Ok(());
    };
    let second = tempfile::tempdir()?;
    let second_binary = a_module_in(second.path()).ok_or("copy")?;
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker"));
    let mut cache = ScanCache::default();
    let disabled = nothing_disabled();
    let mut scan = |root: &Path| {
        let outcome = scan_brokered_reporting(
            &[root.to_path_buf()],
            &disabled,
            Some(&exe),
            &mut cache,
            &mut |_, _, _| {},
        );
        publish(outcome.found)
    };
    let name = "clap:com.lumit.aplug.testplug.gain";
    assert!(scan(first.path()).changed);
    let original = current(name).ok_or("installed")?;
    let weak = Arc::downgrade(&original);
    for _ in 0..5 {
        assert!(!scan(first.path()).changed);
        assert!(Arc::ptr_eq(&original, &current(name).ok_or("unchanged")?));
    }
    assert!(scan(second.path()).changed);
    let moved = current(name).ok_or("moved")?;
    assert_eq!(moved.module, second_binary);
    assert!(Arc::ptr_eq(&original.definition, &moved.definition));
    drop(original);
    assert!(weak.upgrade().is_none());
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&second_binary)?
        .set_modified(later)?;
    assert!(scan(second.path()).changed);
    let replaced = current(name).ok_or("changed binary")?;
    assert!(!Arc::ptr_eq(&moved, &replaced));
    assert!(Arc::ptr_eq(&moved.definition, &replaced.definition));
    let id = moved.descriptor.id.clone();
    disabled.lock().map_err(|_| "disable")?.insert(id.clone());
    assert!(scan(second.path()).changed);
    assert!(current(name).is_none());
    let retired = Arc::downgrade(&moved.definition);
    drop(moved);
    drop(replaced);
    assert!(retired.upgrade().is_none());
    disabled.lock().map_err(|_| "enable")?.remove(&id);
    assert!(scan(second.path()).changed);
    let effect = lumit_core::fx::builtins::instantiate(name).ok_or("effect")?;
    assert_eq!(effect.params.len(), 1);
    let last = Arc::downgrade(&current(name).ok_or("enabled")?.definition);
    assert!(publish(Vec::new()).changed);
    assert!(current(name).is_none());
    assert!(last.upgrade().is_none());
    assert!(lumit_core::fx::builtins::instantiate(name).is_none());
    Ok(())
}

#[test]
fn a_verified_module_is_offered_from_the_cache_without_a_broker() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(module) = a_module_in(root.path()) else {
        return skipped("a_verified_module_is_offered_from_the_cache_without_a_broker");
    };
    let paths = [root.path().to_path_buf()];
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_lumit-aplug-broker"));
    let mut cache = ScanCache::default();
    let other = Arc::new(Mutex::new(
        ["unrelated.disabled".to_owned()].into_iter().collect(),
    ));
    let verified =
        scan_brokered_reporting(&paths, &other, Some(&exe), &mut cache, &mut |_, _, _| {});

    assert!(verified.cache_changed);
    let nowhere = root.path().join("no-broker-here");
    let outcome = scan_brokered_reporting(
        &paths,
        &nothing_disabled(),
        Some(&nowhere),
        &mut cache,
        &mut |_, _, _| {},
    );
    assert!(
        outcome
            .found
            .iter()
            .any(|plugin| plugin.match_name == "clap:com.lumit.aplug.testplug.gain"),
        "the cache should answer: {:?}",
        outcome.skipped
    );

    assert!(!outcome.cache_changed);
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    let touched = std::fs::File::options()
        .write(true)
        .open(&module)
        .and_then(|file| file.set_modified(later));
    assert!(touched.is_ok(), "{touched:?}");
    let outcome = scan_brokered_reporting(
        &paths,
        &nothing_disabled(),
        Some(&nowhere),
        &mut cache,
        &mut |_, _, _| {},
    );
    assert!(outcome.found.is_empty(), "a changed file was offered stale");
}

#[test]
fn a_switched_off_plugin_is_never_described_in_the_broker_either() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let disabled: DisableList = Arc::new(Mutex::new([plugin_id(Kind::Gain)].into_iter().collect()));
    let Some(mut broker) = a_broker(root.path(), &[], &disabled) else {
        return skipped("a_switched_off_plugin_is_never_described_in_the_broker_either");
    };
    assert!(
        !broker
            .descriptors()
            .iter()
            .any(|descriptor| descriptor.id == plugin_id(Kind::Gain)),
        "the list travels with the question, so the plugin is never created"
    );
    assert_eq!(broker.descriptors().len(), 6);
    assert!(matches!(
        broker.create_instance(Bring {
            plugin_id: plugin_id(Kind::Gain),
            rate: 48_000,
            ..Default::default()
        }),
        Err(BrokerError::Disabled)
    ));
}
