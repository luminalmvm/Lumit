use super::*;

const W: u32 = 64;
const H: u32 = 64;

/// An sRGB plate with a value in every part of the curve, so a missed or
/// doubled decode shows up as a difference rather than as rounding.
fn plate() -> std::sync::Arc<Vec<u8>> {
    let mut px = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            px.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8, 255]);
        }
    }
    std::sync::Arc::new(px)
}

fn draw(rgba: &std::sync::Arc<Vec<u8>>) -> CompLayerDraw {
    CompLayerDraw {
        layer: uuid::Uuid::now_v7(),
        source: DrawSource::Pixels {
            rgba: rgba.clone().into(),
            tex_w: W,
            tex_h: H,
            format: lumit_media::decode::PixelFormat::Srgb8,
            colour_space: None,
        },
        natural_size: (W as f32, H as f32),
        position: (W as f32 / 2.0, H as f32 / 2.0),
        anchor: (W as f32 / 2.0, H as f32 / 2.0),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        opacity: 100.0,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        three_d: false,
        ends_run: false,
        matte: None,
        display_blend: false,
        blend: lumit_gpu::composite::Blend::Normal,
        mask_cov: None,
        pre: None,
        fx: lumit_core::fx::params::ResolvedStack::new(),
        fx_ids: Vec::new(),
        graph_fx: Vec::new(),
        neighbours: Vec::new(),
        flow_fields: Vec::new(),
        colour_tables: Vec::new(),
        dof_inputs: Vec::new(),
        mattes: Vec::new(),
        mask_paths: Vec::new(),
        roto_mattes: Vec::new(),
        planes: Vec::new(),
        points_schedules: Vec::new(),
        flare_lens_files: Vec::new(),
        fx_ref_width: None,
        fx_input_key: None,
        mb: Vec::new(),
        lights: Vec::new(),
        material: Default::default(),
        temporal_below: None,
        accumulation_below: None,
        flow_below: Vec::new(),
        before: None,
        in_scene: None,
        reads: Default::default(),
    }
}

fn placed<'a>(
    l: &CompLayerDraw,
    texture: &'a wgpu::Texture,
) -> lumit_gpu::composite::CompositeLayer<'a> {
    lumit_gpu::composite::CompositeLayer {
        texture,
        size: l.natural_size,
        position: l.position,
        anchor: l.anchor,
        scale: l.scale,
        rotation_deg: l.rotation_deg,
        opacity: l.opacity,
        matte: None,
        blend: l.blend,
        z: l.z,
        rotation_x_deg: l.rotation_x_deg,
        rotation_y_deg: l.rotation_y_deg,
        three_d: l.three_d,
        layer_mask: None,
        pre: None,
        premultiplied: false,
    }
}

/// Run `f` with the driver's texture count read either side of it, and
/// hand back its picture and how many textures it made.
///
/// The batch is held open around it so nothing is submitted while it runs:
/// a submission is where wgpu hands back what a render has finished with,
/// and the question here is what the render made, not what survived it.
/// The lease is exclusive, so nothing else is allocating on this device.
///
/// A texture dropped before the count can still be handed back during it,
/// which only ever makes the count smaller, so the largest of three counts
/// is the real one. Seen on CI as one texture short.
fn made(ctx: &lumit_gpu::GpuContext, f: impl Fn() -> wgpu::Texture) -> (Vec<f32>, u64) {
    made_once(ctx, &f);
    let mut most = (Vec::new(), 0);
    for _ in 0..3 {
        let (px, count) = made_once(ctx, &f);
        most = (px, most.1.max(count));
    }
    most
}

fn made_once(ctx: &lumit_gpu::GpuContext, f: &impl Fn() -> wgpu::Texture) -> (Vec<f32>, u64) {
    // Two throwaway renders first, each followed by a command buffer of its
    // own and a wait. A render's dropped textures come back only when a
    // LATER submission finishes, so without something behind them they sit
    // pending and are handed back in the middle of the count instead.
    for _ in 0..2 {
        drop(f());
        drop(ctx.encoder("settling"));
        ctx.settle();
    }
    // The test before this one on the shared device may have dropped far
    // more than a render's worth, and that comes back over several
    // submissions. So wait until the count has stood still twice running.
    let mut live = ctx.live_objects().0;
    let mut still = 0;
    for _ in 0..32 {
        drop(ctx.encoder("settling"));
        ctx.settle();
        let now = ctx.live_objects().0;
        still = if now == live { still + 1 } else { 0 };
        live = now;
        if still == 2 {
            break;
        }
    }
    let before = ctx.live_objects().0;
    ctx.begin_frame();
    let out = f();
    let after = ctx.live_objects().0;
    ctx.end_frame();
    let px =
        lumit_gpu::fx::common::readback_linear_f32(ctx, &out, W, H).expect("the comp reads back");
    drop(out);
    ctx.settle();
    (px, after.saturating_sub(before))
}

