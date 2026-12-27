//! Which installed plugins the user has switched off (docs/12 §2.6), the
//! folders they added.
//!
//! # In plain terms
//!
//! Lumit scans the machine's OFX folders at start-up and offers everything it
//! finds. Not everything found is wanted: a vendor's demo build that nags, a
//! plugin that crashes on this machine, forty effects from a suite the user
//! bought for one. So there is a list of the ones to leave alone, and it is a
//! **preference** — a fact about this person's machine, never about a project —
//! so it lives beside the export defaults in the application's own data area.
//!
//! It holds identifiers and nothing else. A plugin is named by the
//! reverse-domain identifier it declares (`net.sf.openfx.invertPlugin`), which
//! is the one thing about it that does not change when it is upgraded or moved
//! to another folder.
//!
//! Like every other preference file here, losing it costs a re-tick and never
//! an error: an absent or damaged file reads as "nothing has been switched
//! off", which is what Lumit did before the file existed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use lumit_ingress::files;
use serde::{Deserialize, Serialize};

pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        files::create_dir_all(parent)?;
    }
    let part = path.with_extension(format!("{}.part", uuid::Uuid::now_v7()));
    let result = files::write(&part, bytes).and_then(|()| files::rename(&part, path));
    if result.is_err() {
        let _ = files::remove_file(&part);
    }
    result
}

/// Where the list is kept. `None` only when the platform has no home
/// directory, in which case nothing is remembered and nothing is an error.
#[must_use]
pub fn plugin_prefs_path() -> Option<PathBuf> {
    let dirs = crate::dirs::project_dirs()?;
    Some(dirs.data_dir().join("plugins.json"))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginPrefs {
    /// Plugin identifiers to skip, sorted — a set rather than a list so the
    /// file cannot grow a duplicate and the order cannot drift between saves.
    pub disabled: BTreeSet<String>,
    /// Folders of extensions the person added, scanned after Lumit's own
    /// and the machine's.
    pub extension_folders: Vec<PathBuf>,
    pub audio_folders: Vec<PathBuf>,
    /// "Render plugins on the graphics card" turned off, which keeps every OFX
    /// plugin on the CPU. The way out for a bad graphics driver.
    pub plugins_on_cpu: bool,
}

impl PluginPrefs {
    pub fn update_default(update: impl FnOnce(&mut Self)) -> Result<Self, String> {
        static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _writer = WRITER.lock().map_err(|error| error.to_string())?;
        let path =
            plugin_prefs_path().ok_or("this machine has no place to keep plugin preferences")?;
        let mut prefs =
            Self::read(&path).map_err(|error| format!("plugin preferences: {error}"))?;
        update(&mut prefs);
        prefs.save(&path)?;
        Ok(prefs)
    }

    /// Read the list from `path`. An absent or damaged file is "nothing has
    /// been switched off".
    #[must_use]
    pub fn load(path: &Path) -> Self {
        Self::read(path).unwrap_or_default()
    }

    fn read(path: &Path) -> std::io::Result<Self> {
        match files::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(std::io::Error::other),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    #[must_use]
    pub fn load_default() -> Self {
        plugin_prefs_path()
            .map(|path| Self::load(&path))
            .unwrap_or_default()
    }

    #[must_use]
    pub fn is_disabled(&self, identifier: &str) -> bool {
        self.disabled.contains(identifier)
    }

    /// Switch a plugin on or off. `true` when this changed anything, so a
    /// caller can skip a write that would rewrite the same file.
    pub fn set_enabled(&mut self, identifier: &str, enabled: bool) -> bool {
        if enabled {
            self.disabled.remove(identifier)
        } else {
            self.disabled.insert(identifier.to_owned())
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| format!("plugin preferences: {e}"))?;
        if files::read(path).is_ok_and(|old| old == bytes) {
            return Ok(());
        }
        replace(path, &bytes).map_err(|e| format!("plugin preferences: {e}"))
    }

    /// Save to [`plugin_prefs_path`]; a platform with no home directory keeps
    /// the answer for the session and says so calmly.
    ///
    /// # Errors
    ///
    /// As [`PluginPrefs::save`], plus the machine having nowhere to keep it.
    pub fn save_default(&self) -> Result<(), String> {
        match plugin_prefs_path() {
            Some(path) => self.save(&path),
            None => Err("this machine has no place to keep plugin preferences".to_owned()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_disabled_list_round_trips_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("plugins.json");

        let mut prefs = PluginPrefs::default();
        assert!(prefs.set_enabled("com.vendor.nagware", false));
        assert!(!prefs.set_enabled("com.vendor.nagware", false), "no change");
        prefs.extension_folders.push(dir.path().join("effects"));
        prefs.save(&path).unwrap();

        let read = PluginPrefs::load(&path);
        assert_eq!(read, prefs);
        assert!(read.is_disabled("com.vendor.nagware"));
        assert!(!read.is_disabled("com.vendor.good"));
    }

    #[test]
    fn a_save_puts_a_whole_new_list_in_place_of_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plugins.json");
        let old = dir.path().join("old.json");

        let mut prefs = PluginPrefs::default();
        prefs.set_enabled("com.vendor.crashes", false);
        prefs.save(&path).unwrap();
        std::fs::hard_link(&path, &old).unwrap();
        prefs.save(&path).unwrap();
        let marker = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(marker)
            .unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            marker
        );
        let before = prefs.clone();
        prefs.set_enabled("com.vendor.nagware", false);
        prefs.save(&path).unwrap();

        assert_eq!(PluginPrefs::load(&old), before, "it was written over");
        assert_eq!(PluginPrefs::load(&path), prefs);
    }

    #[test]
    fn a_missing_or_damaged_file_switches_nothing_off() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            PluginPrefs::load(&dir.path().join("not-there.json")),
            PluginPrefs::default()
        );

        let damaged = dir.path().join("damaged.json");
        std::fs::write(&damaged, "{ not json").unwrap();
        assert_eq!(PluginPrefs::load(&damaged), PluginPrefs::default());
    }
}
