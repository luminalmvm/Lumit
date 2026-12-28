#![allow(clippy::expect_used, clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use lumit_gpu::composite::{camera_matrix, order::cut_by_depth, Blend, CompositeLayer};
use lumit_gpu::fx::lighting::{LightingKind, LightingLight, LightingMaterial, LightingShadows};
use lumit_gpu::mesh::display::{ModelDisplay, Shading};
use lumit_gpu::mesh::ModelView;
use lumit_scene::{fixtures, Material};
use std::sync::Arc;

const W: u32 = 320;
const H: u32 = 180;

#[test]
fn sample_noise_falls_without_spreading_a_bright_reflection_across_a_material_edge() {
    use lumit_gpu::mesh::denoise::{Denoiser, Quality, SampleSums};
    use wgpu::util::DeviceExt;

    let Some(ctx) = lumit_gpu::test_support::lease() else {
        return lumit_gpu::no_adapter();
    };
    let device = &ctx.device;
    let buffer = |data: &[[f32; 4]]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(data),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        })
    };
    let mut light = [[2.0, 0.0, 0.0, 4.0]; 17];
    light[0] = [0.0; 4];
    light[7] = [4.0, 0.0, 0.0, 16.0];
    light[8..].fill([0.0, 8.0, 0.0, 64.0]);
    let mut material = [[2.0, 0.0, 0.0, 0.0]; 17];
    material[8..].fill([0.0, 2.0, 0.0, 0.0]);
    let mut highlight = [[0.0; 4]; 17];
    highlight[5][2] = 16.0;
    let scratch = buffer(&[[0.0; 4]; 17]);
    let output = buffer(&[[0.0; 4]; 17]);
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: output.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    Denoiser::new(device)
        .encode(
            device,
            &mut encoder,
            SampleSums {
                size: [17, 1],
                samples: 2.try_into().unwrap(),
                radiance_and_squared_length: &buffer(&light),
                unfiltered_radiance: Some(&buffer(&highlight)),
                albedo_and_transmission: &buffer(&material),
                normal_and_depth: &buffer(&[[0.0, 0.0, 2.0, 2.0]; 17]),
            },
            Quality::High,
            &scratch,
            &output,
        )
        .unwrap();
    encoder.copy_buffer_to_buffer(&output, 0, &read, 0, output.size());
    ctx.queue.submit([encoder.finish()]);
    let pixels: Vec<[f32; 4]> =
        lumit_gpu::device::read_buffer(&ctx, "sample denoise", &read).unwrap();
    assert!((1.0..1.9).contains(&pixels[7][0]));
    assert!(pixels[0][0] > 0.0);
    assert_eq!(pixels[5][2], 8.0);
    assert_eq!(pixels.iter().map(|p| p[2]).sum::<f32>(), 8.0);
    assert!((pixels.iter().map(|p| p[0]).sum::<f32>() - 8.0).abs() < 1e-4);
    assert!(pixels[7][1] < 1e-5 && pixels[8][0] < 1e-5);
    assert!((pixels[8][1] - 4.0).abs() < 1e-5);
}

