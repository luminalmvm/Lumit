use super::*;

#[test]
fn recycled_work_textures_stay_charged_and_clear_across_frames() {
    use lumit_budget::Tier;

    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let before = ctx.ledger().used(Tier::Vram);
    let one = crate::texture_bytes(ctx.working(), 64, 36);
    assert!(one > 0, "a 64x36 texture is not nothing");

    ctx.begin_frame();
    let a = upload_linear_f32(&ctx, &[1.0; 64 * 36 * 4], 64, 36);
    assert_eq!(
        ctx.ledger().used(Tier::Vram),
        before + one,
        "a new work texture must be charged"
    );

    let b = work_texture(&ctx, 64, 36, "ledger-b");
    assert_eq!(ctx.ledger().used(Tier::Vram), before + one * 2);

    ctx.recycle(a);
    let held = ctx.ledger().used(Tier::Vram);
    let again = work_texture(&ctx, 64, 36, "ledger-again");
    assert_eq!(
        ctx.ledger().used(Tier::Vram),
        held,
        "a texture out of the pool is memory already counted"
    );

    ctx.flush();
    let pixels = readback_linear_f32(&ctx, &again, 64, 36).expect("scratch readback");
    assert!(pixels.iter().all(|&channel| channel == 0.0));
    drop(again);
    let dirty = upload_linear_f32(&ctx, &[1.0; 64 * 36 * 4], 64, 36);
    let original = dirty.clone();
    ctx.recycle(dirty);
    drop(b);
    ctx.end_frame();
    assert_eq!(ctx.ledger().used(Tier::Vram), before + one);

    let next = ctx.clone_handle();
    next.try_begin_frame(one)
        .expect("reuse the reserved work texture");
    assert_eq!(ctx.ledger().used(Tier::Vram), before + one);
    let kept = work_texture(&next, 64, 36, "next-frame");
    assert_eq!(kept, original);
    assert_eq!(ctx.ledger().used(Tier::Vram), before + one);
    next.flush();
    let pixels = readback_linear_f32(&next, &kept, 64, 36).expect("scratch readback");
    assert!(pixels.iter().all(|&channel| channel == 0.0));
    drop((kept, original));
    next.end_frame();
    assert_eq!(ctx.ledger().used(Tier::Vram), before);
}

#[test]
fn a_frame_that_will_not_fit_is_refused_before_it_starts() {
    use lumit_budget::{BudgetError, Tier};

    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let was = ctx.ledger().budget(Tier::Vram);
    ctx.ledger().set_budget(Tier::Vram, 4096);

    ctx.try_begin_frame(1024).expect("a small frame fits");
    assert!(ctx.ledger().used(Tier::Vram) >= 1024);
    let reserved = ctx.ledger().used(Tier::Vram);
    ctx.charge_vram(512);
    assert_eq!(ctx.ledger().used(Tier::Vram), reserved);
    ctx.charge_vram(768);
    assert_eq!(ctx.ledger().used(Tier::Vram), reserved + 256);
    ctx.end_frame();

    let held = ctx.ledger().used(Tier::Vram);
    ctx.try_begin_frame(3072).expect("nested frame fits");
    ctx.charge_vram(512);
    let child = ctx.child_composite();
    child.try_begin_frame(2560).expect("already reserved");
    assert_eq!(ctx.ledger().used(Tier::Vram), held + 3072);
    child.charge_vram(1024);
    let inner = child.child_composite();
    inner.try_begin_frame(2048).expect("only the difference");
    assert_eq!(ctx.ledger().used(Tier::Vram), held + 3584);
    let msaa = inner.take_frame_credit(1024).expect("included in the peak");
    assert_eq!(ctx.ledger().used(Tier::Vram), held + 3584);
    inner.give_way(2048);
    assert_eq!(inner.given_way(), 1024 - inner.ledger().free(Tier::Vram));
    inner.end_frame();
    child.end_frame();
    assert_eq!(ctx.ledger().used(Tier::Vram), held + 1536);
    drop(msaa);
    assert_eq!(ctx.ledger().used(Tier::Vram), held + 512);
    ctx.end_frame();
    assert_eq!(ctx.ledger().used(Tier::Vram), held);

    let refused = ctx.try_begin_frame(1 << 30);
    assert!(
        matches!(refused, Err(BudgetError::Denied { .. })),
        "{refused:?}"
    );
    assert_eq!(
        ctx.ledger().used(Tier::Vram),
        held,
        "a refused frame must not leave a charge behind"
    );

    ctx.ledger().set_budget(Tier::Vram, was);
}

#[test]
fn a_frame_hands_a_finished_work_texture_to_the_pass_after_it() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let made_before = ctx.work_textures_made();
    ctx.begin_frame();

    let a = work_texture(&ctx, 64, 36, "pool-a");
    let b = work_texture(&ctx, 64, 36, "pool-b");
    assert_ne!(a, b, "two textures in hand at once are two textures");

    ctx.recycle(a.clone());
    let active = ctx.encoder("pool-compute");
    let separate = work_texture(&ctx, 64, 36, "pool-while-encoding");
    assert_ne!(separate, a);
    drop(active);
    assert_eq!(
        work_texture(&ctx, 64, 36, "pool-again"),
        a,
        "the pass after it writes into the one just given back"
    );

    ctx.recycle(a.clone());
    let wider = work_texture(&ctx, 128, 36, "pool-wider");
    assert_ne!(wider, a, "a wider pass cannot be given a narrower texture");
    assert_eq!(
        work_texture(&ctx, 64, 36, "pool-back"),
        a,
        "and the one it would not take is still there for the pass that fits"
    );

    let other = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("pool-eight-bit"),
        size: wgpu::Extent3d {
            width: 64,
            height: 36,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: crate::WORK_USAGE,
        view_formats: &[],
    });
    ctx.recycle(other.clone());
    assert_ne!(
        work_texture(&ctx, 64, 36, "pool-after"),
        other,
        "a pass working in one depth is never given another's texture"
    );

    assert_eq!(
        ctx.work_textures_made() - made_before,
        5,
        "the live encoder needs one new texture alongside the usual four"
    );

    ctx.end_frame();

    let solo = work_texture(&ctx, 64, 36, "pool-solo");
    ctx.recycle(solo.clone());
    assert_ne!(
        work_texture(&ctx, 64, 36, "pool-solo-again"),
        solo,
        "a texture given back outside a frame is not handed out again"
    );
}
