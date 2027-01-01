use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::api::export::{export_poll, BridgeExportSpec, BridgeExportState};
use crate::api::state::BridgeOpened;
use lumit_core::connections::allowed;
use lumit_core::model::{Document, EffectValue, FileParam, LayerKind, ProxyRef};
use lumit_core::template::{author, data::Table, feed, ControlKind, Target, Template};
use lumit_media::{index::tests_support::fixture, sequence::MediaSource};
use lumit_project::connections::{forget, picked};
use serde_json::json;

mod route_tests;

const CHILD: &str = "LUMIT_WAITING_FILES";
const LOG: &str = "LUMIT_TOUCHED";
const AWAY: &str = r"\\host.invalid\media";
const MODEL_FOLDER: &str = r"\\.\C:\folder";

const FOOTAGE: [&str; 16] = [
    "guarded-clip.mp4",
    "guarded-run.0001.png",
    "guarded-sound.wav",
    "guarded-art.psd",
    "guarded-art.ai",
    "guarded-model.gltf",
    route_tests::MODELS_READ[0],
    route_tests::MODELS_READ[1],
    route_tests::MODELS_READ[2],
    route_tests::MODELS_READ[3],
    route_tests::MODELS_READ[4],
    "guarded-smoke.vdb",
    MODELS[0],
    MODELS[1],
    MODELS[2],
    MODELS[3],
];
const MODELS: [&str; 4] = [
    "guarded-scene.blend",
    "guarded-shape.abc",
    OLD,
    "guarded-worn.fbx",
];
const OLD: &str = "guarded-stored.stl";
const EFFECTS: [(&str, &str); 5] = [
    ("lut", "guarded-look.cube"),
    ("ocio_file", "guarded-grade.cdl"),
    ("lens_flare", "guarded-flare.lens"),
    ("depth", "guarded-depth"),
    ("remove_background", "guarded-mattes"),
];
const PROXY: &str = "guarded-proxy.mp4";
const COLOUR: &str = "guarded-show.ocio";
const TEXTURE: &str = "guarded-texture.png";
const ROWS: &str = "guarded-rows.csv";
const CELL: &str = "guarded-cell.png";

#[test]
fn nothing_looks_for_a_file_that_is_still_waiting() {
    if std::env::var_os(CHILD).is_some() {
        return check();
    }
    if lumit_gpu::GpuContext::headless().is_err() {
        return lumit_gpu::no_adapter();
    }
    let dir = tempfile::tempdir().unwrap();
    let (source, library) = (dir.path().join("touches.c"), dir.path().join("touches.so"));
    std::fs::write(&source, include_str!("touches.c")).unwrap();
    let built = Command::new("cc")
        .args(["-shared", "-fPIC", "-w", "-o"])
        .args([&library, &source])
        .arg("-ldl")
        .status()
        .unwrap();
    assert!(built.success());
    let name = std::thread::current().name().unwrap().to_owned();
    let preload = if cfg!(target_os = "macos") {
        "DYLD_INSERT_LIBRARIES"
    } else {
        "LD_PRELOAD"
    };
    let done = Command::new(std::env::current_exe().unwrap())
        .args([&name, "--exact", "--test-threads=1", "--nocapture"])
        .current_dir(dir.path())
        .env(CHILD, "1")
        .env(LOG, dir.path().join("touched.txt"))
        .env("LUMIT_USER_DIRS", dir.path().join("settings"))
        .env(preload, &library)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    let error = String::from_utf8_lossy(&done.stderr);
    assert!(
        done.status.success() && said.contains("1 passed"),
        "{said}\n{error}"
    );
}

struct Seen(usize);

impl Seen {
    fn next(&mut self) -> Vec<String> {
        let log = std::fs::read_to_string(std::env::var_os(LOG).unwrap()).unwrap_or_default();
        let lines: Vec<_> = log.lines().skip(self.0).map(str::to_owned).collect();
        self.0 += lines.len();
        lines
    }
}

