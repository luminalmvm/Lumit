use super::super::particulate_sim::{ColliderKind, SimCollider};

pub(super) fn solids() -> ([SimCollider; 2], Vec<u32>) {
    let rows = |k: f32, at: [f32; 3]| {
        std::array::from_fn(|r| {
            let mut row = [0.0; 4];
            row[r] = k;
            row[3] = at[r];
            row
        })
    };
    let (from, to) = (
        rows(0.04, [3.5, 7.5, 3.5]),
        rows(25.0, [-87.5, -187.5, -87.5]),
    );
    let model = SimCollider {
        from,
        to,
        was_from: from,
        was_to: to,
        lo: [0.0; 2],
        hi: [0.0; 2],
        kind: ColliderKind::Model as u32,
        first: 0,
        n: 0,
        cell: 0.0,
        grid: [0, 8, 8, 8],
    };
    let walls = SimCollider {
        lo: [-1000.0; 2],
        hi: [1000.0; 2],
        kind: ColliderKind::Walls as u32,
        n: 2,
        cell: 4000.0,
        grid: [8, 10, 1, 1],
        ..model
    };
    let edges = [
        150.0, -1000.0, 150.0, 1000.0, -150.0, -1000.0, -150.0, 1000.0,
    ];
    let sphere = (0..512).map(|i| {
        let p = [i % 8, i / 8 % 8, i / 64].map(|v| v as f32 - 3.5);
        (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() - 2.5
    });
    let words = std::iter::once(13)
        .chain(edges.map(f32::to_bits))
        .chain([0, 2, 0, 1])
        .chain(sphere.map(f32::to_bits))
        .collect();
    ([walls, model], words)
}