pub(super) fn realiser<'a>(
    shared: &'a lumit_gpu::test_support::Lease,
    lut_cache: &'a std::cell::RefCell<crate::fxops::LutCache>,
    fx_cache: &'a std::cell::RefCell<crate::fxops::FxCache>,
) -> Realiser<'a> {
    Realiser {
        ctx: shared.clone_handle(),
        engine: shared.colour(),
        compositor: shared.compositor(),
        fx: shared.fx(),
        lut_cache,
        fx_cache,
        render_scale: 1.0,
        samples: 1,
        profiler: None,
        colour_inputs: None,
        colour_config: None,
        flow: None,
        late_clones: None,
        graph_reach: None,
    }
}

/// **A plain eight-bit layer skips the linearise pass.** Its picture is
/// the one the upload-linearise-composite route drew, to the byte, and it
/// costs one texture fewer: at 8K that texture is a quarter of a gigabyte
/// and a full-frame pass, per layer, per frame.
#[test]
fn a_plain_footage_layer_goes_straight_to_the_composite() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = realiser(&ctx, &lut_cache, &fx_cache);
    let rgba = plate();
    let l = draw(&rgba);

    let (got, short) = made(&ctx, || {
        realiser.realise(None, W, H, [0.0; 4], std::slice::from_ref(&l))
    });
    let (want, long) = made(&ctx, || {
        let src = ctx.colour().upload_srgb8(&ctx, &rgba, W, H);
        let linear = ctx.colour().linearise(&ctx, &src);
        ctx.compositor().composite_seeded(
            &ctx,
            W,
            H,
            [0.0; 4],
            &[placed(&l, &linear)],
            None,
            None,
            1.0,
            1,
            None,
        )
    });

    assert_eq!(got, want, "the hardware decode is the decode the pass did");
    // Fewer, not exactly one fewer: the plain route drops its upload inside
    // the call, and a driver that hands it back before the count ends makes
    // the count one short on some runners.
    assert!(
        short < long,
        "the working-format copy is the texture that is no longer made (short {short} long {long})"
    );
}

#[test]
fn deep_video_is_linearised_for_compositing_and_effects() {
    use lumit_gpu::fx::common::{f16_bits, upload_linear_f16};
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = realiser(&ctx, &lut_cache, &fx_cache);
    let pixel = [0.5, 0.5, 0.5, 1.0].map(f16_bits);
    let texture = upload_linear_f16(&ctx, &pixel.repeat((W * H) as usize), W, H);
    let mut layer = draw(&plate());
    layer.source = DrawSource::Resident {
        texture: texture.clone(),
        colour_space: None,
        coverage: None,
        neighbours: Vec::new(),
        motion: Vec::new(),
    };
    let (plain, _) = made_once(&ctx, &|| {
        realiser.realise(None, W, H, [0.0; 4], std::slice::from_ref(&layer))
    });
    let (stacked, _) = made_once(&ctx, &|| {
        realiser.resident_picture(&texture, &None, None, true)
    });
    for pixels in [plain, stacked] {
        assert!((pixels[0] - 0.214_041).abs() < 0.001, "{}", pixels[0]);
    }
}

