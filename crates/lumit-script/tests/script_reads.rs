#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use lumit_core::model::{Composition, Document, Layer};
use lumit_core::store::DocumentStore;
use lumit_script::{dispatch, script::run, script::RunOptions, ExportStatus, Host, ScriptError};
use serde_json::json;
use uuid::Uuid;

struct Bare(DocumentStore);

fn none<T>() -> Result<T, ScriptError> {
    Err(ScriptError::Failed("not here".into()))
}

impl Host for Bare {
    fn store(&self) -> &DocumentStore {
        &self.0
    }
    fn path(&self) -> Option<PathBuf> {
        None
    }
    fn save(&self, _: Option<&Path>) -> Result<PathBuf, ScriptError> {
        none()
    }
    fn import_footage(&self, _: &[PathBuf]) -> Result<Vec<Uuid>, ScriptError> {
        none()
    }
    fn footage_layers(&self, _: &Composition, _: Uuid) -> Result<Vec<Layer>, ScriptError> {
        none()
    }
    fn layer_has_audio(
        &self,
        _: &lumit_core::model::Document,
        _: &lumit_core::model::Layer,
    ) -> bool {
        false
    }
    fn export_start(&self, _: Uuid, _: Option<&Path>) -> Result<u64, ScriptError> {
        none()
    }
    fn export_status(&self, _: u64) -> Result<ExportStatus, ScriptError> {
        none()
    }
    fn export_cancel(&self, _: u64) -> Result<(), ScriptError> {
        none()
    }
}

#[test]
fn a_key_set_by_a_script_keeps_every_axis_where_it_was() {
    let host = Bare(DocumentStore::new(Document::new()));
    let script = r#"var comp = app.project.items.addComp("Shot", 1920, 1080, 1, 4, 30);
var cam = comp.layers.addCamera("Cam");
function keyed(list) {
    lumit.layer.keys({ comp: "Shot", layer: "Cam", property: "position", keys: list });
}
keyed([
    { time: 0, value: [0, 0, -100] },
    { time: 30, value: [0, 0, -90], interp: "hold" },
    { time: 60, value: [0, 0, -80] },
]);
keyed([{ time: 0, value: [0, 0] }, { time: 45, value: [45, 90] }, { time: 90, value: [90, 0] }]);
cam.transform.position.setValueAtTime(3.5, [1, 2, 3]);
"#;
    run(&host, script, RunOptions::default()).result.unwrap();

    let named = json!({ "comp": "Shot", "layer": "Cam" });
    let cam = dispatch(&host, "layer.get", named).unwrap();
    let axes: Vec<Vec<f64>> = (0..3_usize)
        .map(|axis| {
            let keys = cam["properties"]["position"][axis].as_array().unwrap();
            keys.iter().map(|k| k["value"].as_f64().unwrap()).collect()
        })
        .collect();
    assert_eq!(
        axes,
        [
            [0.0, 30.0, 45.0, 60.0, 90.0, 1.0],
            [0.0, 60.0, 90.0, 60.0, 0.0, 2.0],
            [-100.0, -90.0, -90.0, -80.0, -80.0, 3.0],
        ]
    );
}

#[test]
fn a_script_removes_the_layer_it_names_or_counts_to() {
    let host = Bare(DocumentStore::new(Document::new()));
    let script = r#"var shots = app.project.items.addFolder("Shots");
app.project.items.addComp("Loose", 100, 100, 1, 1, 30);
["One", "Two"].forEach(function (name) {
    var comp = shots.items.addComp(name, 100, 100, 1, 1, 30);
    ["A", "B", "C"].forEach(function (layer) { comp.layers.addSolid([1, 1, 1], layer, 100, 100, 1); });
});
var two;
for (var i = 1; i <= shots.numItems; i++) {
    if (shots.item(i).name === "Two") two = shots.item(i);
}
two.layer(two.layer("A").index).remove();
two.layer("C").remove();
"#;
    run(&host, script, RunOptions::default()).result.unwrap();

    let layers = |comp: &str| {
        let got = dispatch(&host, "comp.get", json!({ "comp": comp })).unwrap();
        let layers = got["layers"].as_array().unwrap();
        layers
            .iter()
            .map(|l| l["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(layers("Two"), ["B"]);
    assert_eq!(layers("One").len(), 3);
}

#[test]
fn a_shape_sized_by_an_expression_is_put_where_its_path_says() {
    let host = Bare(DocumentStore::new(Document::new()));
    let new = json!({ "name": "Main", "width": 200, "height": 100 });
    dispatch(&host, "comp.new", new).unwrap();
    let add = |x: serde_json::Value| {
        let still = |v: f64| json!({ "animation": { "Static": v } });
        let corner = |x: f64, y: f64| json!({ "pos": [x, y], "tan_in": [0, 0], "tan_out": [0, 0] });
        let item = json!({
            "path": { "vertices": [corner(0.0, 0.0), corner(9.0, 9.0)], "closed": true },
            "fill": [1.0, 0.0, 0.0, 1.0],
            "primitive": { "kind": 0, "position_x": x, "position_y": still(50.0),
                "width": still(40.0), "height": still(20.0) },
        });
        let args = json!({ "comp": "Main", "items": [item] });
        dispatch(&host, "shape.add", args).unwrap()["position"].clone()
    };
    let still = add(json!({ "animation": { "Static": 70.0 } }));
    let driven = add(json!({ "animation": { "Expression": "time * 30.0 + 70.0" } }));
    assert_eq!(driven, still);
}

#[test]
fn a_script_expression_on_a_shape_number_keeps_the_number_under_it() {
    let host = Bare(DocumentStore::new(Document::new()));
    let new = json!({ "name": "Main", "width": 200, "height": 100 });
    let comp = dispatch(&host, "comp.new", new).unwrap()["id"].clone();
    let comp: Uuid = comp.as_str().unwrap().parse().unwrap();
    let corner = |x: f64, y: f64| json!({ "pos": [x, y], "tan_in": [0, 0], "tan_out": [0, 0] });
    let mut item = json!({
        "name": "Line",
        "path": { "vertices": [corner(0.0, 0.0), corner(9.0, 9.0)], "closed": false },
        "stroke": [1.0, 0.0, 0.0, 1.0],
        "stroke_width": 4.0,
        "id": Uuid::now_v7(),
    });
    let args = json!({ "comp": "Main", "items": [item] });
    let layer = dispatch(&host, "shape.add", args).unwrap()["id"].clone();
    let mut write = |width: &str| {
        item["stroke_width"] = json!({
            "animation": { "Expression": width }, "expr": { "language": "javascript" }
        });
        let fields = json!({ "kind": { "Shape": { "contents": [item] } } });
        let args = json!({ "comp": "Main", "layer": layer, "fields": fields });
        dispatch(&host, "layer.write", args).unwrap()["warnings"].clone()
    };
    assert_eq!(write("value * 2"), json!(null));
    let doc = host.0.snapshot();
    let context = std::sync::Arc::new(lumit_core::expression::ExpressionContext {
        document: doc.clone(),
        ..lumit_core::expression::ExpressionContext::detached()
    });
    let lumit_core::model::LayerKind::Shape { contents } = &doc.comp(comp).unwrap().layers[0].kind
    else {
        panic!("not a shape");
    };
    let line = lumit_core::shape::modifier::items(contents)[0].clone();
    assert_eq!(line.stroke_width.value_in(0.0, &context), 8.0);
    let warned = write("thisComp.layer(\"Gone\").index");
    assert!(warned[0]
        .as_str()
        .unwrap()
        .starts_with("Line.stroke_width failed"));
}