fn check() {
    let folder = std::env::current_dir().unwrap();
    let near = folder.join("near");
    write_files(&near);
    let started = folder.join("started.txt");
    let blender = stand_in(&folder, &started);
    crate::api::blender::choose_blender(blender);
    let mut seen = Seen(0);
    seen.next();
    let _ = std::fs::metadata(format!(r"{AWAY}\guarded"));
    assert_eq!(seen.next(), [format!(r"{AWAY}\guarded")]);

    let near = |name: &str| near.join(name).to_string_lossy().into_owned();
    let model = PathBuf::from(near("guarded-model.gltf"));
    let missing = run(&folder.join("one"), &near, &model, true);
    let none = std::fs::read_to_string(&started).unwrap_or_default();
    assert_eq!(none, "");
    left_out(&missing);
    let touched = seen.next();
    for name in FOOTAGE
        .into_iter()
        .chain(EFFECTS[..3].iter().map(|(_, name)| *name))
        .chain([PROXY, COLOUR, TEXTURE, ROWS, CELL])
    {
        assert!(touched.iter().any(|path| path.ends_with(name)), "{name}");
    }

    let away = |name: &str| format!(r"{AWAY}\{name}");
    let model = Path::new(MODEL_FOLDER).join("model.gltf");
    left_out(&run(&folder.join("two"), &away, &model, false));
    let elsewhere = away("guarded.lum");
    std::fs::copy(folder.join("two/scene.lum"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, folder.join("link.lum")).unwrap();
    let mut asked = seen.next();
    asked.retain(|path| *path != elsewhere);
    let linked = LumitBridgeState::open_project("link.lum", None, None, None).unwrap();
    let followed = !matches!(linked, BridgeOpened::NotOpened);
    asked.extend(seen.next());

    let clip = clip(&folder);
    let queued = away("guarded-queued.mp4");
    std::fs::copy(&clip, &queued).unwrap();
    picked([queued.as_str()]);
    for file in [clip.to_str().unwrap(), &queued] {
        proxy(file, &folder).unwrap();
    }
    forget("host.invalid").unwrap();
    seen.next();
    wait_for_proxies();
    asked.extend(seen.next());
    let _ = proxy(&queued, &folder);
    wait_for_proxies();
    asked.extend(seen.next());
    asked.retain(|path| path.contains(r"\\host.invalid"));
    asked.sort();
    asked.dedup();
    assert!(asked.is_empty(), "{asked:#?}");
    assert!(!followed);
    let mut asked = route_tests::kept_exports(&folder, &mut seen);
    asked.retain(|path| path.contains(r"\\host.invalid"));
    assert!(asked.is_empty(), "{asked:#?}");
    chosen_folders();
    assert!(!started.exists());
    conversions(&folder, &started);
}

fn left_out(missing: &[String]) {
    for name in MODELS {
        assert!(missing.iter().any(|file| file.ends_with(name)), "{name}");
    }
}

fn stand_in(folder: &Path, started: &Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let program = folder.join("blender");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = --version ] && echo 'Blender 5.0.0' && exit\n\
         for out; do case \"$out\" in *.blend|*.abc|*.stl|*.fbx) file=\"$out\";; esac; done\n\
         echo \"${{file##*/}}\" >> '{}'\nprintf glTF > \"$out\"\n",
        started.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
    program.to_string_lossy().into_owned()
}

fn conversions(folder: &Path, started: &Path) {
    let scene = folder.join("one/scene.lum");
    let near = |name: &str| {
        folder
            .join("near")
            .join(name)
            .to_string_lossy()
            .into_owned()
    };
    let both = MODELS.map(near);
    let mut seen = 0;
    let mut starts = || {
        let text = std::fs::read_to_string(started).unwrap_or_default();
        let new: Vec<_> = text.lines().skip(seen).map(str::to_owned).collect();
        seen += new.len();
        new
    };
    let read = |project: &ProjectReference| {
        for item in project.get_items().unwrap() {
            if let ItemReference::Footage(item) = item {
                let _ = item.get_model_missing();
            }
        }
    };
    let script = |path: &str| {
        let host = crate::cli::host::Headless::new_project();
        let _ = lumit_script::dispatch(&host, "blender.import", json!({ "path": path }));
    };
    let save = |text: &str| {
        std::fs::write(&both[0], text).unwrap();
        std::thread::sleep(Duration::from_millis(600));
    };

    let project = opened(&scene);
    assert_eq!(project.waiting_conversions().unwrap(), both);
    script(&both[0]);
    read(&project);
    assert_eq!(starts(), [""; 0]);
    project.convert_files(vec![both[0].clone()]);
    read(&project);
    assert_eq!(starts(), [MODELS[0]]);
    script(&both[0]);
    assert_eq!(starts(), [MODELS[0]]);

    save("saved again");
    read(&project);
    assert_eq!(starts(), [MODELS[0]]);
    project.close().unwrap();
    let project = opened(&scene);
    assert_eq!(project.waiting_conversions().unwrap(), both[1..]);
    project.close().unwrap();
    save("changed by somebody else");
    let project = opened(&scene);
    assert_eq!(project.waiting_conversions().unwrap(), both);
    std::fs::copy(
        folder.join("near").join(MODELS[0]),
        folder.join("named.blend"),
    )
    .unwrap();
    read(&project);
    assert_eq!(starts(), [""; 0]);

    crate::api::connections::picked_files(both.to_vec()).unwrap();
    assert_eq!(project.waiting_conversions().unwrap(), [""; 0]);
    read(&project);
    let mut converted = starts();
    converted.sort();
    assert_eq!(converted, MODELS);
    script(folder.join("named.blend").to_str().unwrap());
    assert_eq!(starts(), ["named.blend"]);
}