/// **An Echo trail on a float plate is the plate's own colour.** The
/// neighbour frames come out of the same decode as the frame they sit beside,
/// so a float plate's neighbours are floats too, and they were uploaded as
/// eight-bit bytes: the trail came out as static and the export with it.
#[test]
fn a_float_plates_neighbours_are_read_as_floats() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = realiser(&ctx, &lut_cache, &fx_cache);
    let colour = [2.0f32, 0.5, 0.25, 1.0];
    let float_plate: Vec<u8> = (0..W * H)
        .flat_map(|_| colour)
        .flat_map(f32::to_le_bytes)
        .collect();
    let mut l = draw(&std::sync::Arc::new(float_plate.clone()));
    if let DrawSource::Pixels { format, .. } = &mut l.source {
        *format = lumit_media::decode::PixelFormat::LinearF32;
    }
    let brighter: Vec<u8> = (0..W * H)
        .flat_map(|_| [colour[0] * 2.0, colour[1] * 2.0, colour[2] * 2.0, 1.0])
        .flat_map(f32::to_le_bytes)
        .collect();
    l.neighbours = vec![(-1, std::sync::Arc::new(brighter), W, H)];
    let mut echo = lumit_core::fx::builtins::instantiate("echo").expect("echo is a built-in");
    for p in &mut echo.params {
        match p.id.as_str() {
            "echoes" => {
                p.value =
                    lumit_core::model::EffectValue::Float(lumit_core::anim::Property::fixed(1.0))
            }
            "mode" => p.value = lumit_core::model::EffectValue::Choice(1),
            _ => {}
        }
    }
    l.fx = lumit_core::fx::resolved::resolve_stack(
        std::slice::from_ref(&echo),
        0.0,
        1000.0,
        1.0,
        &lumit_core::fx::markers::MarkerContext::NONE,
        std::sync::Arc::new(lumit_core::expression::ExpressionContext::detached()),
    );

    let out = realiser.realise(None, W, H, [0.0; 4], std::slice::from_ref(&l));
    let px = lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, W, H).expect("reads back");
    let centre = ((H / 2 * W + W / 2) * 4) as usize;
    for c in 0..3 {
        let want = colour[c] * 1.6;
        assert!(
            (px[centre + c] - want).abs() < want * 0.01,
            "channel {c}: {} where the trail should make {want}",
            px[centre + c]
        );
    }
}

#[test]
fn a_stack_on_a_layers_own_pixels_is_multiplied_out_once() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = realiser(&ctx, &lut_cache, &fx_cache);
    let fill = {
        let inst = lumit_core::fx::builtins::instantiate("fill").expect("a built-in");
        lumit_core::fx::resolved::resolve_stack(
            &[inst],
            0.0,
            1000.0,
            1.0,
            &lumit_core::fx::markers::MarkerContext::NONE,
            std::sync::Arc::new(lumit_core::expression::ExpressionContext::detached()),
        )
    };
    let centre = |alpha: u8| {
        let rgba = std::sync::Arc::new([255u8, 255, 255, alpha].repeat((W * H) as usize));
        let mut l = draw(&rgba);
        l.fx = fill.clone();
        let (px, _) = made(&ctx, || {
            realiser.realise(None, W, H, [0.0; 4], std::slice::from_ref(&l))
        });
        let i = (((H / 2) * W + W / 2) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    let full = centre(255);
    let half = centre(128);
    let a = 128.0 / 255.0;
    assert!(
        full[0] + full[1] + full[2] > 0.1,
        "the fill draws: {full:?}"
    );
    for c in 0..3 {
        assert!(
            (half[c] - full[c] * a).abs() < 4e-3,
            "a half-clear pixel carries half the light, channel {c}: {half:?} of {full:?}"
        );
    }
    assert!((half[3] - a).abs() < 4e-3, "and half the cover: {half:?}");
    let white = std::sync::Arc::new([255u8; 4].repeat((W * H) as usize));
    let mut soft = draw(&white);
    soft.three_d = true;
    soft.scale = (50.0, 50.0);
    let mut camera = lumit_core::camera::default_pose(f64::from(W), f64::from(H));
    camera.dof = Some(lumit_core::model::CameraDof {
        focus_distance: camera.zoom * 4.0,
        aperture: 20.0,
        blur_level: 100.0,
    });
    let (px, _) = made(&ctx, || {
        realiser.realise(Some(camera), W, H, [0.0; 4], std::slice::from_ref(&soft))
    });
    assert!(
        px.chunks_exact(4).any(|p| p[3] > 0.2 && p[3] < 0.8),
        "the camera blurs the edge"
    );
    for p in px.chunks_exact(4) {
        assert!(
            (p[0] - p[3]).abs() < 4e-3,
            "a blurred edge is multiplied by its alpha once: {p:?}"
        );
    }
}

#[test]
fn a_frame_drawn_again_measures_its_motion_once() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let flow = std::cell::RefCell::new(CompositeFlow::default());
    let mut realiser = realiser(&ctx, &lut_cache, &fx_cache);
    realiser.flow = Some(&flow);
    let (now, then) = (
        plate(),
        std::sync::Arc::new(vec![90u8; (W * H * 4) as usize]),
    );
    let mut l = draw(&now);
    l.neighbours = vec![(1, then, W, H)];
    let motion = crate::decode::FlowFieldData::From(now, 1.0);
    let comp = uuid::Uuid::now_v7();
    let drawn = |frame: u64| {
        flow.borrow_mut().next_frame((comp, frame));
        realiser.decoded_field(&l, 1, &motion).expect("a field")
    };
    let first = drawn(4);
    assert_eq!(first, drawn(4), "the same frame reads the same field");
    for frame in 5..8 {
        flow.borrow_mut().next_frame((comp, frame));
    }
    assert_ne!(first, drawn(8), "a field nothing read is let go");
}

