use super::*;
use crate::ipc::broker::BrokerConfig;
use std::sync::mpsc::sync_channel;

#[test]
fn an_export_waits_for_a_plugin_that_is_in_its_own_window() {
    let config = BrokerConfig::new("waiting.ofx", (1, 1));
    let broker = Broker::parked(config, Arc::default(), Vec::new(), Vec::new()).unwrap();
    let shared = Arc::new(SharedBroker::new(broker));
    let (opened, open) = sync_channel(1);
    let (close, closed) = sync_channel::<()>(1);
    let press = {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            let held = shared.lease(Access::Press).unwrap();
            opened.send(()).unwrap();
            closed.recv().unwrap();
            std::thread::sleep(Duration::from_millis(100));
            drop(held);
        })
    };
    open.recv().unwrap();
    assert_eq!(shared.lease(Access::Frame).err().unwrap(), BUSY);

    let waited = stepped::wait_for_plugins(true);
    let stop = stepped::stop_when(Some(|| true));
    assert_eq!(
        shared.lease(Access::Frame).err().unwrap(),
        lumit_core::fx::registry::STOPPED
    );
    stepped::stop_when(stop);

    close.send(()).unwrap();
    assert!(shared.lease(Access::Frame).is_ok());
    stepped::wait_for_plugins(waited);
    press.join().unwrap();
}
