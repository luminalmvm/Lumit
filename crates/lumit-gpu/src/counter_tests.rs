use super::*;

/// A lost device is heard about.
///
/// The whole recovery path hangs off one flag, and the flag is raised by a
/// callback the driver owns — so the thing worth proving is that the wiring
/// carries real news, not that a boolean can be set. `simulate_device_loss`
/// destroys the device for real; if the callback were ever unhooked, or
/// wgpu stopped delivering it, this goes red and the worker's rebuild
/// silently stops happening.
#[test]
fn a_destroyed_device_reports_itself_lost() {
    let Some(ctx) = crate::test_support::lease() else {
        no_adapter();
        return;
    };
    assert!(!ctx.device_lost(), "a fresh device is not lost");
    // A handle taken *before* the loss must hear it too: the realiser and
    // the decode pool hold these, and a stale handle that still claimed to
    // be healthy is how half an engine carries on drawing into nothing.
    let handle = ctx.clone_handle();
    ctx.simulate_device_loss();
    assert!(ctx.device_lost(), "a destroyed device is lost");
    assert!(handle.device_lost(), "and so is every handle on it");
}