fn chosen_folders() {
    let (saved, cache) = (r"\\saved.invalid\exports", r"\\cache.invalid\lumit");
    let mut defaults = crate::export::defaults_get();
    defaults.folder = saved.into();
    crate::export::defaults_set(&defaults).unwrap();
    let start = || crate::api::connections::start_computers(vec![cache.into()]);
    start();
    assert!(allowed(saved) && allowed(cache));
    forget("saved.invalid").unwrap();
    start();
    assert!(!allowed(saved) && allowed(cache));
}

fn clip(folder: &Path) -> PathBuf {
    fixture(folder).expect("FFmpeg made no clip")
}

fn worked<T, E: std::fmt::Debug>(near: bool, done: Result<T, E>) {
    if let (true, Err(error)) = (near, done) {
        panic!("{error:?}");
    }
}

fn proxy(file: &str, folder: &Path) -> Result<(), String> {
    let dest = folder.join(format!("{}.mov", Uuid::now_v7()));
    let source = MediaSource::file(PathBuf::from(file));
    crate::proxy::start(Uuid::now_v7(), Uuid::now_v7(), source, dest)
}

fn wait_for_proxies() {
    let begun = Instant::now();
    while matches!(crate::proxy::poll(), crate::proxy::State::Running { .. }) {
        assert!(begun.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn write_files(near: &Path) {
    std::fs::create_dir_all(near).unwrap();
    std::fs::create_dir_all(MODEL_FOLDER).unwrap();
    let mut picture = Vec::new();
    let mut png = png::Encoder::new(&mut picture, 4, 4);
    png.set_color(png::ColorType::Rgb);
    let mut png = png.write_header().unwrap();
    png.write_image_data(&[90; 4 * 4 * 3]).unwrap();
    png.finish().unwrap();
    for name in [
        "guarded-run.0001.png",
        "guarded-run.0002.png",
        TEXTURE,
        CELL,
    ] {
        std::fs::write(near.join(name), &picture).unwrap();
    }
    let clip = clip(near);
    for name in ["guarded-clip.mp4", PROXY] {
        std::fs::copy(&clip, near.join(name)).unwrap();
    }
    for name in FOOTAGE
        .into_iter()
        .chain(EFFECTS[..3].iter().map(|(_, name)| *name))
        .chain([PROXY, COLOUR])
    {
        let file = near.join(name);
        if !file.exists() {
            std::fs::write(file, name).unwrap();
        }
    }
    let mut worn = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    worn.extend(7400_u32.to_le_bytes());
    std::fs::write(near.join(MODELS[3]), worn).unwrap();
    std::fs::write(near.join(OLD), "solid a\nendsolid a\n").unwrap();
    route_tests::write_models(near);
    std::fs::write(near.join(ROWS), format!("Logo\n{CELL}\n")).unwrap();
    std::fs::write(near.join("guarded-model.gltf"), gltf(TEXTURE)).unwrap();
    let up = format!(r"..\..\UNC\host.invalid\media\{TEXTURE}");
    std::fs::write(Path::new(MODEL_FOLDER).join("model.gltf"), gltf(&up)).unwrap();
}

fn gltf(texture: &str) -> String {
    json!({
        "asset": {"version": "2.0"}, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}], "images": [{"uri": texture}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0, 0, 0], "max": [0, 0, 0]}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "buffers": [{"byteLength": 36,
            "uri": format!("data:application/octet-stream;base64,{}", "A".repeat(48))}]
    })
    .to_string()
}

fn footage(path: &str) -> FootageItem {
    let mut item = json!({
        "id": Uuid::now_v7(), "name": path, "media": {"relative_path": path}
    });
    if lumit_scene::opens_either_way(path) && !path.ends_with(OLD) {
        item["interpretation"] = json!({"read_by_lumit": true});
    }
    if path.contains(".0001.") {
        item["sequence"] = json!({"frame_rate": lumit_core::time::FrameRate::FPS_25});
    }
    serde_json::from_value(item).unwrap()
}

