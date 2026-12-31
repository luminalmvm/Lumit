use super::*;

#[test]
fn a_trigger_with_an_expression_flashes() {
    let mut flash = instantiate("flash").expect("catalogue");
    for p in flash.params.iter_mut().filter(|p| p.id == "trigger") {
        p.value = EffectValue::Float(Property {
            animation: Animation::Expression("time / 4".into()),
            extra: serde_json::Map::new(),
        });
    }
    let read = |id: &str| (id == "trigger").then_some(0.25);
    assert_eq!(markers::manual_flash(&flash, 1.0, &read), 0.25);
}
