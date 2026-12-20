use lumit_ml::{
    error::MlError,
    speech::Speech,
    store::{self, Installed},
};
use std::{sync::Mutex, time::Duration};
use web_time::Instant;

const IDLE: Duration = Duration::from_secs(60);
struct Loaded {
    generation: u64,
    identity: [u8; 32],
    speech: Speech,
}

#[derive(Default)]
pub(super) struct Session(Option<Loaded>);

struct Idle {
    model: Option<(Instant, Loaded)>,
    running: bool,
}
static PARKED: Mutex<Idle> = Mutex::new(Idle {
    model: None,
    running: false,
});

impl Session {
    pub(super) fn model(
        &mut self,
        pack: &Installed,
        alignment: Option<&Installed>,
    ) -> Result<&mut Speech, MlError> {
        let generation = store::generation();
        let identity = lumit_ml::speech::identity_for(pack, alignment);
        let matches = |m: &Loaded| m.generation == generation && m.identity == identity;
        if self.0.as_ref().is_none_or(|m| !matches(m)) {
            self.0 = None;
            let parked = PARKED.lock().ok().and_then(|mut slot| slot.model.take());
            let loaded = match parked.map(|(_, model)| model).filter(matches) {
                Some(m) => m,
                None => Loaded {
                    generation,
                    identity,
                    speech: Speech::with_alignment(pack, alignment)?,
                },
            };
            self.0 = Some(loaded);
        }
        self.0
            .as_mut()
            .map(|m| &mut m.speech)
            .ok_or(MlError::PackUnreadable)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let Some(model) = self.0.take() else { return };
        if model.generation != store::generation() {
            return;
        }
        let Ok(mut slot) = PARKED.lock() else { return };
        let previous = slot.model.replace((Instant::now(), model));
        let start = !slot.running;
        slot.running = true;
        drop(slot);
        drop(previous);
        if start
            && std::thread::Builder::new()
                .name("lumit-speech-idle".into())
                .spawn(expire)
                .is_err()
        {
            let _released = PARKED.lock().ok().and_then(|mut slot| {
                slot.running = false;
                slot.model.take()
            });
        }
    }
}

fn expire() {
    let mut delay = IDLE;
    loop {
        std::thread::sleep(delay);
        let Ok(mut slot) = PARKED.lock() else { return };
        delay = slot
            .model
            .as_ref()
            .map_or(Duration::ZERO, |(at, _)| IDLE.saturating_sub(at.elapsed()));
        if delay.is_zero() {
            slot.running = false;
            let released = slot.model.take();
            drop(slot);
            drop(released);
            return;
        }
    }
}