fn media(path: &str) -> MediaRef {
    serde_json::from_value(json!({ "relative_path": path })).unwrap()
}

fn card(project: &ProjectReference, name: &str, file: &str, cell: &str) {
    let comp = add_comp(project, name);
    let layer = comp.add_text_layer(None).unwrap();
    let doc = document(project);
    let inside = doc.comp(comp.id).unwrap();
    let target = Target::Text {
        layer: layer.layer_id,
    };
    let mut control = author::control_for(&doc, inside, target, "Logo").unwrap();
    control.id = "logo".into();
    control.kind = ControlKind::Footage;
    let template = Template {
        controls: vec![control],
        ..Template::default()
    };
    let table = Table {
        columns: vec!["Logo".into()],
        rows: vec![vec![cell.into()]],
    };
    let data = feed::linked(&template, file.into(), table, None);
    layer
        .commit(Op::SetCompTemplate {
            comp: comp.id,
            template: Some(Box::new(template)),
        })
        .unwrap();
    layer
        .commit(Op::SetCompTemplateData {
            comp: comp.id,
            data: Some(Box::new(data)),
        })
        .unwrap();
}

fn document(project: &ProjectReference) -> std::sync::Arc<Document> {
    let state = project.state().unwrap();
    let state = state.read().unwrap();
    state.store.snapshot()
}

fn write_project(folder: &Path, at: &dyn Fn(&str) -> String) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let project = LumitBridgeState::new_project(None).unwrap();
    let scene = add_comp(&project, "Scene");
    let solid = scene.add_solid_layer(None).unwrap();
    for (index, name) in FOOTAGE.iter().enumerate() {
        let item = footage(&at(name));
        let id = item.id;
        let mut ops = vec![Op::AddItem {
            index,
            item: Box::new(ProjectItem::Footage(item)),
        }];
        if index < 2 {
            ops.push(Op::SetItemProxy {
                id,
                proxy: Some(Box::new(ProxyRef {
                    media: media(&at(PROXY)),
                    enabled: true,
                    extra: Default::default(),
                })),
            });
        }
        solid.commit(Op::Batch { ops }).unwrap();
        scene
            .add_footage_layer(&FootageReference::new(project.id, id), None, None)
            .unwrap();
    }
    let doc = document(&project);
    let layers = &doc.comp(scene.id).unwrap().layers;
    let models = layers.iter();
    let models = models.filter(|layer| matches!(layer.kind, LayerKind::Model { .. }));
    let known = FOOTAGE.iter().filter(|name| lumit_scene::is_model(name));
    assert_eq!(models.count(), known.count());
    let effects = EFFECTS
        .iter()
        .map(|(effect, name)| {
            let mut fx = lumit_core::fx::builtins::instantiate(effect).unwrap();
            for param in &mut fx.params {
                if matches!(param.value, EffectValue::File(_)) {
                    param.value = EffectValue::File(FileParam::single(at(name)));
                }
            }
            fx
        })
        .collect();
    solid
        .commit(Op::SetLayerEffects {
            comp: scene.id,
            layer: solid.layer_id,
            effects,
        })
        .unwrap();
    solid
        .commit(Op::SetColourConfig {
            config: Some(Box::new(media(&at(COLOUR)))),
        })
        .unwrap();
    card(&project, "Rows", &at(ROWS), CELL);
    let local = folder.join("rows.csv");
    std::fs::write(&local, format!("Logo\n{}\n", at(CELL))).unwrap();
    card(&project, "Cells", local.to_str().unwrap(), &at(CELL));
    let file = folder.join("scene.lum");
    lumit_project::save(&document(&project), &file).unwrap();
    file
}

fn opened(file: &Path) -> ProjectReference {
    match LumitBridgeState::open_project(file.to_str().unwrap(), None, None, None).unwrap() {
        BridgeOpened::Opened { project, .. } => project,
        _ => panic!("{} did not open", file.display()),
    }
}

