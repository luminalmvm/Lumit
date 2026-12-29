use std::path::{Path, PathBuf};
use std::sync::Arc;

use flutter_rust_bridge::frb;
use lumit_core::anim::Property;
use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, precomp_layer, CompSettings};
use lumit_core::model::{
    Composition, Document, EffectValue, Folder, FootageItem, Layer, LayerKind, LinearColour,
    MediaRef, ProjectItem, SolidDef,
};
use lumit_core::ops::Op;
use lumit_scene::{Image, ModelScene};
use uuid::Uuid;

use crate::api::composition::CompositionReference;
use crate::api::effect::BridgeEffectInstance;
use crate::api::layer::LayerReference;
use crate::api::project::ProjectReference;
use crate::api::BridgeError;

const PLAIN_EDGE: u32 = 1024;
const SMALLEST_EDGE: u32 = 512;
const SMALLEST_COMP: u32 = 16;
const LARGEST_COMP: u32 = 16384;

#[frb(non_opaque)]
pub struct BridgeTextureNames {
    pub folder: String,
    pub comp: String,
    pub picture: String,
    pub lines: String,
}

impl LayerReference {
    pub fn edit_texture(
        &self,
        material: &BridgeEffectInstance,
        names: BridgeTextureNames,
    ) -> Result<CompositionReference, BridgeError> {
        let id = material.id();
        if let Some(comp) = self.texture_comp(id)? {
            return Ok(CompositionReference::new(self.project_id(), comp));
        }
        let (doc, layer) = (self.document()?, self.item()?);
        let LayerKind::Model { item, .. } = &layer.kind else {
            return Err(BridgeError::InvalidLayer);
        };
        let index =
            lumit_core::model_material::index_of(layer.id, id).ok_or(BridgeError::InvalidEffect)?;
        let scene = lumit_render::model::scene_if_read(&doc, *item)
            .flatten()
            .ok_or(BridgeError::InvalidEffect)?;
        let picture = picture_of(&scene, index);
        let (width, height) = comp_size(picture);
        let lines = lumit_scene::uv_lines::uv_lines(&scene, index, width, height)
            .ok_or(BridgeError::NoTextureCoordinates)?;

        let folder = self.textures_folder(&doc)?;
        let written = |image: &Image, name: &str| -> Result<FootageItem, BridgeError> {
            let bytes = crate::render::png_of(&image.rgba8, image.width, image.height)
                .map_err(|_| BridgeError::WriteFailed)?;
            let path = free_path(&folder, name);
            lumit_ingress::files::write_whole(&path, &bytes)
                .map_err(|_| BridgeError::WriteFailed)?;
            let file = ProjectReference::footage_from_disk(&path.to_string_lossy())?;
            Ok(FootageItem {
                name: name.to_owned(),
                sequence: None,
                media: MediaRef {
                    relative_path: path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    absolute_path: path.to_string_lossy().into_owned(),
                    fingerprint: lumit_project::fingerprint_path(&path).ok(),
                    extra: serde_json::Map::new(),
                },
                ..file
            })
        };
        let file = picture.map(|p| written(p, &names.picture)).transpose()?;
        let guide = written(&lines, &names.lines)?;

        let made = Made {
            size: (width, height),
            picture: file.map(|f| (f, picture.map_or(0, |p| p.width))),
            guide,
            name: names.comp,
            folder: names.folder,
            beside: *item,
        };
        self.place_texture(id, made)
    }

    #[frb(ignore)]
    fn texture_comp(&self, material: Uuid) -> Result<Option<Uuid>, BridgeError> {
        let (doc, layer, comp) = (self.document()?, self.item()?, self.composition()?);
        let list =
            lumit_render::model_material::rows(&doc, &layer).ok_or(BridgeError::InvalidEffect)?;
        let rows = (list.iter().find(|r| r.id == material)).ok_or(BridgeError::InvalidEffect)?;
        let named = rows.layer_ref("base_colour_layer");
        let source = comp.layers.iter().find(|l| Some(l.id) == named);
        Ok(source.and_then(|l| match l.kind {
            LayerKind::Precomp { comp } => doc.comp(comp).map(|c| c.id),
            _ => None,
        }))
    }

