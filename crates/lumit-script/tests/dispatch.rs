// A test asserts by panicking; the engine's no-panic rule is about the engine
// (the same allow every other integration test in the workspace carries).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::model::{Composition, Document, Layer};
use lumit_core::ops::Op;
use lumit_core::store::DocumentStore;
use lumit_core::time::{CompTime, FrameRate};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lumit_script::{
    commands::COMMANDS, dispatch, one_step, script::run, script::RunOptions, ExportStatus,
    FootageInfo, Host, ScriptError,
};
use serde_json::{json, Value};
use uuid::Uuid;

struct Bare(DocumentStore);

thread_local! {
    static ASKED_FOR: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
    static FREED: std::cell::RefCell<Vec<(Uuid, CompTime)>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Host for Bare {
    fn store(&self) -> &DocumentStore {
        &self.0
    }
    fn path(&self) -> Option<PathBuf> {
        None
    }
    fn save(&self, path: Option<&Path>) -> Result<PathBuf, ScriptError> {
        let path = path.ok_or_else(|| ScriptError::Failed("no saving here".into()))?;
        std::fs::write(path, serde_json::to_vec(&*self.0.snapshot()).unwrap()).unwrap();
        Ok(path.to_path_buf())
    }
    fn render_frame(
        &self,
        comp: Uuid,
        _: u64,
        _: f32,
        out: &Path,
    ) -> Result<(u32, u32), ScriptError> {
        let doc = self.0.snapshot();
        std::fs::write(out, serde_json::to_vec(doc.comp(comp).unwrap()).unwrap()).unwrap();
        Ok((1, 1))
    }
    fn import_footage(&self, files: &[PathBuf]) -> Result<Vec<Uuid>, ScriptError> {
        ASKED_FOR.with_borrow_mut(|asked| asked.extend_from_slice(files));
        Err(ScriptError::Failed("no footage here".into()))
    }
    fn footage_layers(&self, _: &Composition, _: Uuid) -> Result<Vec<Layer>, ScriptError> {
        Err(ScriptError::Failed("no footage here".into()))
    }
    fn layer_has_audio(&self, _: &Document, _: &Layer) -> bool {
        false
    }
    fn parent_ops(&self, comp: Uuid, layer: Uuid, parent: Option<Uuid>, at: CompTime) -> Vec<Op> {
        if parent.is_none() {
            FREED.with_borrow_mut(|freed| freed.push((layer, at)));
        }
        vec![Op::SetLayerParent {
            comp,
            layer,
            parent,
        }]
    }
    fn export_start(&self, _: Uuid, _: Option<&Path>) -> Result<u64, ScriptError> {
        Err(ScriptError::Failed("no export here".into()))
    }
    fn export_status(&self, _: u64) -> Result<ExportStatus, ScriptError> {
        Err(ScriptError::Failed("no export here".into()))
    }
    fn export_cancel(&self, _: u64) -> Result<(), ScriptError> {
        Err(ScriptError::Failed("no export here".into()))
    }
    fn footage_info(&self, _: Uuid) -> Option<FootageInfo> {
        let rate = FrameRate::new(30, 1).unwrap();
        Some(FootageInfo {
            width: 2544,
            height: 1373,
            frame_rate: Some(rate),
            duration: Some(lumit_core::time::Duration(
                rate.time_of_frame(127).unwrap().0,
            )),
        })
    }
}

fn call(host: &Bare, name: &str, args: Value) -> Value {
    dispatch(host, name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn a_run_of_commands_is_one_undo_step() {
    for command in COMMANDS {
        serde_json::from_str::<Value>(command.schema)
            .unwrap_or_else(|e| panic!("{}'s schema: {e}", command.name));
    }

    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Main" }));

    one_step(host.store(), || {
        dispatch(
            &host,
            "layer.add",
            json!({ "comp": "Main", "kind": "camera" }),
        )?;
        dispatch(
            &host,
            "layer.keys",
            json!({ "comp": "Main", "layer": "Camera", "property": "position", "keys": [
                { "time": 0, "value": [960, 540, -1500] },
                { "time": { "num": 1, "den": 2 }, "value": [1200, 540, -1200], "interp": "hold" },
            ]}),
        )?;
        dispatch(
            &host,
            "layer.keys",
            json!({ "comp": "Main", "layer": "Camera", "property": "zoom", "value": 1800 }),
        )?;
        dispatch(
            &host,
            "markers.set",
            json!({ "comp": "Main", "markers": [{ "time": 30, "label": "Cut", "duration": 6 }] }),
        )?;
        dispatch(
            &host,
            "layer.add",
            json!({ "comp": "Main", "kind": "null", "name": "Rig" }),
        )?;
        dispatch(
            &host,
            "layer.set",
            json!({ "comp": "Main", "layer": "Camera", "parent": "Rig" }),
        )
    })
    .unwrap();

    let camera = call(
        &host,
        "layer.get",
        json!({ "comp": "Main", "layer": "Camera" }),
    );
    let position = &camera["properties"]["position"];
    assert_eq!(position[0][1]["value"], json!(1200.0));
    assert_eq!(position[0][1]["time"], json!({ "num": 1, "den": 2 }));
    assert_eq!(position[2][0]["value"], json!(-1500.0));
    assert_eq!(camera["properties"]["zoom"], json!(1800.0));
    let rig = call(
        &host,
        "layer.get",
        json!({ "comp": "Main", "layer": "Rig" }),
    );
    assert_eq!(camera["parent"], rig["id"]);

    let doc = host.store().snapshot();
    let comp = doc.items.iter().find_map(|i| match i {
        lumit_core::model::ProjectItem::Composition(c) => Some(c),
        _ => None,
    });
    let comp = comp.unwrap();
    assert_eq!(comp.markers.len(), 1);
    assert_eq!(comp.layers.len(), 2);

    assert_eq!(call(&host, "undo", Value::Null), json!({ "done": true }));
    let main = call(&host, "comp.get", json!({ "comp": "Main" }));
    assert_eq!(main["layers"], json!([]));
    let doc = host.store().snapshot();
    assert!(doc.comp(comp.id).unwrap().markers.is_empty());

    let failed = one_step(host.store(), || {
        dispatch(
            &host,
            "layer.add",
            json!({ "comp": "Main", "kind": "null" }),
        )?;
        dispatch(
            &host,
            "layer.add",
            json!({ "comp": "Nowhere", "kind": "null" }),
        )
    });
    assert_eq!(failed.unwrap_err().code(), "not-found");
    assert_eq!(
        call(&host, "comp.get", json!({ "comp": "Main" }))["layers"],
        json!([])
    );
    assert!(host.store().can_redo());
    assert_eq!(host.store().history().len(), 2);

    host.store().begin_undo_group();
    let nested = one_step(host.store(), || Ok(()));
    host.store().end_undo_group();
    assert_eq!(nested.unwrap_err().code(), "failed");
}

#[test]
fn a_layer_written_in_file_form_keeps_its_id_place_and_links() {
    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Main" }));
    call(
        &host,
        "layer.add",
        json!({ "comp": "Main", "kind": "null", "name": "Rig" }),
    );
    let text = call(
        &host,
        "layer.add",
        json!({ "comp": "Main", "kind": "text", "name": "Title",
        "fields": { "parent": call(&host, "layer.get", json!({ "comp": "Main", "layer": "Rig" }))["id"],
            "kind": { "Text": { "document": { "text": "Hello", "size": 100.0 } } } } }),
    );
    call(
        &host,
        "layer.add",
        json!({ "comp": "Main", "kind": "shape", "name": "Top" }),
    );

    call(
        &host,
        "layer.write",
        json!({ "comp": "Main", "layer": "Title", "fields": { "transform": { "opacity": {
        "animation": { "Keyframed": [
            { "time": [0, 1], "value": 0.0, "interp_in": "Linear", "interp_out": "Linear" },
            { "time": [1, 1], "value": 100.0, "interp_in": "Linear", "interp_out": "Linear" },
        ] } } } } }),
    );

    let after = call(
        &host,
        "layer.read",
        json!({ "comp": "Main", "layer": "Title" }),
    );
    assert_eq!(after["id"], text["id"]);
    assert_eq!(after["kind"]["Text"]["document"]["text"], "Hello");
    assert!(after["transform"]["opacity"]["animation"]["Static"].is_null());
    assert_eq!(
        after["transform"]["opacity"]["animation"]["Keyframed"][1]["value"],
        100.0
    );
    assert!(
        after["parent"].is_string(),
        "the parent link survives the write"
    );
    let layers = call(&host, "comp.get", json!({ "comp": "Main" }))["layers"].clone();
    assert_eq!(
        layers[1]["name"], "Title",
        "the write keeps its place in the stack"
    );
    assert!(
        after["transform"]["anchor_x"]["animation"]["Static"]
            .as_f64()
            .unwrap()
            > 50.0
    );

    let refused = dispatch(
        &host,
        "layer.write",
        json!({ "comp": "Main", "layer": "Title", "fields": { "id": Uuid::nil() } }),
    );
    assert!(refused.is_err(), "a layer keeps its id");

    call(
        &host,
        "layer.add",
        json!({ "comp": "Main", "kind": "null", "name": "Badge",
        "fields": { "parent": text["id"] } }),
    );
    let read = |layer: &str, prop: &str| {
        call(
            &host,
            "layer.read",
            json!({ "comp": "Main", "layer": layer }),
        )["transform"][prop]["animation"]["Static"]
            .as_f64()
            .unwrap()
    };
    let centred =
        json!({ "kind": { "Text": { "document": { "paragraph": { "align": "Centre" } } } } });
    call(
        &host,
        "layer.write",
        json!({ "comp": "Main", "layer": "Title", "fields": centred }),
    );
    let (anchor, badge) = (read("Title", "anchor_x"), read("Badge", "position_x"));
    let retyped = json!({ "kind": { "Text": { "document": { "text": "Hello there" } } } });
    call(
        &host,
        "layer.write",
        json!({ "comp": "Main", "layer": "Title", "fields": retyped }),
    );
    let moved = read("Title", "anchor_x") - anchor;
    assert!(moved > 1.0, "centred words grow both ways");
    assert!((read("Badge", "position_x") - badge - moved).abs() < 1e-9);
}

#[test]
fn a_script_that_runs_away_stops_on_the_flag_and_leaves_nothing() {
    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Main" }));

    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let press = |_: &str| flag.store(true, Ordering::Relaxed);
    let report = run(
        &host,
        "lumit.layer.add({ comp: \"Main\", kind: \"null\" });
print(\"added\");
alert(\"go\");
while (true) {}
",
        RunOptions {
            name: "Runaway.js".into(),
            stop,
            alert: Some(&press),
            ..RunOptions::default()
        },
    );

    let failed = report.result.unwrap_err();
    assert_eq!(failed.error, ScriptError::Stopped);
    assert_eq!(report.log, ["added"]);
    assert_eq!(
        call(&host, "comp.get", json!({ "comp": "Main" }))["layers"],
        json!([])
    );
    assert!(!host.store().can_redo());
}

#[test]
fn an_after_effects_script_keys_a_camera() {
    let host = Bare(DocumentStore::new(Document::new()));
    let script = r#"#target aftereffects
app.beginUndoGroup("Camera");
var comp = app.project.items.addComp("Shot", 1920, 1080, 1, 2, 29.97);
var cam = comp.layers.addCamera("Cam", [960, 540]);
cam.autoOrient = AutoOrientType.NO_AUTO_ORIENT;
var t = cam.property("ADBE Transform Group");
var times = [0, 1 / 29.97, 2 / 29.97];
t.property("ADBE Position").setValuesAtTimes(times, [[0, 0, -100], [10, 20, -90], [20, 40, -80]]);
t.property("ADBE Rotate X").setValuesAtTimes(times, [10, 20, 30]);
t.property("Y Rotation").setValuesAtTimes(times, [40, 50, 60]);
t.property("ADBE Rotate Z").setValue(5);
var zoom = cam.property("ADBE Camera Options Group").property("ADBE Camera Zoom");
zoom.setValuesAtTimes(times, [1000, 1100, 1200]);
zoom.setInterpolationTypeAtKey(2, KeyframeInterpolationType.HOLD);
app.endUndoGroup();
"#;
    let report = run(
        &host,
        script,
        RunOptions {
            name: "Camera.jsx".into(),
            ..RunOptions::default()
        },
    );
    report.result.unwrap();

    let comp = call(&host, "comp.get", json!({ "comp": "Shot" }));
    assert_eq!(comp["frame_rate"], json!({ "num": 30000, "den": 1001 }));
    assert_eq!(comp["frames"], json!(60));
    let cam = call(
        &host,
        "layer.get",
        json!({ "comp": "Shot", "layer": "Cam" }),
    );
    assert_eq!(cam["two_node"], json!(false));
    let p = &cam["properties"];
    let at = |key: &Value, n: usize| key[n]["value"].as_f64().unwrap();
    assert_eq!(p["position"][2].as_array().unwrap().len(), 3);
    assert_eq!(at(&p["position"][1], 2), 40.0);
    assert_eq!(p["zoom"][1]["hold"], json!(true));
    assert_eq!(at(&p["zoom"], 2), 1200.0);
    let angles = |p: &Value| -> Vec<f64> {
        match p {
            Value::Array(keys) => keys.iter().map(|k| k["value"].as_f64().unwrap()).collect(),
            v => vec![v.as_f64().unwrap()],
        }
    };
    let faces = |p: &Value, z: f64| {
        assert_eq!(angles(&p["rotation_x"]), [10.0, 20.0, 30.0]);
        assert_eq!(angles(&p["rotation_y"]), [40.0, 50.0, 60.0]);
        assert_eq!(angles(&p["rotation"]), [z]);
    };
    assert_eq!(cam["after_effects_order"], json!(true));
    faces(p, 5.0);
    let history = host.store().history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].name, "Camera");

    call(
        &host,
        "layer.keys",
        json!({ "comp": "Shot", "layer": "Cam", "property": "position", "keys": [
            { "time": 0, "value": [0, 0] },
            { "time": 3, "value": [30, 60] },
        ]}),
    );
    let again = r#"var comp;
for (var i = 1; i <= app.project.numItems; i++) {
    if (app.project.item(i).name === "Shot") comp = app.project.item(i);
}
var t = comp.layer("Cam").transform;
var read = [t.position.numKeys].concat(t.position.keyValue(2), t.xRotation.keyValue(1), t.yRotation.keyValue(1));
t.zRotation.setValueAtTime(0, 15);
read"#;
    let report = run(&host, again, RunOptions::default());
    let read: Vec<f64> = report
        .result
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    for (got, want) in read.iter().zip([4.0, 10.0, 20.0, -90.0, 10.0, 40.0]) {
        assert!((got - want).abs() < 1e-9, "{read:?}");
    }
    let cam = call(
        &host,
        "layer.get",
        json!({ "comp": "Shot", "layer": "Cam" }),
    );
    faces(&cam["properties"], 15.0);
}

#[test]
fn an_after_effects_script_turns_layers_in_either_rotation_order() {
    use lumit_core::anim::Property;

    let host = Bare(DocumentStore::new(Document::new()));
    let made = r#"var comp = app.project.items.addComp("Shot", 1920, 1080, 1, 2, 30);
var a = comp.layers.addSolid([1, 1, 1], "Imported", 100, 100, 1);
a.threeDLayer = true;
var b = comp.layers.addSolid([1, 1, 1], "Plain", 100, 100, 1);
b.threeDLayer = true;
"#;
    run(&host, made, RunOptions::default()).result.unwrap();
    let shot: Uuid =
        serde_json::from_value(call(&host, "comp.get", json!({ "comp": "Shot" }))["id"].clone())
            .unwrap();
    let order = |name: &str| {
        call(&host, "layer.get", json!({ "comp": "Shot", "layer": name }))["after_effects_order"]
            .clone()
    };
    assert_eq!(order("Imported"), json!(true));
    call(
        &host,
        "layer.set",
        json!({ "comp": "Shot", "layer": "Plain", "after_effects_order": false }),
    );
    assert_eq!(order("Plain"), json!(false));

    let turn = r#"var comp;
for (var i = 1; i <= app.project.numItems; i++) {
    if (app.project.item(i).name === "Shot") comp = app.project.item(i);
}
["Imported", "Plain"].forEach(function (name) {
    var t = comp.layer(name).transform;
    t.orientation.setValue([10, 20, 30]);
    t.xRotation.setValue(40);
    t.yRotation.setValue(50);
    t.zRotation.setValue(60);
});
"#;
    run(&host, turn, RunOptions::default()).result.unwrap();

    let doc = host.store().snapshot();
    let comp = doc.comp(shot).unwrap();
    let read = |_: &Layer, p: &Property| p.value_at(0.0);
    let want = Mat::rx(10.0)
        .mul(Mat::ry(20.0))
        .mul(Mat::rz(30.0))
        .mul(Mat::rx(40.0))
        .mul(Mat::ry(50.0))
        .mul(Mat::rz(60.0));
    for name in ["Imported", "Plain"] {
        let layer = comp.layers.iter().find(|l| l.name == name).unwrap();
        let placed = lumit_core::model::placement(layer, 0.0, &read);
        let got = lumit_core::camera::rotation(placed.rotation_deg);
        for (r, row) in got.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                assert!((v - want.0[r][c]).abs() < 1e-9, "{name}: {got:?}");
            }
        }
        let tr = &layer.transform;
        let orientation = tr.orientation.each_ref().map(|p| p.value_at(0.0));
        assert_eq!(orientation, [10.0, 20.0, 30.0], "{name}");
    }
    let imported = comp.layers.iter().find(|l| l.name == "Imported").unwrap();
    let tr = &imported.transform;
    let rows = [&tr.rotation_x, &tr.rotation_y, &tr.rotation].map(|p| p.value_at(0.0));
    assert_eq!(rows, [40.0, 50.0, 60.0]);
    let back = r#"var comp;
for (var i = 1; i <= app.project.numItems; i++) {
    if (app.project.item(i).name === "Shot") comp = app.project.item(i);
}
var t = comp.layer("Imported").transform;
[t.xRotation.value, t.yRotation.value, t.zRotation.value].concat(t.orientation.value)"#;
    let report = run(&host, back, RunOptions::default());
    let read: Vec<f64> = report
        .result
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(read, [40.0, 50.0, 60.0, 10.0, 20.0, 30.0]);
}

#[test]
fn an_after_effects_script_eases_adds_effects_and_writes_a_file() {
    use lumit_core::anim::{Animation, SideInterp};
    use lumit_core::markers::MarkerKind;
    use lumit_core::model::{EffectValue, LayerKind, ProjectItem, TransformProp};

    let dir = std::env::var_os("LUMIT_USER_DIRS")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("ae-{}", Uuid::now_v7()));
    let folder = dir.join("script");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("edit.jsx");
    std::fs::create_dir_all(folder.join("lib")).unwrap();
    std::fs::write(
        folder.join("lib").join("names.jsx"),
        "#include \"count.jsx\"\nfunction red() { return \"Red\"; }\n",
    )
    .unwrap();
    std::fs::write(folder.join("said.txt"), b"\xef\xbb\xbfHello").unwrap();
    std::fs::write(
        folder.join("lib").join("count.jsx"),
        "var counted = (typeof counted === \"number\" ? counted : 0) + 1;\n",
    )
    .unwrap();
    let script = r#"#include "lib/names.jsx"
//@include "lib/count.jsx"
app.beginUndoGroup("");
app.beginUndoGroup("Edit pass");
var comp = app.project.items.addComp("Edit", 1920, 1080, 1, 4, 30);
comp.comment = "Capture 120 fps";
var inner = app.project.items.addComp("Inner", 640, 360, 1, 2, 30);
var solid = comp.layers.addSolid([1, 0, 0], red(), 800, 600, 1);
var nest = comp.layers.add(inner);
var fade = solid.property("ADBE Transform Group").property("ADBE Opacity");
fade.setValuesAtTimes([0, 1], [0, 100]);
fade.setTemporalEaseAtKey(2, [new KeyframeEase(0, 75)]);
var turn = solid.transform.rotation;
turn.setValuesAtTimes([0, 1], [0, 90]);
turn.setInterpolationTypeAtKey(1, KeyframeInterpolationType.BEZIER);
var blur = solid.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2");
blur.property(1).setValueAtTime(0, 0);
blur.property(1).setValueAtTime(2, 40);
blur.enabled = false;
comp.markerProperty.setValueAtTime(1, new MarkerValue("Hit"));
nest.property("Marker").setValueAtTime(0.5, new MarkerValue("In", "In"));
nest.transform.position.expression = "wiggle(2, 10)";
var here = new File($.fileName).parent;
new Folder(here.fsName + "/out").create();
var log = new File(here.fsName + "/out/log.txt");
log.open("w");
log.writeln("layers " + comp.numLayers);
log.close();
var refused = "";
try {
    new File(here.parent.fsName + "/outside.txt").open("w");
} catch (e) {
    refused = e.message;
}
var pack = app.project.items.addComp("Pack", 640, 360, 1, 2, 30);
var moved = pack.layers.addNull();
pack.layers.addNull();
var packed = pack.layers.precompose([1, 2], "Packed", true);
moved.transform.opacity.setValueAtTime(1, 25);
packed.saveFrameToPng(0, new File(here.fsName + "/out/packed.png"));
app.project.save(new File(here.fsName + "/out/saved.lum"));
var said = new File(here.fsName + "/said.txt");
said.open("r");
var list = new Window("dialog").add("dropdownlist", undefined, undefined, { items: ["A", "B"] });
[app.project.activeItem, refused, fade.keyInTemporalEase(2)[0].influence, counted, packed.numLayers, pack.layer(1).name, comp.comment, said.read(), list.items.length]
"#;
    std::fs::write(&path, script).unwrap();
    let host = Bare(DocumentStore::new(Document::new()));
    let report = run(
        &host,
        script,
        RunOptions {
            name: "edit.jsx".into(),
            path: Some(path),
            ..RunOptions::default()
        },
    );
    let read = report.result.unwrap();
    assert_eq!(read[0], Value::Null);
    assert!(read[1].as_str().unwrap().contains("own folder"), "{read}");
    assert_eq!(read[2].as_f64(), Some(75.0));
    assert_eq!(read[3].as_f64(), Some(1.0));
    assert_eq!(
        (read[4].as_f64(), read[5].as_str()),
        (Some(2.0), Some("Packed"))
    );
    assert_eq!(read[6], json!("Capture 120 fps"));
    assert_eq!((&read[7], read[8].as_f64()), (&json!("Hello"), Some(2.0)));
    assert_eq!(host.store().history()[0].name, "Edit pass");

    let doc = host.store().snapshot();
    let comp = |name: &str| {
        doc.items
            .iter()
            .find_map(|i| match i {
                ProjectItem::Composition(c) if c.name == name => Some(c),
                _ => None,
            })
            .unwrap()
    };
    let (edit, inner) = (comp("Edit"), comp("Inner"));
    assert_eq!(doc.item_comments[&edit.id], "Capture 120 fps");
    let keyed = |c: &Composition| {
        c.layers.iter().any(|l| {
            matches!(
                l.prop(TransformProp::Opacity).unwrap().animation,
                Animation::Keyframed(_)
            )
        })
    };
    assert!(keyed(comp("Packed")));
    let out = |name: &str| std::fs::read(folder.join("out").join(name)).unwrap();
    let frame: Composition = serde_json::from_slice(&out("packed.png")).unwrap();
    assert!(keyed(&frame));
    let saved: Document = serde_json::from_slice(&out("saved.lum")).unwrap();
    assert!(saved
        .items
        .iter()
        .any(|i| matches!(i, ProjectItem::Composition(c) if c.name == "Packed" && keyed(c))));
    let layer = |name: &str| edit.layers.iter().find(|l| l.name == name).unwrap();
    let keys = |l: &Layer, p: TransformProp| match &l.prop(p).unwrap().animation {
        Animation::Keyframed(keys) => keys.clone(),
        other => panic!("{other:?}"),
    };

    let red = layer("Red");
    let LayerKind::Solid { def } = red.kind else {
        panic!("{:?}", red.kind)
    };
    let Some(ProjectItem::Solid(solid)) = doc.item(def) else {
        panic!("no solid")
    };
    assert_eq!((solid.width, solid.height), (800, 600));
    assert_eq!(solid.colour.0, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        keys(red, TransformProp::Opacity)[1].interp_in,
        SideInterp::Bezier {
            speed: 0.0,
            influence: 0.75
        }
    );
    assert!(matches!(
        keys(red, TransformProp::Rotation)[0].interp_out,
        SideInterp::Auto { clamped: false, .. }
    ));

    let blur = &red.effects[0];
    assert_eq!(blur.effect.match_name, "blur");
    assert!(!blur.enabled);
    let radius = blur.params.iter().find(|p| p.id == "radius").unwrap();
    let EffectValue::Float(radius) = &radius.value else {
        panic!("{radius:?}")
    };
    let Animation::Keyframed(radius) = &radius.animation else {
        panic!("{radius:?}")
    };
    assert_eq!(radius.len(), 2);
    assert_eq!(radius[1].value, 40.0);
    assert_eq!(
        radius[1].time,
        lumit_core::time::Rational::new(2, 1).unwrap()
    );

    let nest = layer("Inner");
    assert_eq!(nest.kind, LayerKind::Precomp { comp: inner.id });
    assert_eq!(nest.markers[0].label, "In");
    assert!(matches!(nest.markers[0].kind, MarkerKind::Chapter));
    assert_eq!(edit.markers[0].label, "Hit");

    for (axis, prop) in [TransformProp::PositionX, TransformProp::PositionY]
        .into_iter()
        .enumerate()
    {
        let p = nest.prop(prop).unwrap();
        assert_eq!(p.animation, Animation::Expression("wiggle(2, 10)".into()));
        let slot = lumit_core::expression::script::Slot::read(&p.extra);
        assert_eq!(usize::from(slot.axis), axis);
        assert_eq!(
            slot.language,
            lumit_core::expression::script::Language::JavaScript
        );
    }

    let written = std::fs::read_to_string(folder.join("out").join("log.txt")).unwrap();
    assert_eq!(written.trim_end(), "layers 2");
    assert!(!dir.join("outside.txt").exists());

    let world: lumit_core::model::FootageItem = serde_json::from_value(json!({
        "id": Uuid::now_v7(),
        "name": "world",
        "media": { "relative_path": "world_0000.png" },
    }))
    .unwrap();
    host.store()
        .commit(lumit_core::ops::Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Footage(world)),
        })
        .unwrap();
    let later = r#"var world;
