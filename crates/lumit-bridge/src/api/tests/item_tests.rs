//! Project items: folders, deleting, filing, relinking and placing footage.

use super::*;

/// Deleting a folder takes what is inside it and the layers showing it, and
/// one undo puts them all back.
#[test]
fn deleting_a_folder_takes_its_footage_and_layers_and_one_undo_restores_them() {
    let (project, folder, filed, loose) = project_with_folder();
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let ItemReference::Footage(footage) = &filed else {
        panic!("seeded as footage")
    };
    comp.add_footage_layer(footage, None, None).expect("placed");
    let layers = comp.get_layers().expect("layers");
    assert_eq!(layers[0].get_name().expect("name"), "filed.mp4");
    assert_eq!(folder.uses().expect("counted"), 1);

    folder.delete().expect("deleted");
    assert!(comp.get_layers().expect("layers").is_empty());
    assert!(matches!(filed.name(), Err(BridgeError::InvalidItem)));
    assert!(loose.name().is_ok(), "the loose clip stayed");

    project.undo().expect("undone");
    assert_eq!(comp.get_layers().expect("layers").len(), 1);
    assert!(filed.name().is_ok());
}

/// The other direction: filing a loose item into a folder. One undo step, and
/// an unknown folder is a calm error rather than a panic.
#[test]
fn move_to_folder_files_the_item_and_refuses_an_unknown_folder() {
    let (project, folder, _filed, loose) = project_with_folder();
    let ItemReference::Folder(folder_ref) = &folder else {
        panic!("the fixture built a folder");
    };

    loose.move_to_folder(folder_ref.id()).expect("filed");
    let children = folder_ref.get_children().expect("children");
    assert_eq!(
        children.len(),
        2,
        "the item it held, plus the one just filed"
    );
    assert!(
        children[1].equals(&loose),
        "a filed item lands at the end of the folder"
    );
    assert_eq!(
        project.get_items().expect("roots").len(),
        1,
        "just the folder is left at the root"
    );

    // One undo step, whole.
    project.undo().expect("undone");
    assert_eq!(project.get_items().expect("roots").len(), 2);

    // A folder that is not there, and an id that is not a folder: calm errors.
    assert!(matches!(
        loose.move_to_folder(uuid::Uuid::now_v7()),
        Err(BridgeError::InvalidItem)
    ));
    assert!(matches!(
        loose.move_to_folder(loose.item_id()),
        Err(BridgeError::InvalidItem)
    ));

    // A folder into itself is the cycle refusal, and it says so in its own words.
    assert!(matches!(
        folder.move_to_folder(folder_ref.id()),
        Err(BridgeError::FolderCycle)
    ));
}

/// **Relinking one clip deep inside a moved tree brings the rest of the tree
/// with it.**
///
/// The shape this exists for is an edit's footage: forty-eight clips in
/// forty-eight different subfolders under one root, and the root is what moved.
/// Matching siblings by file name in the folder the user picked finds none of
/// them, because none of them is in that folder. What the move actually says is
/// a prefix rewrite — the tail the two paths share did not move, everything in
/// front of it did — and applying that to every other lost item is one gesture
/// instead of forty-eight.
#[test]
fn relinking_one_clip_rewrites_the_prefix_for_every_other_lost_clip() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path();
    for (folder, file) in [("Cine1", "Depth.avi"), ("Cine5", "World.avi")] {
        std::fs::create_dir_all(root.join("Clips").join(folder)).expect("tree");
        std::fs::write(root.join("Clips").join(folder).join(file), b"clip").expect("clip");
    }

    // Where the project says they were: another root entirely, as an import
    // from another machine leaves them.
    let old_root = std::path::Path::new("/nowhere/Set Me Free Edit");
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let lost = |folder: &str, name: &str| {
        let path = old_root.join("Clips").join(folder).join(name);
        project
            .import_footage(path.to_string_lossy().into_owned())
            .expect("imported")
    };
    let picked = lost("Cine1", "Depth.avi");
    let sibling = lost("Cine5", "World.avi");

    let new_path = root.join("Clips").join("Cine1").join("Depth.avi");
    picked
        .relink(new_path.to_string_lossy().into_owned())
        .expect("relinked");

    assert_eq!(
        picked.file_path().expect("a path"),
        new_path.to_string_lossy()
    );
    assert_eq!(
        sibling.file_path().expect("a path"),
        root.join("Clips")
            .join("Cine5")
            .join("World.avi")
            .to_string_lossy(),
        "the sibling four folders away moved with the root, not with the folder"
    );
}

