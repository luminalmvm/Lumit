use std::path::Path;
use std::sync::Arc;

use lumit_core::model::{Composition, Document, Layer, LayerKind, MediaRef};
use lumit_core::model_layer::ModelSettings;
use lumit_scene::ModelScene;
use lumit_script::{ModelFile, ModelPart, ModelRows, ScriptError};
use uuid::Uuid;

fn unread() -> ScriptError {
    ScriptError::Failed("The model's file cannot be read.".into())
}

fn scene(doc: &Document, item: Uuid) -> Result<Arc<ModelScene>, ScriptError> {
    lumit_render::model::scene(doc, item).ok_or_else(unread)
}

fn model(layer: &Layer) -> Result<(Uuid, &ModelSettings), ScriptError> {
    match &layer.kind {
        LayerKind::Model { item, settings } => Ok((*item, settings)),
        _ => Err(ScriptError::BadArgs(format!(
            "{} is not a Model layer.",
            layer.name
        ))),
    }
}

pub(crate) fn model_file(doc: &Document, item: Uuid) -> Result<ModelFile, ScriptError> {
    let scene = scene(doc, item)?;
    let depth = |mut parent: Option<usize>| {
        let mut depth = 0;
        while let Some(p) = parent.filter(|_| depth < scene.nodes.len()) {
            depth += 1;
            parent = scene.nodes.get(p).and_then(|n| n.parent);
        }
        depth
    };
    let mut materials: Vec<String> = scene.materials.iter().map(|m| m.name.clone()).collect();
    if materials.is_empty() && !scene.meshes.is_empty() {
        materials.push(String::new());
    }
    Ok(ModelFile {
        materials,
        parts: scene
            .nodes
            .iter()
            .map(|n| ModelPart {
                name: n.name.clone(),
                path: n.path.clone(),
                depth: u32::try_from(depth(n.parent)).unwrap_or(u32::MAX),
            })
            .collect(),
        takes: lumit_render::model_motion::take_names(&scene),
        cameras: scene.cameras.len(),
        lights: scene.lights.len(),
    })
}

pub(crate) fn model_rows(doc: &Document, layer: &Layer) -> Result<ModelRows, ScriptError> {
    let (item, settings) = model(layer)?;
    let scene = scene(doc, item)?;
    Ok(ModelRows {
        materials: lumit_render::model_material::rows(doc, layer).ok_or_else(unread)?,
        parts: lumit_render::model_motion::all_rows(layer, settings, &scene),
    })
}

pub(crate) fn model_kind(
    doc: &Document,
    layer: &Layer,
    rows: ModelRows,
) -> Result<LayerKind, ScriptError> {
    let (item, settings) = model(layer)?;
    let scene = scene(doc, item)?;
    let materials =
        lumit_render::model_material::kept(doc, layer, &rows.materials).ok_or_else(unread)?;
    let settings = ModelSettings {
        materials,
        ..lumit_render::model_motion::with_rows(settings, &scene, &rows.parts)
    };
    Ok(LayerKind::Model {
        item,
        settings: Box::new(settings),
    })
}

pub(crate) fn first_lights(comp: &Composition) -> Vec<Layer> {
    crate::api::composition::CompositionReference::first_lights(comp, None)
}

pub(crate) fn colour_config(project: Option<&Path>, path: &Path) -> Result<MediaRef, ScriptError> {
    if !path.is_file() {
        return Err(ScriptError::NotFound(format!(
            "{} could not be found.",
            path.display()
        )));
    }
    Ok(crate::api::footage::media_ref_at(
        project.and_then(Path::parent),
        path,
    ))
}
