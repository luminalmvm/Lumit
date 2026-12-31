use super::*;

fn list(names: &[&str], default: Option<&str>) -> OutputDevices {
    OutputDevices {
        devices: names
            .iter()
            .map(|n| OutputDevice {
                id: (*n).to_owned(),
                name: (*n).to_owned(),
            })
            .collect(),
        default_id: default.map(str::to_owned),
    }
}

#[test]
fn a_chosen_device_resolves_and_a_vanished_one_falls_back() {
    let plugged_in = list(&["Speakers", "Headphones"], Some("Speakers"));
    assert_eq!(
        plugged_in.resolve(Some("Headphones")).as_deref(),
        Some("Headphones")
    );
    assert_eq!(plugged_in.resolve(None).as_deref(), Some("Speakers"));

    let unplugged = list(&["Speakers"], Some("Speakers"));
    assert_eq!(
        unplugged.resolve(Some("Headphones")).as_deref(),
        Some("Speakers"),
        "a device that has gone falls back to the default, calmly"
    );

    assert_eq!(
        list(&["Speakers", "HDMI"], None)
            .resolve(Some("HDMI"))
            .as_deref(),
        Some("HDMI")
    );
    assert_eq!(
        list(&["Speakers", "HDMI"], None).resolve(None).as_deref(),
        Some("Speakers")
    );
    assert_eq!(
        list(&["HDMI"], Some("Speakers")).resolve(None).as_deref(),
        Some("HDMI")
    );

    assert_eq!(list(&[], None).resolve(Some("Speakers")), None);
    assert_eq!(OutputDevices::default().resolve(None), None);
}

#[test]
fn an_output_closes_with_its_engine() {
    let Ok(engine) = AudioEngine::new() else {
        eprintln!("no output here, so nothing was tested");
        return;
    };
    let shared = Arc::downgrade(&engine.shared);
    drop(engine);
    let since = std::time::Instant::now();
    while shared.strong_count() > 0 {
        assert!(since.elapsed() < std::time::Duration::from_secs(10));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn tone(frames: usize) -> Arc<AudioBuffer> {
    let mut samples = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        let v = (n as f32 * 0.05).sin() * 0.25;
        samples.push(v);
        samples.push(v);
    }
    Arc::new(AudioBuffer {
        rate: 48_000,
        samples,
    })
}

#[test]
fn callback_plays_advances_clock_and_stops_at_end() {
    let shared = Shared::new(Some(plan_of(tone(1000))));
    let mut out = vec![1.0f32; 256 * 2];
    let mut scrub = Scrub::new(48_000);
    let mut work = block::MixWork::new(48_000);
    let mut plans = held::Plans::new(48_000, &shared);

    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert!(out.iter().all(|s| *s == 0.0));
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 0);

    shared.playing.store(true, Ordering::Relaxed);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 256);
    assert!((out[0] - 0.0).abs() < 1e-6);
    let late = work.latency() as f32;
    let expected = ((255.0 - late) * 0.05).sin() * 0.25;
    assert!((out[510] - expected).abs() < 1e-5);

    for _ in 0..10 {
        fill(
            &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
        );
    }
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 1000);
    assert!(!shared.playing.load(Ordering::Relaxed));
}

#[test]
fn callback_wraps_the_samples_without_resetting_the_audible_clock() {
    let source = tone(2000);
    let shared = Shared::new(Some(plan_of(Arc::clone(&source))));
    let span = looping::Span {
        first: 300,
        end: 1000,
    };
    shared.looping.store(Some(Arc::new(span)));
    shared.playhead.store(950, Ordering::Relaxed);
    shared.playing.store(true, Ordering::Relaxed);
    let mut plans = held::Plans::new(48_000, &shared);
    let mut scrub = Scrub::new(48_000);
    let mut work = block::MixWork::new(48_000);
    let mut out = vec![0.0; 1024 * 2];
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    let span = shared.looping.load();
    let span = span.as_ref().unwrap();
    let delay = work.latency() as usize;
    for n in delay..1024 {
        let expected = source.samples[span.frame(950 + n - delay) * 2];
        assert!((out[n * 2] - expected).abs() < 1e-5, "sample {n}");
    }
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 1974);
    assert_eq!(shared.step.load(Ordering::Relaxed), 1024);
    assert_eq!(shared.mix_position(), 574);
    assert!(shared.playing.load(Ordering::Relaxed));
}

