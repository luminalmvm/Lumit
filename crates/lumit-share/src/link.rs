use crate::wire::{Out, Packet};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::TcpStream;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;

pub(crate) struct Link {
    pub(crate) id: u32,
    pub(crate) token: u64,
    pub(crate) out: SyncSender<Out>,
    pub(crate) socket: TcpStream,
    looks_since_last_send: HashMap<u32, Look>,
}

#[derive(Clone)]
pub(crate) struct Look(Arc<Mutex<Option<Arc<Packet>>>>);

impl Link {
    pub(crate) fn new(id: u32, token: u64, out: SyncSender<Out>, socket: TcpStream) -> Self {
        Link {
            id,
            token,
            out,
            socket,
            looks_since_last_send: HashMap::new(),
        }
    }

    pub(crate) fn send(&mut self, bytes: Arc<Packet>) -> bool {
        self.looks_since_last_send.clear();
        self.out.try_send(Out::Bytes(bytes)).is_ok()
    }

    pub(crate) fn look(&mut self, peer: u32, latest: Arc<Packet>) {
        if let Some(Look(waiting)) = self.looks_since_last_send.get(&peer) {
            let mut waiting = waiting.lock();
            if waiting.is_some() {
                *waiting = Some(latest);
                return;
            }
        }
        let look = Look(Arc::new(Mutex::new(Some(latest))));
        if self.out.try_send(Out::Look(look.clone())).is_ok() {
            self.looks_since_last_send.insert(peer, look);
        }
    }
}

impl Look {
    pub(crate) fn take(&self) -> Option<Arc<Packet>> {
        self.0.lock().take()
    }
}
