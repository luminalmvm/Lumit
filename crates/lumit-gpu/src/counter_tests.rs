use super::*;

/// A lost device is heard about.
///
/// The whole recovery path hangs off one flag, and the flag is raised by a
/// callback the driver owns — so the thing worth proving is that the wiring
/// carries real news, not that a boolean can be set. `simulate_device_loss`
/// destroys the device for real; if the callback were ever unhooked, or
/// wgpu stopped delivering it, this goes red and the worker's rebuild
/// silently stops happening.
#[test]
fn a_destroyed_device_reports_itself_lost() {
    let Some(ctx) = crate::test_support::lease() else {
        no_adapter();
        return;
    };
    assert!(!ctx.device_lost(), "a fresh device is not lost");
    // A handle taken *before* the loss must hear it too: the realiser and
    // the decode pool hold these, and a stale handle that still claimed to
    // be healthy is how half an engine carries on drawing into nothing.
    let handle = ctx.clone_handle();
    ctx.simulate_device_loss();
    assert!(ctx.device_lost(), "a destroyed device is lost");
    assert!(handle.device_lost(), "and so is every handle on it");
}

#[test]
fn a_read_the_device_is_lost_under_fails() {
    let Some(ctx) = crate::test_support::lease() else {
        no_adapter();
        return;
    };
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    ctx.queue.write_buffer(&buffer, 0, &[0; 4]);
    ctx.queue.submit([]);
    ctx.device.destroy();
    let read = crate::device::read_buffer::<u32>(&ctx, "lost", &buffer);
    assert_eq!(read, None);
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
