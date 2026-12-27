use crate::wire::{Out, Packet, Queue};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::TcpStream;
use std::sync::Arc;

pub(crate) struct Link {
    pub(crate) id: u32,
    pub(crate) token: u64,
    pub(crate) out: Queue,
    pub(crate) socket: TcpStream,
    looks: HashMap<u32, Queued>,
}

struct Queued {
    older: Option<Look>,
    look: Look,
    passed: bool,
}

#[derive(Clone)]
pub(crate) struct Look(Arc<Mutex<Option<Arc<Packet>>>>);

impl Link {
    pub(crate) fn new(id: u32, token: u64, out: Queue, socket: TcpStream) -> Self {
        Link {
            id,
            token,
            out,
            socket,
            looks: HashMap::new(),
        }
    }

    pub(crate) fn send(&mut self, bytes: Arc<Packet>) -> bool {
        self.looks.retain(|_, queued| {
            queued.passed = true;
            queued.look.is_waiting()
        });
        self.out.try_send(Out::Bytes(bytes)).is_ok()
    }

    pub(crate) fn look(&mut self, peer: u32, latest: Arc<Packet>) {
        if let Some(queued) = self.looks.get(&peer).filter(|queued| !queued.passed) {
            let mut waiting = queued.look.0.lock();
            if waiting.is_some() {
                *waiting = Some(latest);
                return;
            }
        }
        let look = Look(Arc::new(Mutex::new(Some(latest))));
        if self.out.try_send(Out::Look(look.clone())).is_ok() {
            let mut older = None;
            if let Some(old) = self.looks.remove(&peer) {
                older = old.older.filter(Look::is_waiting);
                if older.is_some() {
                    old.look.take();
                } else {
                    older = Some(old.look);
                }
            }
            let passed = false;
            self.looks.insert(
                peer,
                Queued {
                    older,
                    look,
                    passed,
                },
            );
        }
    }
}

impl Look {
    fn is_waiting(&self) -> bool {
        self.0.lock().is_some()
    }

    pub(crate) fn take(&self) -> Option<Arc<Packet>> {
        self.0.lock().take()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::wire::{encode, queue, Message, Names};
    use std::net::TcpListener;
    use std::time::Duration;

    #[test]
    fn the_oldest_look_and_the_last_wait_however_many_edits_pass_them() {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let socket = TcpStream::connect(door.local_addr().unwrap()).unwrap();
        let (out, outbox) = queue(100, usize::MAX);
        let mut link = Link::new(1, 0, out, socket);
        let packet = || encode(&Message::Ping, &Names::default()).unwrap();
        let (first, last) = (packet(), packet());
        link.look(2, first.clone());
        for _ in 0..10 {
            assert!(link.send(packet()));
            link.look(2, packet());
        }
        link.look(2, last.clone());

        let (mut edits, mut looks) = (0, Vec::new());
        while let Ok(out) = outbox.next(Duration::ZERO) {
            match out {
                Out::Bytes(_) => edits += 1,
                Out::Look(look) => looks.extend(look.take()),
                Out::Close => {}
            }
        }
        assert_eq!((edits, looks.len()), (10, 2));
        assert!(Arc::ptr_eq(&looks[0], &first));
        assert!(Arc::ptr_eq(&looks[1], &last));
    }
}
