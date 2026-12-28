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
    comp.add_footage_layer(footage, false, None, None)
        .expect("placed");
    assert_eq!(folder.uses().expect("counted"), 1);

    folder.delete().expect("deleted");
    assert!(comp.get_layers().expect("layers").is_empty());
    assert!(matches!(filed.name(), Err(BridgeError::InvalidItem)));
    assert!(loose.name().is_ok(), "the loose clip stayed");

    project.undo().expect("undone");
    assert_eq!(comp.get_layers().expect("layers").len(), 1);
    assert!(filed.name().is_ok());
}

/// The other direction: filing a loose item into a folder, which is what the
/// panel's drag onto a folder row and its **Move to folder** menu do. One undo
/// step, and an unknown folder is a calm error rather than a panic.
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
fn relinking_looks_for_the_other_clips_in_the_picked_folder() {
    let dir = tempfile::tempdir().expect("temp dir");
    let at = |folder: &str, name: &str| dir.path().join(folder).join(name);
    for folder in ["new", "sent"] {
        std::fs::create_dir_all(dir.path().join(folder)).expect("a folder");
        std::fs::write(at(folder, "mine.txt"), b"mine").expect("a file");
    }
    let (away, near) = (at("sent", "mine.txt"), at("new", "mine.txt"));
    let picked = at("new", "depth.mov");
    std::fs::write(&picked, b"depth").expect("a file");
    let taken =
        |name: &str, print: Option<lumit_core::model::Fingerprint>, sent: bool, shared: bool| {
            let project = LumitBridgeState::new_project(None).expect("a new project");
            let clip = |name: &str| {
                let id = Uuid::now_v7();
                let value =
                    serde_json::json!({ "id": id, "name": name, "media": { "relative_path": "" } });
                serde_json::from_value::<FootageItem>(value).expect("footage")
            };
            let (target, mut other) = (clip("depth.mov"), clip(name));
            other.media.fingerprint = print;
            if sent {
                let mark = MediaRef::SENT_BY_NAME.to_owned();
                other.media.extra.insert(mark, true.into());
            }
            let (target_id, other_id) = (target.id, other.id);
            let state = project.state().expect("state");
            {
                let state = state.write().expect("write");
                for item in [target, other] {
                    let item = Box::new(ProjectItem::Footage(item));
                    let add = Op::AddItem { index: 0, item };
                    state.store.commit(add).expect("seeded");
                }
                if shared {
                    state.store.share(false, std::sync::Arc::new(|_| {}));
                }
            }
            FootageReference::new(project.id, target_id)
                .relink(picked.to_string_lossy().into_owned())
                .expect("relinked");
            let doc = state.read().expect("read").store.snapshot();
            let Some(ProjectItem::Footage(other)) = doc.item(other_id) else {
                panic!("footage");
            };
            let path = &other.media.absolute_path;
            (!path.is_empty()).then(|| std::path::PathBuf::from(path))
        };
    let own = || lumit_project::fingerprint_path(&near).ok();
    let another = || {
        own().map(|own| lumit_core::model::Fingerprint {
            head_tail_hash: "00".into(),
            ..own
        })
    };
    let whole = away.to_string_lossy().into_owned();
    for shared in [false, true] {
        assert_eq!(taken(&whole, own(), false, shared), Some(near.clone()));
        let up = taken("../sent/mine.txt", own(), false, shared);
        assert_eq!(up, Some(near.clone()));
        assert_eq!(taken("..", own(), false, shared), None);
        assert_eq!(taken("mine.txt", None, true, shared), None);
    }
    assert_eq!(taken("mine.txt", another(), false, true), None, "shared");
    let theirs = taken("mine.txt", another(), false, false);
    assert_eq!(theirs, Some(near.clone()), "their own");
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

/// **A packed project keeps its footage when the original goes.**
///
/// Packed, the original deleted, saved again the ordinary way: the next open
/// still reads the footage out of the file, and an unpack writes it back
/// beside the project and leaves the file without it.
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
    comp.add_footage_layer(footage, false, None, None)
        .expect("placed");

    let layers = comp.get_layers().expect("layers");
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].get_name().expect("name"), "filed.mp4");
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
                .with_alpha(&path, format, mode);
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
