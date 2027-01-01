//! Stopping a Viewer frame nobody wants any more.
//!
//! The worker sets a token around a render. The build walk checks it between
//! layers and the renderer gives up before compositing, so a newer request
//! waits a layer rather than a whole frame. The composite itself is never cut
//! short: it records into one command buffer and caches precomps as it goes,
//! and stopping half way would leave a cached picture that was never drawn.
//! Particulate's Trails and a Cloud do stop inside it, so once a stop is
//! asked nothing more is filed, and a frame they cut short is not shown. A
//! frame that finished is shown even if a newer one is waiting.

use lumit_eval::epoch::EpochToken;
use lumit_gpu::stop;
use std::cell::RefCell;

pub const CANCELLED: &str = "cancelled";

thread_local! {
    static TOKEN: RefCell<Option<Stop>> = const { RefCell::new(None) };
}

pub fn cut_short() {
    stop::cut_short(true);
}

pub(crate) fn is_short() -> bool {
    stop::is_short()
}

#[must_use]
pub fn drawn_short() -> bool {
    stop::cut_short(false)
}

/// Keeps `token` as this thread's render token until dropped, then puts back
/// whatever was there before. Particulate's walk cannot see the token, so it
/// is handed [`requested`] to ask with.
pub struct Scope(Option<Stop>, [Option<fn() -> bool>; 3]);

pub type Stop = Box<dyn Fn() -> bool>;

impl Scope {
    #[must_use]
    pub fn new(token: EpochToken) -> Self {
        Self::when(Box::new(move || token.cancelled()))
    }

    #[must_use]
    pub fn when(stop: Stop) -> Self {
        let walk = lumit_core::fx::points::stepped::stop_when(Some(requested));
        let psd = lumit_media::psd::room::stop_when(Some(requested));
        let draw = stop::stop_when(Some(requested));
        Self(
            TOKEN.with(|slot| slot.replace(Some(stop))),
            [walk, psd, draw],
        )
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        let previous = self.0.take();
        TOKEN.with(|slot| *slot.borrow_mut() = previous);
        lumit_core::fx::points::stepped::stop_when(self.1[0]);
        lumit_media::psd::room::stop_when(self.1[1]);
        stop::stop_when(self.1[2]);
    }
}

#[must_use]
pub fn or_fault(error: String, what: &str) -> String {
    if error == CANCELLED {
        error
    } else {
        format!("{what}: {error}")
    }
}

#[must_use]
pub fn requested() -> bool {
    TOKEN.with(|slot| slot.borrow().as_ref().is_some_and(|stop| stop()))
}
