//! Named export presets, saved between sessions (docs/07 §11).
//!
//! # In plain terms
//!
//! An export has a lot of settings, and most of the time a person exports the
//! same way twice. A **preset** is that whole set of settings under a name:
//! pick it and every field fills in at once.
//!
//! Two kinds live side by side. **Built-ins** ship with Lumit — "Master" and
//! the delivery presets of docs/06 §7.5 — and are read-only: they mean a fixed
//! thing, and a project that says "YouTube 1080p60" must mean the same thing on
//! someone else's machine. **User presets** are saved from the dialog and live
//! in one small JSON file in the application's data directory, so they follow
//! the user between projects.
//!
//! The file is a convenience, never a correctness matter: a missing or damaged
//! one reads as an empty library rather than an error, because losing your
//! saved presets should cost you a re-save, not an export.

use crate::export::format::ExportFormat;
use crate::export::{Bitrate, ExportPreset, ExportSpec, PRESET_AUDIO_BPS};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NamedPreset {
    pub name: String,
    pub spec: ExportSpec,
}

/// Where the user's own presets are kept. `None` only when the platform has
/// no home directory, in which case the library is in memory for the session
/// and nothing is written — the same answer every other store here gives.
pub fn default_path() -> Option<PathBuf> {
    lumit_project::export_presets_path()
}

/// The presets that ship with Lumit, in the order the list shows them. Every
/// one is read-only: [`PresetLibrary::put`] and [`PresetLibrary::delete`]
/// refuse these names.
pub fn built_ins() -> Vec<NamedPreset> {
    // "Master": the composition's own frame and rate, HEVC at a bitrate
    // worked out from the size, everything on. What you export when the file
    // is for you rather than for a platform.
    let master = NamedPreset {
        name: "Master".to_owned(),
        spec: ExportSpec {
            format: ExportFormat::Video(lumit_media::encode::VideoCodec::Hevc),
            target: None,
            bitrate: Bitrate::Auto,
            ..ExportSpec::default()
        },
    };
    let codec = lumit_media::encode::VideoCodec::ProRes422Hq;
    let intermediate = NamedPreset {
        name: codec.label().to_owned(),
        spec: ExportSpec {
            format: ExportFormat::Video(codec),
            depth: lumit_media::encode::BitDepth::Sixteen,
            audio_depth: crate::export::format::AudioDepth::TwentyFour,
            ..ExportSpec::default()
        },
    };
    let mut out = vec![master, intermediate];
    for preset in ExportPreset::ALL {
        // Custom is the *absence* of a preset stamp, not a preset.
        let Some(params) = preset.params() else {
            continue;
        };
        out.push(NamedPreset {
            name: preset.label().to_owned(),
            spec: ExportSpec {
                format: ExportFormat::Video(params.codec),
                target: Some(params.size),
                bitrate: Bitrate::Manual {
                    target_bps: params.target_bps,
                    peak_bps: Some(params.peak_bps),
                },
                fps: Some(60.0),
                audio_bit_rate: PRESET_AUDIO_BPS,
                ..ExportSpec::default()
            },
        });
    }
    out
}