#[test]
fn a_scrub_burst_sounds_while_stopped_and_leaves_the_clock_alone() {
    let steady = Arc::new(AudioBuffer {
        rate: 48_000,
        samples: vec![0.5; 4000 * 2],
    });
    let shared = Shared::new(Some(plan_of(steady)));
    shared.scrub.store(pack_scrub(1000, 600), Ordering::Relaxed);
    let mut scrub = Scrub::new(48_000);
    let mut work = block::MixWork::new(48_000);
    let mut plans = held::Plans::new(48_000, &shared);
    let mut out = vec![0.0f32; 256 * 2];

    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(out[0], 0.0, "the burst starts from nothing");
    assert!((out[255 * 2] - 0.5).abs() < 1e-6, "and reaches the mix");
    assert!(
        shared.meters.read(meter::MASTER).peak[0] > 0.4,
        "and the meters"
    );
    assert_eq!(scrub.now.at, 1256, "read from where it was asked for");
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 0);
    assert!(!shared.playing.load(Ordering::Relaxed));

    for at in [1400, 1600] {
        shared
            .scrub
            .store(pack_scrub(at, 600) | SCRUB_PENDING, Ordering::Release);
        fill_ahead(&shared, 48_000);
        fill(
            &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
        );
        assert_eq!(scrub.now.at, at + 256);
    }
    shared
        .scrub
        .store(scrub::request(2000..2600, false), Ordering::Release);
    fill_ahead(&shared, 48_000);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(scrub.now.at, 2256);
    assert!((out[0] - 0.5).abs() < 1e-6);
    assert!(out.iter().all(|s| *s <= 0.5 + 1e-6));

    for _ in 0..3 {
        fill(
            &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
        );
    }
    assert!(out.iter().all(|s| *s == 0.0), "a burst is not a loop");
    assert_eq!(shared.meters.read(meter::MASTER).peak[0], 0.0);

    shared
        .scrub
        .store(scrub::request(800..1200, true), Ordering::Release);
    fill_ahead(&shared, 48_000);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(scrub.now.left, 400 - 256);
    shared.period.store(256, Ordering::Relaxed);
    shared
        .scrub
        .store(scrub::request(1100..1500, true), Ordering::Release);
    fill_ahead(&shared, 48_000);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(scrub.now.at, 1100 + 256);
    assert_eq!(scrub.now.at + scrub.now.left, 1500);
    shared.scrub.store(SCRUB_DRAG, Ordering::Release);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(scrub.now.left, 0);
    assert!(out[scrub.ramp * 2..].iter().all(|s| *s == 0.0));

    let mut samples = vec![0.5; 4000 * 2];
    samples[800 * 2..1600 * 2].fill(0.0);
    shared.plan.store(Some(plan_of(Arc::new(AudioBuffer {
        rate: 48_000,
        samples,
    }))));
    let mut plans = held::Plans::new(48_000, &shared);
    for dragging in [true, false] {
        shared
            .scrub
            .store(scrub::request(800..1600, dragging), Ordering::Release);
        fill_ahead(&shared, 48_000);
        for _ in 0..5 {
            fill(
                &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
            );
            assert!(
                out.iter().all(|s| *s == 0.0),
                "speech starts in the next frame"
            );
        }
        assert_eq!(scrub.now.at, 1600);
        shared
            .scrub
            .store(scrub::request(1600..2400, dragging), Ordering::Release);
        fill_ahead(&shared, 48_000);
        fill(
            &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
        );
        assert!(out[128] > 0.4);
        shared
            .scrub
            .store(scrub::request(800..1600, dragging), Ordering::Release);
        fill_ahead(&shared, 48_000);
        fill(
            &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
        );
        assert!(out[scrub.ramp * 2..].iter().all(|s| *s == 0.0));
    }

    shared.scrub.store(pack_scrub(2000, 600), Ordering::Relaxed);
    shared.playing.store(true, Ordering::Relaxed);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(shared.scrub.load(Ordering::Relaxed), 0);
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 256);
}

