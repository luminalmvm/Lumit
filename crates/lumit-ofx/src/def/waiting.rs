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
            let held = shared.broker.lock();
            shared.pressing.store(true, Ordering::Release);
            opened.send(()).unwrap();
            closed.recv().unwrap();
            std::thread::sleep(Duration::from_millis(100));
            shared.pressing.store(false, Ordering::Release);
            drop(held);
        })
    };
    open.recv().unwrap();
    assert!(shared.lock().is_none());
    assert_eq!(turned_away(), BUSY);

    let waited = stepped::wait_for_plugins(true);
    let stop = stepped::stop_when(Some(|| true));
    assert!(shared.lock().is_none());
    assert_eq!(turned_away(), lumit_core::fx::registry::STOPPED);
    stepped::stop_when(stop);

    close.send(()).unwrap();
    assert!(shared.lock().is_some());
    stepped::wait_for_plugins(waited);
    press.join().unwrap();
}
