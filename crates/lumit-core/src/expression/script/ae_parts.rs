use crate::anim::Property;
use crate::fx::effects::custom_controls::{self, CustomControls};
use crate::fx::registry::EffectMetadata;
use crate::model::EffectInstance;

pub(super) struct Parts<'a> {
    pub(super) props: [Option<&'a Property>; 4],
    pub(super) tail: [Option<f64>; 3],
}

pub(super) fn find_param(inst: &EffectInstance, name: &str) -> Option<(usize, Option<usize>)> {
    let at = |id: &str| inst.params.iter().position(|p| p.id == id);
    let name = name.trim();
    let control = custom_controls::id_of(inst, name).and_then(at);
    let direct = || {
        (inst.effect.match_name == CustomControls::SCHEMA.match_name)
            .then(|| at(name))
            .flatten()
    };
    if let Some(i) = control.or_else(direct) {
        return Some((i, None));
    }
    if let Some(def) = crate::fx::registry::installed::Definition::get(&inst.effect.match_name) {
        let row = def
            .rows(inst)
            .find(|row| row.label.eq_ignore_ascii_case(name));
        if let Some(i) = row.and_then(|row| at(row.id)) {
            return Some((i, None));
        }
        let stem = name.to_ascii_lowercase().replace(' ', "_");
        let pair = def.fixed().and_then(|fixed| {
            fixed
                .schema()
                .pairs()
                .find(|pair| pair.stem == stem || (pair.stem == "anchor" && stem == "anchor_point"))
        });
        if let Some(pair) = pair {
            if let (Some(x), Some(y)) = (at(pair.x), at(pair.y)) {
                return Some((x, Some(y)));
            }
        }
    }
    at(name)
        .or_else(|| {
            inst.params.iter().position(|p| {
                p.extra
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|kept| kept.eq_ignore_ascii_case(name))
            })
        })
        .map(|i| (i, None))
}

impl<'a> Parts<'a> {
    pub(super) fn one(p: &'a Property) -> Self {
        Parts {
            props: [Some(p), None, None, None],
            tail: [None; 3],
        }
    }

    pub(super) fn two(x: &'a Property, y: &'a Property) -> Self {
        Parts {
            props: [Some(x), Some(y), None, None],
            tail: [None; 3],
        }
    }

    pub(super) fn fixed(value: f64) -> Self {
        Parts {
            props: [None; 4],
            tail: [Some(value), None, None],
        }
    }
}