for (var i = 1; i <= app.project.numItems; i++) {
    if (app.project.item(i).name === "world") world = app.project.item(i);
}
[world.duration, world.width, world.height, world.frameRate, world.frameDuration]"#;
    let read = run(&host, later, RunOptions::default()).result.unwrap();
    let read: Vec<f64> = read
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(read, [127.0 / 30.0, 2544.0, 1373.0, 30.0, 1.0 / 30.0]);

    std::fs::write(folder.join("lib").join("bad.jsx"), "var a = 1;\nnope();\n").unwrap();
    let failed = run(
        &host,
        "var b = 2;\n#include \"lib/bad.jsx\"\n",
        RunOptions {
            name: "bad-run.jsx".into(),
            path: Some(folder.join("bad-run.jsx")),
            ..RunOptions::default()
        },
    )
    .result
    .unwrap_err();
    assert_eq!(failed.line, Some(2));
    let said = failed.error.to_string();
    assert!(said.contains("bad.jsx, line 2"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

struct Mat([[f64; 3]; 3]);

impl Mat {
    fn turn(deg: f64, axis: usize) -> Mat {
        let (s, c) = deg.to_radians().sin_cos();
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut m = [[0.0; 3]; 3];
        m[axis][axis] = 1.0;
        m[a][a] = c;
        m[b][b] = c;
        m[a][b] = -s;
        m[b][a] = s;
        Mat(m)
    }
    fn rx(deg: f64) -> Mat {
        Mat::turn(deg, 0)
    }
    fn ry(deg: f64) -> Mat {
        Mat::turn(deg, 1)
    }
    fn rz(deg: f64) -> Mat {
        Mat::turn(deg, 2)
    }
    fn mul(self, o: Mat) -> Mat {
        let mut m = [[0.0; 3]; 3];
        for (r, row) in m.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = (0..3).map(|k| self.0[r][k] * o.0[k][c]).sum();
            }
        }
        Mat(m)
    }
}