#[test]
fn swapping_the_plan_keeps_the_clock_and_changes_the_sound(
) -> Result<(), Box<dyn std::error::Error>> {
    let shared = Shared::new(Some(plan_of(tone(1000))));
    shared.playing.store(true, Ordering::Relaxed);
    let mut out = vec![0.0f32; 128 * 2];
    let mut scrub = Scrub::new(48_000);
    let mut work = block::MixWork::new(48_000).owning_live();
    let mut plans = held::Plans::new(48_000, &shared);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 128);

    shared.plan.store(Some(Arc::new(plan::MixPlan {
        total_frames: 1000,
        ..plan::MixPlan::default()
    })));
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(
        shared.playhead.load(Ordering::Relaxed),
        256,
        "the clock kept running across the swap"
    );
    assert!(shared.playing.load(Ordering::Relaxed));
    let steps = out
        .windows(4)
        .map(|w| (w[2] - w[0]).abs())
        .fold(0.0f32, f32::max);
    assert!(
        out.iter().any(|s| *s != 0.0) && steps < 0.02,
        "the old plan fades out"
    );
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    let late = work.latency() as usize;
    assert!(
        out[late * 2..].iter().all(|s| *s == 0.0),
        "and the new plan is all that is heard once it has faded in"
    );

    let mut desk = Arc::unwrap_or_clone(plan_of(Arc::new(AudioBuffer {
        rate: 48_000,
        samples: vec![0.25; 4096],
    })));
    desk.nodes.resize(259, plan::MixNode::default());
    desk.clips[0].node = 257;
    desk.nodes[257].out_on = false;
    desk.nodes[257].sends = vec![plan::MixSend {
        to: 258,
        level: plan::Fader {
            live: Some(1025),
            ..Default::default()
        },
        pre: true,
        on: true,
    }];
    desk.live = Arc::new(live::LiveBank::new(259, 1026));
    desk.live.send(1025).ok_or("missing send")?.hold([0.5; 2]);
    let desk = Arc::new(desk.finish()?);
    shared.reserve(&desk);
    shared.plan.store(Some(Arc::clone(&desk)));
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 640);
    for _ in 0..2 {
        fill(
            &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
        );
    }
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 896);
    assert_eq!(shared.meters.read(257).peak, [0.25; 2]);
    assert_eq!(shared.meters.read(258).peak, [0.125; 2]);
    assert_eq!(shared.meters.read(meter::MASTER).peak, [0.125; 2]);
    assert!(out[late * 2..].iter().all(|&s| (s - 0.125).abs() < 1e-6));
    desk.live.send(1025).ok_or("missing send")?.release(192);
    for block in 0..3 {
        fill(
            &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
        );
        for (i, frame) in out.chunks_exact(2).enumerate() {
            let at = (block * 128 + i).saturating_sub(late);
            let expected = 0.125 + 0.125 * (at as f32 / 192.0).min(1.0);
            assert!(
                frame.iter().all(|&s| (s - expected).abs() < 1e-6),
                "frame {at} got {frame:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_missing_block_is_silence_that_is_counted_and_then_filled() {
    use stream::tests::{ramp_wav, Scratch};
    const RATE: u32 = 8_000;
    let dir = Scratch::new("engine");
    let path = ramp_wav(&dir.0, "ramp.wav", RATE, 5);
    let whole = lumit_media::audio::decode_all(&path, RATE).unwrap();
    let pool = stream::Pool::new(64 * 1024 * 1024);
    let frames = whole.frames();
    let shared = Shared::new(Some(Arc::new(plan::MixPlan::single(
        vec![plan::PlacedClip {
            source: pool.file(&path, RATE),
            start_frame: 0,
            src_start: 0,
            len: frames,
            gain: [1.0, 1.0],
            envelope: None,
            node: 0,
            silent: false,
        }],
        frames,
    ))));
    shared.playing.store(true, Ordering::Relaxed);
    let mut scrub = Scrub::new(48_000);
    let mut work = block::MixWork::new(48_000);
    let mut plans = held::Plans::new(48_000, &shared);
    let mut out = vec![1.0f32; 256 * 2];

    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert!(out.iter().all(|s| *s == 0.0), "nothing decoded: silence");
    assert_eq!(shared.playhead.load(Ordering::Relaxed), 256, "and no wait");
    assert_eq!(shared.starved.load(Ordering::Relaxed), 256);
    assert_eq!(pool.resident_bytes(), 0, "the callback decoded nothing");

    while fill_ahead(&shared, RATE) {}
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    let late = work.latency() as usize;
    assert!(
        out[late * 2..] == whole.samples[256 * 2..(512 - late) * 2],
        "the file, in place"
    );
    assert_eq!(shared.starved.load(Ordering::Relaxed), 256, "nothing more");

    shared.playing.store(false, Ordering::Relaxed);
    shared
        .scrub
        .store(pack_scrub(30_000, 400) | SCRUB_PENDING, Ordering::Relaxed);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert!(out.iter().all(|s| *s == 0.0));
    fill_ahead(&shared, RATE);
    fill(
        &shared, &mut plans, &mut scrub, &mut work, None, &mut out, 2,
    );
    assert_eq!(
        scrub.now.at, 30_256,
        "the burst sounds from where it was asked"
    );
    assert!((out[255 * 2] - whole.samples[30_255 * 2]).abs() < 1e-6);
}

#[test]
fn a_resting_engine_sleeps_until_it_is_woken() {
    let shared = Arc::new(Shared::new(None));
    shared.resting.store(true, Ordering::Relaxed);
    let (told, heard) = std::sync::mpsc::channel();
    let napper = Arc::clone(&shared);
    let thread = std::thread::spawn(move || {
        napper.nap(std::time::Duration::from_millis(1));
        let _ = told.send(());
    });
    let soon = std::time::Duration::from_millis(100);
    assert!(heard.recv_timeout(soon).is_err());
    shared.resting.store(false, Ordering::Relaxed);
    thread.thread().unpark();
    assert!(heard.recv_timeout(20 * soon).is_ok());
}
