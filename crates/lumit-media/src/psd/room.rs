use std::sync::{Condvar, Mutex, PoisonError};

use super::PsdDocument;

const READ_ROOM: u64 = 2 << 30;

static ROOM_TAKEN: Mutex<u64> = Mutex::new(0);
static ROOM_FREED: Condvar = Condvar::new();

pub(super) struct Room(u64);

impl Room {
    pub(super) fn for_layer_of(doc: &PsdDocument) -> Self {
        let pixels = u64::from(doc.width) * u64::from(doc.height);
        let sample = doc.sample() as u64;
        let floats = if sample == 2 { 16 } else { 0 };
        Self::take(pixels * (8 * sample + floats))
    }

    fn take(bytes: u64) -> Self {
        let mut taken = ROOM_TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        while *taken > 0 && *taken + bytes > READ_ROOM {
            taken = ROOM_FREED
                .wait(taken)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *taken += bytes;
        Self(bytes)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let mut taken = ROOM_TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        *taken = taken.saturating_sub(self.0);
        ROOM_FREED.notify_all();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_read_waits_for_room_and_a_big_one_goes_ahead_alone() {
        let big = Room::take(READ_ROOM * 3);
        let (tx, rx) = std::sync::mpsc::channel();
        let waiting = std::thread::spawn(move || {
            let room = Room::take(1);
            tx.send(()).unwrap();
            drop(room);
        });
        let early = rx.recv_timeout(std::time::Duration::from_millis(200));
        assert!(early.is_err(), "a read went ahead while the room was full");
        drop(big);
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .expect("the read went ahead once the room was given back");
        waiting.join().unwrap();
    }
}
