use super::*;

#[test]
fn a_rectangle_overhead_covers_more_sky_as_it_grows_and_less_as_it_retreats() {
    let n = [0.0, 0.0, -1.0];
    let p = [0.0, 0.0, 0.0];
    let rect = |half: f32, z: f32| {
        [
            [-half, -half, z],
            [half, -half, z],
            [half, half, z],
            [-half, half, z],
        ]
    };
    let small = rect_form_factor(p, n, &rect(50.0, -200.0));
    let big = rect_form_factor(p, n, &rect(200.0, -200.0));
    let far = rect_form_factor(p, n, &rect(50.0, -800.0));

    for (name, v) in [("small", small), ("big", big), ("far", far)] {
        assert!(
            (0.0..=1.0).contains(&v),
            "{name} form factor {v} is outside the 0..1 a fraction of the sky can be"
        );
    }
    assert!(
        big > small,
        "a wider light covers more sky: {big} vs {small}"
    );
    assert!(far < small, "a further light covers less: {far} vs {small}");

    let huge = rect_form_factor(p, n, &rect(100_000.0, -1.0));
    assert!(
        huge > 0.98 && huge <= 1.0,
        "a light filling the sky is ~1, got {huge}"
    );
}

#[test]
fn shading_without_lights_changes_nothing_and_a_light_only_brightens() {
    let base: Vec<f32> = (0..16 * 4).map(|i| (i % 7) as f32 * 0.1).collect();
    let surface = ShadingSurface {
        origin: [0.0, 0.0, 0.0],
        du: [1.0, 0.0, 0.0],
        dv: [0.0, 1.0, 0.0],
        normal: [0.0, 0.0, -1.0],
    };

    let mut untouched = base.clone();
    shade(&mut untouched, 4, 4, &surface, &ShadingMaterial::PLAIN, &[]);
    assert_eq!(untouched, base, "no lights is a bit-exact no-op");

    let light = ShadingLight {
        corners: [
            [-50.0, -50.0, -100.0],
            [50.0, -50.0, -100.0],
            [50.0, 50.0, -100.0],
            [-50.0, 50.0, -100.0],
        ],
        colour: [1.0, 1.0, 1.0],
        kind: ShadingKind::Area,
        falloff: crate::model::LightFalloff::None,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis: [0.0, 0.0, 1.0],
        shadow_darkness: 0.0,
        shadow_diffusion: 0.0,
    };
    let mut lit = base.clone();
    shade(&mut lit, 4, 4, &surface, &ShadingMaterial::PLAIN, &[light]);
    for (i, (a, b)) in base.iter().zip(&lit).enumerate() {
        if i % 4 == 3 {
            assert_eq!(a, b, "alpha is untouched at {i}");
        } else {
            assert!(b >= a, "light never darkens: {b} < {a} at {i}");
        }
    }
    assert!(lit != base, "a light overhead actually did something");
}

#[test]
fn a_point_light_follows_the_cosine_law_and_a_spot_respects_its_cone() {
    let n = [0.0, 0.0, -1.0];
    let at = |x: f32, y: f32, z: f32| ShadingLight {
        corners: [[x, y, z]; 4],
        colour: [1.0, 1.0, 1.0],
        kind: ShadingKind::Point,
        falloff: crate::model::LightFalloff::None,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis: [0.0, 0.0, 1.0],
        shadow_darkness: 0.0,
        shadow_diffusion: 0.0,
    };
    let overhead = irradiance([0.0, 0.0, 0.0], n, &at(0.0, 0.0, -100.0));
    let oblique = irradiance([0.0, 0.0, 0.0], n, &at(100.0, 0.0, -100.0));
    assert!(
        (overhead - 1.0).abs() < 1e-5,
        "straight on is full strength, got {overhead}"
    );
    assert!(
        oblique < overhead && oblique > 0.0,
        "45 degrees off is dimmer but not dark, got {oblique}"
    );
    assert_eq!(
        irradiance([0.0, 0.0, 0.0], n, &at(0.0, 0.0, 100.0)),
        0.0,
        "a light behind the surface lights nothing"
    );

    let mut spot = at(0.0, 0.0, -100.0);
    spot.cone_cos = 20f32.to_radians().cos();
    spot.cone_inner = spot.cone_cos + (1.0 - spot.cone_cos) * 0.1;
    let under = irradiance([0.0, 0.0, 0.0], n, &spot);
    let aside = irradiance([500.0, 0.0, 0.0], n, &spot);
    assert!(under > 0.0, "under the spot is lit, got {under}");
    assert_eq!(aside, 0.0, "outside the cone is dark, got {aside}");
}

