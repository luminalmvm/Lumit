use super::*;
use lumit_core::model::{packed_file_id, EffectValue, FileParam, FootageItem, ProxyRef};

fn project_with(dir: &Path, name: &str, bytes: &[u8]) -> (Document, Uuid, PathBuf) {
    let file = dir.join("footage").join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, bytes).unwrap();
    let id = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id,
        name: name.into(),
        extra: serde_json::Map::new(),
        colour_space: None,
        media: MediaRef {
            relative_path: format!("footage/{name}"),
            absolute_path: file.to_string_lossy().into_owned(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        source_layer: None,
        interpretation: Default::default(),
    }));
    (doc, id, file)
}

fn source(item: Uuid, file: &Path) -> PackSource {
    PackSource {
        item,
        files: vec![file.to_path_buf()],
    }
}

fn file_ref(dir: &Path, relative: &str, bytes: &[u8]) -> MediaRef {
    let file = dir.join(relative);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, bytes).unwrap();
    MediaRef {
        relative_path: relative.into(),
        absolute_path: file.to_string_lossy().into_owned(),
        fingerprint: None,
        extra: serde_json::Map::new(),
    }
}

#[test]
fn packed_footage_outlives_its_original() {
    let dir = tempfile::tempdir().unwrap();
    let bytes: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
    let (mut doc, id, _) = project_with(dir.path(), "clip.mov", &bytes);
    let (proxy_id, config_id) = (packed_id(id), packed_id(doc.id));
    doc.proxies.insert(
        id,
        ProxyRef {
            media: file_ref(dir.path(), "footage/clip_proxy.mov", b"small picture"),
            enabled: true,
            extra: serde_json::Map::new(),
        },
    );
    doc.colour.config = Some(file_ref(dir.path(), "ocio/config.ocio", b"a config"));
    file_ref(dir.path(), "ocio/luts/grade.cube", b"a table");
    let look = file_ref(dir.path(), "looks/look.cube", b"a look").absolute_path;
    let mut lut = lumit_core::fx::builtins::instantiate("lut").unwrap();
    let look_id = packed_file_id(lut.id, "file", 0);
    let slot = lut.params.iter_mut().find(|p| p.id == "file").unwrap();
    slot.value = EffectValue::File(FileParam::single(look.clone()));
    let stress = crate::fixtures::stress_document(&crate::fixtures::StressParams::TINY);
    let comp = stress.items.into_iter().find_map(|item| match item {
        ProjectItem::Composition(comp) => Some(comp),
        _ => None,
    });
    let mut comp = std::sync::Arc::unwrap_or_clone(comp.unwrap());
    comp.layers[0].effects.push(lut);
    doc.items.push(ProjectItem::Composition(comp.into()));
    let offered = |doc: &Document| {
        let at = |id| PathBuf::from(doc.packed_path(id).unwrap());
        let table = at(config_id).with_file_name("luts").join("grade.cube");
        vec![
            source(id, &at(id)),
            source(proxy_id, &at(proxy_id)),
            source(look_id, &at(look_id)),
            PackSource {
                item: config_id,
                files: vec![at(config_id), table],
            },
        ]
    };
    let lum = dir.path().join("scene.lum");

    let first = save_packed(&doc, &lum, None, &offered(&doc), &mut |_, _| true).unwrap();
    assert_eq!(first.files, 5);
    fs::remove_dir_all(dir.path().join("footage")).unwrap();
    fs::remove_dir_all(dir.path().join("ocio")).unwrap();
    fs::remove_dir_all(dir.path().join("looks")).unwrap();

    let (mut opened, _) = crate::open(&lum).unwrap();
    let cache = dir.path().join("cache");
    let restored = restore_packed(
        &mut opened,
        std::slice::from_ref(&lum),
        dir.path(),
        &cache,
        &mut |_, _| true,
    )
    .unwrap();
    assert_eq!(restored, (4, Vec::new()));
    let ProjectItem::Footage(f) = opened.item(id).unwrap() else {
        panic!("the footage item");
    };
    let copy = PathBuf::from(&f.media.absolute_path);
    assert_eq!(fs::read(&copy).unwrap(), bytes);
    assert!(Path::new(opened.packed_path(look_id).unwrap()).starts_with(&cache));
    let mut written = opened.clone();
    keep_original_paths(&mut written, &cache);
    assert_eq!(written.packed_path(look_id), Some(look.as_str()));

    let (mut copied, twin) = (opened.clone(), Uuid::now_v7());
    let mut item = f.clone();
    item.id = twin;
    copied.items.push(ProjectItem::Footage(item));
    let pasted = Uuid::now_v7();
    for item in &mut copied.items {
        if let ProjectItem::Composition(comp) = item {
            let effects = std::sync::Arc::make_mut(comp).effects_mut();
            effects
                .filter(|e| e.effect.match_name == "lut")
                .for_each(|e| e.id = pasted);
        }
    }
    let pasted = packed_file_id(pasted, "file", 0);
    let mut from_clipboard = look.clone();
    read_copies(&opened, &cache, std::iter::once(&mut from_clipboard));
    assert_eq!(Some(from_clipboard.as_str()), opened.packed_path(look_id));
    pack_duplicates(&mut copied, &cache);
    let sent = dir.path().join("sent.lum");
    let saved = save_packed(&copied, &sent, Some(&lum), &[], &mut |_, _| true).unwrap();
    assert_eq!(saved.files, 5);
    assert_eq!(saved.packed[&twin].entry, saved.packed[&id].entry);
    assert_eq!(saved.packed[&pasted].original.as_ref(), Some(&look));

    let again = save_packed(&opened, &lum, Some(&lum), &offered(&opened), &mut |_, _| {
        true
    })
    .unwrap();
    assert_eq!(again.packed.len(), 4);
    fs::remove_dir_all(&cache).unwrap();
    let (mut reopened, _) = crate::open(&lum).unwrap();
    restore_packed(
        &mut reopened,
        std::slice::from_ref(&lum),
        dir.path(),
        &cache,
        &mut |_, _| true,
    )
    .unwrap();
    let ProjectItem::Footage(f) = reopened.item(id).unwrap() else {
        panic!("the footage item");
    };
    assert_eq!(fs::read(&f.media.absolute_path).unwrap(), bytes);
    let proxy = &reopened.packed_ref(proxy_id).unwrap().absolute_path;
    assert_eq!(fs::read(proxy).unwrap(), b"small picture");
    let config = Path::new(&reopened.packed_ref(config_id).unwrap().absolute_path);
    assert_eq!(fs::read(config).unwrap(), b"a config");
    let table = config.with_file_name("luts").join("grade.cube");
    assert_eq!(fs::read(table).unwrap(), b"a table");
    let look = reopened.packed_path(look_id).unwrap();
    assert_eq!(fs::read(look).unwrap(), b"a look");

    let unpacked = unpack(&reopened, &[lum], dir.path(), &cache, &mut |_, _| true).unwrap();
    assert!(unpacked.kept.is_empty());
    let moved: HashMap<Uuid, MediaRef> = unpacked.moved.into_iter().collect();
    assert_eq!(moved[&id].relative_path, "media/clip.mov");
    assert_eq!(moved[&proxy_id].relative_path, "media/clip_proxy.mov");
    assert_eq!(moved[&config_id].relative_path, "media/config/config.ocio");
    assert_eq!(moved[&look_id].relative_path, "media/look.cube");
    let media = dir.path().join("media");
    assert_eq!(fs::read(media.join("clip.mov")).unwrap(), bytes);
    assert_eq!(
        fs::read(media.join("config/luts/grade.cube")).unwrap(),
        b"a table"
    );
    let elsewhere = dir.path().join("elsewhere");
    let unpacked = unpack(&reopened, &[], &elsewhere, &cache, &mut |_, _| true).unwrap();
    assert!(unpacked.kept.is_empty());
    assert_eq!(
        fs::read(elsewhere.join("media/config/luts/grade.cube")).unwrap(),
        b"a table"
    );

    let root = dir.path().join("packed");
    let [held, old, unmarked, other] = [(); 4].map(|()| Uuid::now_v7());
    let folder = |id: Uuid| root.join(id.to_string());
    let holding = hold_read_out(&root, held, true).unwrap();
    drop(hold_read_out(&root, old, true));
    fs::create_dir_all(folder(unmarked)).unwrap();
    let long_ago = SystemTime::now() - IDLE - Duration::from_secs(60);
    let marker = File::options().write(true).open(folder(old).join(IN_USE));
    marker.unwrap().set_modified(long_ago).unwrap();
    holding.set_modified(long_ago).unwrap();
    drop(hold_read_out(&root, other, true));
    assert!(folder(held).is_dir() && !folder(old).exists());
    drop(holding);
    drop(hold_read_out(&root, old, false));
    assert!(!folder(held).exists());
    assert!(folder(unmarked).is_dir() && folder(other).is_dir());
}

