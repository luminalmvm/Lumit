use super::*;
use crate::api::footage::FootageReference;
use crate::api::layer::LayerReference;
use lumit_core::model::{Document, EffectValue, LayerKind, ProjectItem};
use std::path::Path;
use std::sync::Arc;

struct Modelled {
    project: ProjectReference,
    comp: CompositionReference,
    model: LayerReference,
}

impl Modelled {
    fn of(project_file: Option<&Path>, model: &Path) -> Self {
        let project = LumitBridgeState::new_project(None).expect("a new project");
        if let Some(file) = project_file {
            let state = project.state().expect("state");
            state.write().expect("write").path = Some(file.to_path_buf());
        }
        let comp = project
            .new_composition("Scene".into(), None)
            .expect("a comp");
        let item =
            ProjectReference::footage_from_disk(&model.to_string_lossy()).expect("the model");
        let item: FootageReference = project.file_footage(item).expect("filed");
        comp.add_footage_layer(&item, None, None).expect("placed");
        let doc = comp.project().expect("project");
        let doc = doc.read().expect("read").store.snapshot();
        let id = (doc.comp(comp.id()).expect("comp").layers.iter())
            .find(|l| matches!(l.kind, LayerKind::Model { .. }))
            .expect("a Model layer")
            .id;
        let model = LayerReference::new(project.id, comp.id(), id);
        model.scene_parts().expect("read");
        Self {
            project,
            comp,
            model,
        }
    }

    fn doc(&self) -> Arc<Document> {
        self.model.document().expect("document")
    }

    fn edit(&self, material: usize) -> CompositionReference {
        self.try_edit(material).expect("a texture to edit")
    }

    fn try_edit(&self, material: usize) -> Result<CompositionReference, crate::api::BridgeError> {
        let materials = self.model.get_materials().expect("materials");
        self.model.edit_texture(
            &materials[material],
            crate::api::model_texture::BridgeTextureNames {
                folder: "Wall textures".into(),
                comp: format!("{material} texture"),
                picture: format!("{material} picture"),
                lines: format!("Part {material}"),
            },
        )
    }

    fn set(&self, material: usize, id: &str, value: EffectValue) {
        let rows = |list: &mut Vec<lumit_core::model::EffectInstance>| {
            let row = list[material].params.iter_mut().find(|p| p.id == id);
            row.expect("the row").value = value;
            Ok(())
        };
        let op = self.model.materials_op(rows, None).expect("the rows");
        self.model.commit(op).expect("set");
    }

    fn frame(&self, doc: &Arc<Document>, to: &Path) -> Option<Vec<u8>> {
        let stop = std::sync::atomic::AtomicBool::new(false);
        crate::render::save_frame(doc, self.comp.id(), 0, 0.5, to, &stop).ok()?;
        let mut reader = png::Decoder::new(std::io::BufReader::new(
            std::fs::File::open(to).expect("a frame"),
        ))
        .read_info()
        .expect("a png");
        let mut out = vec![0; reader.output_buffer_size().expect("a size")];
        reader.next_frame(&mut out).expect("pixels");
        Some(out)
    }
}

fn wall(dir: &Path) -> std::path::PathBuf {
    let pixels: Vec<u8> = (0..640 * 640u32)
        .flat_map(|i| match (i % 640 < 320, i / 640 < 320) {
            (true, true) => [220, 30, 30, 255],
            (false, true) => [30, 200, 30, 255],
            (true, false) => [30, 30, 220, 255],
            (false, false) => [220, 200, 30, 255],
        })
        .collect();
    let picture = crate::render::png_of(&pixels, 640, 640).expect("a png");
    std::fs::write(dir.join("paint.png"), picture).expect("the picture");
    std::fs::write(
        dir.join("wall.mtl"),
        "newmtl paint\nKd 1 1 1\nmap_Kd paint.png\nnewmtl bare\nKd 0.8 0.1 0.1\n",
    )
    .expect("the materials");
    let wall = dir.join("wall.obj");
    std::fs::write(
        &wall,
        "mtllib wall.mtl\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv 1 -1 -1\nv 1 1 -1\n\
         vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl paint\nf 1/1 2/2 3/3 4/4\n\
         usemtl bare\nf 2/1 5/2 6/3 3/4\n",
    )
    .expect("the model");
    wall
}

