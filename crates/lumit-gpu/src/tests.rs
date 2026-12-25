use super::*;

/// **Frames made back to back wait for the card.** A fill that recorded
/// frames faster than the card ran them held every one of them: the
/// textures a frame drops are freed only once its commands have run. No
/// more than [`FRAMES_IN_FLIGHT`] may be left behind, however many are
/// made.
#[test]
fn frames_made_back_to_back_leave_at_most_two_with_the_card() {
    let Ok(ctx) = GpuContext::headless() else {
        return;
    };
    ctx.begin_frame();
    ctx.end_frame();
    assert_eq!(ctx.frames_in_flight(), 0);
    for made in 1..=8usize {
        ctx.begin_frame();
        drop(ctx.encoder("a frame"));
        ctx.end_frame();
        assert_eq!(ctx.frames_in_flight(), made.min(FRAMES_IN_FLIGHT));
    }
    // A nested comp and the next frame are drawn through handles of their
    // own: they count against the same card.
    let other = ctx.clone_handle();
    other.begin_frame();
    drop(other.encoder("a frame on another handle"));
    other.end_frame();
    assert_eq!(other.frames_in_flight(), FRAMES_IN_FLIGHT);
    assert_eq!(ctx.frames_in_flight(), FRAMES_IN_FLIGHT);
}

/// **A machine that is supposed to have an adapter must fail, not skip.**
///
/// Every kernel test here skips itself without an adapter, which is how a
/// Linux job that already installs Mesa's software Vulkan driver could go
/// green while running none of them: a skip and a pass look identical in
/// the summary. `LUMIT_REQUIRE_GPU` is what tells the difference, so the
/// rule it encodes is pinned here rather than only in a workflow file.
#[test]
fn requiring_an_adapter_is_opt_in_and_zero_still_means_skip() {
    assert!(!adapter_is_required(None), "a laptop keeps the polite skip");
    assert!(!adapter_is_required(Some("")), "an empty value is unset");
    assert!(!adapter_is_required(Some("0")), "0 turns it off explicitly");
    assert!(adapter_is_required(Some("1")), "CI sets 1");
    assert!(adapter_is_required(Some("yes")));
}

/// **What the card can do is not what the device will take.** A DX12
/// adapter reporting 8× while the device was opened without the
/// adapter-specific format features made an 8× project setting a
/// validation error at `create_texture`, and the frame came back empty.
#[test]
fn adapter_only_sample_counts_are_dropped_unless_the_device_enabled_them() {
    let card = wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X2
        | wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4
        | wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X8
        | wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE;

    let plain = usable_sample_flags(card, wgpu::Features::empty());
    assert_eq!(sample_count_from(plain, 8), 4, "8× is not guaranteed");
    assert_eq!(sample_count_from(plain, 2), 1, "nor is 2×");
    assert!(
        plain.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE),
        "unrelated flags survive the mask"
    );

    let asked = usable_sample_flags(
        card,
        wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES,
    );
    assert_eq!(
        sample_count_from(asked, 8),
        8,
        "a device that asked gets 8×"
    );
}

#[test]
fn colour_round_trip_is_within_one_lsb() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let engine = ctx.colour();

    let (w, h) = (16u32, 16u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..256u32 {
        rgba.push(i as u8);
        rgba.push((255 - i) as u8);
        rgba.push(((i * 7) % 256) as u8);
        rgba.push(255);
    }

    let src = engine.upload_srgb8(&ctx, &rgba, w, h);
    let linear = engine.linearise(&ctx, &src);
    let shown = engine.display(&ctx, &linear, DisplayParams::NEUTRAL);
    let back = engine.readback8(&ctx, &shown).unwrap();

    assert_eq!(back.len(), rgba.len());
    let mut worst = 0i16;
    for (i, (a, b)) in rgba.iter().zip(back.iter()).enumerate() {
        let d = (i16::from(*a) - i16::from(*b)).abs();
        worst = worst.max(d);
        assert!(d <= 1, "byte {i}: {a} → {b} (Δ{d})");
    }
    eprintln!("worst Δ = {worst}");
}

/// A smooth linear ramp, 4096 steps of it, through the deep display target:
/// far more than the 256 values an eight-bit read-back can hold, which is
/// the whole point of the sixteen-bit export path. Fails on the widened
/// eight-bit path — every value there is a multiple of 257.
#[test]
fn the_deep_display_keeps_more_than_eight_bits_of_a_gradient() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let engine = ctx.colour();
    let (w, h) = (64u32, 64u32);
    let mut linear = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..(w * h) {
        let v = i as f32 / ((w * h - 1) as f32);
        linear.extend_from_slice(&[v, v, v, 1.0]);
    }
    let src = crate::fx::common::upload_linear_f32(&ctx, &linear, w, h);

    let deep = engine.readback16(
        &ctx,
        &engine.display16(&ctx, &src, None, DisplayParams::NEUTRAL),
    );
    let deep = deep.unwrap();
    assert_eq!(deep.len(), (w * h * 4) as usize);
    let distinct: std::collections::BTreeSet<u16> = deep.chunks_exact(4).map(|p| p[0]).collect();
    assert!(
        distinct.len() > 256,
        "a sixteen-bit export must carry more than eight bits' worth: {} values",
        distinct.len()
    );
    assert!(
        deep.chunks_exact(4).any(|p| p[0] % 257 != 0),
        "values a widened byte could never produce"
    );

    let shallow = engine
        .readback8(&ctx, &engine.display(&ctx, &src, DisplayParams::NEUTRAL))
        .unwrap();
    let shallow: std::collections::BTreeSet<u8> = shallow.chunks_exact(4).map(|p| p[0]).collect();
    assert!(shallow.len() <= 256);
}