#[test]
fn relinking_to_another_file_drops_the_proxy() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).expect("a file");
        path.to_string_lossy().into_owned()
    };
    let (first, moved, second) = (
        file("shot_v1.mov", b"one"),
        file("moved.mov", b"one"),
        file("shot_v2.mov", b"two"),
    );
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let item = project.import_footage(first).expect("imported");
    item.set_proxy(file("shot_v1_proxy.mov", b"small"))
        .expect("a proxy");
    item.relink(moved).expect("relinked");
    assert!(item.get_proxy().expect("read").is_some(), "the same file");
    item.relink(second).expect("relinked");
    assert!(item.get_proxy().expect("read").is_none(), "another file");
}

#[test]
fn cancelling_an_open_edit_keeps_a_relink_made_meanwhile() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, b"one").expect("a file");
        path.to_string_lossy().into_owned()
    };
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let item = project.import_footage(file("shot.mov")).expect("imported");
    project.begin_undo_group().expect("begun");
    let relinking = std::thread::spawn({
        let (item, moved) = (item.clone(), file("moved.mov"));
        move || item.relink(moved)
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    project.abandon_undo_group().expect("cancelled");
    relinking.join().expect("ended").expect("relinked");
    assert!(item.file_path().expect("a path").ends_with("moved.mov"));
    project.undo().expect("undone");
    assert!(item.file_path().expect("a path").ends_with("shot.mov"));
}

#[cfg(feature = "media")]
#[test]
fn replacing_a_file_with_a_run_and_back_changes_what_it_is() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, name).expect("a file");
        path.to_string_lossy().into_owned()
    };
    let (movie, take) = (file("shot.mov"), file("take_02.mp4"));
    let run = [1, 2, 3].map(|n| file(&format!("shot_000{n}.png")));
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let item = project.import_footage(movie).expect("imported");
    let name = || ItemReference::Footage(item.clone()).name().expect("named");
    let rate = || item.sequence_rate().expect("read").is_some();
    item.relink(run[1].clone()).expect("relinked");
    assert!(rate());
    assert!(item.file_path().expect("a path").ends_with("shot_0001.png"));
    item.relink(take).expect("relinked");
    assert!(!rate());
    assert_eq!(name(), "take_02.mp4");
    project.undo().expect("undone");
    assert!(rate());
    project.undo().expect("undone");
    assert!(!rate());
    assert_eq!(name(), "shot.mov");

    file("pic_0001.png");
    let still = project
        .import_footage(
            dir.path()
                .join("pic_0001.png")
                .to_string_lossy()
                .into_owned(),
        )
        .expect("imported");
    let runs = || still.sequence_rate().expect("read").is_some();
    assert!(!runs());
    std::fs::create_dir(dir.path().join("moved")).expect("a folder");
    let later = [1, 2].map(|n| file(&format!("moved/pic_000{n}.png")));
    let old = dir.path().join("pic_0001.png");
    let mut tries = 0;
    while std::fs::remove_file(&old).is_err() {
        tries += 1;
        assert!(tries < 100, "the probe never let go of the file");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    still.relink(later[0].clone()).expect("relinked");
    assert!(!runs(), "the same file, moved, is still a still");
    still.relink(later[1].clone()).expect("relinked");
    assert!(runs(), "another of its run makes it the run");
}

