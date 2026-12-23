use lumit_core::anim::{Animation, Property, KEYS_UNDER_EXPRESSION};
use lumit_core::expression::script::SLOT_KEY;
use serde_json::Value;

pub(crate) fn keep<T>(was: &T, now: T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let Ok(mut to) = serde_json::to_value(&now) else {
        return now;
    };
    if !holds_expression(&to) {
        return now;
    }
    let Ok(from) = serde_json::to_value(was) else {
        return now;
    };
    carry(&from, &mut to);
    serde_json::from_value(to).unwrap_or(now)
}

fn is_expression(node: &Value) -> bool {
    node.get("animation")
        .is_some_and(|a| a.get("Expression").is_some())
}

fn holds_expression(node: &Value) -> bool {
    is_expression(node)
        || match node {
            Value::Object(fields) => fields.values().any(holds_expression),
            Value::Array(items) => items.iter().any(holds_expression),
            _ => false,
        }
}

fn carry(was: &Value, now: &mut Value) {
    if is_expression(now) {
        if let Some(kept) = noted(was, now) {
            *now = kept;
        }
        return;
    }
    match (was, now) {
        (Value::Object(was), Value::Object(now)) => {
            for (name, to) in now {
                if let Some(from) = was.get(name) {
                    carry(from, to);
                }
            }
        }
        (Value::Array(was), Value::Array(now)) => {
            for (i, to) in now.iter_mut().enumerate() {
                let same = |field: &str| {
                    let mark = to.get(field)?;
                    was.iter().find(|w| w.get(field) == Some(mark))
                };
                let from = match to.get("id") {
                    Some(_) => same("id"),
                    None => same("name").or_else(|| was.get(i)),
                };
                if let Some(from) = from {
                    carry(from, to);
                }
            }
        }
        _ => {}
    }
}

fn noted(was: &Value, now: &Value) -> Option<Value> {
    let mut kept = match was.as_f64() {
        Some(still) => Property::fixed(still),
        None => serde_json::from_value(was.clone()).ok()?,
    };
    let to: Property = serde_json::from_value(now.clone()).ok()?;
    let sent = to
        .extra
        .get(SLOT_KEY)
        .is_some_and(|note| note.get(KEYS_UNDER_EXPRESSION).is_some());
    let was_expression = matches!(kept.animation, Animation::Expression(_));
    let (language, keys) = (to.expression_language(), to.keys_under_expression());
    kept.set_animation(to.animation);
    kept.set_expression_language(language);
    if was_expression && sent {
        kept.set_keys_under_expression(&keys.unwrap_or_default());
    }
    serde_json::to_value(kept).ok()
}
