use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lumit_core::model::{Document, ProjectItem};
use lumit_core::ops::Op;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::comps::Rate;
use super::{bad, commit, exact, find_comp, present, NoArgs};
use crate::reach::{self, Reach};
use crate::{Host, ScriptError};

pub(super) fn find_item<'a>(doc: &'a Document, key: &str) -> Result<&'a ProjectItem, ScriptError> {
    let id = Uuid::try_parse(key).ok();
    doc.project_items()
        .find(|i| Some(i.id()) == id)
        .or_else(|| doc.project_items().find(|i| i.name() == key))
        .ok_or_else(|| {
            ScriptError::NotFound(format!("There is nothing called \"{key}\" in the project."))
        })
}

pub(super) fn find_folder(doc: &Document, key: &str) -> Result<Uuid, ScriptError> {
    match find_item(doc, key)? {
        ProjectItem::Folder(f) => Ok(f.id),
        _ => Err(bad(format!("\"{key}\" is not a folder."))),
    }
}

pub(super) fn folder_of(doc: &Document, id: Uuid) -> Option<Uuid> {
    doc.items.iter().find_map(|i| match i {
        ProjectItem::Folder(f) if f.children.contains(&id) => Some(f.id),
        _ => None,
    })
}

pub(super) fn folders_of(doc: &Document) -> HashMap<Uuid, Uuid> {
    let mut folders = HashMap::new();
    for item in &doc.items {
        if let ProjectItem::Folder(f) = item {
            for child in &f.children {
                folders.entry(*child).or_insert(f.id);
            }
        }
    }
    folders
}

pub(super) fn kind_of(item: &ProjectItem) -> &'static str {
    match item {
        ProjectItem::Footage(_) => "footage",
        ProjectItem::Folder(_) => "folder",
        ProjectItem::Composition(_) => "comp",
        ProjectItem::Solid(_) => "solid",
    }
}

pub(super) fn item_json(
    media: Option<&dyn Host>,
    doc: &Document,
    item: &ProjectItem,
    folder: Option<Uuid>,
) -> Value {
    let mut answer = json!({
        "id": item.id(),
        "name": item.name(),
        "kind": kind_of(item),
        "folder": folder,
        "comment": doc.item_comments.get(&item.id()).map_or("", String::as_str),
    });
    if let ProjectItem::Footage(f) = item {
        let rate = f
            .sequence
            .as_ref()
            .map(|s| s.frame_rate)
            .or(f.interpretation.frame_rate);
        answer["sequence"] = json!(f.sequence.is_some());
        answer["frame_rate"] = json!(rate.map(|r| json!({ "num": r.num(), "den": r.den() })));
        answer["path"] = json!(f.media.absolute_path);
        answer["interpretation"] = json!(f.interpretation);
        answer["colour_space"] = json!(f.colour_space);
        // The file as it is read, or null when it will not read.
        let media = media.and_then(|host| host.footage_info(f.id));
        answer["media"] = json!(media.map(|m| json!({
            "width": m.width,
            "height": m.height,
            "frame_rate": m.frame_rate.map(|r| json!({ "num": r.num(), "den": r.den() })),
            "duration": m.duration.map(|d| exact(d.0)),
        })));
    }
    if let ProjectItem::Solid(s) = item {
        // A still of its own size, as After Effects has a solid.
        answer["media"] = json!({
            "width": s.width,
            "height": s.height,
            "frame_rate": null,
            "duration": null,
        });
    }
    answer
}

