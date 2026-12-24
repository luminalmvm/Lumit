use crate::fx::params::{ParamId, Params, Value};
use crate::fx::registry::ResolveCx;

const PACE: ParamId = ParamId::new("derived.pace");

pub(super) fn push_pace(cx: &ResolveCx<'_>, row: &str, push: &mut dyn FnMut(ParamId, Value)) {
    if let Some(rate) = (cx.inst).mean_rate(row, (0.0, cx.lt), cx.context.clone()) {
        push(PACE, Value::Float(rate as f32));
    }
}

pub(super) fn pace(p: Params<'_>, now: f32) -> f32 {
    p.float(PACE, now)
}
