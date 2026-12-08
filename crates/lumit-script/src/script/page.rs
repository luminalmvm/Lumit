use std::cell::RefCell;

use serde::Deserialize;
use serde_json::{json, Value};
use wasm_bindgen::closure::ScopedClosure;
use wasm_bindgen::prelude::{wasm_bindgen, JsValue};

use super::{frame_on, keep, place, rate_of, Desk, Place, Setup, AE_JS, LUMIT_JS, SCRIPTUI_JS};
use crate::commands::COMMANDS;
use crate::ScriptError;

const FILE: &str = "script";

#[wasm_bindgen]
extern "C" {
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(catch, js_namespace = lumitScript, js_name = run)]
    fn page_run(
        source: &str,
        lumit: &str,
        ae: &str,
        scriptui: &str,
        commands: &str,
        args: &str,
        path: Option<String>,
        ask: &ScopedClosure<'_, dyn Fn(String, String, String) -> String>,
    ) -> Result<String, JsValue>;
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Ended {
    ok: bool,
    value: Option<String>,
    error: bool,
    message: String,
    name: Option<String>,
    stack: String,
}

pub(super) fn evaluate(
    desk: &Desk<'_>,
    setup: &Setup,
    source: &str,
) -> Result<Value, (ScriptError, Place)> {
    let thrown = RefCell::new(None);
    let ask = |kind: String, a: String, b: String| match answer(desk, &kind, a, b) {
        Ok(value) => format!("={value}"),
        Err(e) => {
            let said = json!({ "message": e.to_string(), "code": e.code() });
            *thrown.borrow_mut() = Some(e);
            format!("!{said}")
        }
    };
    let ask: ScopedClosure<'_, dyn Fn(String, String, String) -> String> =
        ScopedClosure::borrow(&ask);
    let commands = json!(COMMANDS.iter().map(|c| c.name).collect::<Vec<_>>());
    let path = setup
        .path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    let ended = page_run(
        &format!("{source}\n//# sourceURL={FILE}"),
        LUMIT_JS,
        AE_JS,
        SCRIPTUI_JS,
        &commands.to_string(),
        &json!(setup.args).to_string(),
        path,
        &ask,
    )
    .ok()
    .and_then(|text| serde_json::from_str::<Ended>(&text).ok())
    .ok_or_else(|| {
        let error = ScriptError::Failed("The script could not start.".into());
        (error, None)
    })?;
    if ended.ok {
        return Ok(ended
            .value
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null));
    }
    if !ended.error {
        return Err((ScriptError::Failed(ended.message), None));
    }
    let at = place(&ended.stack, FILE);
    let error = match thrown.borrow_mut().take() {
        Some(t) if t.to_string() == ended.message => t,
        _ => ScriptError::Failed(match ended.name.as_deref() {
            None | Some("" | "Error") => ended.message,
            Some(kind) => format!("{kind}: {}", ended.message),
        }),
    };
    Err((error, at))
}

fn answer(desk: &Desk<'_>, kind: &str, a: String, b: String) -> Result<Value, ScriptError> {
    let number = |text: &str| {
        text.parse::<f64>()
            .map_err(|_| ScriptError::BadArgs(format!("{text} is not a number.")))
    };
    match kind {
        "log" => {
            keep(&desk.log, a);
            Ok(Value::Null)
        }
        "rateOf" => rate_of(number(&a)?),
        "frameOn" => {
            let (num, den): (u32, u32) =
                serde_json::from_str(&b).map_err(|e| ScriptError::BadArgs(e.to_string()))?;
            frame_on(number(&a)?, num, den).map(Value::from)
        }
        _ => desk.native(kind, a, b),
    }
}