/// The deep display's hand-written sRGB curve is the hardware's own: the
/// same frame through both targets agrees to within a code of eight bits.
/// This is the guard on the one place a gamma curve is spelled twice.
#[test]
fn the_deep_display_agrees_with_the_eight_bit_one() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let engine = ctx.colour();
    let (w, h) = (16u32, 16u32);
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..256u32 {
        bytes.extend_from_slice(&[i as u8, (255 - i) as u8, ((i * 7) % 256) as u8, 255]);
    }
    let linear = engine.linearise(&ctx, &engine.upload_srgb8(&ctx, &bytes, w, h));
    let shallow = engine
        .readback8(&ctx, &engine.display(&ctx, &linear, DisplayParams::NEUTRAL))
        .unwrap();
    let deep = engine
        .readback16(
            &ctx,
            &engine.display16(&ctx, &linear, None, DisplayParams::NEUTRAL),
        )
        .unwrap();

    for (i, (a, b)) in shallow.iter().zip(deep.iter()).enumerate() {
        let narrowed = (f64::from(*b) * 255.0 / 65_535.0).round() as i16;
        let d = (i16::from(*a) - narrowed).abs();
        assert!(d <= 1, "channel {i}: 8-bit {a} vs deep {b} → {narrowed}");
    }
    assert_eq!(deep[3], 65_535);
}

#[cfg(windows)]
#[test]
fn a_start_up_marker_is_a_crash_only_once_its_process_has_gone() {
    let marker = std::env::temp_dir().join(format!(
        "lumit-gpu-test-vulkan-opening-{}",
        std::process::id()
    ));
    let held = crate::device::hold(&marker).expect("the marker is written");
    assert!(
        !crate::device::let_go(&marker),
        "a marker its running process holds is not a crash"
    );
    assert!(marker.exists(), "and is left to that process");
    assert!(
        std::fs::remove_file(&marker).is_ok(),
        "which clears it while it still holds it"
    );
    drop(held);
    assert!(!marker.exists(), "an open that ended leaves nothing");
    drop(crate::device::hold(&marker));
    assert!(
        crate::device::let_go(&marker),
        "a marker nothing holds is a crash"
    );
    assert!(!marker.exists(), "and is cleared once it is handled");
}

#[test]
fn a_card_that_refuses_the_usual_limits_is_asked_for_its_own() {
    let Ok(adapter) = crate::device::engine_adapter() else {
        crate::no_adapter();
        return;
    };
    let asked = std::cell::RefCell::new(Vec::new());
    let opened = crate::device::open(&adapter, |desc| {
        asked.borrow_mut().push(desc.required_limits.clone());
        match asked.borrow().len() {
            1 => Err(crate::GpuError::Device("limits refused".into())),
            _ => Ok(()),
        }
    });
    assert!(opened.is_ok());
    assert_eq!(
        asked.into_inner(),
        [crate::device::widest_texture(&adapter), adapter.limits()]
    );
}

#[cfg(windows)]
#[test]
fn a_start_up_crash_is_plain_once_and_lasting_only_when_it_repeats() {
    use crate::device::{driver_in, first_frame_in, start_in, Start};
    let dir = std::env::temp_dir().join(format!("lumit-gpu-test-plain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder for the test");
    let crash = || drop(crate::device::hold(&dir.join("vulkan-opening-1")));
    let file = dir.join("vulkan-plain");
    let concurrent_start = || {
        let marker = dir.join("vulkan-opening-2");
        let held = crate::device::hold(&marker).expect("a live process");
        let before = std::fs::read(&file).expect("a start-up stage");
        assert_eq!(start_in(&dir), Start::Normal);
        assert_eq!(std::fs::read(&file).expect("the same stage"), before);
        std::fs::remove_file(marker).expect("a clean exit");
        drop(held);
    };

    crash();
    assert_eq!(start_in(&dir), Start::Once);
    first_frame_in(&dir);
    assert_eq!(
        start_in(&dir),
        Start::Normal,
        "one false alarm costs one plain run"
    );
    assert_eq!(start_in(&dir), Start::Normal);
    assert!(
        !file.exists(),
        "and leaves nothing once a normal run has ended"
    );

    crash();
    assert_eq!(start_in(&dir), Start::Once);
    concurrent_start();
    first_frame_in(&dir);
    assert_eq!(start_in(&dir), Start::Normal);
    concurrent_start();
    crash();
    assert_eq!(
        start_in(&dir),
        Start::Lasting,
        "a crash that repeats after a plain run sticks"
    );
    driver_in(&dir, "10de 2c02 590.1");
    crash();
    assert_eq!(start_in(&dir), Start::Still);
    driver_in(&dir, "10de 2c02 590.1");
    assert_eq!(start_in(&dir), Start::Still, "while the driver is the same");
    driver_in(&dir, "10de 2c02 591.4");
    assert_eq!(start_in(&dir), Start::Normal, "and ends with a new driver");

    crash();
    assert_eq!(start_in(&dir), Start::Once);
    crash();
    assert_eq!(
        start_in(&dir),
        Start::Once,
        "a plain run that never drew is no proof"
    );

    std::fs::write(&file, [0xff, 0xfe, 0x00]).expect("a corrupt file");
    assert_eq!(
        start_in(&dir),
        Start::Normal,
        "a corrupt file reads as normal"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