/// Whether `name` belongs to a built-in — the one question the read-only rule
/// hangs off, asked in one place so the dialog and the store cannot disagree.
pub fn is_built_in(name: &str) -> bool {
    built_ins().iter().any(|p| p.name == name)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PresetLibrary {
    user: Vec<NamedPreset>,
    unread: Vec<serde_json::Value>,
}

impl PresetLibrary {
    /// Read the user's presets from `path`. An absent file is an empty
    /// library; so is a damaged one, because a preset file is a convenience
    /// and refusing to open the export dialog over it would be absurd.
    pub fn load(path: &Path) -> Self {
        let mut library = Self::default();
        let kept = std::fs::read(path)
            .ok()
            .and_then(|text| serde_json::from_slice::<Vec<serde_json::Value>>(&text).ok())
            .unwrap_or_else(|| {
                let _ = std::fs::copy(path, path.with_extension("json.bad"));
                Vec::new()
            });
        for value in kept {
            match serde_json::from_value(value.clone()) {
                Ok(preset) => library.user.push(preset),
                Err(_) => library.unread.push(value),
            }
        }
        library
    }

    pub fn load_default() -> Self {
        default_path().map(|p| Self::load(&p)).unwrap_or_default()
    }

    /// Write the user's presets to `path`, creating the directory. Built-ins
    /// are never written — they are code, and a copy on disk would go stale.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("export presets: {e}"))?;
        }
        let text = self
            .user
            .iter()
            .map(serde_json::to_value)
            .chain(self.unread.iter().cloned().map(Ok))
            .collect::<Result<Vec<_>, _>>()
            .and_then(|all| serde_json::to_string_pretty(&all))
            .map_err(|e| format!("export presets: {e}"))?;
        lumit_ingress::files::write_whole(path, text.as_bytes())
            .map_err(|e| format!("export presets: {e}"))
    }

    pub fn save_default(&self) -> Result<(), String> {
        match default_path() {
            Some(path) => self.save(&path),
            None => Err("this machine has no place to keep presets".to_owned()),
        }
    }

    /// Every preset the list shows, as `(name, read_only)` — built-ins first,
    /// then the user's own in the order they were saved.
    pub fn list(&self) -> Vec<(String, bool)> {
        built_ins()
            .into_iter()
            .map(|p| (p.name, true))
            .chain(self.user.iter().map(|p| (p.name.clone(), false)))
            .collect()
    }

    pub fn get(&self, name: &str) -> Option<ExportSpec> {
        self.user
            .iter()
            .find(|p| p.name == name)
            .map(|p| ExportSpec {
                range: None,
                metadata: Default::default(),
                when_done: Default::default(),
                ..p.spec.clone()
            })
            .or_else(|| {
                built_ins()
                    .into_iter()
                    .find(|p| p.name == name)
                    .map(|p| p.spec)
            })
    }

    /// Save `spec` under `name`, replacing a preset of that name in place —
    /// the *Save as…* button, which is also the overwrite. A built-in's name
    /// is refused rather than shadowed: two presets called "Master" meaning
    /// different things is worse than being told to pick another name.
    pub fn put(&mut self, name: &str, spec: ExportSpec) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a preset needs a name".to_owned());
        }
        if is_built_in(name) {
            return Err(format!(
                "\"{name}\" is a built-in preset and cannot be replaced"
            ));
        }
        match self.user.iter_mut().find(|p| p.name == name) {
            Some(existing) => existing.spec = spec,
            None => self.user.push(NamedPreset {
                name: name.to_owned(),
                spec,
            }),
        }
        Ok(())
    }

    /// Remove a preset of one's own. A built-in and an unknown name both
    /// answer an error rather than a silent no-op, so the dialog can say why.
    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        if is_built_in(name) {
            return Err(format!(
                "\"{name}\" is a built-in preset and cannot be deleted"
            ));
        }
        let before = self.user.len();
        self.user.retain(|p| p.name != name);
        if self.user.len() == before {
            return Err(format!("there is no preset called \"{name}\""));
        }
        Ok(())
    }

    pub fn user_count(&self) -> usize {
        self.user.len()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::export::{Channels, Crop, WhenDone};

    fn a_spec() -> ExportSpec {
        let mut spec = ExportSpec {
            format: ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
            target: Some((640, 360)),
            channels: Channels::RgbAlpha,
            depth: lumit_media::encode::BitDepth::Sixteen,
            crop: Crop {
                top: 10,
                left: 20,
                bottom: 30,
                right: 40,
            },
            when_done: WhenDone::OpenFolder,
            ..ExportSpec::default()
        };
        spec.metadata
            .set(lumit_media::encode::Metadata::TITLE, "Scene 1");
        spec.range = Some((12, 48));
        spec
    }

    fn held() -> ExportSpec {
        ExportSpec {
            range: None,
            metadata: Default::default(),
            when_done: WhenDone::default(),
            ..a_spec()
        }
    }

    #[test]
    fn a_user_preset_round_trips_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("export-presets.json");

        let mut lib = PresetLibrary::default();
        lib.put("My delivery", a_spec()).unwrap();
        lib.save(&path).unwrap();

        let back = PresetLibrary::load(&path);
        assert_eq!(back.user_count(), 1);
        let spec = back.get("My delivery").expect("saved preset is there");
        assert_eq!(spec, held());
    }

    #[test]
    fn a_preset_from_a_newer_version_is_kept_and_hides_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("export-presets.json");
        let mut lib = PresetLibrary::default();
        lib.put("Mine", a_spec()).unwrap();
        lib.save(&path).unwrap();
        let read = || -> Vec<serde_json::Value> {
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
        };
        let mut kept = read();
        let newer = serde_json::json!({"name": "Newer", "spec": {"format": {"Video": "Later"}}});
        kept.insert(0, newer.clone());
        std::fs::write(&path, serde_json::to_string(&kept).unwrap()).unwrap();

        let mut lib = PresetLibrary::load(&path);
        assert_eq!(lib.get("Mine"), Some(held()));
        lib.put("Another", a_spec()).unwrap();
        lib.save(&path).unwrap();
        assert!(read().contains(&newer));
        assert_eq!(PresetLibrary::load(&path).user_count(), 2);
    }

    #[test]
    fn the_built_ins_lead_the_list_and_every_one_resolves() {
        let lib = PresetLibrary::default();
        let list = lib.list();
        assert_eq!(list.first().map(|(n, _)| n.as_str()), Some("Master"));
        assert!(list.iter().all(|(_, read_only)| *read_only));
        for (name, _) in &list {
            let spec = lib.get(name).unwrap_or_else(|| panic!("{name} resolves"));
            spec.check()
                .unwrap_or_else(|e| panic!("built-in {name} is not exportable: {e}"));
            assert!(is_built_in(name));
        }
        assert_eq!(lib.get("Master").unwrap().target, None);
    }
}
