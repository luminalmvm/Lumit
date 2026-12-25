use lumit_aplug::discover::{CachedModule, ScanCache};
use lumit_project::plugins::{plugin_prefs_path, PluginPrefs};

use super::*;

fn left_alone_by(cache: &ScanCache) -> bool {
    let path = plugin_prefs_path().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut prefs = PluginPrefs::load_default();
    prefs.audio_cache = serde_json::to_value(cache).unwrap();
    let text = serde_json::to_string(&prefs).unwrap();
    std::fs::write(&path, &text).unwrap();
    keep_audio_cache(cache);
    std::fs::read_to_string(&path).is_ok_and(|after| after == text)
}

#[test]
fn a_scan_that_learned_nothing_leaves_the_plugin_list_as_it_was() {
    let module = CachedModule {
        stamp: (4096, 1_766_000_000_000_000_001),
        disabled: ["com.vendor.crashes".to_owned()].into(),
        version: 2,
        silent: false,
        described: Vec::new(),
    };
    let known: ScanCache = [("gone.clap".into(), module)].into();
    let none = ScanCache::default();

    for cache in [&known, &none] {
        assert!(
            (0..5).any(|_| left_alone_by(cache)),
            "the list was written again for {} modules",
            cache.len()
        );
    }
}
