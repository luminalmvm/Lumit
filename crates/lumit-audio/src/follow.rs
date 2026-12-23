use crate::{output_devices, Shared};
use std::sync::{atomic::Ordering, Arc};
use std::time::Duration;

const LOOK_EVERY: Duration = Duration::from_secs(2);

fn best(wanted: Option<&str>, playing: &str) -> Option<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let default = || cpal::default_host().default_output_device()?.name().ok();
    if wanted.is_none() && default().is_some_and(|name| name == playing) {
        return Some(playing.to_owned());
    }
    output_devices().resolve(wanted)
}

pub(crate) fn watch(shared: Arc<Shared>, playing: String, wanted: Option<String>) {
    let look = move |shared: &Shared| moved(shared, &playing, best(wanted.as_deref(), &playing));
    let _ = std::thread::Builder::new()
        .name("lumit-audio-follow".into())
        .spawn(move || {
            while !shared.closed.load(Ordering::Relaxed) && !look(&shared) {
                std::thread::park_timeout(LOOK_EVERY);
            }
        });
}

fn moved(shared: &Shared, playing: &str, best: Option<String>) -> bool {
    let moved = best.is_some_and(|best| best != playing);
    if moved {
        shared.device_lost.store(true, Ordering::Relaxed);
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_default_output_is_taken_up() {
        let shared = Shared::new(None);
        assert!(!moved(&shared, "Speakers", Some("Speakers".into())));
        assert!(!moved(&shared, "Speakers", None));
        assert!(!shared.device_lost.load(Ordering::Relaxed));
        assert!(moved(&shared, "Speakers", Some("Headphones".into())));
        assert!(shared.device_lost.load(Ordering::Relaxed));
    }
}