fn run(folder: &Path, at: &dyn Fn(&str) -> String, model: &Path, near: bool) -> Vec<String> {
    let file = write_project(folder, at);
    let text = |name: &str| folder.join(name).to_string_lossy().into_owned();
    let project = opened(&file);
    let comps = crate::api::project::comps_in_file(text("scene.lum")).unwrap();
    let comp = |name: &str| {
        let id = comps.iter().find(|c| c.name == name).unwrap().id;
        CompositionReference::new(project.id, id)
    };
    let scene = comp("Scene");

    for item in project.get_items().unwrap() {
        let ItemReference::Footage(item) = item else {
            continue;
        };
        let _ = item.modified();
        let _ = item.get_status();
        let _ = item.thumbnail(32, 0);
        let _ = item.media_info();
        let _ = item.file_path();
        let _ = item.sequence_rate();
        let _ = item.get_proxy();
        let _ = item.share_state();
        let _ = item.make_proxy();
        let _ = item.timeline_source();
        let _ = item.guess_alpha();
        let _ = item.guess_pulldown();
        let _ = item.audio_streams();
        let _ = item.blender_state();
        let _ = item.get_model_missing();
        let _ = item.reload();
    }
    wait_for_proxies();
    let _ = crate::footage::lacking(&document(&project), scene.id);
    for layer in scene.get_layers().unwrap() {
        let _ = layer.normalise_layer(-6.0);
        let _ = layer.get_info();
    }

    let stop = std::sync::atomic::AtomicBool::new(false);
    for proxies in [true, false] {
        project.set_use_proxies(proxies).unwrap();
        let out = folder.join(format!("{proxies}.png"));
        let still = crate::render::save_frame(&document(&project), scene.id, 0, 0.1, &out, &stop);
        worked(near, still);
        let spec = BridgeExportSpec {
            width: 64,
            height: 36,
            range_start_frame: 0,
            range_end_frame: 1,
            use_proxies: proxies,
            ..BridgeExportSpec::default()
        };
        worked(
            near,
            scene.start_export(spec, text(&format!("{proxies}.mp4"))),
        );
        let begun = Instant::now();
        while matches!(export_poll(), BridgeExportState::Running { .. }) {
            assert!(begun.elapsed() < Duration::from_secs(120));
            std::thread::sleep(Duration::from_millis(20));
        }
        if let (true, BridgeExportState::Failed { error }) = (near, export_poll()) {
            panic!("{error}");
        }
    }

    for (name, path) in [("Rows", at(ROWS)), ("Cells", text("rows.csv"))] {
        let card = comp(name);
        let _ = card.reload_data(String::new());
        let _ = card.check_data_rows(vec![0], "{row}".into());
        let stills = text(&format!("stills-{name}"));
        std::fs::create_dir_all(&stills).unwrap();
        let _ = card.export_data_stills(vec![0], "{row}".into(), stills, false, None, None, 0);
        let _ = scene.place_data_rows(&card, vec![0], 0);
        for args in [
            json!({ "comp": name }),
            json!({ "comp": name, "file": path }),
        ] {
            let args = args.to_string();
            let _ = crate::extension_edit::run(&project, "Guard", true, "data.rows", &args);
        }
    }

    lumit_render::model::set_file_access();
    let _ = lumit_scene::dependants(model);
    let limits = lumit_ingress::Limits::MODEL;
    let _ = lumit_scene::read(model, true, limits, folder, &stop);
    route_tests::named_inside(folder, at);
    let mut placed = footage("model.gltf");
    placed.media.absolute_path = model.to_string_lossy().into_owned();
    let id = placed.id;
    let add = Op::AddItem {
        index: 0,
        item: Box::new(ProjectItem::Footage(placed)),
    };
    let layer = scene.get_layers().unwrap().remove(0);
    layer.commit(add).unwrap();
    let placed = FootageReference::new(project.id, id);
    let _ = scene.add_footage_layer(&placed, None, None);
    let out = folder.join("model.png");
    let _ = crate::render::save_frame(&document(&project), scene.id, 0, 0.1, &out, &stop);

    route_tests::others(&project, &scene, folder, at, near);

    let _ = crate::autosave::sweep_one(project.id, 2);
    let _ = project.restore_journal(text("scene.lum"), None);
    project.save(text("again.lum")).unwrap();
    let _ = project.save_packed(text("packed.lum"), true, None);
    let _ = project.bring_comps(
        text("scene.lum"),
        comps.iter().map(|c| c.id).collect(),
        false,
        "Scene".into(),
    );
    let _ = LumitBridgeState::new_project_from(&text("again.lum"), None, None);
    opened(&folder.join("packed.lum"));

    let (host, missing) = crate::cli::host::Headless::open(&file).unwrap();
    let doc = lumit_script::Host::store(&host).snapshot();
    let out = folder.join("host.png");
    let frame = lumit_script::Host::render_frame(&host, scene.id, 0, 0.1, &out);
    worked(near, frame);
    for item in &doc.items {
        let _ = lumit_script::Host::footage_info(&host, item.id());
    }
    let all = |_: &Path| Ok(());
    let _ = lumit_script::Host::pack(&host, &folder.join("collected"), true, &all);
    std::thread::sleep(Duration::from_millis(500));
    missing
}