#[test]
fn a_lit_model_and_a_crossing_layer_cut_where_they_meet() {
    let Some(lease) = lumit_gpu::test_support::lease() else {
        return lumit_gpu::no_adapter();
    };
    let red = Material {
        base_colour: [0.8, 0.05, 0.05, 1.0],
        metallic: 0.0,
        roughness: 0.6,
        ..Material::default()
    };
    let scene = Arc::new(fixtures::scene(
        vec![(fixtures::cube(1.0, Some(0)), [0.0; 3])],
        vec![red],
        Vec::new(),
    ));
    let pose = lumit_core::camera::default_pose(f64::from(W), f64::from(H));
    let eye = [pose.position.0, pose.position.1, pose.position.2].map(|v| v as f32);
    let camera = camera_matrix(
        W as f32,
        H as f32,
        pose.zoom as f32,
        (eye[0], eye[1], eye[2]),
        (0.0, 0.0, 0.0),
    );
    // A metre is 60 pixels, the cube in the middle of the comp.
    let model_to_comp = Mat4::from_translation(Vec3::new(160.0, 90.0, 0.0))
        * Mat4::from_scale(Vec3::splat(60.0))
        * Mat4::from_rotation_x(std::f32::consts::PI);
    let key = LightingLight {
        corners: [[40.0, 10.0, -300.0]; 4],
        colour: [1.0; 3],
        kind: LightingKind::Point,
        falloff: 0,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis: [0.0, 0.0, 1.0],
        shadow_darkness: 0.0,
        shadow_diffusion: 0.0,
    };
    let draw = |scene: &Arc<lumit_scene::ModelScene>, lights: &[LightingLight]| {
        lease
            .fx()
            .model(
                &lease,
                scene,
                &ModelView {
                    comp: (W, H),
                    render_scale: 1.0,
                    samples: 1,
                    camera,
                    model_to_comp,
                    shutter: &[],
                    shutter_scenes: &[],
                    lights,
                    material: LightingMaterial {
                        eye,
                        ..LightingMaterial::default()
                    },
                    instances: &[],
                    casters: None,
                    maps: None,
                    display: Default::default(),
                    environment: None,
                    looks: &[],
                    behind: None,
                    poses: &[],
                },
            )
            .expect("the model draws")
    };
    let blue =
        lumit_gpu::fx::common::upload_linear_f32(&lease, &[0.0, 0.0, 1.0, 1.0].repeat(16), 4, 4);
    let card = CompositeLayer {
        texture: &blue,
        size: (200.0, 120.0),
        position: (160.0, 90.0),
        anchor: (100.0, 60.0),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        opacity: 100.0,
        matte: None,
        blend: Blend::Normal,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: -60.0,
        three_d: true,
        layer_mask: None,
        pre: None,
        premultiplied: false,
    };
    let frame = |lights: &[LightingLight]| {
        let model = draw(&scene, lights);
        let piece = CompositeLayer {
            texture: &model.colour,
            size: (W as f32, H as f32),
            position: (0.0, 0.0),
            anchor: (0.0, 0.0),
            rotation_y_deg: 0.0,
            ..card.clone()
        };
        let middle =
            |m: Mat4| (camera * m.transform_point3(Vec3::new(0.5, 0.5, 0.0)).extend(1.0)).w;
        let depths = [
            middle(card.world()),
            middle(Mat4::from_translation(Vec3::new(160.0, 90.0, 0.0))),
        ];
        let (order, cuts): (Vec<usize>, Vec<_>) =
            cut_by_depth(&depths, &[false; 2]).into_iter().unzip();
        let layers = [card.clone(), piece];
        let layers: Vec<_> = order.iter().map(|&i| layers[i].clone()).collect();
        let out = lease.compositor().composite_joined(
            &lease,
            W,
            H,
            [0.0; 4],
            &layers,
            Some(camera),
            None,
            1.0,
            1,
            None,
            &cuts,
            std::slice::from_ref(&model),
            false,
        );
        lease.colour().readback_linear_f32(&lease, &out).unwrap()
    };
    let at = |px: &[f32], x: u32, y: u32| {
        let i = ((y * W + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    let lit = frame(&[key]);
    let card_in_front = at(&lit, 160 - 24, 90);
    let cube_in_front = at(&lit, 160 + 15, 90);
    assert!(
        card_in_front[2] > 0.9 && card_in_front[0] < 0.05,
        "{card_in_front:?}"
    );
    assert!(
        cube_in_front[0] > 0.5 && cube_in_front[2] < 0.2,
        "{cube_in_front:?}"
    );
    assert!(at(&lit, 160 + 40, 90)[2] > 0.9);
    assert_eq!(at(&lit, 5, 5), [0.0; 4]);
    let behind = LightingLight {
        corners: [[40.0, 10.0, 300.0]; 4],
        ..key
    };
    assert!(at(&frame(&[behind]), 175, 90)[0] < 0.01);

    let ball = |length: f32| {
        let mut ball = fixtures::sphere(0.5, 12, 8, Some(0));
        ball.normals
            .iter_mut()
            .for_each(|n| *n = n.map(|v| v * length));
        let scene = fixtures::scene(
            vec![(ball, [0.0; 3])],
            vec![Material::default()],
            Vec::new(),
        );
        let drawn = draw(&Arc::new(scene), &[key]).colour;
        lease.colour().readback_linear_f32(&lease, &drawn).unwrap()
    };
    let (unit, short) = (ball(1.0), ball(1e-6));
    let apart = unit.iter().zip(&short).map(|(a, b)| (a - b).abs());
    assert!(apart.fold(0.0, f32::max) < 1e-3, "a short normal is smooth");
}

#[test]
fn a_model_shades_a_layer_behind_it_and_not_its_own_lit_face() {
    let Some(lease) = lumit_gpu::test_support::lease() else {
        return lumit_gpu::no_adapter();
    };
    let scene = Arc::new(fixtures::scene(
        vec![(fixtures::cube(1.0, Some(0)), [0.0; 3])],
        vec![Material::default()],
        Vec::new(),
    ));
    let pose = lumit_core::camera::default_pose(f64::from(W), f64::from(H));
    let eye = [pose.position.0, pose.position.1, pose.position.2].map(|v| v as f32);
    let camera = camera_matrix(
        W as f32,
        H as f32,
        pose.zoom as f32,
        (eye[0], eye[1], eye[2]),
        (0.0, 0.0, 0.0),
    );
    // Turned a quarter about the light, so the map's square is wider than
    // the diamond its shadow is.
    let model_to_comp = Mat4::from_translation(Vec3::new(160.0, 90.0, 0.0))
        * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_4)
        * Mat4::from_scale(Vec3::splat(60.0))
        * Mat4::from_rotation_x(std::f32::consts::PI);
    let key = LightingLight {
        corners: [[160.0, 90.0, -600.0]; 4],
        colour: [1.0; 3],
        kind: LightingKind::Parallel,
        falloff: 0,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis: [0.0, 0.0, 1.0],
        shadow_darkness: 1.0,
        shadow_diffusion: 0.0,
    };
    let fx = lease.fx();
    let caster = lumit_gpu::mesh::shadow::MapCaster {
        scene: &scene,
        model_to_comp,
        pose: None,
    };
    let maps = fx.shadow_maps(&lease, &[caster], &[key], 512);
    assert!(maps.is_some(), "a model and a light that casts make maps");
    let front = |maps, accepts_shadows, shading| {
        let material = LightingMaterial {
            eye,
            accepts_shadows,
            ..LightingMaterial::default()
        };
        let view = ModelView {
            comp: (W, H),
            render_scale: 1.0,
            samples: 1,
            camera,
            model_to_comp,
            shutter: &[],
            shutter_scenes: &[],
            lights: &[key],
            material,
            instances: &[],
            casters: None,
            maps,
            display: ModelDisplay {
                shading,
                faces: false,
            },
            environment: None,
            looks: &[],
            behind: None,
            poses: &[],
        };
        let picture = fx.model(&lease, &scene, &view).expect("the model draws");
        let px = lease
            .colour()
            .readback_linear_f32(&lease, &picture.colour)
            .unwrap();
        let i = ((90 * W + 160) * 4) as usize;
        px[i]
    };
    let on = LightingShadows::On;
    let (alone, shaded) = (
        front(None, on, Shading::Final),
        front(maps.as_ref(), on, Shading::Final),
    );
    assert!(
        alone > 0.1 && (alone - shaded).abs() < 1e-3,
        "{alone} {shaded}"
    );
    let only = |shading| front(maps.as_ref(), LightingShadows::Only, shading);
    assert!(only(Shading::Final) < 1e-3 && only(Shading::Shaded) > 0.1);
    let n = 32;
    let white = lumit_gpu::fx::common::upload_linear_f32(&lease, &[1.0; 4].repeat(n * n), 32, 32);
    for diffusion in [0.0, 40.0] {
        let key = LightingLight {
            shadow_diffusion: diffusion,
            ..key
        };
        let caster = lumit_gpu::mesh::shadow::MapCaster {
            scene: &scene,
            model_to_comp,
            pose: None,
        };
        let maps = fx.shadow_maps(&lease, &[caster], &[key], 512);
        let op = lumit_gpu::fx::lighting::LightingOp {
            origin: [0.0, 0.0, 200.0],
            du: [W as f32 / 32.0, 0.0, 0.0],
            dv: [0.0, H as f32 / 32.0, 0.0],
            normal: [0.0, 0.0, -1.0],
            material: LightingMaterial {
                accepts_shadows: LightingShadows::On,
                ..LightingMaterial::default()
            },
            lights: vec![key],
            own_caster: None,
        };
        let lit = fx.lighting(&lease, &white, 32, 32, &op, None, maps.as_ref(), None);
        let px = lumit_gpu::fx::common::readback_linear_f32(&lease, &lit, 32, 32).unwrap();
        let at = |x: usize, y: usize| px[(y * 32 + x) * 4];
        assert!(
            at(16, 16) < 1.05,
            "{diffusion}, behind the cube: {}",
            at(16, 16)
        );
        for (x, y) in [(2, 2), (19, 22), (15, 25)] {
            assert!(
                at(x, y) > 1.9,
                "{diffusion}, clear at {x} {y}: {}",
                at(x, y)
            );
        }
    }
}

#[test]
fn a_white_environment_lights_white_things_white() {
    let Some(lease) = lumit_gpu::test_support::lease() else {
        return lumit_gpu::no_adapter();
    };
    let fx = lease.fx();
    let sky = lumit_gpu::fx::common::upload_linear_f32(&lease, &[1.0; 4].repeat(64 * 32), 64, 32);
    let surround = lumit_gpu::fx::environment::EnvironmentLight {
        maps: fx.environment(&lease, None, &sky),
        colour: [1.0; 3],
        turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };
    let matte = Material {
        base_colour: [1.0; 4],
        metallic: 0.0,
        roughness: 1.0,
        ..Material::default()
    };
    let scene = Arc::new(fixtures::scene(
        vec![(fixtures::sphere(1.0, 64, 32, Some(0)), [0.0; 3])],
        vec![matte],
        Vec::new(),
    ));
    let pose = lumit_core::camera::default_pose(f64::from(W), f64::from(H));
    let eye = [pose.position.0, pose.position.1, pose.position.2].map(|v| v as f32);
    let camera = camera_matrix(
        W as f32,
        H as f32,
        pose.zoom as f32,
        (eye[0], eye[1], eye[2]),
        (0.0, 0.0, 0.0),
    );
    let view = ModelView {
        comp: (W, H),
        render_scale: 1.0,
        samples: 1,
        camera,
        model_to_comp: Mat4::from_translation(Vec3::new(160.0, 90.0, 0.0))
            * Mat4::from_scale(Vec3::splat(60.0))
            * Mat4::from_rotation_x(std::f32::consts::PI),
        shutter: &[],
        shutter_scenes: &[],
        lights: &[],
        material: LightingMaterial {
            eye,
            ..LightingMaterial::default()
        },
        instances: &[],
        casters: None,
        maps: None,
        display: Default::default(),
        environment: Some(&surround),
        looks: &[],
        behind: None,
        poses: &[],
    };
    let model = fx.model(&lease, &scene, &view).expect("the model draws");
    let px = lease
        .colour()
        .readback_linear_f32(&lease, &model.colour)
        .unwrap();
    let ball = &px[((90 * W + 160) * 4) as usize..][..3];
    let white = lumit_gpu::fx::common::upload_linear_f32(&lease, &[1.0; 4].repeat(16), 4, 4);
    let op = lumit_gpu::fx::lighting::LightingOp {
        origin: [0.0, 0.0, 0.0],
        du: [80.0, 0.0, 0.0],
        dv: [0.0, 45.0, 0.0],
        normal: [0.0, 0.0, -1.0],
        material: LightingMaterial {
            eye,
            ..LightingMaterial::default()
        },
        lights: Vec::new(),
        own_caster: None,
    };
    let lit = fx.lighting(&lease, &white, 4, 4, &op, None, None, Some(&surround));
    let px = lumit_gpu::fx::common::readback_linear_f32(&lease, &lit, 4, 4).unwrap();
    let card = &px[(2 * 4 + 2) * 4..][..3];
    for v in ball.iter().chain(card) {
        assert!((v - 1.0).abs() < 0.02, "ball {ball:?}, card {card:?}");
    }
}

#[test]
fn a_posed_model_draws_and_casts_as_its_pose_has_it() {
    use lumit_scene::pose::pose;
    let Some(lease) = lumit_gpu::test_support::lease() else {
        return lumit_gpu::no_adapter();
    };
    let rig = Arc::new(fixtures::bending(48, 48, 8));
    let view_pose = lumit_core::camera::default_pose(f64::from(W), f64::from(H));
    let eye = [
        view_pose.position.0,
        view_pose.position.1,
        view_pose.position.2,
    ]
    .map(|v| v as f32);
    let camera = camera_matrix(
        W as f32,
        H as f32,
        view_pose.zoom as f32,
        (eye[0], eye[1], eye[2]),
        (0.0, 0.0, 0.0),
    );
    let model_to_comp = Mat4::from_translation(Vec3::new(160.0, 90.0, 0.0))
        * Mat4::from_scale(Vec3::splat(30.0))
        * Mat4::from_rotation_x(std::f32::consts::PI);
    let take = rig.clips.first().expect("the take");
    let at = |t: f64| pose(&rig, Some((take, t)), &[]);
    let (start, bent) = (at(0.0), at(1.0));
    let draw_of = |rig: &Arc<lumit_scene::ModelScene>, poses: &[lumit_scene::pose::Pose]| {
        let shutter = vec![model_to_comp; if poses.len() > 1 { poses.len() } else { 0 }];
        let picture = lease
            .fx()
            .model(
                &lease,
                rig,
                &ModelView {
                    comp: (W, H),
                    render_scale: 1.0,
                    samples: 1,
                    camera,
                    model_to_comp,
                    shutter: &shutter,
                    shutter_scenes: &[],
                    lights: &[],
                    material: LightingMaterial {
                        eye,
                        ..LightingMaterial::default()
                    },
                    instances: &[],
                    casters: None,
                    maps: None,
                    display: Default::default(),
                    environment: None,
                    looks: &[],
                    behind: None,
                    poses,
                },
            )
            .expect("the model draws");
        lease
            .colour()
            .readback_linear_f32(&lease, &picture.colour)
            .unwrap()
    };
    let draw = |poses: &[lumit_scene::pose::Pose]| draw_of(&rig, poses);
    let middle = |px: &[f32]| {
        let (mut sum, mut total) = (0.0, 0.0);
        for (i, p) in px.chunks_exact(4).enumerate() {
            sum += (i as u32 % W) as f32 * p[3];
            total += p[3];
        }
        sum / total
    };
    let (rest, posed) = (
        draw(std::slice::from_ref(&start)),
        draw(std::slice::from_ref(&bent)),
    );
    assert!(
        (middle(&rest) - middle(&posed)).abs() > 2.0,
        "bent over: {} against {}",
        middle(&rest),
        middle(&posed)
    );
    let swells = |px: &[f32]| px.chunks_exact(4).filter(|p| p[3] > 0.5).count();
    assert!(swells(&posed) > swells(&rest), "its morph target swells it");
    assert_eq!(
        posed,
        draw(std::slice::from_ref(&bent)),
        "the same moment again"
    );
    let mut long = lumit_scene::ModelScene {
        ours: true,
        ..(*rig).clone()
    };
    let targets = &mut long.meshes[0].primitives[0].morph_targets;
    *targets = vec![targets[0].clone(); 2400];
    let mut far = bent.clone();
    far.weights = vec![0.0; 2400];
    far.weights[1500] = bent.weights[0];
    let far = draw_of(&Arc::new(long), &[far]);
    assert_eq!(posed, far, "one shape among more than the card keeps");
    let smear = draw(&[start.clone(), bent.clone()]);
    let half = |px: &[f32]| {
        px.chunks_exact(4)
            .filter(|p| (0.3..0.7).contains(&p[3]))
            .count()
    };
    assert!(
        half(&smear) > half(&posed) + 100,
        "half covered: {} against {}",
        half(&smear),
        half(&posed)
    );

    // A box of the rig at each pose for the shadow maps to fit, which a rest
    // pose's box would clip.
    assert!(bent.bounds.max[0] - bent.bounds.min[0] > start.bounds.max[0] - start.bounds.min[0]);
    let light = LightingLight {
        corners: [[160.0, -400.0, -50.0]; 4],
        colour: [1.0; 3],
        kind: LightingKind::Point,
        falloff: 0,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis: [0.0, 0.0, 1.0],
        shadow_darkness: 1.0,
        shadow_diffusion: 0.0,
    };
    let lights = [light];
    let floor = Arc::new(fixtures::scene(
        vec![(fixtures::cube(1.0, None), [0.0; 3])],
        Vec::new(),
        Vec::new(),
    ));
    let floor_place = Mat4::from_translation(Vec3::new(160.0, 170.0, 0.0))
        * Mat4::from_scale(Vec3::new(400.0, 10.0, 400.0))
        * Mat4::from_rotation_x(std::f32::consts::PI);
    let shadowed = |p: Option<&lumit_scene::pose::Pose>| {
        let caster = lumit_gpu::mesh::shadow::MapCaster {
            scene: &rig,
            model_to_comp,
            pose: p,
        };
        let maps = lease
            .fx()
            .shadow_maps(&lease, std::slice::from_ref(&caster), &lights, 512)
            .expect("the light casts");
        let picture = lease
            .fx()
            .model(
                &lease,
                &floor,
                &ModelView {
                    comp: (W, H),
                    render_scale: 1.0,
                    samples: 1,
                    camera,
                    model_to_comp: floor_place,
                    shutter: &[],
                    shutter_scenes: &[],
                    lights: &lights,
                    material: LightingMaterial {
                        eye,
                        accepts_shadows: LightingShadows::On,
                        ..LightingMaterial::default()
                    },
                    instances: &[],
                    casters: None,
                    maps: Some(&maps),
                    display: Default::default(),
                    environment: None,
                    looks: &[],
                    behind: None,
                    poses: &[],
                },
            )
            .expect("the floor draws");
        lease
            .colour()
            .readback_linear_f32(&lease, &picture.colour)
            .unwrap()
    };
    assert_ne!(
        shadowed(Some(&start)),
        shadowed(Some(&bent)),
        "the shadow moves with the pose"
    );
}

#[test]
fn any_number_of_kept_models_still_draw() {
    let Some(lease) = lumit_gpu::test_support::lease() else {
        return lumit_gpu::no_adapter();
    };
    let pose = lumit_core::camera::default_pose(f64::from(W), f64::from(H));
    let eye = [pose.position.0, pose.position.1, pose.position.2].map(|v| v as f32);
    let camera = camera_matrix(
        W as f32,
        H as f32,
        pose.zoom as f32,
        (eye[0], eye[1], eye[2]),
        (0.0, 0.0, 0.0),
    );
    let model_to_comp = Mat4::from_translation(Vec3::new(160.0, 90.0, 0.0))
        * Mat4::from_scale(Vec3::splat(60.0))
        * Mat4::from_rotation_x(std::f32::consts::PI);
    let material = Material {
        base_colour: [0.8, 0.5, 0.2, 1.0],
        metallic: 0.0,
        roughness: 0.5,
        ..Material::default()
    };
    let scenes: Vec<_> = (0..80)
        .map(|_| {
            Arc::new(fixtures::scene(
                vec![(fixtures::cube(1.0, Some(0)), [0.0; 3])],
                vec![material.clone(); 2000],
                Vec::new(),
            ))
        })
        .collect();
    let view = ModelView {
        comp: (W, H),
        render_scale: 1.0,
        samples: 1,
        camera,
        model_to_comp,
        shutter: &[],
        shutter_scenes: &[],
        lights: &[],
        material: LightingMaterial {
            eye,
            ..LightingMaterial::default()
        },
        instances: &[],
        casters: None,
        maps: None,
        display: Default::default(),
        environment: None,
        looks: &[],
        behind: None,
        poses: &[],
    };
    let mut last = None;
    for scene in &scenes {
        last = Some(lease.fx().model(&lease, scene, &view).expect("it draws"));
    }
    let tier = lumit_budget::Tier::Vram;
    let budget = lease.ledger().budget(tier);
    lease.ledger().set_budget(tier, 0);
    let new = Arc::new(fixtures::scene(
        vec![(fixtures::cube(1.0, Some(0)), [0.0; 3])],
        vec![material],
        Vec::new(),
    ));
    let over = lease.fx().model(&lease, &new, &view).map(|_| ());
    lease.ledger().set_budget(tier, budget);
    over.expect("a model over the budget still draws");
    let px = lease
        .colour()
        .readback_linear_f32(&lease, &last.expect("drawn").colour)
        .unwrap();
    let middle = &px[((90 * W + 160) * 4) as usize..][..4];
    assert!(middle[3] > 0.9, "the last model is gone: {middle:?}");
}
