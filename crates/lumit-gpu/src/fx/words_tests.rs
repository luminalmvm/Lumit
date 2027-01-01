use super::common::{readback_linear_f32, upload_linear_f32};
use super::words::{WordDraw, WordPicture, WordRegion, WordTint};
use lumit_core::fx::effects::label_drawing::{composite, LabelDrawing, Placed};
use lumit_core::fx::effects::label_points::{Label, Tint};
use lumit_core::fx::effects::type_fill::TypeFill;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;

fn noise(n: usize) -> f32 {
    ((n as u32).wrapping_mul(2_654_435_761) >> 20) as f32 / 4096.0
}

fn drawing(width: usize, height: usize, seed: usize) -> LabelDrawing {
    let px = (0..width * height)
        .map(|i| {
            let a = if noise(i * 7 + seed) < 0.3 {
                0.0
            } else {
                noise(i * 11 + seed)
            };
            [
                noise(i * 3 + seed) * a,
                noise(i * 5 + seed) * a,
                noise(i + seed) * a,
                a,
            ]
        })
        .collect();
    LabelDrawing { width, height, px }
}

fn draw(picture: usize, p: &Placed<'_>) -> WordDraw {
    WordDraw {
        picture,
        at: p.at,
        anchor: p.anchor,
        shrink: p.shrink,
        turn: [p.cos, p.sin],
        tint: match p.tint {
            None => WordTint::None,
            Some(Tint::Replace([r, g, b, ..])) => WordTint::Replace([r, g, b]),
            Some(Tint::Multiply([r, g, b, ..])) => WordTint::Multiply([r, g, b]),
        },
        bounds: p.bounds,
    }
}

#[test]
fn words_on_the_card_match_the_processor() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let drawings = [drawing(23, 9, 1), drawing(40, 17, 5)];
    let label = |at, rotation, tint| Label {
        text: String::new(),
        at,
        scale: 1.3,
        rotation,
        tint,
    };
    let placed = [
        (
            0,
            Placed::boxed(&drawings[0], [3.25, 4.5, 60.75, 19.0], None).unwrap(),
        ),
        (
            1,
            Placed::boxed(&drawings[1], [-8.0, 14.0, 30.5, 30.25], None)
                .unwrap()
                .clipped_x([2.0, 21.0]),
        ),
        (
            1,
            Placed::new(
                &drawings[1],
                &label([44.0, 34.0], 31.0, None),
                1.5,
                [0.5, 0.5],
            )
            .unwrap(),
        ),
        (
            0,
            Placed::new(
                &drawings[0],
                &label(
                    [20.0, 40.0],
                    -70.0,
                    Some(Tint::Replace([0.2, 0.9, 0.4, 1.0])),
                ),
                2.0,
                [0.0, 1.0],
            )
            .unwrap(),
        ),
        (
            0,
            Placed::new(
                &drawings[0],
                &label([70.0, 8.0], 0.0, Some(Tint::Multiply([0.5, 1.0, 0.1, 1.0]))),
                1.3,
                [0.5, 0.5],
            )
            .unwrap(),
        ),
    ];
    let pictures: Vec<_> = drawings
        .iter()
        .zip([None, Some(9)])
        .map(|(d, key)| WordPicture {
            key,
            px: &d.px,
            size: [d.width as u32, d.height as u32],
        })
        .collect();
    let words: Vec<_> = placed.iter().map(|(i, p)| draw(*i, p)).collect();
    let on_cpu: Vec<_> = placed.into_iter().map(|(_, p)| p).collect();
    let (w, h) = (64u32, 48u32);
    let region: Vec<f32> = (0..(w * h * 4) as usize).map(noise).collect();
    let region_tex = upload_linear_f32(&ctx, &region, w, h);
    for origin in [[0i64, 0], [9, 5]] {
        let cpu = composite(&on_cpu, origin, [64, 48]);
        for _ in 0..2 {
            let out = fx
                .words(&ctx, &pictures, &words, origin, [w, h], None)
                .unwrap();
            let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
            let worst = cpu
                .iter()
                .zip(&gpu)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 2e-3, "{origin:?}: worst {worst}");
        }
    }
    let mut inst = TypeFill::read(Params::EMPTY);
    (inst.threshold, inst.invert) = (40.0, true);
    let keep = WordRegion {
        texture: &region_tex,
        threshold: 0.4,
        invert: true,
        luminance: false,
        down: false,
    };
    let mut cpu = composite(&on_cpu, [0, 0], [64, 48]);
    for (px, r) in cpu.chunks_exact_mut(4).zip(region.chunks_exact(4)) {
        for c in px {
            *c *= inst.coverage(r[3]);
        }
    }
    let out = fx
        .words(&ctx, &pictures, &words, [0, 0], [w, h], Some(&keep))
        .unwrap();
    let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
    let worst = cpu
        .iter()
        .zip(&gpu)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(worst < 2e-3, "kept to a region: worst {worst}");

    let bands = [[-3.0f32, 7.5], [9.0, 30.25], [40.0, 47.0]];
    for down in [false, true] {
        let (span, tall) = if down { (h, w) } else { (w, h) };
        let at = |x: u32, y: u32| {
            let (x, y) = if down { (y, x) } else { (x, y) };
            half::f16::from_f32(region[((y * w + x) * 4 + 3) as usize]).to_f32()
        };
        let keep = WordRegion { down, ..keep };
        let whole = fx.word_reach(&ctx, &keep, &bands, false).unwrap();
        let middle = fx.word_reach(&ctx, &keep, &bands, true).unwrap();
        for (r, band) in bands.iter().enumerate() {
            for x in 0..span {
                let mut want = [u32::MAX, 0];
                for y in (band[0].max(0.0) as u32)..(band[1].ceil() as u32).min(tall) {
                    if inst.coverage(at(x, y)) >= 0.5 {
                        want = [want[0].min(y), y + 1];
                    }
                }
                let i = r * span as usize + x as usize;
                assert_eq!(whole[i], want, "band {r}, column {x}, down {down}");
                let y = (((band[0] + band[1]) * 0.5) as u32).min(tall - 1);
                assert_eq!(f32::from_bits(middle[i][0]), at(x, y));
            }
        }
    }
}