#[test]
fn editing_a_texture_starts_from_the_same_picture_in_one_undo_step() {
    let dir = tempfile::tempdir().expect("temp dir");
    let wall = wall(dir.path());
    let m = Modelled::of(Some(&dir.path().join("poster.lum")), &wall);
    let before = m.doc();
    let first = m.edit(0);
    assert!(dir.path().join("poster.textures").is_dir());
    let after = m.doc();
    assert_eq!(m.edit(0).id(), first.id());
    assert_eq!(m.doc().items.len(), after.items.len());

    m.project.undo().expect("undone");
    assert_eq!(m.doc().items.len(), before.items.len());
    assert_eq!(m.doc().comp(m.comp.id()), before.comp(m.comp.id()));

    let Some(was) = m.frame(&before, &dir.path().join("before.png")) else {
        return;
    };
    assert!(was.chunks(4).any(|p| p[0] > 60 && p[2] < 60));
    m.edit(0);
    m.edit(1);
    let doc = m.doc();
    let folders: Vec<_> = (doc.items.iter())
        .filter_map(|i| match i {
            ProjectItem::Folder(f) if f.name == "Wall textures" => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].children.len(), 6);
    let lines: Vec<_> = (doc.items.iter())
        .filter_map(|i| match i {
            ProjectItem::Footage(f) if f.name.starts_with("Part") => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|f| f.sequence.is_none()));
    assert_ne!(lines[0].media.absolute_path, lines[1].media.absolute_path);
    let now = m.frame(&m.doc(), &dir.path().join("after.png"));
    let now = now.expect("a frame");
    let off = was.iter().zip(&now).filter(|(a, b)| a.abs_diff(**b) > 6);
    assert!(off.count() < was.len() / 200, "the model looks the same");
}

#[test]
fn editing_a_texture_leaves_the_users_own_files_and_layers_alone() {
    let dir = tempfile::tempdir().expect("temp dir");
    let wall = wall(dir.path());
    let textures = dir.path().join("poster.textures");
    std::fs::create_dir_all(&textures).expect("the folder");
    let own = textures.join("0 PICTURE.png");
    std::fs::write(&own, "mine").expect("a file of the user's");
    let m = Modelled::of(Some(&dir.path().join("poster.lum")), &wall);
    m.edit(0);
    assert_eq!(std::fs::read(&own).expect("still there"), b"mine");
    let doc = m.doc();
    let made: Vec<_> = (doc.items.iter())
        .filter_map(|i| match i {
            ProjectItem::Footage(f) => Some(f.media.relative_path.as_str()),
            _ => None,
        })
        .collect();
    assert!(made.contains(&"poster.textures/0 picture (2).png"));

    let other = |l: &&lumit_core::model::Layer| !matches!(l.kind, LayerKind::Model { .. });
    let comp = doc.comp(m.comp.id()).expect("comp");
    let other = (comp.layers.iter().find(other)).expect("a light").id;
    m.set(1, "base_colour_layer", EffectValue::Layer(Some(other)));
    let before = m.doc();
    assert!(m.try_edit(1).is_err());
    assert_eq!(m.doc().items.len(), before.items.len());
}