#[test]
fn a_cancelled_pack_leaves_the_project_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = vec![7u8; CHUNK * 3];
    let (doc, id, original) = project_with(dir.path(), "clip.mov", &bytes);
    let lum = dir.path().join("scene.lum");
    crate::save(&doc, &lum).unwrap();
    let before = fs::read(&lum).unwrap();

    let stopped = save_packed(
        &doc,
        &lum,
        Some(&lum),
        &[source(id, &original)],
        &mut |done, _| done < CHUNK as u64 * 2,
    );
    assert!(matches!(stopped, Err(ProjectError::Cancelled)));
    assert_eq!(fs::read(&lum).unwrap(), before);
    let left: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| n.to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(left.is_empty(), "no half-written file is left behind");
}

#[test]
fn an_entry_that_points_outside_is_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let (mut doc, id, original) = project_with(dir.path(), "clip.mov", b"picture");
    let fingerprint = fingerprint_path(&original).unwrap();
    fs::remove_file(&original).unwrap();
    doc.packed.insert(
        id,
        PackedMedia {
            entry: "media/../../escaped.mov".into(),
            fingerprint: fingerprint.clone(),
            original: None,
            extra: serde_json::Map::new(),
        },
    );
    let lum = dir.path().join("crafted.lum");
    let mut zip = ZipWriter::new(File::create(&lum).unwrap());
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("media/../../escaped.mov", stored).unwrap();
    zip.write_all(b"picture").unwrap();
    zip.finish().unwrap();

    let cache = dir.path().join("a").join("b").join("cache");
    let restored = restore_packed(&mut doc, &[lum], dir.path(), &cache, &mut |_, _| true).unwrap();
    assert_eq!(restored.0, 0);
    assert!(!dir.path().join("a").join("escaped.mov").exists());
    assert!(!dir.path().join("a").join("b").join("escaped.mov").exists());

    let lum = dir.path().join("listed.lum");
    let mut zip = ZipWriter::new(File::create(&lum).unwrap());
    zip.start_file("media/held/other.mov", stored).unwrap();
    zip.write_all(b"another picture").unwrap();
    zip.finish().unwrap();
    for (folder, stays) in [("gone", false), ("held", true)] {
        let entry = PackedMedia {
            entry: format!("media/{folder}/clip.mov"),
            fingerprint: fingerprint.clone(),
            original: None,
            extra: serde_json::Map::new(),
        };
        doc.packed.insert(id, entry);
        let archive = std::slice::from_ref(&lum);
        let (_, unplaced) =
            restore_packed(&mut doc, archive, dir.path(), &cache, &mut |_, _| true).unwrap();
        assert_eq!(doc.packed.contains_key(&id), stays, "{folder}");
        assert_eq!(unplaced == [id], stays, "{folder}");
    }
}

