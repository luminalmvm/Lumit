use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;

pub(super) fn particulate_fixture(
    mode: u32,
    cap: i32,
) -> (
    lumit_core::fx::effects::particulate::Particulate,
    lumit_core::fx::points::schedule::Schedule,
    lumit_core::fx::points::schedule::PointsSchedule,
) {
    particulate_fixture_3d(mode, cap, None)
}

pub(super) fn particulate_fixture_3d(
    mode: u32,
    cap: i32,
    projection: Option<lumit_core::fx::points::Projection>,
) -> (
    lumit_core::fx::effects::particulate::Particulate,
    lumit_core::fx::points::schedule::Schedule,
    lumit_core::fx::points::schedule::PointsSchedule,
) {
    use lumit_core::fx::effects::particulate::rows_classic_emitter::ClassicEmitter;
    use lumit_core::fx::effects::particulate::rows_classic_motion::ClassicMotion;
    use lumit_core::fx::effects::particulate::rows_classic_particle::ClassicParticle;
    use lumit_core::fx::effects::particulate::rows_classic_render::ClassicRender;
    use lumit_core::fx::effects::particulate::Particulate as P;
    let deep = projection.is_some();
    let base = P::read(Params::EMPTY);
    let inst = P {
        emitter: ClassicEmitter {
            shape: 2,
            position_x: 64.0,
            position_y: 48.0,
            position_z: if deep { -30.0 } else { 0.0 },
            depth: if deep { 90.0 } else { 0.0 },
            direction_z: if deep { 25.0 } else { 0.0 },
            spread_z: if deep { 70.0 } else { 0.0 },
            width: 60.0,
            height: 40.0,
            emitter_angle: 20.0,
            path_from: 0,
            mask_path: false,
            emitter_layer: false,
            emit_rate: 220.0,
            burst: 0,
            burst_count: 100.0,
            burst_interval: 24.0,
            trigger: 0.0,
            direction: -90.0,
            spread: 200.0,
            initial_speed: 70.0,
            speed_jitter: 40.0,
            density_layer: false,
            density_layer_placement: 0,
        },
        particle: ClassicParticle {
            life: 1.5,
            life_jitter: 35.0,
            size: 9.0,
            size_jitter: 45.0,
            size_over_life: lumit_core::fx::params::CurvePoints::default(),
            opacity_over_life: lumit_core::fx::params::CurvePoints::default(),
            colour: [0.9, 0.6, 0.3, 1.0],
            end_colour: [0.2, 0.4, 1.0, 1.0],
            rotation: 15.0,
            rotation_jitter: 240.0,
            spin: 90.0,
            align_to_motion: false,
            size_by: 0,
            opacity_by: 0,
            colour_by: 0,
            speed_min: 0.0,
            speed_max: 200.0,
            ..base.particle
        },
        motion: ClassicMotion {
            wind_z: if deep { 35.0 } else { 0.0 },
            edge: 0,
            edge_margin: 20.0,
            collide_with: false,
            on_contact: 0,
            bounciness: 60.0,
            friction: 10.0,
            separation: 0.0,
            alignment: 0.0,
            cohesion: 0.0,
            flock_radius: 50.0,
            sparks: 0.0,
            spark_speed: 200.0,
            spark_life: 0.5,
            spark_size: 50.0,
            persistence: 0.0,
            zoom: 0.0,
            turn: 0.0,
            gravity: 120.0,
            wind_x: 40.0,
            wind_y: -10.0,
            drag: 0.8,
            turbulence_amount: 18.0,
            turbulence_scale: 70.0,
            turbulence_speed: 0.4,
            ..base.motion
        },
        render: ClassicRender {
            mode,
            feather: 60.0,
            sprite_layer: false,
            streak_length: 0.05,
            particle_blend: 0,
            max_particles: cap,
            ..base.render
        },
        seed: 7,
        mix: 100.0,
        ..base
    };
    let dt = 1.0 / 24.0;
    let t = 24.0 * dt;
    let rate = f64::from(inst.emitter.emit_rate);
    let sched = lumit_core::fx::points::schedule::Schedule::scan(
        dt,
        (t / dt).floor() as i64,
        inst.window_frames(dt),
        &|_| rate,
    );
    let carriage = lumit_core::fx::points::schedule::PointsSchedule {
        schedule: sched.clone(),
        t,
        projection,
        ..Default::default()
    };
    (inst, sched, carriage)
}
