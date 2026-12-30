use std::io::Write;

use super::*;
use crate::api::addons::{addon_install, addon_list, addon_remove, BridgeAddonKind};
use crate::api::blender::{choose_blender, find_blender};
use crate::api::export::BridgeExportSpec;

const MANIFEST: &str = r#"{"format":2,"id":"blend-import","kind":"program","name":"Test","version":"5.2.6",
    "size":SIZE,"platforms":{"any":{"runs":"app/run","installed_bytes":77,"downloads":[
      {"url":"https://example.invalid/app.zip",
       "sha256":"0000000000000000000000000000000000000000000000000000000000000004",
       "size":SIZE,"unpack":"folder"}]}}}"#;

fn install(dir: &std::path::Path) {
    let packed = dir.join("app.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&packed).expect("a zip"));
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    zip.start_file("app/run", options).expect("an entry");
    zip.write_all(b"#!/bin/sh\n").expect("a program");
    zip.finish().expect("the zip");
    let size = std::fs::metadata(&packed).expect("the zip").len();
    addon_install(
        MANIFEST.replace("SIZE", &size.to_string()),
        vec![packed.to_string_lossy().into_owned()],
    )
    .expect("installed");
}

#[test]
fn a_blend_needs_its_addon_until_it_is_installed_and_again_once_it_is_removed() {
    let _queue = export_queue_test();
    let _serial = addons_serially();
    let root = tempfile::tempdir().expect("a folder");
    lumit_ml::store::with_dir(Some(root.path().join("addons")));
    choose_blender(String::new());
    if find_blender().is_some() {
        lumit_ml::store::with_dir(None);
        eprintln!("there is a converter on this machine, nothing checked");
        return;
    }

    let project = crate::api::state::LumitBridgeState::new_project(None).expect("a project");
    let comp = add_comp(&project, "Scene");
    let needed = |codec: &str| {
        comp.addon_needed(BridgeExportSpec {
            codec: codec.into(),
            ..Default::default()
        })
    };
    let picture = BridgeExportSpec::default().codec;
    assert_eq!(needed(&picture), None);
    let blend = root.path().join("cube.blend");
    std::fs::write(&blend, b"BLENDER-v502").expect("a file");
    let item = project
        .import_footage(blend.to_string_lossy().into_owned())
        .expect("imported");
    let id = item.id;
    comp.place_items(vec![ItemReference::Footage(item)], Default::default())
        .expect("placed");
    assert_eq!(comp.drawn_models().expect("the scene's"), [id]);
    let other = add_comp(&project, "Titles");
    assert!(other.drawn_models().expect("none").is_empty());
    let out = root.path().join("out.mp4").to_string_lossy().into_owned();
    let refused = || {
        let started = comp.start_export(BridgeExportSpec::default(), out.clone());
        let queued = comp.queue_export(BridgeExportSpec::default(), out.clone(), false);
        needed(&picture).as_deref() == Some("blend-import")
            && matches!(started, Err(BridgeError::AddonMissing))
            && matches!(queued, Err(BridgeError::AddonMissing))
    };
    assert!(refused());
    assert_eq!(needed("wav"), None, "a sound file has no picture");

    install(root.path());
    let row = addon_list().remove(0);
    assert_eq!(row.kind, BridgeAddonKind::Program);
    assert_eq!((row.size_bytes, row.task.as_str()), (77, "files"));
    if cfg!(unix) {
        let found = find_blender().expect("the addon's program");
        assert_eq!((found.version.as_str(), found.addon), ("5.2.6", true));
        assert_eq!(needed(&picture), None);
        let away = || {
            assert!(find_blender().is_none(), "never the copy being replaced");
            Ok(())
        };
        crate::api::blender::changing("blend-import", away).expect("changed");
        assert!(find_blender().is_some());
    }

    addon_remove("blend-import".into()).expect("removed");
    assert!(find_blender().is_none());
    assert!(refused());
    lumit_ml::store::with_dir(None);
}
