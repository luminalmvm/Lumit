//! What the export dialogue opens on, remembered between sessions (docs/07 §15).
//!
//! It is **not** part of a project. It is a preference about how this person
//! exports, so it sits beside the export-preset library in the application's
//! own data area and follows the user between projects.
//!
//! The file is written with `serde(default)` and unknown fields ignored, so a
//! file written by a newer Lumit still opens here.

use std::path::{Path, PathBuf};

use crate::held_file::HeldFile;

/// Ask where to write, every time — the answer that cannot put a file
/// somewhere the user did not look at.
pub const DESTINATION_ASK: &str = "ask";
/// Write beside the project file. Falls back to asking when the project has
/// never been saved and so has no folder of its own.
pub const DESTINATION_PROJECT: &str = "project";
pub const DESTINATION_FOLDER: &str = "folder";

/// Where the defaults are kept. `None` only when the platform has no home
/// directory, in which case nothing is remembered and nothing is an error.
pub fn default_path() -> Option<PathBuf> {
    lumit_project::export_defaults_path()
}

/// A preset, and what was changed from it by the names a spec is stored under.
/// No preset is Custom.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Start {
    pub preset: String,
    pub changed: serde_json::Map<String, serde_json::Value>,
}

impl Start {
    pub fn preset(name: &str) -> Self {
        Self {
            preset: name.to_owned(),
            ..Self::default()
        }
    }

    pub fn is_set(&self) -> bool {
        *self != Self::default()
    }

    /// The preset it still is, or nothing once a setting was changed.
    pub fn name(&self) -> &str {
        match self.changed.is_empty() {
            true => &self.preset,
            false => "",
        }
    }
}

static HELD: HeldFile<ExportDefaults> = HeldFile::new(
    || default_path().map_or_else(ExportDefaults::default, |p| ExportDefaults::load(&p)),
    |defaults| match default_path() {
        Some(path) => defaults.save(&path),
        None => Err("this machine has no place to keep export defaults".to_owned()),
    },
);

/// Every empty answer means "nothing has been said", which is what makes
/// [`Default`] the same thing as an absent file.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ExportDefaults {
    #[serde(flatten)]
    pub chosen: Start,
    pub last: Start,
    /// A format an earlier Lumit kept beside the preset, only read.
    #[serde(skip_serializing)]
    pub codec: String,
    /// The filename pattern, in `{comp}`/`{preset}`/`{date}`. Empty gives each
    /// preset's own suggested name, byte for byte.
    pub filename_template: String,
    /// [`DESTINATION_ASK`], [`DESTINATION_PROJECT`] or [`DESTINATION_FOLDER`].
    /// Read through [`ExportDefaults::policy`], never directly: an answer a
    /// newer Lumit wrote must not send this one hunting for a folder it cannot
    /// name.
    pub destination: String,
    /// The folder [`DESTINATION_FOLDER`] means. Empty is the same as asking.
    pub folder: String,
    #[serde(flatten)]
    pub unread: serde_json::Map<String, serde_json::Value>,
}

impl ExportDefaults {
    /// The destination policy this file actually states. An unrecognised
    /// answer — a newer Lumit's, or a hand-edited file's — reads as
    /// [`DESTINATION_ASK`], which is the one answer that cannot write a file
    /// somewhere surprising.
    ///
    /// A folder policy with **no folder yet** is still a folder policy: that is
    /// the state Settings ▸ Export is in between choosing the option and
    /// choosing the folder, and the dialogue treats an empty folder as asking
    /// anyway.
    pub fn policy(&self) -> &'static str {
        match self.destination.as_str() {
            DESTINATION_PROJECT => DESTINATION_PROJECT,
            DESTINATION_FOLDER => DESTINATION_FOLDER,
            _ => DESTINATION_ASK,
        }
    }

    /// Read the defaults from `path`. An absent or damaged file is "nothing
    /// has been said", never an error: losing this must cost a re-save, not an
    /// export.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read(path) else {
            return Self::default();
        };
        let Ok(mut fields) =
            serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&text)
        else {
            let _ = std::fs::copy(path, path.with_extension("json.bad"));
            return Self::default();
        };
        let read = |fields| serde_json::from_value::<Self>(serde_json::Value::Object(fields));
        fields.retain(|name, value| {
            read(serde_json::Map::from_iter([(name.clone(), value.clone())])).is_ok()
        });
        read(fields).unwrap_or_default()
    }

    pub fn load_default() -> Self {
        HELD.get()
    }

    pub fn refresh_default() {
        HELD.refresh();
    }

    pub fn change_default(
        edit: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        HELD.change(edit)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("export defaults: {e}"))?;
        }
        let text =
            serde_json::to_string_pretty(self).map_err(|e| format!("export defaults: {e}"))?;
        lumit_ingress::files::write_whole(path, text.as_bytes())
            .map_err(|e| format!("export defaults: {e}"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn some_defaults() -> ExportDefaults {
        ExportDefaults {
            chosen: Start::preset("My delivery"),
            last: Start {
                preset: "YouTube".to_owned(),
                changed: serde_json::Map::from_iter([("fps".to_owned(), 24.into())]),
            },
            codec: String::new(),
            filename_template: "{comp}-{date}".to_owned(),
            destination: DESTINATION_FOLDER.to_owned(),
            folder: "/deliveries".to_owned(),
            unread: serde_json::Map::from_iter([("from_later".to_owned(), 1.into())]),
        }
    }

    #[test]
    fn the_defaults_round_trip_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("export-defaults.json");

        some_defaults().save(&path).unwrap();

        assert_eq!(ExportDefaults::load(&path), some_defaults());
        std::fs::write(&path, r#"{"preset":"Master","codec":"hevc"}"#).unwrap();
        let earlier = ExportDefaults::load(&path);
        assert_eq!((earlier.chosen.name(), &*earlier.codec), ("Master", "hevc"));
        assert!(!earlier.last.is_set());
    }

    #[test]
    fn a_bad_value_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export-defaults.json");
        some_defaults().save(&path).unwrap();
        let whole = std::fs::read_to_string(&path).unwrap();
        let mut fields: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&whole).unwrap();
        fields.insert("last".to_owned(), serde_json::Value::Null);
        std::fs::write(&path, serde_json::to_vec(&fields).unwrap()).unwrap();
        let kept = ExportDefaults {
            last: Start::default(),
            ..some_defaults()
        };
        assert_eq!(ExportDefaults::load(&path), kept);

        std::fs::write(&path, "{").unwrap();
        assert_eq!(ExportDefaults::load(&path), ExportDefaults::default());
        let aside = path.with_extension("json.bad");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "{");
    }
}
