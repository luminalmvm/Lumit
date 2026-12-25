use super::*;

#[allow(unsafe_code)]
#[test]
fn work_metal_gives_up_on_loses_the_device() {
    let Some(ctx) = crate::test_support::lease() else {
        no_adapter();
        return;
    };
    ctx.settle();
    assert!(!ctx.device_lost(), "work that finished loses nothing");
    let told = unsafe {
        ctx.device.as_hal::<wgpu::hal::api::Metal, _, _>(|device| {
            device.is_some_and(|device| device.refused().set("a test".into()).is_ok())
        })
    };
    assert!(told, "nothing had been refused before");
    ctx.settle();
    assert!(ctx.device_lost(), "the next look at the card hears of it");
}
