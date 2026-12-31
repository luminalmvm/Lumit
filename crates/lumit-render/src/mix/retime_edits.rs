use std::sync::Arc;

use crate::headless::tests::{push_comp, push_footage_item, push_layer, seed_has_audio};
use crate::headless::AudioJobsBuilder;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::model::{Document, LayerKind};
use lumit_core::sequence::placement;
use lumit_core::time::{CompTime, Rational};
use lumit_media::audio::AudioBuffer;

#[test]
fn splitting_and_trimming_a_layer_ramp_preserves_source_frames_and_sound(
) -> Result<(), Box<dyn std::error::Error>> {
    let r = Rational::new;
    let mut doc = Document::new();
    let shot = push_footage_item(&mut doc, "ramp.wav");
    let comp = push_comp(&mut doc, "Programme", 32, 32);
    push_layer(&mut doc, comp, LayerKind::Footage { item: shot });
    seed_has_audio(&doc, shot);
    let rate = 44100;
    let sound = lumit_audio::stream::Source::whole(Arc::new(AudioBuffer {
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
    }));
    let mix = |doc: &Document| -> Result<_, &str> {
        let jobs = AudioJobsBuilder::new().audio_jobs(
            &Arc::new(doc.clone()),
            doc.comp(comp).ok_or("missing composition")?,
        );
        let jobs = jobs.iter().collect::<Vec<_>>();
        let pieces = super::window::pieces(&jobs, 0, rate as i64 * 2, rate, &|_| sound.clone());
        Ok(lumit_audio::mix::sum_stereo(
            &pieces.iter().map(|p| p.placed(0)).collect::<Vec<_>>(),
            rate as usize * 2,
        ))
    };
    for tape in [true, false] {
        let layer = &mut doc.comp_mut(comp).ok_or("missing composition")?.layers[0];
        layer.kind = LayerKind::Footage { item: shot };
        layer.start_offset = CompTime(r(1, 10)?);
        layer.in_point = CompTime(r(2, 10)?);
        layer.out_point = CompTime(r(11, 10)?);
        layer.pitch_follows_speed = tape;
        let ease = SideInterp::Bezier {
            speed: 0.0,
            influence: 0.45,
        };
        let keys = [(0, 0.12), (4, 1.24), (6, 1.24), (10, 0.12)]
            .into_iter()
            .map(|(t, value)| {
                Ok::<_, lumit_core::time::TimeError>(Keyframe {
                    time: r(t, 10)?,
                    value,
                    interp_in: ease,
                    interp_out: ease,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        layer.retime = Some(Property {
            animation: Animation::Keyframed(keys),
            extra: Default::default(),
        });
        let native = layer.clone();
        let before = mix(&doc)?;
        assert!(before.iter().any(|v| v.abs() > 0.3));
        let mut row = placement::as_sequence(&native)?.ok_or("missing placement")?;
        let LayerKind::Sequence { clips } = &mut row.kind else {
            return Err("expected a sequence".into());
        };
        let (left, tail) = clips[0].cut(r(31, 100)?).ok_or("invalid cut")?;
        let (freeze, tail) = tail.cut(r(53, 100)?).ok_or("invalid cut")?;
        let (reverse, last) = tail.cut(r(79, 100)?).ok_or("invalid cut")?;
        assert_eq!(left.constant_speed(), None);
        assert_eq!(
            freeze
                .trim_start(r(4, 10)?)
                .ok_or("invalid trim_start")?
                .constant_speed(),
            Some(0.0)
        );
        let trimmed = last.trim_end(r(91, 100)?).ok_or("invalid trim_end")?;
        let head = left.trim_start(r(17, 100)?).ok_or("invalid trim_start")?;
        assert_eq!(
            head.extend_start(left.place_start)
                .ok_or("invalid extend_start")?
                .retime,
            left.retime
        );
        assert_eq!(
            trimmed
                .extend_end(last.place_end())
                .ok_or("invalid extend_end")?
                .retime,
            last.retime
        );
        *clips = vec![head, freeze, reverse, trimmed].into();
        for i in 170..910 {
            let t = r(i, 1000)?;
            let c = clips
                .iter()
                .find(|c| c.contains(t.to_f64()))
                .ok_or("gap after split")?;
            assert!(
                (c.held_source_time(t.to_f64()) - native.source_time_at(t.to_f64())).abs() < 1e-8
            );
        }
        doc.comp_mut(comp).ok_or("missing composition")?.layers[0] = row;
        let after = mix(&doc)?;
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
    Ok(())
}
