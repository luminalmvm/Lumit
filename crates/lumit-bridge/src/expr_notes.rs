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
        (Value::Array(was), Value::Array(now)) if now.iter().any(holds_expression) => {
            let from = sources(was, now);
            for (from, to) in from.into_iter().zip(now) {
                if let Some(from) = from {
                    carry(&was[from], to);
                }
            }
        }
        _ => {}
    }
}

fn sources(was: &[Value], now: &[Value]) -> Vec<Option<usize>> {
    let bare = |items: &[Value]| items.iter().map(without_notes).collect::<Vec<_>>();
    let (before, after) = (bare(was), bare(now));
    let mut taken = vec![false; was.len()];
    let mut out: Vec<Option<usize>> = vec![None; now.len()];
    let mut pair = |same: &dyn Fn(usize, usize) -> bool| {
        for (j, from) in out.iter_mut().enumerate() {
            if from.is_none() {
                *from = (0..was.len()).find(|&i| !taken[i] && same(i, j));
                if let Some(i) = *from {
                    taken[i] = true;
                }
            }
        }
    };
    let alike = |field: &str, i: usize, j: usize| {
        was[i].get(field).is_some() && was[i].get(field) == now[j].get(field)
    };
    pair(&|i, j| alike("id", i, j));
    let loose = |i: usize, j: usize| was[i].get("id").is_none() && now[j].get("id").is_none();
    pair(&|i, j| loose(i, j) && i == j && before[i] == after[j]);
    pair(&|i, j| loose(i, j) && before[i] == after[j]);
    pair(&|i, j| loose(i, j) && (alike("tag", i, j) || alike("name", i, j)));
    let level = was.len() == now.len();
    pair(&|i, j| loose(i, j) && level && i == j);
    for (j, from) in out.iter_mut().enumerate() {
        *from = from.or_else(|| (0..was.len()).find(|&i| loose(i, j) && before[i] == after[j]));
    }
    out
}

fn without_notes(node: &Value) -> Value {
    if is_expression(node) {
        return node["animation"].clone();
    }
    match node {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, v)| (name.clone(), without_notes(v)))
            .collect(),
        Value::Array(items) => items.iter().map(without_notes).collect(),
        still => still.clone(),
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::keep;
    use lumit_core::anim::{Animation, Property};
    use lumit_core::text::TextAnimator;

    #[test]
    fn a_value_under_an_expression_follows_its_animator() {
        let put = |value: f64, note: bool| {
            let mut a = TextAnimator::new("Fade");
            a.opacity = Property::fixed(value);
            let mut p = Property::fixed(if note { 40.0 } else { 0.0 });
            p.set_animation(Animation::Expression("value".into()));
            a.rotation = p;
            a
        };
        let was = vec![put(1.0, false), put(2.0, true)];
        let held = |list: &[TextAnimator], i: usize| list[i].rotation.underneath(0.0);
        let sent = |v: f64| put(v, false);
        let first_gone = keep(&was, vec![sent(2.0)]);
        assert_eq!(held(&first_gone, 0), Some(40.0));
        let doubled = keep(&was, vec![sent(1.0), sent(2.0), sent(2.0)]);
        assert_eq!(held(&doubled, 2), Some(40.0));
    }
}