/// **A packed project keeps its footage when the original goes.**
///
/// Packed, the original deleted, saved again the ordinary way: the next open
/// still reads the footage out of the file, and an unpack writes it back
/// beside the project and leaves the file without it.
#[test]
fn journal_replay_resolves_footage_beside_the_project() {
    let dir = tempfile::tempdir().expect("project folders");
    let original = dir.path().join("original");
    let moved = dir.path().join("moved");
    std::fs::create_dir(&original).unwrap();
    std::fs::create_dir(&moved).unwrap();
    let clip = original.join("clip.mov");
    std::fs::write(&clip, b"footage resolver fixture").unwrap();
    let project = LumitBridgeState::new_project(None).unwrap();
    let footage = project
        .import_footage(clip.to_string_lossy().into_owned())
        .unwrap();
    project
        .save(original.join("scene.lum").to_string_lossy().into_owned())
        .unwrap();
    std::fs::copy(original.join("scene.lum"), moved.join("scene.lum")).unwrap();
    std::fs::rename(clip, moved.join("clip.mov")).unwrap();

    project
        .restore_journal(moved.join("scene.lum").to_string_lossy().into_owned(), None)
        .unwrap();
    let restored = std::fs::canonicalize(footage.file_path().unwrap()).unwrap();
    assert_eq!(
        restored,
        std::fs::canonicalize(moved.join("clip.mov")).unwrap()
    );
    project.close().unwrap();
}

#[test]
fn a_packed_project_keeps_its_footage_when_the_original_goes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clip = dir.path().join("clip.mov");
    std::fs::write(&clip, b"not really a movie").expect("clip");
    let lum = dir.path().join("scene.lum");

    let project = LumitBridgeState::new_project(None).expect("a new project");
    let footage = project
        .import_footage(clip.to_string_lossy().into_owned())
        .expect("imported");
    let packed = project
        .save_packed(lum.to_string_lossy().into_owned(), true, None)
        .expect("packed");
    assert_eq!((packed.packed, packed.left_out), (1, 0));
    assert_eq!(project.pack_state().expect("state").packed, 1);

    // The original goes, and an ordinary save still carries the footage.
    crate::test_files::remove_when_free(&clip);
    project.new_composition("Later".into(), None).expect("comp");
    project.save(String::new()).expect("saved");

    // What an open does with the file.
    let (mut doc, _) = lumit_project::open(&lum).expect("opens");
    crate::packing::restore(&mut doc, &lum, dir.path(), |_| {});
    let Some(ProjectItem::Footage(read_out)) = doc.item(footage.id) else {
        panic!("the footage is still there");
    };
    assert_eq!(
        std::fs::read(&read_out.media.absolute_path).expect("read out of the file"),
        b"not really a movie"
    );

    let (mut copy, _) = lumit_project::open(&lum).expect("template");
    let template = copy.id;
    use lumit_core::model::packed_id;
    let Some(ProjectItem::Footage(item)) = copy.item(footage.id) else {
        panic!("template footage");
    };
    copy.colour.config = Some(item.media.clone());
    let packed = copy.packed[&footage.id].clone();
    copy.packed.insert(packed_id(template), packed);
    copy.auto_pack = true;
    crate::packing::from_template(&mut copy, &lum, dir.path(), |_| {});
    assert_ne!(copy.id, template);
    assert!(!copy.auto_pack);
    assert!(!copy.packed.contains_key(&packed_id(template)));
    assert!(copy.packed.contains_key(&packed_id(copy.id)));
    for id in [footage.id, packed_id(copy.id)] {
        let path = std::path::Path::new(copy.packed_path(id).expect("copy"));
        assert!(path.starts_with(crate::packing::read_out_dir(copy.id)));
        assert_eq!(std::fs::read(path).expect("copied"), b"not really a movie");
    }

    let unpacked = project.unpack(None).expect("unpacked");
    assert_eq!((unpacked.written, unpacked.kept), (1, 0));
    assert_eq!(
        std::fs::read(dir.path().join("media").join("clip.mov")).expect("written back out"),
        b"not really a movie"
    );
    assert_eq!(project.pack_state().expect("state").packed, 0);
    let (mut doc, _) = lumit_project::open(&lum).expect("opens");
    assert!(doc.packed.is_empty(), "the file no longer carries it");
    project.close().expect("closed");

    // A file from somebody else can arrive saying that every save packs. It
    // is not believed: it opens with that off, and a save packs nothing. Once
    // it is switched on here, a save packs. Opened the way a recovery opens
    // one, which leaves the projects other tests have open alone.
    doc.auto_pack = true;
    let sent = dir.path().join("sent.lum");
    lumit_project::save(&doc, &sent).expect("written");
    let open = || {
        let opened = LumitBridgeState::new_project(None).expect("a new project");
        let name = sent.to_string_lossy().into_owned();
        opened.restore_journal(name, None).expect("opens");
        opened
    };
    let packed = || lumit_project::open(&sent).expect("opens").0.packed.len();
    let received = open();
    assert!(!received.pack_state().expect("state").auto_pack);
    received.save(String::new()).expect("saved");
    assert_eq!(packed(), 0, "nothing went into the file");
    received.set_auto_pack(true).expect("switched on");
    received.save(String::new()).expect("saved");
    assert_eq!(packed(), 1);
    received.close().expect("closed");
    // And this machine's own choice is still there the next time.
    let again = open();
    assert!(again.pack_state().expect("state").auto_pack);
    again.close().expect("closed");
}

