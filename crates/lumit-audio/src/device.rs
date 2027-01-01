use super::*;

impl AudioEngine {
    pub fn new_on(wanted: Option<&str>) -> Result<Self, AudioError> {
        use cpal::traits::StreamTrait;
        let device = Self::get_device(wanted)?;
        let config = device
            .default_output_config()
            .map_err(|e| AudioError::Device(e.to_string()))?;

        let device_rate = config.sample_rate().0;
        let channels = usize::from(config.channels());

        let shared = Arc::new(Shared::new(None));
        let cb = shared.clone();
        let mut plans = held::Plans::new(device_rate, &shared);
        let mut scrub = Scrub::new(device_rate);
        let mut edge = Edge::default();
        let mut stretch = slow::Stretch::new(device_rate);
        let mut loudness = loudness::Loudness::new(device_rate);
        let mut work = block::MixWork::new(device_rate).owning_live();
        let mut mmcss = None;
        let mut late = 0.0f64;
        let lost = shared.clone();
        let racks = rack_thread::spawn(Arc::clone(&shared), device_rate)
            .map_err(|e| AudioError::Device(e.to_string()))?;
        let wake = racks.clone();

        let silent_output = cfg!(test)
            || std::env::var("FLUTTER_TEST").as_deref() == Ok("true")
            || std::env::var("LUMIT_TEST_SILENT_OUTPUT").as_deref() == Ok("1");
        let stream = device
            .build_output_stream(
                &config.config(),
                move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    mmcss.get_or_insert_with(priority::pro_audio);
                    let when = nanos();
                    let stamp = info.timestamp();
                    let began = cb.playhead.load(Ordering::Relaxed);
                    if let Some(gap) = stamp.playback.duration_since(&stamp.callback) {
                        let frames = gap.as_secs_f64() * f64::from(device_rate);
                        late += (frames - late) * LATENCY_SMOOTHING;
                        cb.device_latency
                            .store(late.round() as u32, Ordering::Relaxed);
                    }
                    let meter = &mut loudness;
                    fill_smooth(
                        &cb,
                        &mut plans,
                        &mut scrub,
                        &mut edge,
                        &mut stretch,
                        &mut work,
                        meter,
                        out,
                        channels,
                    );
                    if cb.playing.load(Ordering::Relaxed) {
                        wake.unpark();
                    }
                    if silent_output {
                        out.fill(0.0);
                    }
                    if edge.playing {
                        cb.timeline.push(
                            when,
                            began,
                            edge.next,
                            device_rate,
                            &cb,
                            out.len() / channels.max(1),
                        );
                    }
                },
                move |err| {
                    if ends_stream(&err) {
                        lost.device_lost.store(true, Ordering::Relaxed);
                    }
                },
                None,
            )
            .map_err(|e| {
                shared.closed.store(true, Ordering::Relaxed);
                AudioError::Device(e.to_string())
            })?;
        stream.play().map_err(|e| {
            shared.closed.store(true, Ordering::Relaxed);
            AudioError::Device(e.to_string())
        })?;

        let ahead = shared.clone();
        let filler = std::thread::Builder::new()
            .name("lumit-audio-fill".into())
            .stack_size(32 << 20)
            .spawn(move || {
                priority::raise(false);
                while !ahead.closed.load(Ordering::Relaxed) {
                    ahead.bury();
                    if !fill_ahead(&ahead, device_rate) {
                        ahead.nap(FILL_REST);
                    }
                }
            })
            .map_err(|e| AudioError::Device(e.to_string()))?
            .thread()
            .clone();

        #[cfg(any(windows, target_os = "macos"))]
        if let Ok(playing) = device.name() {
            follow::watch(shared.clone(), playing, wanted.map(str::to_owned));
        }
        Ok(Self {
            stream,
            shared,
            device_rate,
            channels,
            filler,
            racks,
        })
    }
}

fn ends_stream(err: &cpal::StreamError) -> bool {
    cfg!(windows) || matches!(err, cpal::StreamError::DeviceNotAvailable)
}

#[cfg(test)]
mod tests {
    use super::ends_stream;

    #[test]
    fn any_sound_error_on_windows_opens_the_output_again() {
        let err = cpal::BackendSpecificError {
            description: "the sound service stopped".to_owned(),
        };
        let other = cpal::StreamError::BackendSpecific { err };
        assert_eq!(ends_stream(&other), cfg!(windows));
        assert!(ends_stream(&cpal::StreamError::DeviceNotAvailable));
    }
}
