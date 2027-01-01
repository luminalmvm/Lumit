use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use flutter_rust_bridge::frb;
use lumit_core::anim::Property;
use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, precomp_layer, CompSettings};
use lumit_core::model::{
    Composition, Document, EffectInstance, EffectValue, Folder, FootageItem, Layer, LayerKind,
    LinearColour, ProjectItem, SolidDef,
};
use lumit_core::ops::Op;
use lumit_ingress::{files, names::composed};
use lumit_scene::{AlphaMode, Image, ModelScene};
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
const LONGEST_NAME: usize = 100;

static MAKING: Mutex<()> = Mutex::new(());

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
        let _making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
        let id = material.id();
        if let Some(comp) = self.texture_comp(id)? {
            return Ok(CompositionReference::new(self.project_id(), comp));
        }
        self.make_texture(id, names, None)
    }

    pub fn choose_texture(
        &self,
        material: &BridgeEffectInstance,
        path: String,
        names: BridgeTextureNames,
    ) -> Result<(), BridgeError> {
        let _making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
        let id = material.id();
        let size = size_of(Path::new(&path)).ok_or(BridgeError::MediaPathUnresolved)?;
        let project_dir = self.project_dir()?;
        let chosen = (file_at(project_dir.as_deref(), Path::new(&path))?, size);
        match self.texture_comp(id)? {
            Some(comp) => self.cover_texture(comp, chosen, names.folder),
            None => self.make_texture(id, names, Some(chosen)).map(|_| ()),
        }
    }

    #[frb(ignore)]
    fn cover_texture(
        &self,
        comp: Uuid,
        chosen: Picture,
        folder: String,
    ) -> Result<(), BridgeError> {
        let doc = self.document()?;
        let inner = doc.comp(comp).ok_or(BridgeError::InvalidComp)?;
        let LayerKind::Model { item, .. } = self.item()?.kind else {
            return Err(BridgeError::InvalidLayer);
        };
        let (file, natural) = chosen;
        let kind = LayerKind::Footage { item: file.id };
        let layer = filling(inner, &file.name, kind, natural);
        let index = (inner.layers.iter())
            .position(|l| !l.switches.guide)
            .unwrap_or(inner.layers.len());
        let (id, at) = (file.id, doc.items.len());
        let mut ops = vec![Op::AddItem {
            index: at,
            item: Box::new(ProjectItem::Footage(file)),
        }];
        filed(&doc, &mut ops, at + 1, folder, item, &[id]);
        ops.push(Op::AddLayer {
            comp,
            index,
            layer: Box::new(layer),
        });
        self.commit(Op::Batch { ops })
    }

    #[frb(ignore)]
    fn make_texture(
        &self,
        id: Uuid,
        names: BridgeTextureNames,
        chosen: Option<Picture>,
    ) -> Result<CompositionReference, BridgeError> {
        let (doc, layer) = (self.document()?, self.item()?);
        let LayerKind::Model { item, .. } = &layer.kind else {
            return Err(BridgeError::InvalidLayer);
        };
        let index =
            lumit_core::model_material::index_of(layer.id, id).ok_or(BridgeError::InvalidEffect)?;
        let scene = lumit_render::model::scene_if_read(&doc, *item)
            .flatten()
            .ok_or(BridgeError::InvalidEffect)?;
        let rows = self.material_rows(&doc, id)?;
        let shown = !matches!(rows.param("textures"), Some(EffectValue::Bool(false)));
        let picture = picture_of(&scene, index).filter(|_| shown);
        let own = picture.as_deref().map(|p| (p.width, p.height));
        let (width, height) = comp_size(chosen.as_ref().map(|c| c.1).or(own));
        let lines = lumit_scene::uv_lines::uv_lines(&scene, index, width, height)
            .ok_or(BridgeError::NoTextureCoordinates)?;

        let (project_dir, folder) = self.textures_folder(&doc)?;
        let written = |image: &Image, name: &str| -> Result<Picture, BridgeError> {
            let bytes = crate::render::png_of(&image.rgba8, image.width, image.height)
                .map_err(|_| BridgeError::WriteFailed)?;
            let path = free_path(&folder, name).map_err(|_| BridgeError::WriteFailed)?;
            files::write_whole(&path, &bytes).map_err(|_| BridgeError::WriteFailed)?;
            let file = FootageItem {
                name: name.to_owned(),
                ..file_at(project_dir.as_deref(), &path)?
            };
            Ok((file, (image.width, image.height)))
        };
        let tinted = picture.is_some();
        let solid = (scene.materials.get(index)).is_some_and(|m| m.alpha_mode == AlphaMode::Opaque);
        let picture = match chosen {
            Some((mut file, size)) => {
                if solid {
                    file.interpretation.alpha = lumit_core::interpretation::AlphaMode::Ignore;
                }
                Some((file, size))
            }
            None => (picture.as_deref())
                .map(|p| written(p, &names.picture))
                .transpose()?,
        };
        let made = Made {
            size: (width, height),
            picture,
            tinted,
            guide: written(&lines, &names.lines)?,
            name: names.comp,
            folder: names.folder,
            beside: *item,
        };
        self.place_texture(id, made)
    }

    #[frb(ignore)]
    fn material_rows(
        &self,
        doc: &Arc<Document>,
        material: Uuid,
    ) -> Result<EffectInstance, BridgeError> {
        lumit_render::model_material::rows(doc, &self.item()?)
            .and_then(|list| list.into_iter().find(|r| r.id == material))
            .ok_or(BridgeError::InvalidEffect)
    }

    #[frb(ignore)]
    fn texture_comp(&self, material: Uuid) -> Result<Option<Uuid>, BridgeError> {
        let (doc, comp) = (self.document()?, self.composition()?);
        let named = self
            .material_rows(&doc, material)?
            .layer_ref("base_colour_layer");
        let source = comp.layers.iter().find(|l| Some(l.id) == named);
        match source.map(|l| &l.kind) {
            Some(LayerKind::Precomp { comp }) => Ok(doc.comp(*comp).map(|c| c.id)),
            Some(_) => Err(BridgeError::InvalidLayer),
            None => Ok(None),
        }
    }

    #[frb(ignore)]
    fn project_dir(&self) -> Result<Option<PathBuf>, BridgeError> {
        let project = self.project()?;
        let project = project.read().map_err(|_| BridgeError::ReadFailed)?;
        let dir = project.path.as_deref().and_then(Path::parent);
        Ok(dir.map(Path::to_path_buf))
    }

    #[frb(ignore)]
    fn textures_folder(&self, doc: &Document) -> Result<(Option<PathBuf>, PathBuf), BridgeError> {
        let project = self.project()?;
        let saved = (project.read().map_err(|_| BridgeError::ReadFailed)?)
            .path
            .clone();
        let folder = saved
            .as_ref()
            .and_then(|path| {
                let mut name = path.file_stem()?.to_os_string();
                name.push(".textures");
                Some(path.parent()?.join(name))
            })
            .or_else(|| lumit_project::textures_dir().map(|dir| dir.join(doc.id.to_string())))
            .ok_or(BridgeError::WriteFailed)?;
        files::create_dir_all(&folder).map_err(|_| BridgeError::WriteFailed)?;
        let project_dir = saved.and_then(|path| Some(path.parent()?.to_path_buf()));
        Ok((project_dir, folder))
    }

    #[frb(ignore)]
    fn place_texture(
        &self,
        material: Uuid,
        made: Made,
    ) -> Result<CompositionReference, BridgeError> {
        let (doc, outer) = (self.document()?, self.composition()?);
        let rows = self.material_rows(&doc, material)?;
        let plain = match rows.param("base_colour") {
            Some(EffectValue::Colour(c))
                if !made.tinted && !c.iter().any(Property::is_animated) =>
            {
                Some([&c[0], &c[1], &c[2]].map(|p| p.value_at(0.0) as f32))
            }
            _ => None,
        };
        let (inner, mut ops) = texture_ops(&doc, &outer, made, plain.unwrap_or([1.0; 3]))?;
        let mut hidden = precomp_layer(&doc, &outer, &inner);
        hidden.switches.visible = false;
        let source = hidden.id;
        let link = |list: &mut Vec<EffectInstance>| {
            let rows =
                (list.iter_mut().find(|r| r.id == material)).ok_or(BridgeError::InvalidEffect)?;
            for p in &mut rows.params {
                match (p.id.as_str(), &mut p.value) {
                    ("base_colour_layer", value) => *value = EffectValue::Layer(Some(source)),
                    ("camera", value) => *value = EffectValue::Layer(None),
                    ("base_colour", EffectValue::Colour(c)) if plain.is_some() => {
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

type Picture = (FootageItem, (u32, u32));

struct Made {
    size: (u32, u32),
    picture: Option<Picture>,
    tinted: bool,
    guide: Picture,
    name: String,
    folder: String,
    beside: Uuid,
}

fn file_at(project_dir: Option<&Path>, path: &Path) -> Result<FootageItem, BridgeError> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Ok(FootageItem {
        name: name.into_owned(),
        sequence: None,
        media: crate::api::footage::media_ref_at(project_dir, path),
        ..ProjectReference::footage_from_disk(&path.to_string_lossy())?
    })
}

#[cfg(feature = "media")]
fn size_of(path: &Path) -> Option<(u32, u32)> {
    let probe = crate::probe::ensure_probed(lumit_media::sequence::MediaSource::file(path))?;
    let video = probe.video.as_ref()?;
    (video.width > 0 && video.height > 0).then_some((video.width, video.height))
}

#[cfg(not(feature = "media"))]
fn size_of(_: &Path) -> Option<(u32, u32)> {
    None
}

fn filling(comp: &Composition, name: &str, kind: LayerKind, natural: (u32, u32)) -> Layer {
    let (w, h) = (f64::from(natural.0), f64::from(natural.1));
    let mut transform = centred_transform(w, h, comp.width, comp.height);
    transform.scale_x = Property::fixed(100.0 * f64::from(comp.width) / w);
    transform.scale_y = Property::fixed(100.0 * f64::from(comp.height) / h);
    base_layer(name.to_owned(), kind, comp.duration.0, transform)
}

fn free_path(folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let taken: Vec<String> = files::list(folder)?
        .into_iter()
        .map(|(name, _)| composed(&name).to_lowercase())
        .collect();
    let plain: String = name
        .char_indices()
        .take_while(|(at, c)| at + c.len_utf8() <= LONGEST_NAME)
        .map(|(_, c)| match c.is_alphanumeric() || " -_".contains(c) {
            true => c,
            false => '-',
        })
        .collect();
    let plain = plain.trim();
    let mut path = format!("{plain}.png");
    let mut n = 2;
    while taken.contains(&composed(&path).to_lowercase()) {
        path = format!("{plain} ({n}).png");
        n += 1;
    }
    Ok(folder.join(path))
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

fn picture_of(scene: &ModelScene, material: usize) -> Option<Cow<'_, Image>> {
    let material = scene.materials.get(material)?;
    let texture = scene.textures.get(material.base_colour_texture?.texture)?;
    let image = texture.image.as_ref()?;
    if image.width == 0 || image.height == 0 {
        return None;
    }
    let mut image = Cow::Borrowed(image);
    let times = enlarged(image.width, image.height);
    if texture.nearest && times > 1 {
        let row = |row: &[u8]| -> Vec<u8> {
            let each = row
                .chunks_exact(4)
                .map(|pixel| pixel.repeat(times as usize));
            each.collect::<Vec<_>>().concat().repeat(times as usize)
        };
        let rows = image.rgba8.chunks_exact(image.width as usize * 4);
        image = Cow::Owned(Image {
            width: image.width * times,
            height: image.height * times,
            rgba8: rows.map(row).collect::<Vec<_>>().concat(),
        });
    }
    let clear = |i: &Image| i.rgba8.chunks_exact(4).any(|p| p[3] < 255);
    if material.alpha_mode == AlphaMode::Opaque && clear(&image) {
        for pixel in image.to_mut().rgba8.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    Some(image)
}

fn enlarged(width: u32, height: u32) -> u32 {
    let (long, short) = (width.max(height), width.min(height));
    let times = SMALLEST_EDGE
        .div_ceil(long)
        .max(SMALLEST_COMP.div_ceil(short));
    times.min(LARGEST_COMP / long).max(1)
}

fn comp_size(picture: Option<(u32, u32)>) -> (u32, u32) {
    let Some((width, height)) = picture else {
        return (PLAIN_EDGE, PLAIN_EDGE);
    };
    let times = enlarged(width, height);
    let edge = |v: u32| (v * times).clamp(SMALLEST_COMP, LARGEST_COMP);
    (edge(width), edge(height))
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
    let placed = |name: &str, kind: LayerKind, natural: (u32, u32)| -> Layer {
        filling(&inner, name, kind, natural)
    };
    let bottom = match made.picture {
        Some((file, natural)) => {
            let layer = placed(&file.name, LayerKind::Footage { item: file.id }, natural);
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
            let layer = placed(&solid.name, LayerKind::Solid { def: solid.id }, made.size);
            add(&mut ops, ProjectItem::Solid(solid));
            layer
        }
    };
    let (guide, natural) = made.guide;
    let mut lines = placed(&guide.name, LayerKind::Footage { item: guide.id }, natural);
    lines.switches.guide = true;
    lines.switches.locked = true;
    lines.transform.opacity = Property::fixed(50.0);
    add(&mut ops, ProjectItem::Footage(guide));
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