#[test]
fn a_rename_can_change_only_the_capitals() {
    use crate::api::{flare, stills};

    let was = format!("streak {}", Uuid::now_v7());
    let now = format!("STREAK{}", &was[6..]);

    let json = flare::flare_presets()[0].json.clone();
    let mut design: serde_json::Value = serde_json::from_str(&json).expect("design");
    design["name"] = was.clone().into();
    flare::save_flare(design.to_string()).expect("saved");
    assert_eq!(
        flare::rename_flare(was.clone(), now.clone(), None).expect("renamed"),
        now
    );
    let mine: Vec<_> = flare::flare_presets()
        .into_iter()
        .filter(|p| p.name.to_lowercase() == was.to_lowercase())
        .map(|p| p.name)
        .collect();
    assert_eq!(mine, std::slice::from_ref(&now));

    let twin = format!("{was} twin");
    let dir = lumit_project::flares_dir().expect("folder");
    design["name"] = now.clone().into();
    std::fs::write(dir.join(format!("{twin}.flare")), design.to_string()).expect("written");
    flare::delete_flare(twin.clone()).expect("the twin goes by its file's name");
    assert!(flare::flare_presets().iter().any(|p| p.name == now));
    flare::delete_flare(now.clone()).expect("deleted");

    let album = stills::make_still_album(was).expect("album");
    assert_eq!(
        stills::rename_still_album(album, now.clone()).expect("renamed"),
        now
    );
    assert!(stills::list_still_albums().expect("albums").contains(&now));
    stills::delete_still_album(now).expect("deleted");
}

