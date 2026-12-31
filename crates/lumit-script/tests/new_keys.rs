#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use lumit_core::anim::SideInterp;
use lumit_core::model::{Composition, Document, Layer};
use lumit_core::store::DocumentStore;
use lumit_script::{script::run, script::RunOptions, ExportStatus, Host, ScriptError};
use uuid::Uuid;

struct Keyed(DocumentStore, SideInterp);

fn none<T>() -> Result<T, ScriptError> {
    Err(ScriptError::Failed("not here".into()))
}

impl Host for Keyed {
    fn store(&self) -> &DocumentStore {
        &self.0
    }
    fn new_key_side(&self) -> SideInterp {
        self.1
    }
    fn path(&self) -> Option<PathBuf> {
        None
    }
    fn save(&self, _: Option<&Path>) -> Result<PathBuf, ScriptError> {
        none()
    }
    fn render_frame(&self, _: Uuid, _: u64, _: f32, _: &Path) -> Result<(u32, u32), ScriptError> {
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
fn an_after_effects_script_reads_the_type_its_new_keys_take() {
    let bezier = SideInterp::Bezier {
        speed: 0.0,
        influence: 1.0 / 3.0,
    };
    for (side, name, half) in [
        (SideInterp::Linear, "LINEAR", 50),
        (SideInterp::Hold, "HOLD", 0),
        (bezier, "BEZIER", 50),
    ] {
        let host = Keyed(DocumentStore::new(Document::new()), side);
        let script = format!(
            r#"var comp = app.project.items.addComp("Shot", 1920, 1080, 1, 4, 30);
var fade = comp.layers.addSolid([1, 0, 0], "Dot", 100, 100, 1).transform.opacity;
fade.setValuesAtTimes([0, 1], [0, 100]);
var T = KeyframeInterpolationType;
if (fade.keyInInterpolationType(1) !== T.{name}) throw new Error("in");
if (fade.keyOutInterpolationType(1) !== T.{name}) throw new Error("out");
if (fade.valueAtTime(0.5, false) !== {half}) throw new Error("half");
fade.setInterpolationTypeAtKey(1, T.LINEAR);
if (fade.keyOutInterpolationType(1) !== T.LINEAR) throw new Error("set");
"#
        );
        run(&host, &script, RunOptions::default())
            .result
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}