#[test]
fn slowed_frames_share_the_two_moments_they_are_made_from() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let first = plate();
    let mut second = first.to_vec();
    second.rotate_right(6 * 4);
    let moments = [first.clone(), std::sync::Arc::new(second)];
    let moment = |rgba: &std::sync::Arc<Vec<u8>>| {
        LayerInputDraw::Layer(crate::draw::DofInputDraw {
            resident: None,
            rgba: rgba.clone().into(),
            tex_w: W,
            tex_h: H,
            format: lumit_media::decode::PixelFormat::Srgb8,
            fx: Default::default(),
            colour_tables: Vec::new(),
            flare_lens_files: Vec::new(),
            roto_mattes: Vec::new(),
            planes: Vec::new(),
            nested: None,
            colour_space: None,
            natural: [W as f32, H as f32],
            place: None,
            graph_fx: Vec::new(),
            points_schedules: Vec::new(),
            mask_paths: Vec::new(),
            dof_inputs: Vec::new(),
            mattes: Vec::new(),
            moment: true,
        })
    };
    let mut warp = lumit_core::fx::builtins::instantiate("timewarp").expect("a built-in");
    for p in &mut warp.params {
        if let ("speed", lumit_core::model::EffectValue::Float(speed)) = (&p.id[..], &mut p.value) {
            *speed = lumit_core::anim::Property::fixed(25.0);
        }
    }
    let after = || lumit_core::fx::builtins::instantiate("invert").expect("a built-in");
    let stack = [warp, after(), after()];
    let drawn = |frames: &[u64]| {
        let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
        let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
        let flow = std::cell::RefCell::new(CompositeFlow::default());
        let mut realiser = realiser(&ctx, &lut_cache, &fx_cache);
        realiser.flow = Some(&flow);
        let comp = uuid::Uuid::now_v7();
        let pictures: Vec<Vec<f32>> = frames
            .iter()
            .map(|&frame| {
                flow.borrow_mut().next_frame((comp, frame));
                fx_cache.borrow_mut().unpin_nested((comp, frame));
                let mut l = draw(&first);
                l.fx = lumit_core::fx::resolved::resolve_stack(
                    &stack,
                    frame as f64,
                    1000.0,
                    1.0,
                    &lumit_core::fx::markers::MarkerContext::NONE,
                    std::sync::Arc::new(lumit_core::expression::ExpressionContext::detached()),
                );
                let shown = if frame == 0 { 1 } else { 2 };
                let shown = moments.iter().take(shown).map(moment).collect();
                l.dof_inputs = vec![LayerInputDraw::Several(shown)];
                ctx.begin_frame();
                let out = realiser.realise(None, W, H, [0.0; 4], std::slice::from_ref(&l));
                ctx.end_frame();
                lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, W, H).expect("reads back")
            })
            .collect();
        let counts = fx_cache.borrow().nested_counts();
        (pictures, counts)
    };
    let (together, counts) = drawn(&[0, 1, 2, 3]);
    assert_eq!(counts, (2, 5), "each moment is drawn once");
    for (frame, picture) in (0..).zip(&together) {
        let alone = drawn(&[frame]).0.remove(0);
        assert!(*picture == alone, "frame {frame} is the one drawn alone");
    }
    assert!(together[1] != together[2], "the frames move");
}

