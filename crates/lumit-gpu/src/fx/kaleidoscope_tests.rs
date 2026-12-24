use super::common::*;
use super::kaleidoscope::KaleidoscopeOp;
use super::tests::{smooth_corpus, worst_diff};
use lumit_core::fx::effects::kaleidoscope::{kaleidoscope, Kaleidoscope, KaleidoscopeParams};
use lumit_core::fx::{params::Params, registry::EffectMetadata};

const W: u32 = 48;
const H: u32 = 32;

fn op_of(p: &KaleidoscopeParams) -> KaleidoscopeOp {
    KaleidoscopeOp {
        centre: p.centre,
        step: p.step,
        turn: p.turn,
        frame: p.frame,
        slice: p.slice,
        reach: p.reach,
        mix: p.mix,
        edge: p.edge,
    }
}

#[test]
fn wgsl_kaleidoscope_matches_the_cpu_oracle() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let img = smooth_corpus(W, H);
    let tex = upload_linear_f32(&ctx, &img, W, H);
    let mut base = Kaleidoscope::read(Params::EMPTY);
    base.centre_x = 24.0;
    base.centre_y = 16.0;
    for (name, k) in [
        ("default", base),
        (
            "one-segment",
            Kaleidoscope {
                segments: 1,
                ..base
            },
        ),
        (
            "turned",
            Kaleidoscope {
                segments: 5,
                rotation: 400.0,
                slice_angle: -77.0,
                ..base
            },
        ),
        (
            "off-centre",
            Kaleidoscope {
                centre_x: 5.5,
                centre_y: 40.5,
                ..base
            },
        ),
        (
            "small-mirrored",
            Kaleidoscope {
                scale: 25.0,
                ..base
            },
        ),
        (
            "small-empty",
            Kaleidoscope {
                scale: 40.0,
                edge: 0,
                ..base
            },
        ),
        (
            "large-repeat",
            Kaleidoscope {
                scale: 250.0,
                edge: 1,
                ..base
            },
        ),
        ("mixed", Kaleidoscope { mix: 40.0, ..base }),
    ] {
        let p = k.packed_in(Params::EMPTY, W, H);
        let mut cpu = img.clone();
        kaleidoscope(&mut cpu, W, H, &p);
        let out = fx.kaleidoscope(&ctx, &tex, W, H, &op_of(&p));
        let gpu = readback_linear_f32(&ctx, &out, W, H).unwrap();
        let worst = worst_diff(&cpu, &gpu);
        eprintln!("kaleidoscope {name}: worst {worst}");
        assert!(worst < 4e-3, "{name}: worst diff {worst}");
    }
}

#[test]
fn a_kaleidoscope_repeats_as_often_as_it_has_segments() {
    let side = 40u32;
    let img = smooth_corpus(side, side);
    let mut k = Kaleidoscope::read(Params::EMPTY);
    k.segments = 4;
    k.centre_x = 20.0;
    k.centre_y = 20.0;
    let mut out = img;
    kaleidoscope(
        &mut out,
        side,
        side,
        &k.packed_in(Params::EMPTY, side, side),
    );
    let at = |x: u32, y: u32| &out[((y * side + x) * 4) as usize..][..4];
    for y in 0..side {
        for x in 0..side {
            let far = side - 1;
            for (name, other) in [
                ("a quarter turn", at(far - y, x)),
                ("its reflection", at(far - x, y)),
            ] {
                assert!(worst_diff(at(x, y), other) < 2e-3, "{name} at {x},{y}");
            }
        }
    }
}