    #[frb(ignore)]
    fn textures_folder(&self, doc: &Document) -> Result<PathBuf, BridgeError> {
        let project = self.project()?;
        let saved = (project.read().map_err(|_| BridgeError::ReadFailed)?)
            .path
            .clone();
        let folder = saved
            .and_then(|path| {
                let mut name = path.file_stem()?.to_os_string();
                name.push(".textures");
                Some(path.parent()?.join(name))
            })
            .or_else(|| lumit_project::textures_dir().map(|dir| dir.join(doc.id.to_string())))
            .ok_or(BridgeError::WriteFailed)?;
        std::fs::create_dir_all(&folder).map_err(|_| BridgeError::WriteFailed)?;
        Ok(folder)
    }

    #[frb(ignore)]
    fn place_texture(
        &self,
        material: Uuid,
        made: Made,
    ) -> Result<CompositionReference, BridgeError> {
        let (doc, outer) = (self.document()?, self.composition()?);
        let mut colour = [1.0; 3];
        let plain = made.picture.is_none();
        if plain {
            let list = lumit_render::model_material::rows(&doc, &self.item()?)
                .ok_or(BridgeError::InvalidEffect)?;
            let rows = list.iter().find(|r| r.id == material);
            if let Some(EffectValue::Colour(c)) = rows.and_then(|r| r.param("base_colour")) {
                colour = [&c[0], &c[1], &c[2]].map(|p| p.value_at(0.0) as f32);
            }
        }
        let (inner, mut ops) = texture_ops(&doc, &outer, made, colour)?;
        let mut hidden = precomp_layer(&doc, &outer, &inner);
        hidden.switches.visible = false;
        let source = hidden.id;
        let link = |list: &mut Vec<lumit_core::model::EffectInstance>| {
            let rows =
                (list.iter_mut().find(|r| r.id == material)).ok_or(BridgeError::InvalidEffect)?;
            for p in &mut rows.params {
                match (p.id.as_str(), &mut p.value) {
                    ("base_colour_layer", value) => *value = EffectValue::Layer(Some(source)),
                    ("camera", value) => *value = EffectValue::Layer(None),
                    ("base_colour", EffectValue::Colour(c)) if plain => {
                        *c = [1.0; 4].map(Property::fixed);
                    }
                    _ => {}
                }
            }
            Ok(())
        };
        let below = outer.layers.iter().position(|l| l.id == self.layer_id);
        ops.push(Op::AddLayer {
            comp: self.comp_id,
            index: below.map_or(outer.layers.len(), |i| i + 1),
            layer: Box::new(hidden),
        });
        ops.push(self.materials_op(link, None)?);
        self.commit(Op::Batch { ops })?;
        Ok(CompositionReference::new(self.project_id(), inner.id))
    }
}

struct Made {
    size: (u32, u32),
    picture: Option<(FootageItem, u32)>,
    guide: FootageItem,
    name: String,
    folder: String,
    beside: Uuid,
}

fn free_path(folder: &Path, name: &str) -> PathBuf {
    let plain: String = name
        .chars()
        .map(|c| match c.is_alphanumeric() || " -_".contains(c) {
            true => c,
            false => '-',
        })
        .take(80)
        .collect();
    let plain = plain.trim();
    (1..1000)
        .map(|n| match n {
            1 => folder.join(format!("{plain}.png")),
            n => folder.join(format!("{plain} ({n}).png")),
        })
        .find(|path| !path.exists())
        .unwrap_or_else(|| folder.join(format!("{}.png", Uuid::now_v7())))
}

fn filed(
    doc: &Document,
    ops: &mut Vec<Op>,
    index: usize,
    name: String,
    beside: Uuid,
    items: &[Uuid],
) {
    let folders = || {
        doc.items.iter().filter_map(|item| match item {
            ProjectItem::Folder(f) => Some(f),
            _ => None,
        })
    };
    let holder = |id: Uuid| folders().find(|f| f.children.contains(&id));
    let parent = holder(beside);
    let kept =
        folders().find(|f| f.name == name && holder(f.id).map(|p| p.id) == parent.map(|p| p.id));
    let mut children = kept.map_or_else(Vec::new, |f| f.children.clone());
    children.extend(items);
    if let Some(kept) = kept {
        ops.push(Op::SetFolderChildren {
            folder: kept.id,
            children,
        });
        return;
    }
    let folder = Folder {
        id: Uuid::now_v7(),
        name,
        children,
        extra: serde_json::Map::new(),
    };
    let id = folder.id;
    ops.push(Op::AddItem {
        index,
        item: Box::new(ProjectItem::Folder(folder)),
    });
    if let Some(parent) = parent {
        ops.push(lumit_core::edits::file_into_folder_op(doc, parent.id, id));
    }
}

