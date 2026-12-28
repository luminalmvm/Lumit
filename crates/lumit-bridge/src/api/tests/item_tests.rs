//! Project items: folders, deleting, filing, relinking and placing footage.

use super::*;

/// The panel draws roots then recurses, so a folder must report its own
/// children and nothing else — a flat list of everything would nest wrongly.
#[test]
fn a_folder_reports_only_its_own_children() {
    let (project, folder, filed, _loose) = project_with_folder();

    // Roots only: the folder and the unfiled item. The filed footage is reached
    // through the folder, never listed again at the top level — drawing it at both
    // levels was the bug this asserts against.
    let roots = project.get_items().expect("roots");
    assert_eq!(roots.len(), 2, "the folder and the unfiled item");
    assert!(
        !roots.iter().any(|r| r.equals(&filed)),
        "a filed item must not also appear at the root"
    );

    let ItemReference::Folder(folder_ref) = &folder else {
        panic!("the fixture built a folder");
    };
    let children = folder_ref.get_children().expect("children");
    assert_eq!(children.len(), 1);
    assert!(children[0].equals(&filed));
}

#[test]
fn delete_removes_the_item_and_a_second_delete_is_a_calm_error() {
    let (project, _folder, _filed, loose) = project_with_folder();

    loose.delete().expect("deleted");
    assert_eq!(
        project.get_items().expect("roots").len(),
        1,
        "just the folder is left at the root"
    );

    // The reference now outlives its item: an error, never a panic.
    assert!(matches!(loose.delete(), Err(BridgeError::InvalidItem)));
}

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
    let footage = |name: &str, folder: &str| FootageItem {
        colour_space: None,
        sequence: None,
        id: Uuid::now_v7(),
        name: name.into(),
        media: MediaRef {
            relative_path: name.into(),
            absolute_path: old_root
                .join("Clips")
                .join(folder)
                .join(name)
                .to_string_lossy()
                .into_owned(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        extra: serde_json::Map::new(),
        source_layer: None,
        interpretation: Default::default(),
    };
    let picked_item = footage("Depth.avi", "Cine1");
    let sibling = footage("World.avi", "Cine5");
    let (picked_id, sibling_id) = (picked_item.id, sibling.id);

    let project = LumitBridgeState::new_project(None).expect("a new project");
    {
        let state = project.state().expect("state");
        let state = state.write().expect("write");
        for (index, item) in [
            ProjectItem::Footage(picked_item),
            ProjectItem::Footage(sibling),
        ]
        .into_iter()
        .enumerate()
        {
            state
                .store
                .commit(Op::AddItem {
                    index,
                    item: Box::new(item),
                })
                .expect("seeded");
        }
    }

    let new_path = root.join("Clips").join("Cine1").join("Depth.avi");
    FootageReference::new(project.id, picked_id)
        .relink(new_path.to_string_lossy().into_owned())
        .expect("relinked");

    let state = project.state().expect("state");
    let state = state.read().expect("read");
    let doc = state.store.snapshot();
    let media_of = |id: Uuid| match doc.item(id) {
        Some(ProjectItem::Footage(f)) => f.media.absolute_path.clone(),
        _ => panic!("the footage is still there"),
    };
    assert_eq!(media_of(picked_id), new_path.to_string_lossy());
    assert_eq!(
        media_of(sibling_id),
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

/// A placed clip must land in the composition; the span/size fallbacks are what
/// let a *missing* file still place, so the user can relink rather than being
/// unable to add it at all.
#[test]
fn footage_places_into_a_composition_even_when_the_media_is_missing() {
    let (project, _folder, filed, _loose) = project_with_folder();
    let ItemReference::Footage(footage) = &filed else {
        panic!("the fixture built footage");
    };

    let comp = add_comp(&project, "Scene");
    assert!(comp.get_layers().expect("layers").is_empty());

    // The fixture's media has an empty absolute path and an unsaved project, so
    // it cannot resolve — the comp's own duration and size are used.
    comp.add_footage_layer(footage, None, None).expect("placed");

    let layers = comp.get_layers().expect("layers");
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].get_name().expect("name"), "filed.mp4");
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
