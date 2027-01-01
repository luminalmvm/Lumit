use super::*;
use lumit_core::model::MediaRef;

#[test]
fn a_save_keeps_the_footage_the_project_packs() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let clip = dir.path().join("footage").join("clip.mov");
    std::fs::create_dir_all(clip.parent().ok_or("footage folder")?)?;
    std::fs::write(&clip, vec![7u8; 100_000])?;
    let source = Headless::new_project();
    lumit_script::dispatch(
        &source,
        "comp.new",
        serde_json::json!({ "name": "Removed" }),
    )?;
    let private = source.active_comp().ok_or("missing artwork")?;
    let mut doc = source.store.snapshot().as_ref().clone();
    doc.comp_mut(private)
        .ok_or("missing artwork")?
        .extra
        .insert(lumit_core::sequence::ownership::ARTWORK.into(), true.into());
    let id = Uuid::now_v7();
    doc.items.push(ProjectItem::Footage(FootageItem {
        id,
        name: "clip.mov".into(),
        media: MediaRef {
            relative_path: "footage/clip.mov".into(),
            absolute_path: clip.to_string_lossy().into_owned(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        sequence: None,
        extra: serde_json::Map::new(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let lum = dir.path().join("scene.lum");
    let source = lumit_project::pack::PackSource {
        item: id,
        files: vec![clip.clone()],
    };
    lumit_project::pack::save_packed(&doc, &lum, None, &[source], &mut |_, _| true)?;
    std::fs::remove_dir_all(dir.path().join("footage"))?;

    let (host, missing) = Headless::open(&lum)?;
    assert!(missing.is_empty(), "{missing:?}");
    lumit_script::dispatch(&host, "comp.new", serde_json::json!({ "name": "Added" }))?;
    host.save(None)?;

    let autosave = lumit_project::autosave(&host.store.snapshot(), &lum, 2)?;
    let (recovered, missing) = Headless::open(&autosave)?;
    assert!(missing.is_empty());
    let rescued = recovered.save(Some(&dir.path().join("rescued.lum")))?;
    assert!(lumit_project::open(&rescued)?.0.packed.contains_key(&id));

    let moved = dir.path().join("moved.lum");
    host.save(Some(&moved))?;
    std::fs::remove_file(&lum)?;
    host.save(None)?;

    let (mut saved, _) = lumit_project::open(&moved)?;
    assert!(saved.items.iter().any(|item| match item {
        ProjectItem::Composition(c) => c.name == "Added",
        _ => false,
    }));
    assert!(saved.packed.contains_key(&id));
    assert!(host.store.snapshot().comp(private).is_some());
    let only = host.active_comp().ok_or("one visible composition")?;
    assert_eq!(host.find_comp(None)?.0, only);
    assert!(host.find_comp(Some("Removed")).is_err());
    assert_eq!(host.comps().len(), 1);
    let describe = |key| lumit_script::dispatch(&host, key, serde_json::json!({}));
    assert_eq!(describe("project.info")?["comps"], 1);
    assert_eq!(describe("comp.list")?["comps"][0]["id"], only.to_string());
    assert!(describe("item.list")?["items"]
        .as_array()
        .is_some_and(|items| items.iter().all(|i| i["id"] != private.to_string())));
    assert!(saved.comp(private).is_none());
    let out = dir.path().join("read-out");
    let restored = lumit_project::pack::restore_packed(
        &mut saved,
        std::slice::from_ref(&moved),
        dir.path(),
        &out,
        &mut |_, _| true,
    )?;
    assert_eq!(restored, (1, Vec::new()));
    Ok(())
}

#[test]
fn a_frame_is_a_png_of_the_size_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let host = Headless::new_project();
    let args = serde_json::json!({ "name": "Shot", "width": 64, "height": 32 });
    let made = lumit_script::dispatch(&host, "comp.new", args).unwrap();
    let comp = Uuid::try_parse(made["id"].as_str().unwrap()).unwrap();
    let solid = serde_json::json!({
        "comp": "Shot", "kind": "solid", "colour": [1.0, 0.5, 0.0], "width": 21, "height": 13
    });
    lumit_script::dispatch(&host, "layer.add", solid).unwrap();
    if crate::render::thumbnail(&host.store.snapshot(), comp, 0, 1.0).is_none() {
        eprintln!("no graphics adapter; skipping");
        return;
    }
    let out = dir.path().join("shot.png");
    let args = serde_json::json!({ "comp": "Shot", "scale": 0.5, "out": out });
    let answer = lumit_script::dispatch(&host, "comp.frame", args.clone()).unwrap();
    assert_eq!(
        (answer["width"].as_u64(), answer["height"].as_u64()),
        (Some(32), Some(16))
    );
    let bytes = std::io::Cursor::new(std::fs::read(&out).unwrap());
    let png = png::Decoder::new(bytes).read_info().unwrap();
    assert_eq!((png.info().width, png.info().height), (32, 16));
    assert!(lumit_script::dispatch(&host, "comp.frame", args.clone()).is_err());
    let first = std::fs::read(&out).unwrap();
    let mut over = args;
    over["overwrite"] = true.into();
    lumit_script::dispatch(&host, "comp.frame", over).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), first);
}

#[test]
fn a_frame_waits_for_the_stabilise_it_shows() {
    use lumit_render::{stabilise::progress, track::Progress};
    let dir = tempfile::tempdir().unwrap();
    let host = Headless::new_project();
    let run = |name: &str, args| lumit_script::dispatch(&host, name, args).unwrap();
    for name in ["Inner", "Shot"] {
        let args = serde_json::json!({ "name": name, "width": 64, "height": 32, "duration": 240 });
        run("comp.new", args);
    }
    let solid = serde_json::json!({ "comp": "Inner", "kind": "solid", "colour": [1.0, 0.5, 0.0] });
    run("layer.add", solid);
    let inner = serde_json::json!({ "comp": "Shot", "kind": "precomp", "item": "Inner" });
    let layer = run("layer.add", inner);
    let args = serde_json::json!({ "comp": "Shot", "layer": layer["id"], "effect": "stabilise" });
    let added = run("effect.add", args);
    let effect = Uuid::try_parse(added["id"].as_str().unwrap()).unwrap();
    let out = dir.path().join("shot.png");
    let args = serde_json::json!({ "comp": "Shot", "out": out });
    if lumit_script::dispatch(&host, "comp.frame", args).is_err() {
        eprintln!("no graphics adapter; skipping");
        return;
    }
    assert!(matches!(
        progress(effect),
        Some(Progress::Done | Progress::Failed(_))
    ));
}

#[test]
#[cfg(feature = "media")]
fn footage_sizes_the_precomp_it_leaves_and_is_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("wide.png");
    let mut png = png::Encoder::new(std::fs::File::create(&file).unwrap(), 300, 200);
    png.set_color(png::ColorType::Rgb);
    let mut png = png.write_header().unwrap();
    png.write_image_data(&[200; 300 * 200 * 3]).unwrap();
    png.finish().unwrap();
    let host = Headless::new_project();
    let run = |name: &str, args| lumit_script::dispatch(&host, name, args).unwrap();
    let made = run("footage.import", serde_json::json!({ "paths": [file] }));
    let item = &made["items"][0]["id"];
    run(
        "comp.new",
        serde_json::json!({ "name": "Shot", "width": 64, "height": 32 }),
    );
    let layer = run(
        "layer.add",
        serde_json::json!({ "comp": "Shot", "kind": "footage", "item": item }),
    );
    let was = std::fs::read(&file).unwrap();
    let over = serde_json::json!({ "comp": "Shot", "out": file, "overwrite": true });
    assert!(lumit_script::dispatch(&host, "comp.frame", over).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), was);
    let inner = run(
        "comp.precompose",
        serde_json::json!({ "comp": "Shot", "layers": [layer["id"]], "leave_attributes": true }),
    );
    let size = (&inner["comp"]["width"], &inner["comp"]["height"]);
    assert_eq!((size.0.as_u64(), size.1.as_u64()), (Some(300), Some(200)));
}