#[test]
fn feather_falloff_parallel_and_ambient_shade_as_after_effects_does() {
    use crate::model::LightFalloff;
    let n = [0.0, 0.0, -1.0];
    let plain = ShadingLight {
        corners: [[0.0, 0.0, -100.0]; 4],
        colour: [1.0, 1.0, 1.0],
        kind: ShadingKind::Point,
        falloff: LightFalloff::None,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis: [0.0, 0.0, 1.0],
        shadow_darkness: 0.0,
        shadow_diffusion: 0.0,
    };
    let close = |a: f32, b: f32| (a - b).abs() < 1e-4;

    let cos30 = 30f32.to_radians().cos();
    let off_axis = [100.0 * 25f32.to_radians().tan(), 0.0, 0.0];
    let hard = ShadingLight {
        cone_cos: cos30,
        cone_inner: cos30,
        ..plain
    };
    let soft = ShadingLight {
        cone_inner: 1.0,
        ..hard
    };
    let (h, s) = (
        irradiance(off_axis, n, &hard),
        irradiance(off_axis, n, &soft),
    );
    assert!(s > 0.0 && s < h * 0.5, "the feather fades: {s} vs {h}");

    let below = [0.0, 0.0, 0.0];
    let smooth = |radius_px, falloff_px| ShadingLight {
        falloff: LightFalloff::Smooth,
        radius_px,
        falloff_px,
        ..plain
    };
    assert!(close(irradiance(below, n, &smooth(150.0, 50.0)), 1.0));
    assert!(close(irradiance(below, n, &smooth(50.0, 100.0)), 0.5));
    // After Effects' own, read off its render of a spot falling off from
    // 350 over 350, at 362, 512, 637 and 687 pixels from the light.
    for (d, ae) in [(362.0, 0.995), (512.0, 0.554), (637.0, 0.086), (687.0, 0.0)] {
        let reach = irradiance(
            below,
            n,
            &ShadingLight {
                corners: [[0.0, 0.0, -d]; 4],
                ..smooth(350.0, 350.0)
            },
        );
        assert!(
            (reach - ae).abs() < 0.01,
            "{d} px: {reach}, After Effects {ae}"
        );
    }
    let old = |radius_px, falloff_px| ShadingLight {
        legacy: true,
        ..smooth(radius_px, falloff_px)
    };
    assert!(close(irradiance(below, n, &old(50.0, 100.0)), 0.25));
    assert!(close(irradiance(below, n, &old(0.0, 0.0)), 1.0));
    let inverse = ShadingLight {
        falloff: LightFalloff::InverseSquareClamped,
        radius_px: 50.0,
        ..plain
    };
    assert!(close(irradiance(below, n, &inverse), 0.25));

    let sun = ShadingLight {
        kind: ShadingKind::Parallel,
        ..plain
    };
    assert!(close(irradiance([5000.0, -3000.0, 0.0], n, &sun), 1.0));

    let ambient = ShadingLight {
        kind: ShadingKind::Ambient,
        colour: [0.5, 0.25, 0.0],
        ..plain
    };
    let surface = ShadingSurface {
        origin: [0.0, 0.0, 0.0],
        du: [1.0, 0.0, 0.0],
        dv: [0.0, 1.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    };
    let mut px = vec![0.4, 0.4, 0.4, 1.0];
    shade(&mut px, 1, 1, &surface, &ShadingMaterial::PLAIN, &[ambient]);
    assert!(close(px[0], 0.6) && close(px[1], 0.5) && close(px[2], 0.4));

    let dark = ShadingLight {
        colour: [-0.5, -3.0, 0.0],
        ..ambient
    };
    let mut px = vec![0.4, 0.4, 0.4, 1.0];
    shade(&mut px, 1, 1, &surface, &ShadingMaterial::PLAIN, &[dark]);
    assert!(close(px[0], 0.2) && px[1] == 0.0 && close(px[2], 0.4));
}

#[test]
fn diffuse_scales_the_light_and_specular_adds_a_highlight() {
    use crate::model::LightFalloff;
    let n = [0.0, 0.0, -1.0];
    let light = ShadingLight {
        corners: [[0.0, 0.0, -100.0]; 4],
        colour: [1.0, 1.0, 1.0],
        kind: ShadingKind::Point,
        falloff: LightFalloff::None,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis: [0.0, 0.0, 1.0],
        shadow_darkness: 0.0,
        shadow_diffusion: 0.0,
    };
    let eye = [0.0, 0.0, -1000.0];
    let under = highlight([0.0, 0.0, 0.0], n, &light, eye, 6.0);
    let aside = highlight([150.0, 0.0, 0.0], n, &light, eye, 6.0);
    assert!((under - 1.0).abs() < 1e-4, "dead on is full, got {under}");
    assert!(aside > 0.0 && aside < under * 0.5, "it fades: {aside}");
    assert!(highlight([150.0, 0.0, 0.0], n, &light, eye, 60.0) < aside);
    // After Effects' own, from its render of a light at (420, 120, -300)
    // on a card at Shininess 0 seen from (320, 180, -888.89). Specular and
    // Diffuse are both 50 there, so a pixel over the same pixel with no
    // Specular is 1 + highlight / irradiance.
    let lamp = ShadingLight {
        corners: [[420.0, 120.0, -300.0]; 4],
        ..light
    };
    let ae_eye = [320.0, 180.0, -888.89];
    let exponent = ShadingMaterial::exponent_for(0.0);
    for (x, y, ae) in [(0.5, 359.5, 1.882), (60.5, 300.5, 1.684)] {
        let p = [x, y, 0.0];
        let ratio = highlight(p, n, &lamp, ae_eye, exponent) / irradiance(p, n, &lamp);
        assert!(
            (ratio - ae).abs() < 0.02,
            "({x}, {y}): {ratio}, After Effects {ae}"
        );
    }

    let surface = ShadingSurface {
        origin: [0.0, 0.0, 0.0],
        du: [1.0, 0.0, 0.0],
        dv: [0.0, 1.0, 0.0],
        normal: n,
    };
    let shaded = |m: ShadingMaterial, px: [f32; 4]| {
        let mut px = px.to_vec();
        shade(&mut px, 1, 1, &surface, &m, &[light]);
        px
    };
    let grey = [0.25, 0.25, 0.25, 1.0];
    let plain = ShadingMaterial {
        eye,
        ..ShadingMaterial::PLAIN
    };
    let full = shaded(
        ShadingMaterial {
            diffuse: 2.0,
            ..plain
        },
        grey,
    );
    let half = shaded(plain, grey);
    assert!(full[0] > half[0], "more diffuse, more light");
    assert!(
        shaded(
            ShadingMaterial {
                diffuse: 0.0,
                ..plain
            },
            grey
        ) == grey,
        "no diffuse takes no light"
    );
    let ae = shaded(
        ShadingMaterial {
            base: 0.0,
            diffuse: 0.5,
            ..plain
        },
        grey,
    );
    assert!((ae[0] - 0.125).abs() < 1e-4, "{ae:?}");
    let shown = shaded(
        ShadingMaterial {
            base: 0.0,
            diffuse: 0.5,
            encoded: true,
            ..plain
        },
        grey,
    );
    let want = decode(encode(0.25) * 0.5);
    assert!((shown[0] - want).abs() < 1e-4, "{shown:?} vs {want}");

    let black = [0.0, 0.0, 0.0, 1.0];
    let shiny = ShadingMaterial {
        specular: 0.5,
        exponent: 6.0,
        ..plain
    };
    assert_eq!(shaded(shiny, black)[0], 0.0);
    let plastic = shaded(
        ShadingMaterial {
            metal: 0.0,
            ..shiny
        },
        black,
    );
    assert!(plastic[0] > 0.0 && plastic[3] == 1.0, "{plastic:?}");
    assert!(shaded(shiny, grey)[0] > half[0], "the highlight adds");
}

#[test]
fn a_card_casts_its_shadow_on_the_floor_beneath_it() {
    use crate::model::{LightFalloff, ShadowMode};
    let light = ShadingLight {
        corners: [[0.0, 0.0, -200.0]; 4],
        colour: [1.0, 1.0, 1.0],
        kind: ShadingKind::Point,
        falloff: LightFalloff::None,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis: [0.0, 0.0, 1.0],
        shadow_darkness: 1.0,
        shadow_diffusion: 0.0,
    };
    let place = caster_box(64, 40.0, 40.0, 0.0);
    let card = |rgb: [f32; 3], transmission: f32| ShadowCaster {
        origin: [-20.0, -20.0, -100.0],
        u: [40.0, 0.0, 0.0],
        v: [0.0, 40.0, 0.0],
        transmission,
        place: place.map(|t| t as f32 / 64.0),
        levels: caster_square(
            &[rgb[0], rgb[1], rgb[2], 1.0].repeat(16),
            4,
            4,
            1.0,
            64,
            place,
            false,
        ),
        size: 64,
    };
    let white = card([1.0, 1.0, 1.0], 0.0);
    let floor = ShadingSurface {
        origin: [-50.0, -0.5, 0.0],
        du: [100.0, 0.0, 0.0],
        dv: [0.0, 1.0, 0.0],
        normal: [0.0, 0.0, -1.0],
    };
    let m = ShadingMaterial {
        base: 0.0,
        accepts_shadows: ShadowMode::On,
        ..ShadingMaterial::PLAIN
    };
    let lit = |m: &ShadingMaterial, l: &ShadingLight, c: &[ShadowCaster], own| {
        let mut px = [0.5, 0.5, 0.5, 1.0].repeat(2);
        shade_with_shadows(&mut px, 2, 1, &floor, m, &[*l], c, own);
        px
    };
    let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let px = lit(&m, &light, std::slice::from_ref(&white), None);
    assert!(close(px[0], 0.0), "under the card is dark: {px:?}");
    assert!(px[4] > 0.4, "beside it is lit: {px:?}");

    let half = ShadingLight {
        shadow_darkness: 0.5,
        ..light
    };
    let px = lit(&m, &half, std::slice::from_ref(&white), None);
    assert!(close(px[0], 0.25), "half as dark: {px:?}");

    let red = card([1.0, 0.0, 0.0], 1.0);
    let px = lit(&m, &light, &[red], None);
    assert!(
        close(px[0], 0.5) && close(px[1], 0.0),
        "red gets through: {px:?}"
    );

    let px = lit(&m, &light, std::slice::from_ref(&white), Some(0));
    assert!(close(px[0], 0.5), "its own card is not in its way: {px:?}");

    let only = ShadingMaterial {
        accepts_shadows: ShadowMode::Only,
        ..m
    };
    let px = lit(&only, &light, std::slice::from_ref(&white), None);
    assert_eq!(
        px,
        [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        "only the shadow"
    );
    let red = card([1.0, 0.0, 0.0], 1.0);
    let px = lit(&only, &light, &[red], None);
    assert_eq!(&px[..4], &[1.0, 0.0, 0.0, 1.0], "red gets through");
    let back = ShadingSurface {
        normal: [0.0, 0.0, 1.0],
        ..floor
    };
    let mut px = [0.5, 0.5, 0.5, 1.0].repeat(2);
    let casters = std::slice::from_ref(&white);
    shade_with_shadows(&mut px, 2, 1, &back, &only, &[light], casters, None);
    assert_eq!(
        px,
        [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        "its back to the light"
    );

    let unlit = ShadingMaterial { unlit: true, ..m };
    let px = lit(&unlit, &light, &[white], None);
    assert!(
        close(px[0], 0.0) && px[4] == 0.5,
        "shadowed, not lit: {px:?}"
    );

    let soft = ShadingLight {
        shadow_diffusion: 20.0,
        ..light
    };
    let edge = |z: f32| {
        let spread = 20.0 * DIFFUSION_SPREAD * MAX_STRETCH;
        let place = caster_box(64, 40.0, 40.0, spread);
        let card = ShadowCaster {
            origin: [-20.0, -20.0, z],
            u: [40.0, 0.0, 0.0],
            v: [0.0, 40.0, 0.0],
            transmission: 0.0,
            place: place.map(|t| t as f32 / 64.0),
            levels: caster_square(&[1.0; 64], 4, 4, 1.0, 64, place, false),
            size: 64,
        };
        let row = ShadingSurface {
            origin: [0.0, -0.5, 0.0],
            du: [1.0, 0.0, 0.0],
            dv: [0.0, 1.0, 0.0],
            normal: [0.0, 0.0, -1.0],
        };
        let mut px = [0.5, 0.5, 0.5, 1.0].repeat(80);
        let mut full = px.clone();
        shade_with_shadows(&mut px, 80, 1, &row, &m, &[soft], &[card], None);
        shade(&mut full, 80, 1, &row, &m, &[soft]);
        px.chunks(4)
            .zip(full.chunks(4))
            .filter(|(p, f)| p[0] > 0.05 * f[0] && p[0] < 0.95 * f[0])
            .count()
    };
    let (foot, high) = (edge(-1.0), edge(-100.0));
    assert!(foot <= 2, "hard where it stands on the floor: {foot}");
    assert!(high >= 10, "soft where it is held up: {high}");
}
