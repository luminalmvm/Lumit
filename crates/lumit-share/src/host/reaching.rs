use super::{Host, Hub, BEAT};
use crate::reach::{self, Closed};
use crate::{dialled, room, Event, Reach, Relayed};
use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;
use std::sync::Arc;
use std::thread;
use web_time::Instant;

impl Host {
    /// Ask this network's router to send the port here, so people outside
    /// the network can join without a VPN. Answers at once. What comes of it
    /// is an [`Event::Reach`], and [`Self::reach`] from then on. The port is
    /// closed again when sharing stops.
    pub fn reach_out(&self) {
        let mut reaching = self.reaching.lock();
        if reaching.is_some() {
            return;
        }
        *self.hub.reach.lock() = Reach::Asking;
        let (done, gone) = sync_channel(1);
        let hub = self.hub.clone();
        let spawned = thread::Builder::new()
            .name("lumit-share-reach".into())
            .spawn(move || {
                hub.reach();
                let _ = done.try_send(());
            });
        match spawned {
            Ok(_) => *reaching = Some(gone),
            Err(_) => *self.hub.reach.lock() = Reach::Refused,
        }
    }

    /// For a share that is not asking the router for anything: take back a
    /// port an earlier run left open for good and never got to close.
    /// Answers at once, and does nothing where no run left one.
    pub fn reach_back(&self) {
        let hub = self.hub.clone();
        let _ = thread::Builder::new()
            .name("lumit-share-reach".into())
            .spawn(move || reach::take_back(&hub.stop));
    }

    #[must_use]
    pub fn reach(&self) -> Reach {
        self.hub.reach.lock().clone()
    }

    /// Keep a room at the relay at `relay`, a `host:port`, so a guest that
    /// no address of this machine lets in can still join. Answers at once.
    /// What comes of it is an [`Event::Relayed`], and [`Self::relayed`] from
    /// then on. An invite made after this names the relay. The room goes
    /// when sharing stops.
    pub fn relay_through(&self, relay: &str) {
        let relay = relay.trim().to_owned();
        {
            let mut asked = self.hub.relay.lock();
            if relay.is_empty() || asked.is_some() {
                return;
            }
            *asked = Some((relay.clone(), Relayed::Asking));
        }
        let hub = self.hub.clone();
        let spawned = thread::Builder::new()
            .name("lumit-share-relay".into())
            .spawn(move || hub.relayed(&relay));
        if spawned.is_err() {
            *self.hub.relay.lock() = None;
        }
    }

    #[must_use]
    pub fn relayed(&self) -> Relayed {
        let relay = self.hub.relay.lock();
        relay.as_ref().map_or(Relayed::Off, |(_, relayed)| *relayed)
    }
}

impl Hub {
    fn reach(&self) {
        let said = |reach: Reach| {
            self.reach.lock().clone_from(&reach);
            (self.events)(Event::Reach(reach));
        };
        let mapping = match reach::open(self.port, &self.stop) {
            // Sharing ended while the router was being asked. Nothing was
            // open before, and nothing is left open or said to be.
            Ok((mapping, _)) if self.stop.load(Ordering::Relaxed) => return mapping.close(),
            Ok((mapping, address)) => {
                said(Reach::Open {
                    address: address.to_string(),
                });
                mapping
            }
            Err(Closed::Refused) => return said(Reach::Refused),
            Err(Closed::Behind) => return said(Reach::Behind),
        };
        let mut asked = Instant::now();
        while !self.stop.load(Ordering::Relaxed) {
            thread::sleep(BEAT);
            if asked.elapsed() < reach::RENEW {
                continue;
            }
            asked = Instant::now();
            if !mapping.renew() {
                said(Reach::Refused);
            }
        }
        mapping.close();
    }

    /// The relay thread: keep a room at `relay` for as long as the project
    /// is shared, and take each guest that comes to it. The room is named
    /// after the invite's secret, so when that is replaced the room is too.
    fn relayed(self: &Arc<Self>, relay: &str) {
        let said = |relayed: Relayed| {
            let mut now = self.relay.lock();
            let changed = now.as_ref().is_some_and(|(_, was)| *was != relayed);
            if let Some((_, was)) = now.as_mut() {
                *was = relayed;
            }
            drop(now);
            if changed {
                (self.events)(Event::Relayed(relayed));
            }
        };
        while !self.stop.load(Ordering::Relaxed) {
            // The link's own secret, and never the key a password has gone
            // into: the name is said in the clear.
            let key = self.seats.lock().key;
            let name = room(&key);
            let current = || !self.stop.load(Ordering::Relaxed) && self.seats.lock().key == key;
            // Lumit's own relay with no door to it open is as good as one
            // that does not answer.
            let at = dialled(relay);
            match at
                .as_deref()
                .map(|at| (at, lumit_relay::Room::open(at, &name)))
            {
                Some((at, Ok(mut kept))) => {
                    said(Relayed::Open);
                    while current() {
                        match kept.guest(BEAT) {
                            Ok(Some(guest)) => self.take(at, &name, kept.token(), guest),
                            Ok(None) => {}
                            Err(_) => break,
                        }
                    }
                }
                _ => said(Relayed::Unreachable),
            }
            let asked = Instant::now();
            while current() && asked.elapsed() < lumit_relay::PING {
                thread::sleep(BEAT);
            }
        }
    }

    fn take(self: &Arc<Self>, relay: &str, name: &str, token: &str, guest: u64) {
        let Some(id) = self.greet(None, None) else {
            return;
        };
        let (hub, relay, name) = (self.clone(), relay.to_owned(), name.to_owned());
        let token = token.to_owned();
        let spawned = thread::Builder::new()
            .name("lumit-share-guest".into())
            .spawn(
                move || match lumit_relay::take(relay.as_str(), &name, &token, guest) {
                    Ok(socket) => {
                        hub.arrived(id, &socket);
                        let _ = hub.seat(socket, id);
                    }
                    Err(_) => hub.greeted(id),
                },
            );
        if spawned.is_err() {
            self.greeted(id);
        }
    }
}