#[test]
fn removing_a_menu_option_takes_its_own_look() {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Title".into(), None).expect("comp");
    let solid = comp.add_solid_layer(None).expect("solid");
    let names = |names: [&str; 3]| names.map(String::from).to_vec();
    let menu = comp
        .add_menu_control("Mood".into(), names(["Calm", "Warm", "Wild"]), "Rig".into())
        .expect("a menu");
    comp.start_recording(menu.clone(), 2).expect("recording");
    solid
        .commit(lumit_core::ops::Op::SetTransformProperty {
            comp: solid.comp_id,
            layer: solid.layer_id,
            prop: lumit_core::model::TransformProp::Opacity,
            animation: lumit_core::anim::Animation::Static(30.0),
        })
        .expect("a look");
    comp.stop_recording(true).expect("kept");
    let control = || {
        let template = comp
            .composition()
            .expect("comp")
            .template()
            .expect("template");
        template.controls[0].clone()
    };
    let wild = control().looks[2].clone();
    assert!(!wild.is_empty());
    comp.set_menu_options(menu, names(["Calm", "", "Wild"]))
        .expect("removed");
    let left = control();
    assert_eq!(left.options, ["Calm", "Wild"]);
    assert_eq!(left.looks[1], wild);
    let rig = comp.get_layers().expect("layers");
    let rig = rig
        .iter()
        .filter_map(|l| l.item().ok())
        .find(|l| l.name == "Rig")
        .expect("rig");
    let held = |p: &lumit_core::model::EffectParam| {
        matches!(p.value, lumit_core::model::EffectValue::Choice(1))
    };
    assert!(rig.effects[0].params.iter().any(held));

    let opacity = |to: f64| {
        let op = lumit_core::ops::Op::SetTransformProperty {
            comp: solid.comp_id,
            layer: solid.layer_id,
            prop: lumit_core::model::TransformProp::Opacity,
            animation: lumit_core::anim::Animation::Static(to),
        };
        solid.commit(op).expect("set");
    };
    let shown = || {
        let layer = solid.item().expect("solid");
        layer.transform.opacity.value_at(0.0)
    };
    let main = project.new_composition("Main".into(), None).expect("comp");
    let copy = main.add_precomp_layer(&comp, None, None).expect("a copy");
    let choose = crate::api::template::BridgeControlValue::Choice;
    let menu = || control().id;
    comp.set_control_value(menu(), choose(0)).expect("calm");
    assert!((shown() - 30.0).abs() > 1.0);
    copy.set_copy_value(menu(), choose(1), None).expect("wild");
    copy.set_copy_as_default(menu(), None, 0).expect("default");
    assert!((shown() - 30.0).abs() < 1e-6);

    comp.start_recording(menu(), 1).expect("recording");
    comp.set_menu_options(menu(), vec![String::new(), "Wild".into()])
        .expect("removed");
    opacity(55.0);
    comp.stop_recording(true).expect("kept");
    let look = &control().looks;
    assert_eq!(look.len(), 1);
    let value = lumit_core::template::Value::Number(55.0);
    assert!(look[0].iter().any(|s| s.value == value), "{look:?}");
}

#[test]
fn the_source_list_follows_the_folders_and_leaves_out_what_a_layer_cannot_take() {
    let (project, _folder, filed, loose) = project_with_folder();
    project.new_folder("Empty".into(), None).expect("folder");
    let inner = project.new_composition("Inner".into(), None).expect("comp");
    let outer = project.new_composition("Outer".into(), None).expect("comp");
    outer.add_precomp_layer(&inner, None, None).expect("nested");
    let ItemReference::Footage(footage) = &filed else {
        panic!("seeded as footage")
    };
    inner
        .add_footage_layer(footage, None, None)
        .expect("placed");
    let layer = inner.get_layers().expect("layers").remove(0);

    let list = |layers| -> Vec<(String, u32, bool)> {
        let rows = project.source_choices(layers).expect("listed");
        rows.into_iter()
            .map(|r| (r.name, r.depth, r.current))
            .collect()
    };
    let row = |name: &str, depth, current| (name.to_string(), depth, current);

    let offered = list(vec![layer.clone()]);
    assert!(offered.contains(&row("loose.mp4", 0, false)));
    let folder = offered.iter().position(|r| r.0 == "Clips").expect("folder");
    assert_eq!(offered[folder + 1], row("filed.mp4", 1, true));
    for left_out in ["Empty", "Inner", "Outer"] {
        assert!(!offered.iter().any(|r| r.0 == left_out), "{left_out}");
    }

    let everything = list(Vec::new());
    assert!(everything.iter().any(|r| r.0 == "Outer"), "{everything:?}");

    loose.delete().expect("deleted");
    assert!(!list(vec![layer.clone()]).iter().any(|r| r.0 == "loose.mp4"));
    layer.delete().expect("deleted");
    assert!(list(vec![layer.clone()]).is_empty());
}