#[test]
fn a_part_matte_follows_the_copy_a_precompose_makes() {
    use lumit_core::model::EffectValue;
    let host = Headless::new_project();
    let run = |name: &str, args| lumit_script::dispatch(&host, name, args).unwrap();
    let made = run("comp.new", serde_json::json!({ "name": "Shot" }));
    let id = |v: &serde_json::Value| Uuid::try_parse(v["id"].as_str().unwrap()).unwrap();
    let comp = id(&made);
    let solid = serde_json::json!({ "comp": "Shot", "kind": "solid" });
    let (read, matte) = (
        id(&run("layer.add", solid.clone())),
        id(&run("layer.add", solid)),
    );
    let number = |id: Uuid| lumit_scene::parts::layer_number(id.as_bytes()).to_string();
    let mut e = lumit_core::fx::builtins::instantiate("part_matte").unwrap();
    for p in &mut e.params {
        match p.id.as_str() {
            "source" => p.value = EffectValue::Layer(Some(read)),
            "parts" => p.value = EffectValue::Text(number(read)),
            _ => {}
        }
    }
    let effects = vec![e];
    let op = lumit_core::ops::Op::SetLayerEffects {
        comp,
        layer: matte,
        effects,
    };
    host.store.commit(op).unwrap();
    run(
        "comp.precompose",
        serde_json::json!({ "comp": "Shot", "layers": [read] }),
    );
    let doc = host.store.snapshot();
    let mut layers = doc.comp(comp).unwrap().layers.iter();
    let e = &layers.find(|l| l.id == matte).unwrap().effects[0];
    let copy = e.layer_ref("source").unwrap();
    assert_ne!(copy, read);
    assert_eq!(e.text("parts"), Some(number(copy).as_str()));
}

