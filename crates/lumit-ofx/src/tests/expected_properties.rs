use super::*;
use crate::ffi::{param_types, prop_keys as keys};

#[test]
fn an_effect_is_told_where_it_is_installed() {
    let Some((root, bundle, _)) = a_described_bundle("an_effect_is_told_where") else {
        return;
    };
    let plugin = plugin_of(&bundle, "com.lumitlab.testplug.identity");
    let props = crate::describe::base_property_set(plugin);
    let told = props.get_string(keys::FILE_PATH, 0).expect("a path");
    let told = Path::new(told.to_str().expect("text"));
    assert!(told.starts_with(&root) && told.is_dir(), "{told:?}");
    assert!(told.to_string_lossy().ends_with(".ofx.bundle"), "{told:?}");
    for key in [
        keys::PARAM_PAGE_ORDER,
        keys::CLIP_PREFERENCES_SLAVE_PARAM,
        keys::OPENGL_PIXEL_DEPTH,
    ] {
        assert_eq!(props.dimension(key), Ok(0), "{key}");
    }
}

#[test]
fn a_parameter_answers_what_the_support_library_reads() {
    for param_type in param_types::ALL {
        let props = crate::suites::parameter::param_property_set("amount", param_type);
        for (key, value) in [
            (keys::PARAM_IS_ANIMATING, 0),
            (keys::PARAM_IS_AUTO_KEYING, 0),
            (keys::PARAM_PERSISTENT, 1),
            (keys::PARAM_EVALUATE_ON_CHANGE, 1),
        ] {
            assert_eq!(props.get_int(key, 0), Ok(value), "{param_type} {key}");
        }
    }
    let number = crate::suites::parameter::param_property_set("amount", param_types::DOUBLE);
    assert_eq!(number.get_double(keys::PARAM_INCREMENT, 0), Ok(1.0));
    assert_eq!(number.get_int(keys::PARAM_DIGITS, 0), Ok(2));
}