#[cfg(feature = "media")]
#[test]
fn a_run_picked_with_its_neighbours_is_one_item() {
    let dir = tempfile::tempdir().expect("temp dir");
    let made = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, name).expect("the still writes");
        path.to_string_lossy().into_owned()
    };
    let mut paths: Vec<String> = (3..9).map(|n| made(&format!("shot_{n:04}.png"))).collect();
    paths.rotate_left(2);
    paths.push(made("shot_0020.png"));
    paths.push(made("poster.png"));
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let bins = vec!["Shoot".to_owned(); paths.len()];
    project
        .import_while(paths, bins, None, Default::default(), &mut |_, _| true)
        .expect("the files import");
    let state = project.state().expect("state");
    let doc = state.read().expect("read").store.snapshot();
    let names: Vec<&str> = doc
        .items
        .iter()
        .filter_map(|i| match i {
            ProjectItem::Footage(f) => Some(f.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        names,
        ["shot_[0003-0008].png", "shot_0020.png", "poster.png"]
    );
}

#[test]
fn a_duplicated_composition_keeps_its_comment() {
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Title".into(), None).expect("comp");
    let comment = "For the client".to_owned();
    let op = Op::SetItemComment {
        id: comp.id,
        comment: comment.clone(),
    };
    comp.commit(op).expect("a comment");
    let copy = comp.duplicate(false).expect("copied");
    let doc = comp.document().expect("doc");
    assert_eq!(doc.item_comments.get(&copy.id), Some(&comment));
}

#[test]
fn a_template_copied_with_its_folder_leaves_the_library() {
    let (project, folder, _, _) = project_with_folder();
    let comp = project.new_composition("Title".into(), None).expect("comp");
    let state = project.state().expect("state");
    let template = lumit_core::template::Template {
        library: Some(Uuid::now_v7()),
        version: 3,
        ..Default::default()
    };
    let op = Op::SetCompTemplate {
        comp: comp.id,
        template: Some(Box::new(template)),
    };
    let committed = state.write().expect("write").store.commit(op);
    committed.expect("a template");
    ItemReference::Composition(comp)
        .move_to_folder(folder.item_id())
        .expect("filed");

    let ItemReference::Folder(copy) = folder.duplicate().expect("copied") else {
        panic!("a folder")
    };
    let doc = state.read().expect("read").store.snapshot();
    let children = copy.get_children().expect("children");
    let copied = children.iter().find_map(|c| doc.comp(c.item_id()));
    let template = copied.and_then(|c| c.template()).expect("a template");
    assert_eq!((template.library, template.version), (None, 0));
}

#[test]
fn a_packed_model_takes_only_the_files_it_uses() {
    let dir = tempfile::tempdir().expect("temp dir");
    let [sent, near, far] = ["sent", "near", "far"].map(|name| dir.path().join(name));
    for folder in [&sent, &near, &far] {
        std::fs::create_dir(folder).expect("folder");
    }
    let whole = |name: &str| far.join(name).to_string_lossy().replace('\\', "/");
    let named = ["wood.gif", "notes", &whole("far.gif"), &whole("far.txt")];
    let images = named.map(|name| serde_json::json!({ "uri": name }));
    let model = sent.join("scene.gltf");
    let text = serde_json::json!({ "asset": { "version": "2.0" }, "images": images });
    std::fs::write(&model, text.to_string()).expect("model");
    let picture = |words: &str| format!("GIF89a{words}");
    std::fs::write(sent.join("wood.gif"), picture("grain")).expect("picture");
    std::fs::write(near.join("notes"), "near words").expect("words");
    let lum = dir.path().join("scene.lum");
    let holds = |words: &str| {
        let file = std::fs::read(&lum).expect("project");
        file.windows(words.len()).any(|w| w == words.as_bytes())
    };
    let project = LumitBridgeState::new_project(None).expect("a new project");
    project
        .import_footage(model.to_string_lossy().into_owned())
        .expect("imported");
    let name = lum.to_string_lossy().into_owned();
    project
        .save_packed(name.clone(), true, None)
        .expect("packed");
    project.close().expect("closed");
    let packed = ["grain", "near words"].map(holds);
    std::fs::remove_dir_all(&sent).expect("the original goes");

    std::fs::write(far.join("far.gif"), picture("far picture")).expect("picture");
    std::fs::write(far.join("far.txt"), "far words").expect("words");
    let opened = LumitBridgeState::new_project(None).expect("a new project");
    opened.restore_journal(name, None).expect("opens");
    opened.save(String::new()).expect("saved");
    opened.close().expect("closed");
    let again = ["grain", "far picture", "far words"].map(holds);
    assert_eq!((packed, again), ([true, false], [true, false, false]));
}

#[cfg(feature = "media")]
#[test]
fn a_packed_link_takes_only_its_own_kind_of_file() {
    #[cfg(unix)]
    use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};

    let dir = tempfile::tempdir().expect("temp dir");
    let [sent, own] = ["sent", "own"].map(|name| dir.path().join(name));
    for folder in [&sent, &own] {
        std::fs::create_dir(folder).expect("folder");
    }
    for name in ["notes", "notes.bin", "wood.mtl", "shot.png"] {
        std::fs::write(own.join(name), "words").expect("words");
    }
    let made = symlink_dir(&own, sent.join("folder"));
    if cfg!(windows) && made.is_err() && std::env::var_os("CI").is_none() {
        return;
    }
    made.expect("a link");
    let link = |name: &str, to: &str| {
        symlink_file(own.join(to), sent.join(name)).expect("a link");
    };
    link("own.mtl", "notes");
    link("wood.mtl", "wood.mtl");
    link("own.bin", "notes.bin");
    link("shot_0002.png", "notes");
    link("shot_0003.png", "shot.png");
    let written = |name: &str, text: &str| {
        let path = sent.join(name);
        std::fs::write(&path, text).expect("a file");
        path.to_string_lossy().into_owned()
    };
    written("in.bin", "data");
    let files = [
        written("a.obj", "mtllib own.mtl\nmtllib wood.mtl\nv 0 0 0\n"),
        written(
            "b.gltf",
            r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":4,"uri":"in.bin"},
                {"byteLength":4,"uri":"own.bin"},{"byteLength":4,"uri":"folder/notes.bin"}]}"#,
        ),
        written("shot_0001.png", "one"),
    ];
    let project = LumitBridgeState::new_project(None).expect("a new project");
    for file in files {
        project.import_footage(file).expect("imported");
    }
    let state = project.state().expect("state");
    let doc = state.read().expect("state").store.snapshot();
    let packed: Vec<Vec<_>> = crate::packing::sources(&doc, dir.path(), true)
        .into_iter()
        .map(|source| {
            let files = source.files.iter();
            files
                .map(|file| file.file_name().unwrap().to_owned())
                .collect()
        })
        .collect();
    let wanted: [&[&str]; 3] = [
        &["a.obj", "wood.mtl"],
        &["b.gltf", "in.bin"],
        &["shot_0001.png", "shot_0003.png"],
    ];
    assert_eq!(packed, wanted);
}

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
#[test]
fn packed_alpha_survives_transfer_and_fresh_import() {
    use lumit_media::encode::{
        image_alpha::{self, ImageAlpha},
        sequence_frame_path, BitDepth, ColourTags, ImageFormat, ImageSequenceEncoder,
    };
    use lumit_project::pack;
    use std::{fs, path::Path};
    for (name, format, depth, mode, frames) in [
        (
            "gem.png",
            ImageFormat::Png,
            BitDepth::Eight,
            ImageAlpha::Premultiplied,
            2,
        ),
        (
            "gem.tiff",
            ImageFormat::Tiff,
            BitDepth::Eight,
            ImageAlpha::Straight,
            2,
        ),
        (
            "gem.exr",
            ImageFormat::Exr,
            BitDepth::Half,
            ImageAlpha::Premultiplied,
            1,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join(name);
        let first = sequence_frame_path(&path, 1);
        let mut encoder =
            ImageSequenceEncoder::open(&path, format, 32, 16, 30, 1, depth, ColourTags::Srgb)
                .unwrap()
                .with_alpha(format, mode);
        let pixels = vec![0; 32 * 16 * if depth == BitDepth::Half { 16 } else { 4 }];
        for _ in 0..frames {
            encoder.write_rgba(&pixels).unwrap();
        }
        encoder.finish().unwrap();
        drop(encoder);
        let read =
            |path: &Path| ProjectReference::footage_from_disk(&path.to_string_lossy()).unwrap();
        let item = read(&first);
        let id = item.id;
        let mut doc = lumit_core::model::Document::new();
        doc.items.push(ProjectItem::Footage(item));
        let sources = crate::packing::sources(&doc, root, true);
        let archive = root.join("transfer.lum");
        let mut progress = |_, _| true;
        let packed = pack::save_packed(&doc, &archive, None, &sources, &mut progress).unwrap();
        assert_eq!(packed.files, frames);
        doc.packed = packed.packed;
        let cache = root.join("cache");
        let archives = std::slice::from_ref(&archive);
        for n in 1..=frames {
            fs::remove_file(sequence_frame_path(&path, n as usize)).unwrap();
        }
        let unpack = |doc: &lumit_core::model::Document,
                      paths: &[std::path::PathBuf],
                      dest: &str| {
            let out = pack::unpack(doc, paths, &root.join(dest), &cache, &mut |_, _| true).unwrap();
            assert_eq!(out.written, frames);
            let restored = Path::new(&out.moved[0].1.absolute_path);
            for n in 1..=frames {
                let frame = restored
                    .with_file_name(sequence_frame_path(&path, n as usize).file_name().unwrap());
                assert_eq!(image_alpha::read(&frame), Some(mode));
            }
            assert_eq!(
                matches!(
                    read(restored).interpretation.alpha,
                    lumit_core::interpretation::AlphaMode::Premultiplied { .. }
                ),
                mode == ImageAlpha::Premultiplied
            );
        };
        unpack(&doc, archives, "extracted");

        doc.packed_path_mut(id).unwrap().clear();
        pack::restore_packed(
            &mut doc,
            archives,
            &root.join("other"),
            &cache,
            &mut progress,
        )
        .unwrap();
        unpack(&doc, &[], "from-cache");
    }
}

#[test]
fn a_cloud_and_a_particles_layer_read_back_the_shadows_they_were_given() {
    use crate::api::layer::{BridgeLayerKind, BridgeMaterialSettings, BridgeShadowMode};
    let (_project, layer) = project_with_layer();
    let comp = CompositionReference::new(layer.project_id, layer.comp_id);
    let given = BridgeMaterialSettings {
        casts_shadows: BridgeShadowMode::On,
        accepts_shadows: BridgeShadowMode::Only,
        holdout: false,
    };
    for kind in [BridgeLayerKind::Cloud, BridgeLayerKind::Particles] {
        let made = comp.add_scene_layer(kind, None).expect("a scene layer");
        made.set_material_settings(given).expect("set");
        assert_eq!(made.get_info().expect("read").material, Some(given));
        assert!(made.get_transform().expect("read").material.is_some());
    }
    let null = comp.add_null_layer(None).expect("a null");
    assert_eq!(null.get_info().expect("read").material, None);
}

#[cfg(feature = "media")]
#[test]
fn a_closed_project_has_nothing_to_say_and_a_deleted_item_still_faults() {
    let (project, folder, filed, loose) = project_with_folder();
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let (ItemReference::Footage(filed), ItemReference::Footage(loose)) = (filed, loose) else {
        panic!("seeded as footage")
    };
    comp.add_footage_layer(&loose, None, None).expect("placed");
    let layer = comp.get_layers().expect("layers").remove(0);

    folder.delete().expect("deleted");
    assert!(matches!(filed.media_info(), Err(BridgeError::InvalidItem)));

    project.close().expect("closed");
    assert!(matches!(loose.media_info(), Ok(None)));
    assert!(matches!(layer.scene_parts(), Ok(None)));
}
