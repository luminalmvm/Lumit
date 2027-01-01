use std::path::Path;

use crate::{Material, ModelScene};

const FACE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\n";

fn wall(dir: &Path, name: &str, materials: &[&str]) -> std::path::PathBuf {
    let mut text = FACE.to_string();
    for m in materials {
        text += &format!("usemtl {m}\nf 1/1 2/2 3/3\n");
    }
    let file = dir.join(name);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(&file, text).unwrap();
    file
}

fn paint(file: &Path, colour: [u8; 3]) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(2, 2, image::Rgb(colour))
        .save_with_format(file, image::ImageFormat::Png)
        .unwrap();
}

fn read(file: &Path) -> ModelScene {
    with(file, &crate::find_pictures(file))
}

fn with(file: &Path, found: &[String]) -> ModelScene {
    crate::read_with_pictures(file, found, lumit_ingress::Limits::MODEL, &false.into()).unwrap()
}

fn colour(scene: &ModelScene, m: &Material) -> Option<[u8; 3]> {
    let image = scene.textures[m.base_colour_texture?.texture]
        .image
        .as_ref()?;
    Some([image.rgba8[0], image.rgba8[1], image.rgba8[2]])
}

#[test]
fn pictures_named_after_a_material_dress_it() {
    let root = tempfile::tempdir().unwrap();
    let model = wall(&root.path().join("source"), "car.obj", &["Car_Body", "Car"]);
    let held = root.path().join("textures");
    paint(&held.join("Car_Body_Base_color.tga.png"), [200, 0, 0]);
    paint(&held.join("Car_BaseColor_2K.png"), [0, 200, 0]);
    paint(&held.join("Car_Body_Normal_DirectX.png"), [128, 28, 255]);
    paint(&held.join("Car_Body_Metallic.png"), [40; 3]);
    paint(&held.join("Car_Body_Roughness.png"), [90; 3]);
    let scene = read(&model);
    let [body, car] = ["Car_Body", "Car"].map(|name| {
        let mut all = scene.materials.iter();
        all.find(|m| m.name == name).unwrap()
    });
    assert_eq!(colour(&scene, body), Some([200, 0, 0]));
    assert_eq!(colour(&scene, car), Some([0, 200, 0]));
    let first = |t: Option<crate::TextureRef>| {
        let image = scene.textures[t.unwrap().texture].image.as_ref();
        image.unwrap().rgba8[..3].to_vec()
    };
    assert_eq!(first(body.normal_texture), [128, 227, 255]);
    assert_eq!(first(body.metallic_roughness_texture), [0, 90, 40]);
    assert_eq!((body.metallic, body.roughness), (1.0, 1.0));
    let found = crate::find_pictures(&model);
    assert_eq!(found.len(), 5);
    assert_eq!(found[0], "../textures/Car_BaseColor_2K.png");
    assert_eq!(crate::found_files(&model, &found).len(), 5);
    assert!(!scene.lacks_pictures());
    let plain = crate::read_here(&model, lumit_ingress::Limits::MODEL, &false.into()).unwrap();
    assert!(plain.textures.is_empty(), "only when asked");
    assert!(plain.lacks_pictures());
}

#[test]
fn a_picture_the_file_names_is_kept() {
    let root = tempfile::tempdir().unwrap();
    let model = wall(root.path(), "a.obj", &["Oak"]);
    let text = std::fs::read_to_string(&model).unwrap();
    std::fs::write(&model, format!("mtllib a.mtl\n{text}")).unwrap();
    let mtl = "newmtl Oak\nmap_Kd own.tga\nmap_Bump lost.png\n";
    std::fs::write(root.path().join("a.mtl"), mtl).unwrap();
    paint(&root.path().join("own.png"), [7, 8, 9]);
    paint(&root.path().join("Oak_BaseColor.png"), [200; 3]);
    paint(&root.path().join("Oak_Normal.png"), [128, 128, 255]);
    let scene = read(&model);
    assert_eq!(colour(&scene, &scene.materials[0]), Some([7, 8, 9]));
    let normal = scene.materials[0].normal_texture.unwrap();
    assert!(scene.textures[normal.texture].image.is_some());
}

#[test]
fn pictures_nothing_ties_to_a_material_are_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let dressed = |dir: &str| {
        let scene = read(&root.path().join(dir).join("a.obj"));
        let any = |m: &Material| m.base_colour_texture.is_some();
        scene.materials.iter().any(any)
    };
    let one = root.path().join("one");
    wall(&one, "a.obj", &["lambert7SG"]);
    paint(&one.join("chair_albedo.png"), [9; 3]);
    assert!(dressed("one"), "the only pictures of the only material");
    let two = root.path().join("two");
    wall(&two, "a.obj", &["Material 1", "Material 2"]);
    paint(&two.join("Mesh_0051_tex00.png"), [9; 3]);
    paint(&two.join("chair_albedo.png"), [9; 3]);
    assert!(!dressed("two"), "two materials");
    let shared = root.path().join("shared");
    wall(&shared, "a.obj", &["lambert7SG"]);
    wall(&shared, "b.obj", &["lambert7SG"]);
    paint(&shared.join("chair_albedo.png"), [9; 3]);
    assert!(!dressed("shared"), "another model beside it");
}

#[test]
fn a_picture_that_shares_one_word_with_one_material_goes_on_it() {
    let root = tempfile::tempdir().unwrap();
    let model = wall(
        &root.path().join("source").join("racer"),
        "racer.obj",
        &["obj_tyre0.mat", "racer_door1", "racer_boot1"],
    );
    let held = root.path().join("textures");
    paint(&held.join("tyre3.png"), [30; 3]);
    paint(&held.join("racer.png"), [200; 3]);
    let scene = read(&model);
    let dressed = scene.materials.iter().map(|m| colour(&scene, m));
    assert_eq!(dressed.collect::<Vec<_>>(), [Some([30; 3]), None, None]);
}

