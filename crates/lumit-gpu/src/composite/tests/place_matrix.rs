use super::*;

#[test]
fn place_matrix_concatenation_matches_composed_transforms() {
    let ident_scale = (100.0, 100.0);
    let parent = place_matrix((100.0, 50.0), (0.0, 0.0), ident_scale, 0.0, 0.0, 0.0, 0.0);
    let inner = place_matrix((10.0, 20.0), (0.0, 0.0), ident_scale, 0.0, 0.0, 0.0, 0.0);
    let p = Mat4::from_cols_array_2d(&concat_place(parent, inner)) * glam::vec4(0.0, 0.0, 0.0, 1.0);
    assert!((p.x - 110.0).abs() < 1e-4 && (p.y - 70.0).abs() < 1e-4);
    let parent2 = place_matrix(
        (100.0, 50.0),
        (0.0, 0.0),
        (200.0, 200.0),
        0.0,
        0.0,
        0.0,
        0.0,
    );
    let q =
        Mat4::from_cols_array_2d(&concat_place(parent2, inner)) * glam::vec4(0.0, 0.0, 0.0, 1.0);
    assert!((q.x - 120.0).abs() < 1e-4 && (q.y - 90.0).abs() < 1e-4);
}
