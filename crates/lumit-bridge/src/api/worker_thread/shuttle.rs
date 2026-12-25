use super::{BridgeShuttleAudio, Playback};

#[derive(Default)]
pub(super) struct Sound {
    mode: BridgeShuttleAudio,
    last: Option<web_time::Instant>,
}

impl Sound {
    pub(super) fn new(mode: BridgeShuttleAudio) -> Self {
        Self { mode, last: None }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        #[cfg(feature = "media")]
        if self.last.is_some() {
            crate::audio::scrub::stop_shuttle();
        }
    }
}

pub(super) fn follow(playback: &mut Playback) {
    if !playback.pre_rolled || !playback.shuttling() {
        return;
    }
    let now = web_time::Instant::now();
    if playback
        .shuttle
        .last
        .is_some_and(|last| now.duration_since(last).as_millis() < 100)
    {
        return;
    }
    playback.shuttle.last = Some(now);
    #[cfg(feature = "media")]
    {
        use lumit_audio::shuttle::Mode;
        let Ok(project) = playback.comp.project() else {
            return;
        };
        let Ok(doc) = project.read().map(|p| p.store.snapshot()) else {
            return;
        };
        let mode = match playback.shuttle.mode {
            BridgeShuttleAudio::Speech => Mode::Speech,
            BridgeShuttleAudio::Spectral => Mode::Spectral,
            BridgeShuttleAudio::VariSpeed => Mode::VariSpeed,
        };
        let percent = playback.rate.percent() as i32 * if playback.reverse { -1 } else { 1 };
        let at = playback.from as f64 / playback.fps
            + now.duration_since(playback.started).as_secs_f64() * f64::from(percent) / 100.;
        crate::audio::scrub::shuttle(playback.comp.id, doc, at.max(0.0), percent, mode);
    }
}
