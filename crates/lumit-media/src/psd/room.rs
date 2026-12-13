use std::sync::{Condvar, Mutex, PoisonError};

use super::{Channel, PsdDocument, PsdLayer};

const READ_ROOM: u64 = 2 << 30;

struct Queue {
    taken: u64,
    tickets: u64,
    served: u64,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    taken: 0,
    tickets: 0,
    served: 0,
});
static ROOM_FREED: Condvar = Condvar::new();

pub(super) struct Room(u64);

impl Room {
    pub(super) fn for_read(doc: &PsdDocument, index: usize, base: Option<usize>) -> Self {
        let sample = doc.sample() as u64;
        let frame = u64::from(doc.width) * u64::from(doc.height) * 4 * sample;
        let floats = if sample == 2 { frame * 2 } else { 0 };
        let base_frame = if base.is_some() { frame } else { 0 };
        let plane = [Some(index), base]
            .into_iter()
            .flatten()
            .filter_map(|i| doc.layers.get(i))
            .flat_map(|layer| layer.channels.iter().map(|c| plane_bytes(layer, c, sample)))
            .max()
            .unwrap_or(0);
        Self::take(frame.saturating_add(floats.max(base_frame.saturating_add(plane))))
    }

    fn take(bytes: u64) -> Self {
        let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
        let ticket = queue.tickets;
        queue.tickets += 1;
        while queue.served != ticket
            || (queue.taken > 0 && queue.taken.saturating_add(bytes) > READ_ROOM)
        {
            queue = ROOM_FREED
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
        queue.served += 1;
        queue.taken = queue.taken.saturating_add(bytes);
        ROOM_FREED.notify_all();
        Self(bytes)
    }
}

fn plane_bytes(layer: &PsdLayer, channel: &Channel, sample: u64) -> u64 {
    let rect = match layer.mask {
        Some(mask) if channel.id == -2 => mask.rect,
        _ => layer.rect,
    };
    let unpacked = rect.width().saturating_mul(rect.height());
    unpacked.saturating_mul(sample).saturating_add(channel.len)
}

impl Drop for Room {
    fn drop(&mut self) {
        let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
        queue.taken = queue.taken.saturating_sub(self.0);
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
