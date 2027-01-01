use super::super::*;

#[test]
fn an_emoji_far_larger_than_the_frame_draws_only_what_shows() {
    let square = |far: f32| {
        let at = |x: f32, y: f32| zeno::Point::new(x * far, y * far);
        vec![
            Command::MoveTo(at(-1.0, -1.0)),
            Command::LineTo(at(1.0, -1.0)),
            Command::LineTo(at(1.0, 1.0)),
            Command::LineTo(at(-1.0, 1.0)),
            Command::Close,
        ]
    };
    let draw = |side: f32, half: f32, right: f32| {
        let colour = [200, 100, 50, 255];
        let layers = vec![(square(half), colour); 120];
        let mut rgba = vec![0; 64 * 64 * 4];
        let matrix = Transform::scale(side, side).then_translate(right, 32.0);
        emoji::Art::Layers(layers).colour(&mut rgba, (64, 64), matrix, 1.0);
        rgba
    };
    let started = std::time::Instant::now();
    for side in [10.0, 7_000.0, 40_000.0, 1_000_000.0] {
        let covered = draw(side, 1.0, 32.0 - side);
        let row = &covered[32 * 64 * 4..33 * 64 * 4];
        for (x, px) in row.chunks_exact(4).enumerate() {
            let inside = x < 32 && x as f32 >= 32.0 - 2.0 * side;
            let want = if inside { [200, 100, 50, 255] } else { [0; 4] };
            assert_eq!(px, want, "{side} at {x}");
        }
        let missed = draw(side, 1.0, 65.0 + side);
        assert!(missed.iter().all(|v| *v == 0), "{side}");
    }
    let took = started.elapsed();
    assert!(took.as_secs() < 5, "{took:?}");
}
