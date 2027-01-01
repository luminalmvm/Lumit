#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used)]

use lumit_gpu::{device::Fault, GpuContext};
use std::sync::mpsc::channel;
use std::time::Duration;

fn copies(ctx: &GpuContext) -> wgpu::CommandBuffer {
    let make = |usage| {
        ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4096,
            usage,
            mapped_at_creation: false,
        })
    };
    let from = make(wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST);
    let to = make(wgpu::BufferUsages::COPY_DST);
    ctx.queue.write_buffer(&from, 0, &[7; 4096]);
    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_buffer_to_buffer(&from, 0, &to, 0, 4096);
    encoder.finish()
}

#[test]
fn a_card_lost_mid_submit_does_not_hold_the_thread() {
    let Ok(ctx) = GpuContext::headless() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (tell, told) = channel();
    std::thread::spawn(move || {
        ctx.submit([copies(&ctx)]);
        let work = copies(&ctx);
        let before = wgpu::core::FAILED_SUBMISSIONS.get();
        wgpu::core::LOSE_NEXT_SUBMIT.set(true);
        ctx.submit([work]);
        assert_eq!(wgpu::core::FAILED_SUBMISSIONS.get(), before + 1);
        let _ = tell.send(ctx.device_lost());
    });
    assert_eq!(
        told.recv_timeout(Duration::from_secs(60)),
        Ok(true),
        "the submit came back and the loss is known"
    );
    let ctx = GpuContext::headless().unwrap();
    ctx.submit([copies(&ctx)]);
    ctx.device.poll(wgpu::Maintain::Wait);
    assert!(!ctx.device_lost(), "a new device works");
}

#[test]
fn a_frame_refused_by_a_lost_device_is_drawn_again() {
    let Ok(ctx) = GpuContext::headless() else {
        lumit_gpu::no_adapter();
        return;
    };
    ctx.device.set_device_lost_callback(|_, _| {});
    ctx.watch_faults();
    ctx.device.destroy();
    drop(copies(&ctx));
    let fault = ctx.faults();
    assert!(matches!(fault, Some(Fault::Starved(_))), "{fault:?}");
    assert!(ctx.device_lost(), "known before the driver says so");
}

#[test]
fn a_new_device_is_not_taken_for_the_lost_one() {
    let (Ok(lost), Ok(new)) = (GpuContext::headless(), GpuContext::headless()) else {
        lumit_gpu::no_adapter();
        return;
    };
    assert!(lost.device != new.device);
    assert!(lost.device == lost.device.clone());
}

#[test]
fn work_that_outlasts_a_wait_is_waited_for_again() {
    let Ok(ctx) = GpuContext::headless() else {
        lumit_gpu::no_adapter();
        return;
    };
    ctx.submit([copies(&ctx)]);
    wgpu::core::LATE_WAITS.set(3);
    let done = ctx.device.poll(wgpu::Maintain::Wait);
    assert_eq!(
        wgpu::core::LATE_WAITS.get(),
        0,
        "it asked until it was done"
    );
    assert!(done.is_queue_empty() && !ctx.device_lost());

    ctx.submit([copies(&ctx)]);
    wgpu::core::LATE_WAITS.set(u32::MAX);
    let wait = || ctx.device.poll(wgpu::Maintain::Wait);
    let gave_up = std::panic::catch_unwind(std::panic::AssertUnwindSafe(wait));
    wgpu::core::LATE_WAITS.set(0);
    assert!(gave_up.is_err() && ctx.device_lost(), "and not for ever");
}

#[test]
fn a_full_card_refusing_filled_buffers_stops_nothing() {
    use wgpu::util::{BufferInitDescriptor, DeviceExt};
    let Ok(ctx) = GpuContext::headless() else {
        lumit_gpu::no_adapter();
        return;
    };
    let before = wgpu::core::FAILED_SUBMISSIONS.get();
    for _ in 0..8 {
        let refused = ctx.device.create_buffer_init(&BufferInitDescriptor {
            label: Some("Not enough memory"),
            contents: &[7; 64],
            usage: wgpu::BufferUsages::empty(),
        });
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.clear_buffer(&refused, 0, None);
        ctx.submit([encoder.finish()]);
    }
    assert_eq!(wgpu::core::FAILED_SUBMISSIONS.get(), before + 8);
    ctx.submit([copies(&ctx)]);
    ctx.device.poll(wgpu::Maintain::Wait);
    assert!(!ctx.device_lost(), "the card draws once there is room");
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
#[test]
fn a_lost_renderer_comes_back_on_the_windows_device() {
    use lumit_gpu::desktop_device::{window_draws, DesktopDevice};
    const ALONE: &str = "LUMIT_WINDOW_DEVICE_TEST";
    if std::env::var_os(ALONE).is_none() {
        let name = "lost_card::a_lost_renderer_comes_back_on_the_windows_device";
        let alone = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(ALONE, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&alone.stdout);
        let passed = alone.status.success() && said.contains("1 passed");
        assert!(passed, "{said}{}", String::from_utf8_lossy(&alone.stderr));
        return;
    }
    let Ok(_window) = DesktopDevice::open(None) else {
        lumit_gpu::no_adapter();
        return;
    };
    for _ in 0..3 {
        let lost = GpuContext::headless().unwrap();
        let shown = lost.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        lost.submit([copies(&lost)]);
        lost.simulate_device_loss();
        assert!(lost.device_lost());
        #[allow(unsafe_code)]
        // SAFETY: only asks whether the image is still there.
        let there =
            unsafe { shown.as_hal::<wgpu::hal::api::Vulkan, _, _>(|texture| texture.is_some()) };
        assert!(there, "the window may still be drawing it");

        let new = GpuContext::headless().unwrap();
        assert!(!new.device_lost() && new.device != lost.device);
        assert!(window_draws(&new), "the window can draw its pictures");
        drop((lost, shown));
        new.submit([copies(&new)]);
        new.device.poll(wgpu::Maintain::Wait);
        assert!(!new.device_lost());
    }
}
