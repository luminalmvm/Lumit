use lumit_core::anim::Property;
use lumit_core::model::{EffectInstance, EffectValue};

use crate::schema::{Side, ValueRoute};

pub(super) fn to_frame(routes: &[ValueRoute], fresh: &mut EffectInstance, width: f64, height: f64) {
    for param in &mut fresh.params {
        let side = routes
            .iter()
            .find(|route| route.row == param.id)
            .and_then(|route| route.share);
        let Some(side) = side else {
            continue;
        };
        let across = match side {
            Side::Width => width,
            Side::Height => height,
        };
        if let EffectValue::Float(value) = &mut param.value {
            *value = Property::fixed(value.value_at(0.0) * across / side.nominal());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use lumit_core::fx::builtins::default_param_value;
    use lumit_core::model::EffectParam;

    use super::*;
    use crate::describe::{ParamDescription, PluginDescriptor};
    use crate::ffi::{coordinates, double_types, param_types, prop_keys as keys};
    use crate::instance::ParamSnapshot;
    use crate::props::PropValue;
    use crate::schema::{schema_of, value_routes};
    use crate::suites::parameter::param_property_set;

    #[test]
    fn a_size_given_as_a_share_of_the_frame_lands_as_the_whole_frame() {
        let mut props = param_property_set("size", param_types::DOUBLE_2D);
        let offered = props
            .get_string(keys::PARAM_DEFAULT_COORDINATES, 0)
            .unwrap();
        assert_eq!(offered.to_str().unwrap(), coordinates::CANONICAL);
        for (key, value) in [
            (keys::PARAM_DOUBLE_TYPE, double_types::XY),
            (keys::PARAM_DEFAULT_COORDINATES, coordinates::NORMALISED),
        ] {
            props.set(key, PropValue::string(value).unwrap());
        }
        props.set(keys::PARAM_DEFAULT, PropValue::Double(vec![1.0, 0.5]));
        let descriptor = PluginDescriptor {
            identifier: "test.share".to_owned(),
            version: (1, 0),
            grouping: String::new(),
            label: "Share test plugin".to_owned(),
            contexts: vec![crate::describe::Context::Filter],
            params: vec![ParamDescription {
                name: "size".to_owned(),
                param_type: param_types::DOUBLE_2D.to_owned(),
                props,
            }],
            clips: Vec::new(),
            temporal: false,
            render_thread_safety: None,
        };
        let held = ParamSnapshot::from_defaults(&descriptor);
        assert_eq!(
            held.get("size"),
            Some(&PropValue::Double(vec![1920.0, 540.0]))
        );
        let mut fresh = lumit_core::fx::builtins::instantiate("blur").unwrap();
        fresh.params = schema_of(&descriptor)
            .unwrap()
            .params
            .iter()
            .map(|row| EffectParam::new(row.id, default_param_value(&row.kind).unwrap()))
            .collect();
        to_frame(&value_routes(&descriptor), &mut fresh, 640.0, 360.0);
        let at = |id: &str| match &fresh.params.iter().find(|p| p.id == id).unwrap().value {
            EffectValue::Float(value) => value.value_at(0.0),
            _ => panic!("a number"),
        };
        assert_eq!((at("size_x"), at("size_y")), (640.0, 180.0));
    }
}