#[test]
fn a_material_with_its_textures_off_starts_from_its_colour() {
    let dir = tempfile::tempdir().expect("temp dir");
    let m = Modelled::of(None, &wall(dir.path()));
    m.set(0, "textures", EffectValue::Bool(false));
    let doc = m.doc();
    let made = m.edit(0).id();
    let now = m.doc();
    let bottom = now.comp(made).expect("the texture").layers.last().cloned();
    assert!(matches!(
        bottom.expect("a layer").kind,
        LayerKind::Solid { .. }
    ));
    let files = |doc: &Document| -> Vec<std::path::PathBuf> {
        let file = |i: &ProjectItem| match i {
            ProjectItem::Footage(f) => Some(f.media.absolute_path.clone().into()),
            _ => None,
        };
        doc.items.iter().filter_map(file).collect()
    };
    let had = files(&doc);
    let new: Vec<_> = (files(&now).into_iter())
        .filter(|f| !had.contains(f))
        .collect();
    assert_eq!(new.len(), 1, "only the lines are written");
    let folder = new[0].parent().expect("a folder");
    std::fs::remove_dir_all(folder).expect("cleaned up");
}

#[test]
fn editing_a_pixelated_picture_keeps_its_hard_edges() {
    let dir = tempfile::tempdir().expect("temp dir");
    let wall = wall(dir.path());
    let pixels = [[0, 0, 0, 255], [255, 255, 255, 255]].concat().repeat(128);
    let small = crate::render::png_of(&pixels, 16, 16).expect("a png");
    std::fs::write(dir.path().join("paint.png"), small).expect("the picture");
    let m = Modelled::of(Some(&dir.path().join("poster.lum")), &wall);
    m.set(0, "pixelated", EffectValue::Bool(true));
    m.edit(0);
    let made = dir.path().join("poster.textures/0 picture.png");
    let made = std::io::BufReader::new(std::fs::File::open(made).expect("written"));
    let made = png::Decoder::new(made).read_info().expect("a png");
    assert_eq!((made.info().width, made.info().height), (512, 512));
}

#[test]
fn a_chosen_picture_gets_a_composition_of_its_own() {
    let dir = tempfile::tempdir().expect("temp dir");
    let m = Modelled::of(Some(&dir.path().join("poster.lum")), &wall(dir.path()));
    for (n, (w, h)) in [(64, 32), (200, 100), (24, 24)].into_iter().enumerate() {
        let picture = crate::render::png_of(&[90, 200, 40, 128].repeat(w * h), w as u32, h as u32);
        let path = dir.path().join(format!("skin_{n:04}.png"));
        std::fs::write(path, picture.expect("a png")).expect("written");
    }
    let choose = |n: usize| {
        let names = crate::api::model_texture::BridgeTextureNames {
            folder: "Wall textures".into(),
            comp: "bare texture".into(),
            picture: "bare picture".into(),
            lines: "bare lines".into(),
        };
        let path = dir.path().join(format!("skin_{n:04}.png"));
        let materials = m.model.get_materials().expect("materials");
        (m.model).choose_texture(&materials[1], path.to_string_lossy().into_owned(), names)
    };
    let before = m.doc();
    if !cfg!(feature = "media") {
        assert!(choose(1).is_err());
        return;
    }
    let shown = |comp: Uuid| {
        let doc = m.doc();
        let comp = doc.comp(comp).expect("the texture");
        let top = (comp.layers.iter())
            .find(|l| !l.switches.guide)
            .expect("a layer");
        let LayerKind::Footage { item } = top.kind else {
            panic!("not a picture");
        };
        let Some(ProjectItem::Footage(f)) = doc.item(item) else {
            panic!("no file");
        };
        assert!(f.sequence.is_none(), "one picture, not a sequence");
        let ignored = f.interpretation.alpha == lumit_core::interpretation::AlphaMode::Ignore;
        assert!(ignored, "the material is solid");
        (f.name.clone(), (comp.width, comp.height), comp.layers.len())
    };
    choose(0).expect("chosen");
    let first = m.edit(1).id();
    assert_eq!(shown(first), ("skin_0000.png".into(), (64, 32), 2));
    choose(1).expect("chosen again");
    let second = m.edit(1).id();
    assert_ne!(first, second);
    assert_eq!(shown(second), ("skin_0001.png".into(), (200, 100), 2));
    assert_eq!(shown(first), ("skin_0000.png".into(), (64, 32), 2));

    m.project.undo().expect("undone");
    assert_eq!(m.edit(1).id(), first);
    m.project.undo().expect("undone");
    assert_eq!(m.doc().items.len(), before.items.len());
    assert!(choose(9).is_err(), "a file that isn't there");
    assert_eq!(m.doc().items.len(), before.items.len());
}