/// MCP clients stop at the first field out of place, so the handshake, the
/// tool list and a call are pinned here.
#[test]
fn mcp_answers_in_the_shape_clients_expect() {
    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Main" }));
    let ask = |line: Value| -> Value {
        let reply = lumit_script::mcp::answer(&line.to_string(), &host).unwrap();
        assert!(!reply.contains('\n'));
        serde_json::from_str(&reply).unwrap()
    };

    let hello = ask(
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": { "name": "test", "version": "1" } } }),
    );
    assert_eq!(hello["id"], json!(1));
    assert_eq!(hello["result"]["protocolVersion"], json!("2025-06-18"));
    assert_eq!(hello["result"]["capabilities"], json!({ "tools": {} }));
    assert_eq!(hello["result"]["serverInfo"]["name"], json!("lumit"));
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(
        lumit_script::mcp::answer(&initialized.to_string(), &host),
        None
    );

    let list = ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), COMMANDS.len() + 1);
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        assert!(name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
        assert_eq!(tool["inputSchema"]["type"], json!("object"), "{name}");
        assert!(tool["description"].is_string());
    }

    let added = ask(
        json!({ "jsonrpc": "2.0", "id": "a", "method": "tools/call", "params": {
        "name": "layer_add", "arguments": { "comp": "Main", "kind": "camera" } } }),
    );
    assert_eq!(added["result"]["isError"], json!(false));
    let text = added["result"]["content"][0]["text"].as_str().unwrap();
    let layer: Value = serde_json::from_str(text).unwrap();
    assert!(layer["id"].is_string(), "{text}");

    let missing = ask(
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
        "name": "comp_get", "arguments": { "comp": "Nowhere" } } }),
    );
    assert_eq!(missing["result"]["isError"], json!(true));
    let unknown = ask(json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/list" }));
    assert_eq!(unknown["error"]["code"], json!(-32601));
}