fn picture_of(scene: &ModelScene, material: usize) -> Option<&Image> {
    let read = scene.materials.get(material)?.base_colour_texture?;
    let image = scene.textures.get(read.texture)?.image.as_ref()?;
    (image.width > 0 && image.height > 0).then_some(image)
}

fn comp_size(picture: Option<&Image>) -> (u32, u32) {
    let Some(p) = picture else {
        return (PLAIN_EDGE, PLAIN_EDGE);
    };
    let (long, short) = (p.width.max(p.height), p.width.min(p.height));
    let times = (SMALLEST_EDGE.div_ceil(long)).max(SMALLEST_COMP.div_ceil(short));
    let edge = |v: u32| v.saturating_mul(times).min(LARGEST_COMP);
    (edge(p.width), edge(p.height))
}

fn texture_ops(
    doc: &Arc<Document>,
    outer: &Composition,
    made: Made,
    colour: [f32; 3],
) -> Result<(Composition, Vec<Op>), BridgeError> {
    let (width, height) = made.size;
    let settings = CompSettings {
        name: made.name,
        width,
        height,
        frame_rate: outer.frame_rate,
        duration: outer.duration,
        background: [0.0, 0.0, 0.0, 1.0],
        shutter_angle: outer.motion_blur.shutter_angle,
        motion_blur_samples: outer.motion_blur.samples,
        motion_blur_limit: outer.motion_blur.limit,
    };
    let (id, ops) = new_comp_ops(doc, settings, None);
    let inner = ops
        .iter()
        .find_map(|op| match op {
            Op::AddItem { item, .. } => match &**item {
                ProjectItem::Composition(c) if c.id == id => Some(Composition::clone(c)),
                _ => None,
            },
            _ => None,
        })
        .ok_or(BridgeError::InvalidComp)?;
    let mut index = doc.items.len();
    let mut inside = vec![id];
    let mut ops = vec![Op::AddItem {
        index,
        item: Box::new(ProjectItem::Composition(inner.clone().into())),
    }];
    index += 1;
    let mut add = |ops: &mut Vec<Op>, item: ProjectItem| {
        inside.push(item.id());
        ops.push(Op::AddItem {
            index,
            item: Box::new(item),
        });
        index += 1;
    };
    let (w, h) = (f64::from(width), f64::from(height));
    let placed = |name: &str, kind: LayerKind, times: f64| -> Layer {
        let mut transform = centred_transform(w / times, h / times, width, height);
        transform.scale_x = Property::fixed(100.0 * times);
        transform.scale_y = Property::fixed(100.0 * times);
        base_layer(name.to_owned(), kind, inner.duration.0, transform)
    };
    let bottom = match made.picture {
        Some((file, natural)) => {
            let layer = placed(
                &file.name,
                LayerKind::Footage { item: file.id },
                w / f64::from(natural.max(1)),
            );
            add(&mut ops, ProjectItem::Footage(file));
            layer
        }
        None => {
            let [r, g, b] = colour;
            let solid = SolidDef {
                id: Uuid::now_v7(),
                name: inner.name.clone(),
                colour: LinearColour([r, g, b, 1.0]),
                width,
                height,
                extra: serde_json::Map::new(),
            };
            let layer = placed(&solid.name, LayerKind::Solid { def: solid.id }, 1.0);
            add(&mut ops, ProjectItem::Solid(solid));
            layer
        }
    };
    let mut lines = placed(
        &made.guide.name,
        LayerKind::Footage {
            item: made.guide.id,
        },
        1.0,
    );
    lines.switches.guide = true;
    lines.switches.locked = true;
    lines.transform.opacity = Property::fixed(50.0);
    add(&mut ops, ProjectItem::Footage(made.guide));
    filed(doc, &mut ops, index, made.folder, made.beside, &inside);
    for (index, layer) in [lines, bottom].into_iter().enumerate() {
        ops.push(Op::AddLayer {
            comp: id,
            index,
            layer: Box::new(layer),
        });
    }
    Ok((inner, ops))
}
