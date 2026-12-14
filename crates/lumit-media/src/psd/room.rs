use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use super::{Channel, PsdDocument, PsdLayer};
use crate::MediaError;

thread_local! {
    static STOP: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
}

pub fn stop_when(check: Option<fn() -> bool>) -> Option<fn() -> bool> {
    STOP.with(|stop| stop.replace(check))
}

const READ_ROOM: u64 = 2 << 30;

struct Queue {
    taken: u64,
    tickets: u64,
    waiting: VecDeque<u64>,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    taken: 0,
    tickets: 0,
    waiting: VecDeque::new(),
});
static ROOM_FREED: Condvar = Condvar::new();

pub(super) struct Room(u64);

impl Room {
    pub(super) fn for_read(
        doc: &PsdDocument,
        index: usize,
        base: Option<usize>,
    ) -> Result<Self, MediaError> {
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

    fn take(bytes: u64) -> Result<Self, MediaError> {
        let room = lumit_budget::process::process_budgets()
            .map_or(READ_ROOM, |(_, ram)| READ_ROOM.min(ram / 4));
        let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
        let ticket = queue.tickets;
        queue.tickets += 1;
        queue.waiting.push_back(ticket);
        loop {
            drop(queue);
            let cancelled = STOP.with(|stop| stop.get().is_some_and(|check| check()));
            queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
            if cancelled {
                queue.waiting.retain(|&t| t != ticket);
                ROOM_FREED.notify_all();
                return Err(MediaError::Cancelled);
            }
            if queue.waiting.front() == Some(&ticket)
                && (queue.taken == 0 || queue.taken.saturating_add(bytes) <= room)
            {
                break;
            }
            queue = ROOM_FREED
                .wait_timeout(queue, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        queue.waiting.pop_front();
        queue.taken = queue.taken.saturating_add(bytes);
        ROOM_FREED.notify_all();
        Ok(Self(bytes))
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
        let big = Room::take(READ_ROOM * 3).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let waiting = std::thread::spawn(move || {
            let room = Room::take(1).unwrap();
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
