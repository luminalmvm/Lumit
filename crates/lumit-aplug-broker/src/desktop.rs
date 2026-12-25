#[cfg(not(target_os = "macos"))]
use lumit_aplug::linux_editor as native;
#[cfg(target_os = "macos")]
use lumit_aplug::mac_editor as native;

pub(super) struct Event(std::thread::Thread);

impl Event {
    pub(super) fn new() -> Result<Self, String> {
        Ok(Self(std::thread::current()))
    }

    pub(super) fn signal(&self) -> Result<(), String> {
        self.0.unpark();
        Ok(())
    }

    pub(super) fn wait(&self, open: bool) -> Result<(), String> {
        if open || native::has_sources() {
            std::thread::park_timeout(std::time::Duration::from_millis(8));
        } else if cfg!(target_os = "macos") {
            // Nothing wakes a parked thread for a plugin's own timers.
            std::thread::park_timeout(std::time::Duration::from_millis(100));
        } else {
            std::thread::park();
        }
        Ok(())
    }

    pub(super) fn dispatch(&self, interrupt: impl Fn() -> bool) {
        native::dispatch_until(interrupt);
        crate::events::deliver();
    }
}
