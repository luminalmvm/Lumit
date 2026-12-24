use super::*;

#[test]
fn a_plugin_that_holds_another_frame_is_given_that_frame() {
    let _ledger = image_ledger();
    let Some((_root, bundle, report)) = a_described_bundle("a_plugin_that_holds") else {
        return;
    };
    let name = "com.lumitlab.testplug.identity";
    let plugin = plugin_of(&bundle, name);
    let instance = Instance::create(
        plugin,
        &described(&report, name).descriptor,
        Context::Filter,
        &ParamSnapshot::new(),
    )
    .expect("an instance");
    let held = Frame16::black(9, 4).expect("a frame");
    let mut request = RenderRequest::filter(2.0, a_test_frame(9, 4));
    request.neighbours = vec![(-1, a_test_frame(9, 4)), (-2, held.clone())];
    let token = Epoch::new().token();
    let shown = crate::render::render(plugin, &instance, &request, &token).expect("it rendered");
    assert!(
        shown.frame.pixels() == held.pixels(),
        "frame 0 is held at 2"
    );
    instance.destroy(plugin).expect("destroyed");
}
