use std::collections::BTreeMap;
use std::ffi::CString;

use lumit_core::fx::params::{ParamId, Params, Value};
use lumit_core::model::{EffectInstance, EffectValue};
use parking_lot::Mutex;

use super::hash_of;
use crate::ffi::param_types;
use crate::instance::ParamSnapshot;
use crate::props::PropValue;
use crate::schema::ValueRoute;

static PICKED: Mutex<BTreeMap<i32, CString>> = Mutex::new(BTreeMap::new());

fn files(routes: &[ValueRoute]) -> impl Iterator<Item = &ValueRoute> {
    routes
        .iter()
        .filter(|route| route.param_type == param_types::STRING)
}

fn id_of(route: &ValueRoute) -> ParamId {
    ParamId::new(&format!("derived.file.{}", route.row))
}

fn picked(inst: &EffectInstance, route: &ValueRoute, lt: f64) -> Option<CString> {
    let param = inst.params.iter().find(|param| param.id == route.row)?;
    let EffectValue::File(file) = &param.value else {
        return None;
    };
    CString::new(file.path_at(lt)?).ok()
}

pub(super) fn into_bag(
    routes: &[ValueRoute],
    inst: &EffectInstance,
    lt: f64,
    push: &mut dyn FnMut(ParamId, Value),
) {
    for route in files(routes) {
        if let Some(path) = picked(inst, route, lt) {
            let name = hash_of(path.as_bytes()) as i32;
            PICKED.lock().insert(name, path);
            push(id_of(route), Value::Int(name));
        }
    }
}

pub(super) fn out_of_bag(routes: &[ValueRoute], bag: Params<'_>, snapshot: &mut ParamSnapshot) {
    for route in files(routes) {
        if let Some(Value::Int(name)) = bag.get(id_of(route)) {
            if let Some(path) = PICKED.lock().get(&name) {
                snapshot.set(&route.name, PropValue::String(vec![path.clone()]));
            }
        }
    }
}

pub(super) fn of_instance(
    routes: &[ValueRoute],
    inst: &EffectInstance,
    lt: f64,
    snapshot: &mut ParamSnapshot,
) {
    for route in files(routes) {
        if let Some(path) = picked(inst, route, lt) {
            snapshot.set(&route.name, PropValue::String(vec![path]));
        }
    }
}
