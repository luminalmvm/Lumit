use super::*;
use lumit_core::fx::params::{ParamId, Params};
use lumit_core::model::FileParam;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Told(Mutex<Vec<Option<PropValue>>>);

impl PluginHost for Told {
    fn render(
        &self,
        _instance: uuid::Uuid,
        _time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        _neighbours: &[(i32, Frame16)],
    ) -> Rendering {
        self.0.lock().unwrap().push(params.get("lutPath").cloned());
        Rendering {
            frame: source,
            error: None,
        }
    }

    fn frames_needed(
        &self,
        _instance: uuid::Uuid,
        _time: f64,
        params: &ParamSnapshot,
    ) -> Option<Vec<i32>> {
        self.0.lock().unwrap().push(params.get("lutPath").cloned());
        None
    }

    fn press(
        &self,
        _instance: uuid::Uuid,
        _time: f64,
        _params: &ParamSnapshot,
        _name: &str,
        _source: Frame16,
    ) -> Result<crate::instance::Settled, String> {
        Err("no buttons".to_owned())
    }
}

#[test]
fn a_file_picked_for_a_plugin_reaches_it() {
    let Some((_root, _bundle, report)) = a_described_bundle("a_file_picked_for") else {
        return;
    };
    let descriptor = &found(&report, "com.lumitlab.testplug", 1)
        .expect("described")
        .descriptor;
    let schema = a_leaked_schema(&report, "com.lumitlab.testplug", 1);
    let host = Arc::new(Told::default());
    let def = OfxEffectDef::new(descriptor, schema, host.clone());
    let mut inst = lumit_core::fx::builtins::instantiate("blur").expect("an effect");
    inst.params = vec![lumit_core::model::EffectParam::new(
        "lutPath",
        EffectValue::File(FileParam::single("C:/looks/warm.cube")),
    )];
    let mut kept = ParamSnapshot::new();
    let saved = PropValue::string("C:/looks/cold.cube").unwrap();
    kept.set("lutPath", saved);
    inst.set_plugin_state(&bincode::serialize(&kept).unwrap());
    let cx = lumit_core::fx::registry::ResolveCx {
        inst: &inst,
        lt: 0.0,
        diag_px: 100.0,
        px_scale: 1.0,
        markers: &lumit_core::fx::markers::MarkerContext::NONE,
        context: Arc::new(lumit_core::expression::ExpressionContext::detached()),
    };
    let mut bag: Vec<(ParamId, Value)> = Vec::new();
    def.resolve_derived(&cx, &mut |id, value| bag.push((id, value)));
    let mut rgba = [0.5_f32; 4];
    def.apply_cpu_at(inst.id, 0.0, &mut rgba, 1, 1, Params::new(&bag));
    def.frames_needed(&inst, 0.0);
    def.apply_cpu_at(inst.id, 0.0, &mut rgba, 1, 1, Params::EMPTY);

    let picked = PropValue::string("C:/looks/warm.cube").ok();
    let unset = PropValue::string("").ok();
    assert_eq!(*host.0.lock().unwrap(), [picked.clone(), picked, unset]);
}
