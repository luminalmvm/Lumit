use super::*;

fn written(effect: &str, id: &str, says: &str) -> f32 {
    let mut e = instantiate(effect).expect("catalogue");
    for p in e.params.iter_mut().filter(|p| p.id == id) {
        p.value = EffectValue::Float(Property {
            animation: Animation::Expression(says.into()),
            extra: serde_json::Map::new(),
        });
    }
    let bag = resolve_bag(&[e], 0.0, 1000.0, 1.0, &MarkerContext::NONE);
    let p = Params::new(&bag);
    match (effect, id) {
        ("blur", _) => effects::blur::Blur::read(p).radius,
        (_, "angle") => effects::directional_blur::DirectionalBlur::read(p).angle,
        _ => effects::directional_blur::DirectionalBlur::read(p).length,
    }
}

#[test]
fn an_expression_stays_inside_the_limits_a_typed_value_has() {
    assert_eq!(written("blur", "radius", "300"), 300.0);
    assert_eq!(written("blur", "radius", "1000000000"), 2000.0);
    assert_eq!(written("blur", "radius", "-5"), 0.0);
    assert_eq!(written("directional_blur", "length", "5000"), 5000.0);
}

#[test]
fn an_angle_keeps_turning_past_its_limit() {
    assert_eq!(written("directional_blur", "angle", "3600"), 3600.0);
    assert_eq!(written("directional_blur", "angle", "36090"), 90.0);
    assert_eq!(written("directional_blur", "angle", "-7290"), -90.0);
}