#[test]
fn the_live_endpoint_answers_only_a_program_holding_the_secret() {
    use lumit_script::live;
    use std::io::{BufRead, Write};

    let dir = std::env::var_os("LUMIT_USER_DIRS")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("live-{}", Uuid::now_v7()));
    let file = dir.join("endpoint");
    let (listener, secret) = live::open(&file).unwrap();
    let host = Bare(DocumentStore::new(Document::new()));
    let (stop, leave) = (AtomicBool::new(false), AtomicBool::new(false));
    let working = AtomicBool::new(false);

    // Stops the endpoint however the checks end, or a failed one would
    // leave the scope waiting on it for ever.
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    std::thread::scope(|s| {
        s.spawn(|| {
            live::serve(
                &listener,
                &secret,
                &stop,
                &leave,
                &mut |_| {},
                &mut |line| {
                    if line == "slow" {
                        working.store(true, Ordering::Relaxed);
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        return None;
                    }
                    lumit_script::mcp::answer(line, &host)
                },
            );
        });
        let _stop = Stop(&stop);

        let text = std::fs::read_to_string(&file).unwrap();
        let name = text.lines().next().unwrap();
        let wrong = dir.join("wrong");
        let other = lumit_peer::Secret::generate().unwrap().to_handover();
        std::fs::write(&wrong, format!("{name}\n{other}")).unwrap();
        assert_eq!(live::connect(&wrong).err(), Some(live::Unreached::Denied));

        let mut link = live::connect(&file).unwrap();
        let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#;
        let named = |reply: &str| {
            let reply: Value = serde_json::from_str(reply).unwrap();
            assert_eq!(reply["result"]["serverInfo"]["name"], json!("lumit"));
        };
        writeln!(link.to, "{hello}").unwrap();
        let mut reply = String::new();
        link.from.read_line(&mut reply).unwrap();
        named(&reply);

        let (heard, hears) = std::sync::mpsc::channel();
        let live::Link { mut from, mut to } = link;
        s.spawn(move || {
            let mut reply = String::new();
            let _ = from.read_line(&mut reply);
            let _ = heard.send(reply);
        });
        let quiet = hears.recv_timeout(std::time::Duration::from_millis(300));
        assert!(quiet.is_err(), "a quiet program was let go: {quiet:?}");
        assert_eq!(live::connect(&file).err(), Some(live::Unreached::Busy));
        writeln!(to, "{hello}").unwrap();
        named(&hears.recv().unwrap());

        writeln!(to, "slow").unwrap();
        while !working.load(Ordering::Relaxed) {
            std::thread::yield_now();
        }
        let restarted = s.spawn(|| live::connect(&file).err());
        std::thread::sleep(std::time::Duration::from_millis(400));
        drop(to);
        assert_eq!(restarted.join().unwrap(), None);
        for _ in 0..20 {
            drop(live::connect(&file).unwrap());
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_copy_takes_its_own_values_and_its_data_row() {
    use lumit_core::template::{author, Target, Template};

    let host = Bare(DocumentStore::new(Document::new()));
    let card = call(&host, "comp.new", json!({ "name": "Card" }));
    let card = Uuid::parse_str(card["id"].as_str().unwrap()).unwrap();
    let title = call(
        &host,
        "layer.add",
        json!({ "comp": "Card", "kind": "text", "name": "Title" }),
    );
    let layer = Uuid::parse_str(title["id"].as_str().unwrap()).unwrap();
    let doc = host.store().snapshot();
    let mut control = author::control_for(
        &doc,
        doc.comp(card).unwrap(),
        Target::Text { layer },
        "Title",
    )
    .unwrap();
    control.id = "title".into();
    let template = Template {
        controls: vec![control],
        ..Template::default()
    };
    host.store()
        .commit(lumit_core::ops::Op::SetCompTemplate {
            comp: card,
            template: Some(Box::new(template)),
        })
        .unwrap();
    call(&host, "comp.new", json!({ "name": "Main" }));
    call(
        &host,
        "layer.add",
        json!({ "comp": "Main", "kind": "precomp", "item": "Card", "name": "Copy" }),
    );

    let set = call(
        &host,
        "layer.values",
        json!({ "comp": "Main", "layer": "Copy", "set": { "Title": "Hello" } }),
    );
    assert_eq!(set["controls"][0]["value"], json!("Hello"));
    assert_eq!(set["controls"][0]["own"], json!(true));
    let own = call(&host, "comp.controls", json!({ "comp": "Card" }));
    assert_ne!(own["controls"][0]["value"], json!("Hello"));

    let dir = std::env::temp_dir().join(format!("lumit-rows-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rows.csv");
    std::fs::write(&file, "Title\nFirst\nSecond\n").unwrap();
    let rows = call(&host, "data.rows", json!({ "comp": "Card", "file": file }));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rows["rows"], json!(2));
    assert_eq!(rows["columns"][0]["control"], json!("title"));
    let fed = call(
        &host,
        "layer.values",
        json!({ "comp": "Main", "layer": "Copy", "reset": true, "row": 2 }),
    );
    assert_eq!(fed["row"], json!(2));
    assert_eq!(fed["controls"][0]["value"], json!("Second"));
    assert_eq!(fed["controls"][0]["fed"], json!(true));
    assert_eq!(fed["controls"][0]["own"], json!(false));
}

#[test]
fn rows_kept_in_a_project_bring_in_only_files_beside_their_own() {
    use lumit_core::template::{author, ControlKind, Target, Template};

    let host = Bare(DocumentStore::new(Document::new()));
    let card = call(&host, "comp.new", json!({ "name": "Card" }));
    let card = Uuid::parse_str(card["id"].as_str().unwrap()).unwrap();
    let title = json!({ "comp": "Card", "kind": "text", "name": "Title" });
    let title = call(&host, "layer.add", title);
    let layer = Uuid::parse_str(title["id"].as_str().unwrap()).unwrap();
    let doc = host.store().snapshot();
    let target = Target::Text { layer };
    let comp = doc.comp(card).unwrap();
    let mut control = author::control_for(&doc, comp, target, "Logo").unwrap();
    control.id = "logo".into();
    control.kind = ControlKind::Footage;
    let template = Template {
        controls: vec![control],
        ..Template::default()
    };
    host.store()
        .commit(lumit_core::ops::Op::SetCompTemplate {
            comp: card,
            template: Some(Box::new(template)),
        })
        .unwrap();

    let dir = std::env::temp_dir().join(format!("lumit-cells-{}", Uuid::now_v7()));
    let rows = dir.join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    let away = dir.join("away.png");
    for file in [&away, &rows.join("near.png")] {
        std::fs::write(file, "a picture").unwrap();
    }
    let file = rows.join("rows.csv");
    let text = format!("Logo\nnear.png\n../away.png\n{}\n", away.display());
    std::fs::write(&file, text).unwrap();

    let asked = |args: Value| {
        ASKED_FOR.take();
        call(&host, "data.rows", args);
        ASKED_FOR.take()
    };
    let near = rows.join("near.png");
    let all = vec![near.clone(), rows.join("../away.png"), away.clone()];
    let read = asked(json!({ "comp": "Card", "file": file }));
    let kept = asked(json!({ "comp": "Card", "feeds": { "Logo": "Logo" } }));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(read, all);
    assert_eq!(kept, vec![near]);
}

#[test]
fn a_script_setting_emit_rate_sets_the_physical_rate() {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::{model::EffectValue, ops::Op, time::Rational};

    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Main" }));
    let at = json!({ "comp": "Main", "kind": "solid", "name": "Sparks" });
    call(&host, "layer.add", at);
    let on = |more: Value| {
        let mut args = json!({ "comp": "Main", "layer": "Sparks" });
        args.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        args
    };
    call(&host, "effect.add", on(json!({ "effect": "particulate" })));
    call(
        &host,
        "effect.set",
        on(json!({ "effect": 0, "param": "emit_rate", "value": 250 })),
    );
    call(
        &host,
        "effect.set",
        on(json!({ "effect": 0, "param": "gravity", "value": 100 })),
    );
    let refused = dispatch(
        &host,
        "effect.set",
        on(json!({ "effect": 0, "param": "shape", "value": 1 })),
    );
    assert!(refused.unwrap_err().to_string().contains("Shape"));

    let doc = host.store().snapshot();
    let comp = doc.items.iter().find_map(|i| match i {
        lumit_core::model::ProjectItem::Composition(c) => Some(c),
        _ => None,
    });
    let (comp, mut effects) = (comp.unwrap(), comp.unwrap().layers[0].effects.clone());
    let e = &comp.layers[0].effects[0];
    assert_eq!(e.float_at("physical_rate", 0.0), Some(250.0));
    assert_eq!(e.float_at("emit_rate", 0.0), Some(150.0));
    let gravity = e.float_at("motion_gravity", 0.0).unwrap();
    assert!((gravity - 100.0 * 100.0 / (9.81 * 600.0)).abs() < 1e-9);

    let mut seeds = effects[0].params.iter_mut();
    let seed = seeds.find(|p| matches!(p.value, EffectValue::Seed(_)));
    let seed = seed.unwrap();
    let key = |t: i64, value: f64| Keyframe {
        time: Rational::new(t, 1).unwrap(),
        value,
        interp_in: SideInterp::Hold,
        interp_out: SideInterp::Hold,
    };
    let keys = vec![key(0, 3.0), key(1, 8.0)];
    seed.set_seed(Animation::Keyframed(keys));
    let param = seed.id.clone();
    host.store()
        .commit(Op::SetLayerEffects {
            comp: comp.id,
            layer: comp.layers[0].id,
            effects,
        })
        .unwrap();
    let sampled = call(
        &host,
        "layer.sample",
        on(json!({ "effect": 0, "param": param, "times": [0, { "num": 2, "den": 1 }] })),
    );
    assert_eq!(sampled["values"], json!([3, 8]));
}

#[test]
fn a_script_finds_a_control_by_the_name_it_had() {
    let host = Bare(DocumentStore::new(Document::new()));
    let script = r#"var comp = app.project.items.addComp("Shot", 1920, 1080, 1, 4, 30);
var dot = comp.layers.addSolid([1, 0, 0], "Dot", 100, 100, 1);
var wave = dot.property("ADBE Effect Parade").addProperty("Wave warp");
wave.property("Wave speed").setValue(3);
[wave.property("Wave frequency").value, wave.property("Wave speed").name]
"#;
    let read = run(&host, script, RunOptions::default()).result.unwrap();
    assert_eq!(read, json!([3, "Wave frequency"]));
}

#[test]
fn an_after_effects_ease_on_position_goes_along_its_path() {
    use lumit_core::anim::{Animation, SideInterp};
    use lumit_core::model::{EffectValue, ProjectItem, TransformProp};

    let host = Bare(DocumentStore::new(Document::new()));
    let script = r#"var comp = app.project.items.addComp("Shot", 1920, 1080, 1, 4, 30);
var dot = comp.layers.addSolid([1, 0, 0], "Dot", 100, 100, 1);
var at = dot.transform.position;
at.setValuesAtTimes([0, 1], [[100, 500], [400, 900]]);
at.setTemporalEaseAtKey(1, [new KeyframeEase(200, 50)], [new KeyframeEase(200, 50)]);
at.setTemporalEaseAtKey(2, [new KeyframeEase(0, 50)], [new KeyframeEase(0, 50)]);
var blur = dot.property("ADBE Effect Parade").addProperty("ADBE Gaussian Blur 2").property(1);
blur.setValuesAtTimes([0, 1], [0, 40]);
comp.layer(1).startTime = 1;
blur.setValueAtTime(3, 10);
"#;
    run(&host, script, RunOptions::default()).result.unwrap();
    let doc = host.store().snapshot();
    let layer = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) => c.layers.first(),
            _ => None,
        })
        .unwrap();
    let speeds = [TransformProp::PositionX, TransformProp::PositionY].map(|p| {
        match &layer.prop(p).unwrap().animation {
            Animation::Keyframed(keys) => match keys[0].interp_out {
                SideInterp::Bezier { speed, .. } => speed,
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    });
    assert!(
        (speeds[0] - 120.0).abs() < 1e-6 && (speeds[1] - 160.0).abs() < 1e-6,
        "{speeds:?}"
    );
    let blur = layer.effects[0].params.iter().find(|p| p.id == "radius");
    let EffectValue::Float(blur) = &blur.unwrap().value else {
        panic!("no radius")
    };
    let Animation::Keyframed(keys) = &blur.animation else {
        panic!("{blur:?}")
    };
    let times: Vec<f64> = keys.iter().map(|k| k.time.to_f64()).collect();
    assert_eq!(times, [0.0, 1.0, 2.0]);
}

#[test]
fn trimming_a_clip_keeps_its_volume_keys_on_the_sound() {
    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Inner" }));
    call(&host, "comp.new", json!({ "name": "Main" }));
    let row = call(
        &host,
        "layer.add",
        json!({ "comp": "Main", "kind": "sequence", "name": "Row" }),
    );
    let clip = call(
        &host,
        "clip.add",
        json!({ "comp": "Main", "layer": row["id"], "item": "Inner", "at": 0, "duration": 100,
            "gain_keys": [{ "time": 0, "value": 0 }, { "time": 50, "value": -6 }] }),
    );
    let trimmed = call(
        &host,
        "clip.set",
        json!({ "comp": "Main", "layer": row["id"], "clip": clip["id"], "trim_start": 10 }),
    );
    assert_eq!(
        trimmed["gain_keys"][1]["time"],
        clip["gain_keys"][1]["time"]
    );
}

#[test]
fn a_clip_can_be_trimmed_to_before_or_after_where_it_was() {
    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Inner" }));
    call(&host, "comp.new", json!({ "name": "Main" }));
    let row = call(
        &host,
        "layer.add",
        json!({ "comp": "Main", "kind": "sequence", "name": "Row" }),
    );
    let clip = call(
        &host,
        "clip.add",
        json!({ "comp": "Main", "layer": row["id"], "item": "Inner", "at": 100, "duration": 50 }),
    );
    let trim = |start: i64, end: i64| {
        call(
            &host,
            "clip.set",
            json!({ "comp": "Main", "layer": row["id"], "clip": clip["id"],
                "trim_start": start, "trim_end": end }),
        )
    };
    trim(20, 60);
    trim(200, 240);
    let back = trim(100, 150);
    assert_eq!(
        (&back["at"], &back["duration"]),
        (&clip["at"], &clip["duration"])
    );
}

#[test]
fn an_added_clip_is_sized_to_the_comp_as_a_dragged_one_is() {
    use lumit_core::model::{LayerKind, ProjectItem};
    use lumit_core::sequence::geometry::{PicturePlacement, Sizing};
    let host = Bare(DocumentStore::new(Document::new()));
    let comp = |name: &str, width: u32, height: u32| {
        let args = json!({ "name": name, "width": width, "height": height });
        call(&host, "comp.new", args)
    };
    comp("Inner", 640, 360);
    let main = comp("Main", 1920, 1080);
    let footage = serde_json::from_value(json!({
        "id": Uuid::now_v7(),
        "name": "still",
        "media": { "relative_path": "still.png" },
    }));
    let item = Box::new(ProjectItem::Footage(footage.unwrap()));
    let op = lumit_core::ops::Op::AddItem { index: 0, item };
    host.store().commit(op).unwrap();
    let row = json!({ "comp": "Main", "kind": "sequence", "name": "Row" });
    let row = call(&host, "layer.add", row);
    for (item, at) in [("still", 0), ("Inner", 50), ("Main 2", 100)] {
        if item == "Main 2" {
            comp(item, 1920, 1080);
        }
        let args = json!({ "comp": "Main", "layer": row["id"], "item": item, "at": at,
            "duration": 50 });
        call(&host, "clip.add", args);
    }
    let doc = host.store().snapshot();
    let main = Uuid::try_parse(main["id"].as_str().unwrap()).unwrap();
    let main = doc.comp(main).unwrap();
    let LayerKind::Sequence { clips } = &main.layers[0].kind else {
        panic!("not a row of clips")
    };
    let placed: Vec<_> = clips.iter().map(|c| c.placement.as_deref()).collect();
    let canvas = (1920.0, 1080.0);
    let still = PicturePlacement::new((2544.0, 1373.0), canvas, Sizing::Fit);
    let inner = PicturePlacement::new((640.0, 360.0), canvas, Sizing::Original);
    assert_eq!(placed, [Some(&still), Some(&inner), None]);
}

#[test]
fn retime_written_on_a_row_of_clips_is_refused_and_not_ignored() {
    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Main" }));
    let row = json!({ "comp": "Main", "kind": "sequence", "name": "Row" });
    call(&host, "layer.add", row);
    let before = host.store().snapshot();
    let write = |retime: Value| {
        let fields = json!({ "comp": "Main", "layer": "Row", "fields": { "retime": retime } });
        dispatch(&host, "layer.write", fields)
    };
    let refused = write(json!({ "animation": { "Static": 1.0 } }));
    assert!(refused.unwrap_err().to_string().contains("Retime"));
    assert_eq!(*before, *host.store().snapshot());
    write(Value::Null).unwrap();
}

#[test]
fn deleting_a_layer_lets_go_of_the_layers_that_followed_it() {
    let host = Bare(DocumentStore::new(Document::new()));
    call(&host, "comp.new", json!({ "name": "Main" }));
    for name in ["Rig", "Child"] {
        let layer = json!({ "comp": "Main", "kind": "null", "name": name });
        call(&host, "layer.add", layer);
    }
    let parent = json!({ "comp": "Main", "layer": "Child", "parent": "Rig" });
    call(&host, "layer.set", parent);
    let before = host.store().snapshot();
    let comp = before.items.iter().find_map(|item| match item {
        lumit_core::model::ProjectItem::Composition(comp) => Some(comp),
        _ => None,
    });
    let comp = comp.unwrap();
    let id = comp.layers.iter().find(|l| l.name == "Child").unwrap().id;
    for frame in [0, 45] {
        if frame > 0 {
            host.store().note_playhead(comp.id, frame);
        }
        let rig = json!({ "comp": "Main", "layer": "Rig" });
        call(&host, "layer.delete", rig);
        let child = json!({ "comp": "Main", "layer": "Child" });
        assert_eq!(call(&host, "layer.get", child)["parent"], Value::Null);
        let at = comp.frame_rate.time_of_frame(frame).unwrap();
        assert_eq!(FREED.take(), [(id, at)]);
        assert_eq!(*host.store().undo().unwrap().unwrap(), *before);
    }
}

#[test]
fn a_reaction_reaches_an_effect_or_the_layers_own_transform_in_one_step() {
    let host = Bare(DocumentStore::new(Document::new()));
    let call = |name: &str, args: Value| dispatch(&host, name, args).unwrap();
    let comp = call("comp.new", json!({ "name": "Main" }));
    let at = json!({ "comp": comp["id"], "layer": "Box" });
    let with = |more: Value| {
        let mut all = at.clone();
        let more = more.as_object().unwrap().clone();
        all.as_object_mut().unwrap().extend(more);
        all
    };
    call(
        "layer.add",
        json!({ "comp": comp["id"], "kind": "solid", "name": "Box" }),
    );
    let moved = call(
        "layer.react",
        with(
            json!({ "param": ["scale_x", "scale_y"], "reaction": "pulse", "settings": { "from": 30, "to": 90 } }),
        ),
    );
    let read = || {
        let doc = host.0.snapshot();
        let id = comp["id"].as_str().unwrap().parse().unwrap();
        doc.comp(id).unwrap().layers[0].clone()
    };
    let layer = read();
    assert_eq!(layer.effects.len(), 1);
    let band = &layer.graph.nodes[0];
    assert_eq!(band.float_at("from", 0.0), Some(30.0));
    assert_eq!(moved["drivers"][0], json!(band.id));
    let again = with(json!({ "param": "rotation", "reaction": "bounce", "band": band.id }));
    call("layer.react", again);
    let layer = read();
    assert_eq!(layer.effects.len(), 1, "the Transform is reused");
    let bands = layer.graph.nodes.iter();
    let bands = bands.filter(|n| n.effect.match_name == "frequency_band");
    assert_eq!(bands.count(), 1, "and so is the band");
    host.0.undo().unwrap();
    host.0.undo().unwrap();
    let layer = read();
    assert!(layer.effects.is_empty() && layer.graph.nodes.is_empty());
    call(
        "layer.add",
        json!({ "comp": comp["id"], "kind": "null", "name": "Rig" }),
    );
    let rig =
        json!({ "comp": comp["id"], "layer": "Rig", "param": "rotation", "reaction": "pulse" });
    assert!(dispatch(&host, "layer.react", rig).is_err());
}

#[test]
fn a_drawing_named_svgz_is_imported() {
    let path = std::env::temp_dir().join(format!("{}.svgz", Uuid::now_v7()));
    let art = r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0h9v9z"/></svg>"#;
    std::fs::write(&path, art).unwrap();
    let host = Bare(DocumentStore::new(Document::new()));
    let made = call(&host, "svg.import", json!({ "path": path }));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(made["left_out"], json!([]));
}
