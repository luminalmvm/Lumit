use std::path::{Path, PathBuf};

use lumit_core::model::{AntiAliasing, ColourDepth, Document, WorkingSpace};
use lumit_core::oklab;
use lumit_core::ops::Op;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{commit, present};
use crate::reach::{self, Reach};
use crate::{Host, ScriptError};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PackArgs {
    path: PathBuf,
    #[serde(default)]
    collect: bool,
}

pub(super) fn pack(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: PackArgs,
) -> Result<Value, ScriptError> {
    pack_to(host, reach, reach::plain(&a.path)?, a.collect)
}

pub(crate) fn pack_to(
    host: &dyn Host,
    reach: Option<&Reach>,
    path: &Path,
    collect: bool,
) -> Result<Value, ScriptError> {
    let mut path = path.to_path_buf();
    if collect {
        path.push("project.lum");
    } else if path.extension().is_none() {
        path.set_extension("lum");
    }
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("lum"))
    {
        return Err(super::bad("A packed project needs a .lum file."));
    }
    if let Some(r) = reach {
        path = r
            .save(host, Some(&path))?
            .ok_or_else(|| super::bad("Give a new file."))?;
    }
    host.pack(&path, collect, &|file| {
        if let Some(r) = reach {
            r.footage(host, reach::plain(file)?)?;
        }
        Ok(())
    })
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Mixing {
    Oklab,
    Oklch,
    Rgb,
}

fn mixing_name(mode: u32) -> &'static str {
    match mode {
        oklab::OKLAB => "oklab",
        oklab::OKLCH => "oklch",
        _ => "rgb",
    }
}

#[derive(Deserialize, Clone, Copy)]
#[serde(try_from = "u32")]
struct Depth(ColourDepth);

impl TryFrom<u32> for Depth {
    type Error = &'static str;

    fn try_from(bits: u32) -> Result<Self, Self::Error> {
        match bits {
            8 => Ok(Self(ColourDepth::Eight)),
            16 => Ok(Self(ColourDepth::Sixteen)),
            32 => Ok(Self(ColourDepth::ThirtyTwo)),
            _ => Err("colour_depth is 8, 16 or 32"),
        }
    }
}

fn bits(depth: ColourDepth) -> u32 {
    match depth {
        ColourDepth::Eight => 8,
        ColourDepth::Sixteen => 16,
        ColourDepth::ThirtyTwo => 32,
    }
}

pub(super) fn settings_json(doc: &Document) -> Value {
    json!({
        "colour_mixing": mixing_name(doc.colour_mixing),
        "colour_depth": bits(doc.colour_depth),
        "anti_aliasing": doc.anti_aliasing,
        "colour_config": doc.colour.config.as_ref().map(|c| c.on_disk()),
        "working_space": doc.colour.working_space,
        "notes": doc.notes,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SetArgs {
    colour_mixing: Option<Mixing>,
    colour_depth: Option<Depth>,
    anti_aliasing: Option<AntiAliasing>,
    #[serde(default, deserialize_with = "present")]
    colour_config: Option<Option<PathBuf>>,
    working_space: Option<WorkingSpace>,
    notes: Option<String>,
}

pub(super) fn project_set(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: SetArgs,
) -> Result<Value, ScriptError> {
    let mut ops = Vec::new();
    if let Some(mode) = a.colour_mixing {
        ops.push(Op::SetColourMixing {
            colour_mixing: match mode {
                Mixing::Oklab => oklab::OKLAB,
                Mixing::Oklch => oklab::OKLCH,
                Mixing::Rgb => oklab::RGB,
            },
        });
    }
    if let Some(Depth(colour_depth)) = a.colour_depth {
        ops.push(Op::SetColourDepth { colour_depth });
    }
    if let Some(anti_aliasing) = a.anti_aliasing {
        ops.push(Op::SetAntiAliasing { anti_aliasing });
    }
    if let Some(config) = a.colour_config {
        let config = match config {
            Some(path) => {
                let path = reach::plain(&path)?;
                let path = match reach {
                    Some(reach) => reach.footage(host, path)?,
                    None => path.to_path_buf(),
                };
                Some(Box::new(host.colour_config(&path)?))
            }
            None => None,
        };
        ops.push(Op::SetColourConfig { config });
    }
    if let Some(working_space) = a.working_space {
        ops.push(Op::SetColourWorkingSpace { working_space });
    }
    if let Some(notes) = a.notes {
        ops.push(Op::SetNotes { notes });
    }
    commit(host.store(), ops)?;
    Ok(settings_json(&host.store().snapshot()))
}
