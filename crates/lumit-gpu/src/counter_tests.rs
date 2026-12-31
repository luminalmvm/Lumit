use super::*;

#[test]
fn a_read_the_device_is_lost_under_fails() {
    let Some(ctx) = crate::test_support::lease() else {
        no_adapter();
        return;
    };
    let engine = ColourEngine::new(&ctx);
    let read = engine
        .upload_display8(&ctx, &[0; 4], 1, 1, false)
        .map(|tex| engine.start_readback8(&ctx, &tex));
    ctx.simulate_device_loss();
    assert!(read.is_some_and(|mut read| read.wait(&ctx).is_err()));
}

#[test]
fn a_card_at_rest_keeps_no_upload_buffers() {
    let Some(ctx) = crate::test_support::lease() else {
        no_adapter();
        return;
    };
    let held = || ctx.ledger().used(lumit_budget::Tier::Ram);
    ctx.rest();
    let before = held();
    let picture = ColourEngine::new(&ctx).upload_display8(&ctx, &[0; 4], 1, 1, false);
    assert!(picture.is_some());
    ctx.settle();
    assert!(held() > before, "the buffer is kept for the next upload");
    ctx.rest();
    assert_eq!(held(), before);
}

#[cfg(target_os = "macos")]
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