#[test]
fn rendering_without_a_window_reports_the_computer_and_never_substitutes_a_local_file() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("scene.lum");
    std::fs::write(dir.path().join("shot.mov"), b"another shot").unwrap();
    let mut doc = Document::new();
    let id = Uuid::now_v7();
    let file = r"\\absent.invalid\media\shot.mov";
    doc.items.push(ProjectItem::Footage(
        serde_json::from_value(serde_json::json!({
            "id": id, "name": "shot.mov", "media": { "relative_path": file }
        }))
        .unwrap(),
    ));
    lumit_project::save(&doc, &project).unwrap();
    let (host, missing) = Headless::open(&project).unwrap();
    assert!(missing.iter().any(|name| name == file), "{missing:?}");
    let opened = host.store.snapshot();
    let media = opened.packed_ref(id).unwrap();
    assert!(media.on_disk().is_empty());
    assert!(media.absolute_path.is_empty());
    assert_eq!(media.relative_path, file);
}

#[cfg(windows)]
#[test]
fn rendering_without_a_window_names_the_tables_a_config_keeps_on_another_computer() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("scene.lum");
    let config = "ocio_profile_version: 1
colorspaces:
  - !<ColorSpace>
    name: film
    to_reference: !<FileTransform> {src: '//absent.invalid/luts/film.cube'}
";
    std::fs::write(dir.path().join("config.ocio"), config).unwrap();
    let mut doc = Document::new();
    let media = serde_json::json!({ "relative_path": "config.ocio" });
    doc.colour.config = Some(serde_json::from_value(media).unwrap());
    lumit_project::save(&doc, &project).unwrap();
    let (_, missing) = Headless::open(&project).unwrap();
    assert_eq!(missing, ["//absent.invalid/luts/film.cube"]);
}

#[test]
fn a_typed_path_is_known_and_one_from_the_project_or_a_script_is_not() {
    use crate::cli::{parse, remember_typed};
    use lumit_core::connections::allowed;
    let typed = |line: &str| {
        let args = line.split(' ').map(std::ffi::OsString::from);
        remember_typed(&parse(args.collect()).unwrap());
    };
    for line in [
        r"export a.lum --out \\typed.invalid\s\a.mp4",
        r"export a.lum --data \\typed.invalid\s\a.csv",
        r"export a.lum --spec \\typed.invalid\s\a.json",
        r"export \\typed.invalid\s\a.lum",
        r"pack a.lum --out \\typed.invalid\s\a.lum",
        r"run \\typed.invalid\s\a.js",
        r"run a.js --project \\typed.invalid\s\a.lum",
        r"run a.js --save-as \\typed.invalid\s\a.lum",
        r"run a.js --arg file=\\typed.invalid\s\a.mov",
        r"mcp --project \\typed.invalid\s\a.lum",
    ] {
        typed(line);
        assert!(allowed(r"\\typed.invalid\s"), "{line}");
        lumit_project::connections::forget("typed.invalid").unwrap();
    }

    let host = Headless::new_project();
    for args in [
        serde_json::json!({ "paths": [r"\\asked.invalid\s\a.mov"] }),
        serde_json::json!({ "path": r"\\asked.invalid\s\a.lum" }),
    ] {
        for command in ["footage.import", "project.pack", "project.save"] {
            assert!(lumit_script::dispatch(&host, command, args.clone()).is_err());
        }
    }
    assert!(!allowed(r"\\asked.invalid\s"));
}

#[test]
fn a_frame_already_made_is_used_until_it_changes() {
    use crate::render::{held_still, quality_for, with_ready};

    let host = Headless::new_project();
    let args = serde_json::json!({ "name": "Shot", "width": 64, "height": 32 });
    let made = lumit_script::dispatch(&host, "comp.new", args).unwrap();
    let comp = Uuid::try_parse(made["id"].as_str().unwrap()).unwrap();
    let doc = host.store.snapshot();
    let quality = quality_for(1.0);
    let Some(key) = with_ready(|r| r.frame_key(&doc, comp, 3, quality)).flatten() else {
        eprintln!("no graphics adapter; skipping");
        return;
    };
    let _guard = crate::framecache::test_guard();
    assert_eq!(held_still(&doc, comp, 3, 16), None);
    let at = lumit_render::headless::FrameProvenance {
        comp,
        frame: 3,
        scale_q: 1000,
        quality,
    };
    let pink = [255, 0, 255, 255].repeat(64 * 32);
    crate::framecache::put_rendered(key, at, 64, 32, &pink);
    let (width, height, rgba) = held_still(&doc, comp, 3, 16).unwrap();
    assert_eq!((width, height), (16, 8));
    assert_eq!(rgba, [255, 0, 255, 255].repeat(16 * 8));
    assert_eq!(held_still(&doc, comp, 4, 16), None);

    let solid = serde_json::json!({
        "comp": "Shot", "kind": "solid", "colour": [1.0, 0.5, 0.0], "width": 21, "height": 13
    });
    lumit_script::dispatch(&host, "layer.add", solid).unwrap();
    assert_eq!(held_still(&host.store.snapshot(), comp, 3, 16), None);
}