#[test]
fn a_chosen_picture_leaves_a_composition_of_the_users_alone() {
    let dir = tempfile::tempdir().expect("temp dir");
    let m = Modelled::of(Some(&dir.path().join("poster.lum")), &wall(dir.path()));
    let path = dir.path().join("skin.png");
    let picture = crate::render::png_of(&[9, 9, 9, 255].repeat(32 * 32), 32, 32).expect("a png");
    std::fs::write(&path, picture).expect("written");
    let painted = m.edit(1).id();
    let was = m.doc().comp(painted).expect("painted").layers.clone();
    let names = crate::api::model_texture::BridgeTextureNames {
        folder: "Wall textures".into(),
        comp: "bare texture".into(),
        picture: "bare picture".into(),
        lines: "bare lines".into(),
    };
    let materials = m.model.get_materials().expect("materials");
    let chosen = (m.model).choose_texture(&materials[1], path.to_string_lossy().into(), names);
    assert_eq!(chosen.is_ok(), cfg!(feature = "media"));
    assert_eq!(m.doc().comp(painted).expect("still there").layers, was);
}

#[test]
fn found_pictures_leave_the_users_rows_alone_and_undo_in_one_step() {
    let dir = tempfile::tempdir().expect("temp dir");
    let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl Oak\nf 1/1 2/2 3/3\n";
    let (models, textures) = (dir.path().join("models"), dir.path().join("textures"));
    for folder in [&models, &textures] {
        std::fs::create_dir(folder).expect("a folder");
    }
    std::fs::write(models.join("oak.obj"), text).expect("the model");
    let paint = |name: &str, colour: [u8; 4]| {
        let picture = crate::render::png_of(&colour.repeat(16), 4, 4).expect("a png");
        std::fs::write(textures.join(name), picture).expect("the picture");
    };
    let m = Modelled::of(None, &models.join("oak.obj"));
    assert!(m.model.can_find_pictures().expect("read"));
    let none = m.doc();
    assert_eq!(m.model.find_pictures().expect("looked"), 0);
    assert!(
        Arc::ptr_eq(&none, &m.doc()),
        "nothing found, nothing changed"
    );

    paint("Oak_BaseColor.png", [200, 20, 20, 255]);
    paint("Oak_Metallic.png", [255; 4]);
    m.set(
        0,
        "base_colour",
        EffectValue::Colour([0.1, 0.2, 0.3, 1.0].map(lumit_core::anim::Property::fixed)),
    );
    let before = m.doc();
    let row = |id: &str| {
        let rows = lumit_render::model_material::rows(&m.doc(), &m.model.item().expect("layer"));
        rows.expect("read")[0].param(id).expect("the row").clone()
    };
    let fixed = |v: f64| EffectValue::Float(lumit_core::anim::Property::fixed(v));
    let own = row("base_colour");
    assert_ne!(row("metallic"), fixed(100.0));
    assert_eq!(m.model.find_pictures().expect("looked"), 2);
    assert_eq!(row("base_colour"), own, "the user's own colour");
    assert_eq!(row("metallic"), fixed(100.0), "as the picture says");
    let found = m.doc();
    assert_eq!(m.model.find_pictures().expect("looked"), 2);
    assert!(Arc::ptr_eq(&found, &m.doc()), "found already");

    let packed = crate::packing::sources(&found, dir.path(), true);
    assert_eq!(packed[0].files.len(), 3, "the pictures travel with it");

    super::undo_once(&m.project);
    assert_eq!(*m.doc(), *before);
    assert!(m.model.can_find_pictures().expect("read"));
}
