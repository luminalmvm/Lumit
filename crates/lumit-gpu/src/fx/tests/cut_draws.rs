use crate::fx::points_draw::{DrawPoint, FieldTest, PointsDrawOp, SpriteFit};
use crate::stop;
use crate::test_support::cut_draws_at;

fn points(count: u32) -> Vec<DrawPoint> {
    (0..count)
        .map(|i| {
            let at = [(i * 37 % 64) as f32, (i * 23 % 48) as f32, 0.0];
            let shade = (i % 7) as f32 / 7.0;
            DrawPoint {
                position: at,
                size: 4.0 + (i % 40) as f32,
                rotation: 0.0,
                colour: [0.5 * shade, 0.3, 0.1, 0.6],
                id: i,
                tail: at,
                stretch: [1.0, 1.0],
                age: 0.0,
                life: 1.0,
            }
        })
        .collect()
}

fn op(points: &[DrawPoint]) -> PointsDrawOp<'_> {
    PointsDrawOp {
        points,
        feather: 0.4,
        mix: 1.0,
        projection: None,
        field: FieldTest::None,
        seed: 0,
        mode: 0,
        sprite: None,
    }
}

#[test]
fn points_drawn_in_pieces_are_the_same_picture() {
    let Some(ctx) = crate::test_support::lease() else {
        return;
    };
    let (w, h) = (64, 48);
    let ground: Vec<f32> = (0..w * h).flat_map(|_| [0.2, 0.1, 0.05, 1.0]).collect();
    let tex = crate::fx::common::upload_linear_f32(&ctx, &ground, w, h);
    let (a, b) = (points(200), points(90));
    let draw = |cut| {
        cut_draws_at(cut);
        let runs = [
            (op(&a), SpriteFit::default()),
            (op(&b), SpriteFit::default()),
        ];
        let out = ctx.fx().points_draw_runs(&ctx, &tex, w, h, &runs);
        cut_draws_at(None);
        crate::fx::common::readback_linear_f32(&ctx, &out, w, h).unwrap()
    };
    let whole = draw(None);
    assert_ne!(whole, ground);
    for cut in [1.0, 2000.0, 30_000.0] {
        assert_eq!(whole, draw(Some(cut)), "in pieces of {cut} pixels");
    }

    stop::cut_short(false);
    let before = stop::stop_when(Some(|| true));
    let stopped = draw(Some(2000.0));
    stop::stop_when(before);
    assert!(stop::cut_short(false), "a stopped draw says it is short");
    assert_ne!(stopped, whole);
}
