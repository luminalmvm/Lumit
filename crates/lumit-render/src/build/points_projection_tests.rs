use super::*;

fn seen_by_the_compositor(cam: glam::Mat4, place: [[f32; 4]; 4], p: [f32; 3]) -> [f32; 2] {
    let a = (cam * glam::Mat4::from_cols_array_2d(&place)).to_cols_array_2d();
    let at = |r: usize| a[0][r] * p[0] + a[1][r] * p[1] + a[2][r] * p[2] + a[3][r];
    let w = at(3);
    [at(0) / w, at(1) / w]
}

/// **The claim**, stated as a test: a particle drawn at the projection's
/// answer, *on the layer's flat plane*, ends up exactly where the
/// compositor would have put the particle at its true depth.
///
/// That is the whole of what the third axis does, and it is the one thing a
/// hand-written 3×4 could get subtly wrong in a way no picture test would
/// name. Both sides read `lumit_gpu`'s own matrices, so what is being
/// checked is the restriction and its inverse, not a second camera.
#[test]
fn a_projected_particle_lands_where_the_camera_would_have_put_it() {
    use lumit_core::edits::base_layer;
    use lumit_core::model::{Document, LayerKind, ProjectItem, TransformGroup};
    let cam = lumit_gpu::composite::camera_matrix(
        1920.0,
        1080.0,
        900.0,
        (860.0, 600.0, -900.0),
        (8.0, -20.0, 5.0),
    );
    let place = lumit_gpu::composite::place_matrix(
        (960.0, 540.0),
        (400.0, 300.0),
        (120.0, 80.0),
        17.0,
        -150.0,
        25.0,
        -40.0,
    );
    let fixed = lumit_core::anim::Property::fixed;
    let ten = lumit_core::time::Rational::new(10, 1).unwrap();
    let camera = base_layer(
        "Camera".into(),
        LayerKind::Camera {
            zoom: fixed(900.0),
            options: Box::default(),
            solve_link: None,
            correction_base: None,
        },
        ten,
        TransformGroup {
            position_x: fixed(860.0),
            position_y: fixed(600.0),
            position_z: fixed(-900.0),
            rotation_x: fixed(8.0),
            rotation_y: fixed(-20.0),
            rotation: fixed(5.0),
            ..TransformGroup::default()
        },
    );
    let mut layer = base_layer(
        "Plane".into(),
        LayerKind::Solid { def: Uuid::nil() },
        ten,
        TransformGroup {
            position_x: fixed(960.0),
            position_y: fixed(540.0),
            position_z: fixed(-150.0),
            anchor_x: fixed(400.0),
            anchor_y: fixed(300.0),
            scale_x: fixed(120.0),
            scale_y: fixed(80.0),
            rotation_x: fixed(25.0),
            rotation_y: fixed(-40.0),
            rotation: fixed(17.0),
            ..TransformGroup::default()
        },
    );
    layer.switches.three_d = true;
    let mut comp = render_below_at_tests::comp_with(30, vec![camera, layer]);
    (comp.width, comp.height) = (1920, 1080);
    let mut doc = Document::new();
    doc.items
        .push(ProjectItem::Composition(comp.clone().into()));
    let doc = Arc::new(doc);
    let context = lumit_core::model::comp_context(&doc, &comp, 0.0);
    let proj = points_projection(&doc, &comp, &comp.layers[1], 0.0, 0.0, context)
        .expect("a placed layer is not singular");

    for p in [
        [0.0f32, 0.0, 0.0],
        [640.0, 200.0, 0.0],
        [640.0, 200.0, 250.0],
        [100.0, 700.0, -300.0],
        [800.0, 800.0, 120.0],
    ] {
        let (flat, scale) = proj.apply(p);
        let drawn = seen_by_the_compositor(cam, place, [flat[0], flat[1], 0.0]);
        let truth = seen_by_the_compositor(cam, place, p);
        assert!(
            (drawn[0] - truth[0]).abs() < 5e-2 && (drawn[1] - truth[1]).abs() < 5e-2,
            "a particle at {p:?} is drawn at {drawn:?} and belongs at {truth:?}"
        );
        if p[2] == 0.0 {
            assert!((scale - 1.0).abs() < 1e-4, "the plane foreshortened");
            assert!((flat[0] - p[0]).abs() < 1e-2 && (flat[1] - p[1]).abs() < 1e-2);
        }
    }
}