pub(super) fn item_list(host: &dyn Host, _: NoArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let folders = folders_of(&doc);
    let items: Vec<Value> = doc
        .project_items()
        .map(|i| item_json(Some(host), &doc, i, folders.get(&i.id()).copied()))
        .collect();
    Ok(json!({ "items": items }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ItemSetArgs {
    item: String,
    name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    folder: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    frame_rate: Option<Option<Rate>>,
    comment: Option<String>,
    interpretation: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    colour_space: Option<Option<String>>,
}

pub(super) fn item_set(host: &dyn Host, a: ItemSetArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let item = find_item(&doc, &a.item)?;
    let id = item.id();
    let mut ops = Vec::new();
    if let Some(name) = a.name {
        ops.push(Op::RenameItem { id, name });
    }
    if let Some(comment) = a.comment {
        ops.push(Op::SetItemComment { id, comment });
    }
    let footage = match item {
        ProjectItem::Footage(f) => Some(f),
        _ => None,
    };
    if footage.is_none()
        && (a.frame_rate.is_some() || a.interpretation.is_some() || a.colour_space.is_some())
    {
        return Err(bad(
            "Only footage has a frame rate, an interpretation and a colour space.",
        ));
    }
    if let Some(f) = footage {
        let mut interpretation = match a.interpretation {
            Some(patch) => super::write::patched(&f.interpretation, patch, "interpretation")?,
            None => f.interpretation.clone(),
        };
        if let Some(rate) = a.frame_rate {
            let rate = rate.map(Rate::checked).transpose()?;
            let rates = rate.map(|rate| (id, rate.fps()));
            ops.extend(lumit_core::tracking::rate_ops(&doc, rates.as_slice()));
            // A run of stills keeps its rate on the run, a video on how it is read.
            if f.sequence.is_some() {
                ops.push(Op::SetSequenceRate {
                    id,
                    frame_rate: rate.ok_or_else(|| {
                        bad("A run of stills has no rate of its own to go back to.")
                    })?,
                });
            } else {
                interpretation.frame_rate = rate;
            }
        }
        if interpretation != f.interpretation {
            ops.push(Op::SetFootageInterpretation {
                id,
                interpretation: Box::new(interpretation),
            });
        }
        if let Some(space) = a.colour_space {
            ops.push(Op::SetFootageColourSpace { id, space });
        }
    }
    match a.folder {
        Some(Some(key)) => {
            let folder = find_folder(&doc, &key)?;
            ops.extend(
                lumit_core::ops::move_to_folder_ops(&doc, id, folder)
                    .ok_or_else(|| bad("A folder cannot go inside itself."))?,
            );
        }
        Some(None) => {
            if let Some(ProjectItem::Folder(f)) = folder_of(&doc, id).and_then(|f| doc.item(f)) {
                ops.push(Op::SetFolderChildren {
                    folder: f.id,
                    children: f.children.iter().copied().filter(|c| *c != id).collect(),
                });
            }
        }
        None => {}
    }
    commit(store, ops)?;
    let doc = store.snapshot();
    let item = doc
        .item(id)
        .ok_or_else(|| ScriptError::Failed("The item went away.".into()))?;
    Ok(item_json(Some(host), &doc, item, folder_of(&doc, id)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FolderArgs {
    #[serde(default)]
    name: String,
    parent: Option<String>,
}

pub(super) fn folder_new(host: &dyn Host, a: FolderArgs) -> Result<Value, ScriptError> {
    let store = host.store();
    let doc = store.snapshot();
    let parent = a.parent.map(|key| find_folder(&doc, &key)).transpose()?;
    let (id, ops) = lumit_core::ops::new_folder_ops(&doc, &a.name, parent);
    commit(store, ops)?;
    let doc = store.snapshot();
    let item = doc
        .item(id)
        .ok_or_else(|| ScriptError::Failed("The folder was not made.".into()))?;
    Ok(item_json(Some(host), &doc, item, folder_of(&doc, id)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportArgs {
    paths: Vec<PathBuf>,
    #[serde(default)]
    as_new: bool,
}

pub(super) fn footage_import(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: ImportArgs,
) -> Result<Value, ScriptError> {
    let paths = a
        .paths
        .iter()
        .map(|path| match (reach::plain(path)?, reach) {
            (path, Some(reach)) => reach.footage(host, path),
            (path, None) => Ok(path.to_path_buf()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let before = host.store().snapshot();
    let mut ids = host.import_footage(&paths)?;
    if a.as_new {
        let doc = host.store().snapshot();
        let mut ops = Vec::new();
        for id in &mut ids {
            if before.item(*id).is_none() {
                continue;
            }
            if let Some(ProjectItem::Footage(f)) = doc.item(*id) {
                let mut copy = f.clone();
                copy.id = Uuid::now_v7();
                *id = copy.id;
                ops.push(Op::AddItem {
                    index: doc.items.len() + ops.len(),
                    item: Box::new(ProjectItem::Footage(copy)),
                });
            }
        }
        commit(host.store(), ops)?;
    }
    let doc = host.store().snapshot();
    let items: Vec<Value> = ids
        .iter()
        .map(|id| {
            let name = match doc.item(*id) {
                Some(ProjectItem::Footage(f)) => Some(f.name.clone()),
                _ => None,
            };
            json!({ "id": id, "name": name })
        })
        .collect();
    Ok(json!({ "items": items }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExportArgs {
    comp: String,
    out: Option<PathBuf>,
    preset: Option<String>,
    spec: Option<Value>,
    range: Option<[usize; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PresetArgs {
    name: String,
    spec: Value,
}

pub(super) fn save_preset(host: &dyn Host, a: PresetArgs) -> Result<Value, ScriptError> {
    host.save_export_preset(&a.name, a.spec)?;
    Ok(json!({ "name": a.name.trim() }))
}

pub(super) fn export_start(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: ExportArgs,
) -> Result<Value, ScriptError> {
    let comp = find_comp(&host.store().snapshot(), &a.comp)?.id;
    let out = a.out.as_deref().map(reach::plain).transpose()?;
    let out = match reach {
        Some(reach) => reach.export(host, out)?,
        None => out.map(Path::to_path_buf),
    };
    let job = host.export_with(
        comp,
        out.as_deref(),
        crate::ExportOptions {
            preset: a.preset,
            spec: a.spec,
            range: a.range,
        },
    )?;
    Ok(json!({ "job": job }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SceneArgs {
    path: PathBuf,
}

pub(super) fn blender_import(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: SceneArgs,
) -> Result<Value, ScriptError> {
    let path = reach::plain(&a.path)?;
    let path = match reach {
        Some(r) => r.footage(host, path)?,
        None => path.to_path_buf(),
    };
    let text = match path.extension().and_then(|s| s.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("jsx") => {
            lumit_ingress::read_to_string_capped(&path, 64 << 20)
                .map_err(|e| ScriptError::Failed(e.to_string()))?
        }
        Some(ext) if ext.eq_ignore_ascii_case("blend") => host.blender_scene(&path)?,
        _ => return Err(bad("Give a Blender scene or its .jsx camera export.")),
    };
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let imported = lumit_import::blender::import(&text, stem).map_err(|e| bad(e.to_string()))?;
    let store = host.store();
    let base = store.snapshot().items.len();
    let ops = imported
        .items
        .into_iter()
        .enumerate()
        .map(|(n, item)| Op::AddItem {
            index: base + n,
            item: Box::new(item),
        })
        .collect();
    commit(store, ops)?;
    let doc = store.snapshot();
    let comp = doc
        .comp(imported.comp)
        .ok_or_else(|| bad("The imported comp has gone."))?;
    Ok(super::comp_json(comp))
}

pub(super) fn lottie_import(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: SceneArgs,
) -> Result<Value, ScriptError> {
    let path = match (reach::plain(&a.path)?, reach) {
        (path, Some(reach)) => reach.lottie(host, path)?,
        (path, None) => path.to_path_buf(),
    };
    let (comp, left_out) = host.import_lottie(&path)?;
    let doc = host.store().snapshot();
    let name = doc.comp(comp).map(|c| c.name.clone());
    Ok(json!({ "comp": comp, "name": name, "left_out": left_out }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SvgArgs {
    path: PathBuf,
    layers: Option<String>,
}

pub(super) fn svg_import(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: SvgArgs,
) -> Result<Value, ScriptError> {
    use lumit_lottie::import::svg::SvgLayers;
    let taken = a.path.extension().is_some_and(|e| {
        ["svg", "svgz", "eps"]
            .iter()
            .any(|n| e.eq_ignore_ascii_case(n))
    });
    if !taken {
        return Err(ScriptError::BadArgs(format!(
            "{} is not an .svg, .svgz or .eps file.",
            a.path.display()
        )));
    }
    let layers = match a.layers.as_deref() {
        None | Some("parts") => SvgLayers::Parts,
        Some("paths") => SvgLayers::Paths,
        Some(other) => {
            return Err(ScriptError::BadArgs(format!(
                "layers is parts or paths, not \"{other}\"."
            )))
        }
    };
    let path = match (reach::plain(&a.path)?, reach) {
        (path, Some(reach)) => reach.lottie(host, path)?,
        (path, None) => path.to_path_buf(),
    };
    let (comp, left_out) = host.import_vector(&path, layers)?;
    let doc = host.store().snapshot();
    let name = doc.comp(comp).map(|c| c.name.clone());
    Ok(json!({ "comp": comp, "name": name, "left_out": left_out }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VectorArgs {
    comp: String,
    out: PathBuf,
    format: Option<String>,
    text: Option<String>,
    minify: Option<bool>,
}

pub(super) fn export_vector(
    host: &dyn Host,
    reach: Option<&Reach>,
    a: VectorArgs,
) -> Result<Value, ScriptError> {
    use lumit_lottie::settings::{Format, Settings, TextMode};
    let comp = find_comp(&host.store().snapshot(), &a.comp)?.id;
    let by_name = a.out.extension().and_then(|e| e.to_str()).and_then(|e| {
        match e.to_ascii_lowercase().as_str() {
            "json" => Some(Format::Lottie),
            "lottie" => Some(Format::DotLottie),
            "svg" => Some(Format::Svg),
            _ => None,
        }
    });
    let format = match a.format.as_deref() {
        Some(key) => Format::from_key(key)
            .ok_or_else(|| bad(format!("There is no format called \"{key}\".")))?,
        None => by_name
            .ok_or_else(|| bad("Name the format, or end the file in .json, .lottie or .svg."))?,
    };
    let out = reach::plain(&a.out)?;
    let out = match reach {
        Some(reach) => reach.vector(host, out, format.extension())?,
        None => out.to_path_buf(),
    };
    let text = match a.text.as_deref() {
        None | Some("shapes") => TextMode::Shapes,
        Some("text") => TextMode::Text,
        Some(other) => return Err(bad(format!("text is shapes or text, not {other}."))),
    };
    let settings = Settings {
        format,
        text,
        minify: a.minify.unwrap_or(false),
        file_stem: out
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "animation".into()),
        ..Settings::default()
    };
    let left_out = host.export_vector(comp, &out, &settings)?;
    Ok(json!({ "file": out, "left_out": left_out }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JobArgs {
    job: u64,
}

pub(super) fn export_status(host: &dyn Host, a: JobArgs) -> Result<Value, ScriptError> {
    serde_json::to_value(host.export_status(a.job)?).map_err(|e| ScriptError::Failed(e.to_string()))
}

pub(super) fn export_cancel(host: &dyn Host, a: JobArgs) -> Result<Value, ScriptError> {
    host.export_cancel(a.job)?;
    Ok(json!({}))
}