#[test]
fn a_spread_is_given_only_the_room_the_frame_shows() {
    let frame = [0.0, 0.0, W as f32, H as f32];
    let room = |l: &CompLayerDraw| grow::shown_room(l, (W, H), frame);
    let mut l = draw(&plate());
    assert_eq!(room(&l), Some([0, 0]), "a layer that fills the frame");
    l.scale = (50.0, 50.0);
    assert_eq!(room(&l), Some([40, 40]), "one half its size");
    l.mb = vec![lumit_gpu::composite::MbSample {
        position: (l.position.0 + 24.0, l.position.1),
        anchor: l.anchor,
        scale: l.scale,
        rotation_deg: 0.0,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        pre: None,
    }];
    assert_eq!(
        room(&l),
        Some([88, 40]),
        "one that moves while the shutter is open"
    );
    l.three_d = true;
    assert_eq!(room(&l), None, "one a camera sees");
}

#[test]
fn a_spread_cut_to_the_frame_is_the_same_picture_inside_it() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = realiser(&ctx, &lut_cache, &fx_cache);
    let frame = [0.0, 0.0, W as f32, H as f32];
    for name in ["blur", "channel_blur", "directional_blur", "light_rays"] {
        let mut inst = lumit_core::fx::builtins::instantiate(name).expect("a built-in");
        for p in &mut inst.params {
            if p.id == "repeat_edge_pixels" {
                p.value = lumit_core::model::EffectValue::Bool(false);
            }
        }
        let fx = lumit_core::fx::resolved::resolve_stack(
            &[inst],
            0.0,
            (W as f32).hypot(H as f32),
            1.0,
            &lumit_core::fx::markers::MarkerContext::NONE,
            std::sync::Arc::new(lumit_core::expression::ExpressionContext::detached()),
        );
        for (scale, turn) in [(100.0, 0.0), (60.0, 20.0)] {
            let mut l = draw(&plate());
            l.fx = fx.clone();
            l.scale = (scale, scale);
            l.rotation_deg = turn;
            let picture = |seen| {
                let none = (None, None, None);
                realiser
                    .layer_picture(&l, None, (W, H), none, &mut None, seen)
                    .0
            };
            let (cut, whole) = (picture(Some(frame)), picture(None));
            let (w, h) = (cut.width(), cut.height());
            assert!(w <= whole.width(), "{name} at {scale}: {w} at most");
            assert!(
                scale < 100.0 || (w == W && whole.width() + whole.height() > W + H),
                "{name}: cut"
            );
            let read = |tex: &wgpu::Texture| {
                lumit_gpu::fx::common::readback_linear_f32(&ctx, tex, w, h).expect("reads back")
            };
            let whole = read(&lumit_gpu::fx::fit_centred(&ctx, whole, w, h));
            let cut = read(&cut);
            let gap = |i: &usize| (cut[*i] - whole[*i]).abs();
            let worst = (0..cut.len())
                .max_by(|a, b| gap(a).total_cmp(&gap(b)))
                .expect("a pixel");
            let (x, y) = (worst as u32 / 4 % w, worst as u32 / 4 / w);
            assert!(
                gap(&worst) < 8e-3,
                "{name} at {scale}: {} for {} at {x}, {y}",
                cut[worst],
                whole[worst]
            );
        }
    }
}

#[test]
fn a_layer_faded_right_out_is_not_drawn() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let realiser = realiser(&ctx, &lut_cache, &fx_cache);
    let mut l = draw(&plate());
    let size = |l: &CompLayerDraw| {
        let none = (None, None, None);
        let (picture, ..) = realiser.layer_picture(l, None, (W, H), none, &mut None, None);
        picture.width()
    };
    assert_eq!(size(&l), W);
    l.opacity = 0.0;
    assert_eq!(size(&l), 1);
    let frame = |layers: &[CompLayerDraw]| {
        let out = realiser.realise(None, W, H, [0.2, 0.4, 0.6, 1.0], layers);
        lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, W, H).expect("reads back")
    };
    for blend in [
        lumit_gpu::composite::Blend::Normal,
        lumit_gpu::composite::Blend::Multiply,
    ] {
        l.blend = blend;
        assert_eq!(frame(std::slice::from_ref(&l)), frame(&[]));
    }
}

fn plain() -> crate::draw::pixels::Raster {
    crate::draw::pixels::Raster::Bytes(plate())
}

