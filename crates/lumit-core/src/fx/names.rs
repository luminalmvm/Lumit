//! The name an effect goes by, and a free one for a copy.
//!
//! An expression or a link finds an effect by name and takes the first that
//! answers, so two effects on one layer must never share one.

use crate::model::{EffectInstance, Layer};
use std::collections::HashSet;

#[must_use]
pub fn name_of(inst: &EffectInstance) -> std::borrow::Cow<'_, str> {
    use super::registry::installed::Definition;
    use std::borrow::Cow;
    if let Some(name) = &inst.custom_name {
        return Cow::Borrowed(name);
    }
    let name = &inst.effect.match_name;
    match Definition::get(name) {
        Some(Definition::Fixed(def)) => Cow::Borrowed(def.schema().label),
        Some(Definition::Plugin(plugin)) => Cow::Owned(plugin.schema().label.clone()),
        None => Cow::Borrowed(name),
    }
}

pub fn label_now<'a>(labels: impl IntoIterator<Item = &'a str>, name: &'a str) -> &'a str {
    let now = name.to_ascii_lowercase().replace("speed", "frequency");
    let mut found = name;
    for label in labels {
        if label.eq_ignore_ascii_case(name) {
            return name;
        }
        if label.eq_ignore_ascii_case(&now) {
            found = label;
        }
    }
    found
}

/// Give each of `copies` a name no effect in `stack` or an earlier copy has,
/// "Glow 2" for a second Glow. A copy whose name is still free keeps it.
pub fn name_copies(stack: &[EffectInstance], copies: &mut [EffectInstance]) {
    let mut taken: Vec<String> = stack.iter().map(|e| name_of(e).to_lowercase()).collect();
    for copy in copies {
        if let Some(free) = free_name(&name_of(copy), &taken) {
            copy.custom_name = Some(free);
        }
        taken.push(name_of(copy).to_lowercase());
    }
}

pub fn name_layer_copy(layers: &[Layer], copy: &mut Layer) {
    let taken: Vec<String> = layers.iter().map(|l| l.name.to_lowercase()).collect();
    if let Some(free) = free_name(&copy.name, &taken) {
        copy.name = free;
    }
}

/// A name none of `taken` (kept in lower case) has, or `None` while `name`
/// itself is free. A name ending in a number counts on from it, so a copy of
/// "Mask 1" is "Mask 2"; any other gets " 2", or the next number free.
#[must_use]
pub fn free_name(name: &str, taken: &[String]) -> Option<String> {
    if !taken.contains(&name.to_lowercase()) {
        return None;
    }
    let (stem, from) = match name.rsplit_once(' ') {
        Some((stem, n)) if !stem.is_empty() => match n.parse::<u32>() {
            Ok(n) => (stem, n.saturating_add(1)),
            Err(_) => (name, 2),
        },
        _ => (name, 2),
    };
    let before = format!("{stem} ").to_lowercase();
    let used: HashSet<u32> = taken
        .iter()
        .filter_map(|t| t.strip_prefix(&before))
        .filter(|n| *n == "0" || !n.starts_with(['0', '+']))
        .filter_map(|n| n.parse().ok())
        .collect();
    (from..)
        .find(|n| !used.contains(n))
        .map(|n| format!("{stem} {n}"))
}
