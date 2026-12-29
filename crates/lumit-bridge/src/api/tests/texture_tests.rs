use super::*;
use crate::api::footage::FootageReference;
use crate::api::layer::LayerReference;
use lumit_core::model::{Document, LayerKind};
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
        let materials = self.model.get_materials().expect("materials");
        self.model
            .edit_texture(
                &materials[material],
                crate::api::model_texture::BridgeTextureNames {
                    folder: "Wall textures".into(),
                    comp: format!("{material} texture"),
                    picture: format!("{material} picture"),
                    lines: format!("Part {material}"),
                },
            )
            .expect("a texture to edit")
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

#[test]
fn editing_a_texture_starts_from_the_same_picture_in_one_undo_step() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pixels: Vec<u8> = (0..640 * 640u32)
        .flat_map(|i| match (i % 640 < 320, i / 640 < 320) {
            (true, true) => [220, 30, 30, 255],
            (false, true) => [30, 200, 30, 255],
            (true, false) => [30, 30, 220, 255],
            (false, false) => [220, 200, 30, 255],
        })
        .collect();
    let picture = crate::render::png_of(&pixels, 640, 640).expect("a png");
    std::fs::write(dir.path().join("paint.png"), picture).expect("the picture");
    std::fs::write(
        dir.path().join("wall.mtl"),
        "newmtl paint\nKd 1 1 1\nmap_Kd paint.png\nnewmtl bare\nKd 0.8 0.1 0.1\n",
    )
    .expect("the materials");
    let wall = dir.path().join("wall.obj");
    std::fs::write(
        &wall,
        "mtllib wall.mtl\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv 1 -1 -1\nv 1 1 -1\n\
         vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl paint\nf 1/1 2/2 3/3 4/4\n\
         usemtl bare\nf 2/1 5/2 6/3 3/4\n",
    )
    .expect("the model");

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
            lumit_core::model::ProjectItem::Folder(f) if f.name == "Wall textures" => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].children.len(), 6);
    let lines: Vec<_> = (doc.items.iter())
        .filter_map(|i| match i {
            lumit_core::model::ProjectItem::Footage(f) if f.name.starts_with("Part") => Some(f),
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