#[test]
fn a_look_on_a_grade_group_or_a_stored_version_is_packed() {
    use lumit_core::grade::{groups::GradeGroup, versions::*};
    let dir = tempfile::tempdir().unwrap();
    let look = |name: &str| {
        let mut lut = lumit_core::fx::builtins::instantiate("lut").unwrap();
        let slot = lut.params.iter_mut().find(|p| p.id == "file").unwrap();
        let path = file_ref(dir.path(), name, name.as_bytes()).absolute_path;
        slot.value = EffectValue::File(FileParam::single(path));
        lut
    };
    let mut doc = crate::fixtures::stress_document(&crate::fixtures::StressParams::TINY);
    let comp = doc.items.iter_mut().find_map(|item| match item {
        ProjectItem::Composition(comp) => Some(std::sync::Arc::make_mut(comp)),
        _ => None,
    });
    comp.unwrap().layers[0].grade_versions = Some(GradeVersions {
        live: Uuid::now_v7(),
        versions: vec![GradeVersion {
            id: Uuid::now_v7(),
            name: "Version 2".into(),
            effects: vec![look("version.cube")],
            places: Vec::new(),
        }],
    });
    doc.grade_groups.push(GradeGroup {
        id: Uuid::now_v7(),
        name: "Night".into(),
        pre: vec![look("pre.cube")],
        post: vec![look("post.cube")],
        shared: false,
    });
    let files: Vec<PackSource> = (doc.effect_files())
        .map(|(id, path)| source(id, Path::new(path)))
        .collect();
    let lum = dir.path().join("scene.lum");
    let saved = save_packed(&doc, &lum, None, &files, &mut |_, _| true).unwrap();
    assert_eq!((saved.files, saved.packed.len()), (3, 3));
    for id in saved.packed.keys() {
        assert!(doc.packed_path_mut(*id).is_some());
    }
}

#[test]
fn two_runs_that_open_on_the_same_frame_unpack_apart() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Document::new();
    let mut offered = Vec::new();
    for take in ["take_a", "take_b"] {
        let name = |n: u32| format!("{take}/shot_000{n}.png");
        let (one, id, first) = project_with(dir.path(), &name(1), b"slate");
        doc.items.extend(one.items);
        let second = dir.path().join("footage").join(name(2));
        fs::write(&second, take).unwrap();
        offered.push(PackSource {
            item: id,
            files: vec![first, second],
        });
    }
    let lum = dir.path().join("edit.lum");
    let saved = save_packed(&doc, &lum, None, &offered, &mut |_, _| true).unwrap();
    doc.packed = saved.packed;
    fs::remove_dir_all(dir.path().join("footage")).unwrap();
    let cache = dir.path().join("cache");
    let unpacked = unpack(&doc, &[lum], dir.path(), &cache, &mut |_, _| true).unwrap();
    assert_eq!(unpacked.moved.len(), 2);
    for (id, media) in unpacked.moved {
        let take = if id == offered[0].item {
            "take_a"
        } else {
            "take_b"
        };
        let second = Path::new(&media.absolute_path).with_file_name("shot_0002.png");
        assert_eq!(fs::read(second).unwrap(), take.as_bytes());
    }
}