#[test]
fn another_kind_of_map_is_never_the_colour() {
    let root = tempfile::tempdir().unwrap();
    for (dir, name) in ["Tyre_N", "Tyre_Height", "Tyre_Mask", "Tyre_wear"]
        .into_iter()
        .enumerate()
    {
        let dir = root.path().join(dir.to_string());
        let model = wall(&dir, "racer.obj", &["obj_tyre0.mat", "racer_door1"]);
        paint(&dir.join(format!("{name}.png")), [128, 128, 255]);
        assert_eq!(crate::find_pictures(&model), [""; 0], "{name}");
    }
}

#[test]
fn a_maps_first_letter_says_what_it_is() {
    let root = tempfile::tempdir().unwrap();
    let model = wall(root.path(), "car.obj", &["Car_Body", "Car_Body_R"]);
    for (name, colour) in [
        ("Car_Body_D", [200, 0, 0]),
        ("Car_Body_N", [128, 128, 255]),
        ("Car_Body_M", [40; 3]),
        ("Car_Body_R", [0, 0, 200]),
        ("Car_Body_H", [70; 3]),
    ] {
        paint(&root.path().join(format!("{name}.png")), colour);
    }
    let scene = read(&model);
    let [left, right] = ["Car_Body", "Car_Body_R"].map(|name| {
        let mut all = scene.materials.iter();
        all.find(|m| m.name == name).unwrap()
    });
    assert_eq!(colour(&scene, left), Some([200, 0, 0]));
    assert!(left.normal_texture.is_some() && left.metallic_roughness_texture.is_some());
    assert_eq!(left.metallic, 1.0);
    assert_eq!(colour(&scene, right), Some([0, 0, 200]), "its own name");
    assert_eq!(crate::find_pictures(&model).len(), 4);
}

#[test]
fn the_word_base_in_base_colour_ties_nothing() {
    let root = tempfile::tempdir().unwrap();
    let model = wall(root.path(), "a.obj", &["obj_base1", "obj_tyre0"]);
    paint(&root.path().join("Old_Tyre_Base_Color.png"), [30; 3]);
    let scene = read(&model);
    let dressed = scene.materials.iter().map(|m| colour(&scene, m));
    assert_eq!(dressed.collect::<Vec<_>>(), [None, Some([30; 3])]);
}

#[test]
fn only_the_models_own_folders_are_looked_in() {
    let root = tempfile::tempdir().unwrap();
    let model = wall(&root.path().join("models"), "a.obj", &["Oak"]);
    paint(
        &root.path().join("holiday").join("Oak_BaseColor.png"),
        [9; 3],
    );
    assert_eq!(crate::find_pictures(&model), [""; 0]);
    paint(
        &root.path().join("Textures").join("Oak_Normal.png"),
        [128, 128, 255],
    );
    let found = crate::find_pictures(&model);
    assert_eq!(found, ["../Textures/Oak_Normal.png"]);
    paint(
        &root.path().join("models").join("Oak_BaseColor.png"),
        [9; 3],
    );
    let later = with(&model, &found);
    assert_eq!(colour(&later, &later.materials[0]), None, "as it was found");
}

#[test]
fn a_saved_name_leads_only_where_the_search_looks() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("sent").join("source");
    let model = wall(&source.join("car"), "car.obj", &["Oak"]);
    let places = [
        ("sent/source/car/Oak_D.png", "Oak_D.png"),
        ("sent/source/car/more/Oak_N.png", "more/Oak_N.png"),
        ("sent/source/textures/Oak_M.png", "../textures/Oak_M.png"),
        ("sent/textures/Oak_R.png", "../../textures/Oak_R.png"),
    ];
    let names: Vec<_> = places.map(|(_, name)| name.to_string()).to_vec();
    for (file, _) in places {
        paint(&root.path().join(file), [9; 3]);
    }
    assert_eq!(crate::found_files(&model, &names).len(), 4);
    assert_eq!(crate::find_pictures(&model).len(), 4);

    let own = root.path().join("own").join("Oak_E.png");
    paint(&own, [9; 3]);
    paint(&root.path().join("textures").join("Oak_E.png"), [9; 3]);
    paint(&source.join("other").join("Oak_E.png"), [9; 3]);
    std::fs::write(source.join("car").join("notes.txt"), "words").unwrap();
    std::fs::write(source.join("car").join("words.png"), "words").unwrap();
    let whole = own.to_string_lossy().into_owned();
    for name in [
        whole.as_str(),
        "../../../own/Oak_E.png",
        "../../../textures/Oak_E.png",
        "../other/Oak_E.png",
        "../textures/../other/Oak_E.png",
        "more/../../other/Oak_E.png",
        "//other/share/Oak_D.png",
        "\\\\other\\share\\Oak_D.png",
        "\\\\?\\C:\\Oak_D.png",
        "C:Oak_D.png",
        "http://other/Oak_D.png",
        "Oak_E.png",
        "notes.txt",
        "words.png",
        "..",
        "",
    ] {
        let found = crate::found_files(&model, &[name.to_string()]);
        assert!(found.is_empty(), "{name} gave {found:?}");
    }
}

#[test]
fn a_packed_picture_is_found_beside_its_model() {
    let root = tempfile::tempdir().unwrap();
    let model = wall(root.path(), "a.obj", &["Oak"]);
    let beside = root.path().join("Oak_BaseColor.png");
    paint(&beside, [9; 3]);
    let name = "../textures/Oak_BaseColor.png".to_string();
    assert_eq!(crate::found_files(&model, &[name]), [beside]);
}
