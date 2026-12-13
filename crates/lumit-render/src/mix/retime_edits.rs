use std::sync::Arc;

use crate::headless::tests::{push_comp, push_footage_item, push_layer, seed_has_audio};
use crate::headless::AudioJobsBuilder;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::model::{Document, LayerKind};
use lumit_core::sequence::placement;
use lumit_core::time::{CompTime, Rational};
use lumit_media::audio::AudioBuffer;

#[test]
fn splitting_and_trimming_a_layer_ramp_preserves_source_frames_and_sound() {
    let r = |n, d| Rational::new(n, d).unwrap();
    let mut doc = Document::new();
    let shot = push_footage_item(&mut doc, "ramp.wav");
    let comp = push_comp(&mut doc, "Programme", 32, 32);
    push_layer(&mut doc, comp, LayerKind::Footage { item: shot });
    seed_has_audio(&doc, shot);
    let rate = 44100;
    let sound = Arc::new(AudioBuffer {
        rate,
        samples: (0..rate * 2)
            .flat_map(|i| {
                let x = i as f64;
                [
                    (x * 0.13 + x * x * 0.000002).sin() as f32 * 0.5,
                    (x * 0.0941).cos() as f32 * 0.4,
                ]
            })
            .collect(),
    });
    let mix = |doc: &Document| {
        let jobs =
            AudioJobsBuilder::new().audio_jobs(&Arc::new(doc.clone()), doc.comp(comp).unwrap());
        let jobs = jobs.iter().collect::<Vec<_>>();
        let pieces =
            super::window::pieces(&jobs, 0, rate as i64 * 2, rate, &|_| Some(sound.clone()));
        lumit_audio::mix::sum_stereo(
            &pieces.iter().map(|p| p.placed(0)).collect::<Vec<_>>(),
            rate as usize * 2,
        )
    };
    for tape in [true, false] {
        let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
        layer.kind = LayerKind::Footage { item: shot };
        layer.start_offset = CompTime(r(1, 10));
        layer.in_point = CompTime(r(2, 10));
        layer.out_point = CompTime(r(11, 10));
        layer.pitch_follows_speed = tape;
        let ease = SideInterp::Bezier {
            speed: 0.0,
            influence: 0.45,
        };
        let keys = [(0, 0.12), (4, 1.24), (6, 1.24), (10, 0.12)].map(|(t, value)| Keyframe {
            time: r(t, 10),
            value,
            interp_in: ease,
            interp_out: ease,
        });
        layer.retime = Some(Property {
            animation: Animation::Keyframed(keys.to_vec()),
            extra: Default::default(),
        });
        let native = layer.clone();
        let before = mix(&doc);
        assert!(before.iter().any(|v| v.abs() > 0.3));
        let mut row = placement::as_sequence(&native).unwrap().unwrap();
        let LayerKind::Sequence { clips } = &mut row.kind else {
            panic!("sequence")
        };
        let (left, tail) = clips[0].cut(r(31, 100)).unwrap();
        let (freeze, tail) = tail.cut(r(53, 100)).unwrap();
        let (reverse, last) = tail.cut(r(79, 100)).unwrap();
        assert_eq!(left.constant_speed(), None);
        assert_eq!(
            freeze.trim_start(r(4, 10)).unwrap().constant_speed(),
            Some(0.0)
        );
        let trimmed = last.trim_end(r(91, 100)).unwrap();
        let head = left.trim_start(r(17, 100)).unwrap();
        assert_eq!(
            head.extend_start(left.place_start).unwrap().retime,
            left.retime
        );
        assert_eq!(
            trimmed.extend_end(last.place_end()).unwrap().retime,
            last.retime
        );
        *clips = vec![head, freeze, reverse, trimmed];
        for i in 170..910 {
            let t = r(i, 1000);
            let c = clips.iter().find(|c| c.contains(t.to_f64())).unwrap();
            assert!(
                (c.held_source_time(t.to_f64()) - native.source_time_at(t.to_f64())).abs() < 1e-8
            );
        }
        doc.comp_mut(comp).unwrap().layers[0] = row;
        let after = mix(&doc);
        let lo = rate as usize * 27 / 100 * 2;
        let hi = rate as usize * 101 / 100 * 2;
        let error = after[lo..hi]
            .iter()
            .zip(&before[lo..hi])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(error < 0.00005, "tape={tape} maximum error {error}");
        assert!(after[..lo].iter().chain(&after[hi..]).all(|s| *s == 0.0));
    }
}
