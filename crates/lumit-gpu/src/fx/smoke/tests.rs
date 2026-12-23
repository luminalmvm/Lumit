use super::*;

fn step(air: [u32; 3], k: usize) -> SmokeStep {
    let c = air.map(|c| c as f32);
    let l = c[1];
    SmokeStep {
        cells: [c[0], c[1], c[2], 1.0 / 30.0],
        fine: [c[0] * 2.0, c[1] * 2.0, c[2] * 2.0, k as f32 / 30.0],
        wind: [0.0, 0.0, 0.0, 1.0],
        emit: [4.0, 0.9, 1.0, 0.0],
        middle: [c[0] * 0.5, c[1] * 0.85, c[2] * 0.5, 0.0],
        reach: [c[0] * 0.25, c[1] * 0.1, c[2] * 0.25, l * 0.3],
        jet: [0.0; 4],
        motion: [l * 7.0, 0.0, l * 0.05, 1.5],
        turb: [l * 2.0, 2.0, 0.4, 1.0],
        burn: [2.5, 1.5, 0.5, 0.5],
        fade: [0.18, 0.5, 2.0, 0.1],
        more: [0.02, 0.5, 3.0, 3.0],
        drift: [0.0; 4],
        seed: [0.0; 4],
        maps: [
            f32::from(k.is_multiple_of(12)),
            f32::from(k % 12 == 6),
            f32::from(!(3..=9).contains(&(k % 12))),
            0.0,
        ],
        solids: [0.0; 4],
        embers: [(k * 20) as f32, 20.0, 1.0, 1.0],
        sparks: [l * 0.35, l * 0.3, l * 0.03, 0.0],
        to_model: [[0.0; 4]; 3],
        model_cells: [1.0; 4],
    }
}

#[test]
fn the_same_steps_come_to_the_same_bytes_and_heat_rises() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let cells = [48, 64, 48];
    let emit = SmokeEmit {
        distances: None,
        particles: false,
        model: false,
        solids: false,
    };
    let work = fx.smoke_work(&ctx, cells, &emit);
    let walk = |from: usize, to: usize| {
        for k in from..to {
            fx.smoke_steps(&ctx, &work, &[step(work.air, k)]);
        }
    };
    fx.smoke_clear(&ctx, &work);
    walk(0, 13);
    let pool = crate::fx::kept::KeptPool::default();
    let kept = fx.smoke_keep(&ctx, &work, (&pool, u64::MAX)).unwrap();
    walk(13, 30);
    let first = fx.smoke_read(&ctx, &work).unwrap();
    fx.smoke_clear(&ctx, &work);
    walk(0, 30);
    assert!(first == fx.smoke_read(&ctx, &work).unwrap(), "from empty");
    fx.smoke_restore(&ctx, &work, kept.slice());
    walk(13, 30);
    assert!(
        first == fx.smoke_read(&ctx, &work).unwrap(),
        "from a kept state"
    );

    let mut rows = vec![0.0f32; cells[1] as usize];
    let row = row_bytes(cells) as usize;
    for (y, sum) in rows.iter_mut().enumerate() {
        for z in 0..cells[2] as usize {
            for x in 0..cells[0] as usize {
                let at = (y + z * cells[1] as usize) * row + x * 8;
                *sum += half::f16::from_le_bytes([first[at], first[at + 1]]).to_f32();
            }
        }
    }
    let high: f32 = rows[..cells[1] as usize / 2].iter().sum();
    assert!(high > 1.0, "smoke rose past the middle: {rows:?}");
    assert!(rows.iter().all(|v| v.is_finite()));
    let embers = &first[first.len() - EMBER_BYTES as usize..];
    let life = |e: &[u8]| f32::from_le_bytes([e[12], e[13], e[14], e[15]]);
    let alight = embers.chunks_exact(32).filter(|e| life(e) > 0.0).count();
    assert!((20..=600).contains(&alight), "{alight} embers");
}