#[test]
fn a_shape_uploaded_twice_in_a_frame_is_kept_on_a_nearly_full_card() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let flow = std::cell::RefCell::new(CompositeFlow::default());
    let mut realiser = realiser(&ctx, &lut_cache, &fx_cache);
    realiser.flow = Some(&flow);
    let tier = lumit_budget::Tier::Vram;
    ctx.ledger().set_budget(tier, 1 << 30);
    let free = ctx.ledger().free(tier);
    let _held = ctx.ledger().try_reserve(tier, free / 20 * 19);
    assert!(ctx.vram_pressure().should_trim());
    let shape = crate::draw::PicturePixels::generated(7, None, Box::new(plain));
    let l = draw(&plate());
    let uploaded = || realiser.kept_source(&l, (&shape, Some(7)), W, H, false);
    flow.borrow_mut().next_frame((l.layer, 1));
    let first = uploaded();
    let second = uploaded();
    assert_ne!(first, second);
    assert_eq!(second, uploaded());
    flow.borrow_mut().next_frame((l.layer, 2));
    assert_eq!(second, uploaded(), "a still is found again a frame later");
}

#[test]
fn a_shape_asked_for_again_takes_the_place_of_one_asked_for_once() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let flow = std::cell::RefCell::new(CompositeFlow::default());
    let mut realiser = realiser(&ctx, &lut_cache, &fx_cache);
    realiser.flow = Some(&flow);
    let tier = lumit_budget::Tier::Vram;
    ctx.ledger().set_budget(tier, 1 << 30);
    let l = draw(&plate());
    let shape = |name| crate::draw::PicturePixels::generated(name, None, Box::new(plain));
    let (once, often) = (shape(7), shape(8));
    let uploaded = |s: &crate::draw::PicturePixels, name| {
        realiser.kept_source(&l, (s, Some(name)), W, H, false)
    };
    flow.borrow_mut().next_frame((l.layer, 1));
    let kept = uploaded(&once, 7);
    let free = ctx.ledger().free(tier);
    let held = ctx.ledger().try_reserve(tier, free);
    assert!(held.is_some());
    let first = uploaded(&often, 8);
    let second = uploaded(&often, 8);
    assert_ne!(first, second);
    assert_eq!(second, uploaded(&often, 8));
    assert_ne!(kept, uploaded(&once, 7));
    assert_ne!(kept, uploaded(&once, 7));
    assert_eq!(
        second,
        uploaded(&often, 8),
        "equals don't push each other out"
    );
}

#[test]
fn a_frame_kept_on_the_card_is_read_as_each_effect_asks() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let lut_cache = std::cell::RefCell::new(crate::fxops::LutCache::default());
    let fx_cache = std::cell::RefCell::new(crate::fxops::FxCache::default());
    let flow = std::cell::RefCell::new(CompositeFlow::default());
    let mut realiser = realiser(&ctx, &lut_cache, &fx_cache);
    realiser.flow = Some(&flow);
    let [now, then] = [0, 3].map(|on| {
        let level = |i: u32| [i * 5, i * 11, i * 3, 255].map(|v| v as u8);
        let px: Vec<u8> = (on..W * H + on).flat_map(level).collect();
        ctx.colour().upload_srgb8(&ctx, &px, W, H)
    });
    let l = draw(&plate());
    let before = [(-1, then.clone())];
    let read = |t: &wgpu::Texture| {
        lumit_gpu::fx::common::readback_linear_f32(&ctx, t, t.width(), t.height()).expect("reads")
    };
    let (ordinary, _) = realiser.resident_neighbours(&l, &now, &before, &[], &None);
    let _asked = lumit_gpu::same_read::ask(true);
    let (pictures, fields) = realiser.resident_neighbours(&l, &now, &before, &[-1], &None);
    let afresh = realiser.resident_picture(&then, &None, None, true);
    assert_eq!(read(&pictures[0].1), read(&afresh));
    if lumit_gpu::same_read::wanted() {
        assert_ne!(read(&pictures[0].1), read(&ordinary[0].1));
    }
    let [a, b] = [&now, &then].map(|raw| ctx.colour().linearise(&ctx, raw));
    let field = realiser.measure_flow(&a, &b, 1.0).expect("a field");
    assert_eq!(read(&fields[0].1), read(&field));
}
