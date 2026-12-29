use super::{BridgeShuttleAudio, Playback};

#[derive(Default)]
pub(super) struct Sound {
    #[cfg(feature = "media")]
    mode: BridgeShuttleAudio,
    last: Option<web_time::Instant>,
}

impl Sound {
    pub(super) fn new(mode: BridgeShuttleAudio) -> Self {
        #[cfg(not(feature = "media"))]
        let _ = mode;
        Self {
            #[cfg(feature = "media")]
            mode,
            last: None,
        }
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::api::composition::{BridgePlaybackMode, CompositionReference};

    #[test]
    fn a_drag_leaves_the_frames_of_a_playing_comp_alone() {
        let (project, comp) = super::super::tests::project_with_solid_of(60);
        let Some(mut state) = super::super::tests::worker_state(project) else {
            return;
        };
        let comp = CompositionReference::new(state.project.id, comp);
        let mut stream = crate::frb_generated::StreamSink::deserialize("0".into());
        let mut drag = |state: &mut super::super::WorkerState| {
            let document = {
                let held = state.project.state().expect("state");
                let held = held.read().expect("read");
                held.store.snapshot()
            };
            super::super::publish_preview(state, &mut stream, &comp, 0, 1.0, document)
                .expect("a preview");
            state.presented.is_some()
        };
        if !drag(&mut state) {
            eprintln!("no picture to present here; skipping");
            return;
        }
        super::super::start_playback(
            super::super::PlayRequest {
                comp: comp.clone(),
                from: 0,
                view: 0,
                mode: BridgePlaybackMode::EveryFrame,
                scale: 1.0,
                reverse: false,
                speed: 1,
                shuttle_audio: Default::default(),
                slow: 1,
                until: None,
                loop_from: None,
                audio: None,
            },
            &mut state,
        )
        .expect("plays");
        assert!(!drag(&mut state), "a drag drew over the playing frames");
    }
}
