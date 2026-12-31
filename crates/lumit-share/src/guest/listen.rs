use super::*;

impl Inner {
    /// Read from the host until the connection goes or the two documents are
    /// found to have drifted apart, either of which is put right by finding
    /// the host again. An ending when the host said this is over.
    pub(super) fn listen(&self, receiver: &mut Receiver) -> Option<Ending> {
        let me = self.me.load(Ordering::Relaxed);
        while !self.stop.load(Ordering::Relaxed) {
            let Ok(bytes) = receiver.read(wire::DOCUMENT_LIMIT) else {
                break;
            };
            let too_large = std::mem::take(&mut *self.too_large.lock());
            if crate::local::reject(&self.store, &too_large, &self.events).is_err() {
                break;
            }
            let message = decode(&bytes, &self.seat.names, self.seat.root.as_deref());
            if !message.as_ref().is_ok_and(|m| wire::fits(m, &bytes)) {
                break;
            }
            match message {
                Ok(Message::Applied { peer, id, mut op }) => {
                    if !sane(&op) {
                        break;
                    }
                    place(&mut op, &self.store.snapshot(), self.seat.root.as_deref());
                    // One of this guest's own comes back when the host
                    // applied it differently from how it was sent.
                    let applied = if peer == me {
                        self.store.commit_answer(id, &op)
                    } else {
                        self.store.commit_remote(&op, None, RemoteTag { peer, id })
                    };
                    if applied.is_err() {
                        break;
                    }
                }
                Ok(Message::Accepted { id }) => {
                    if !self.store.acknowledge(id) {
                        break;
                    }
                }
                Ok(Message::Rejected { id }) => {
                    if crate::local::reject(&self.store, &[id], &self.events).is_err() {
                        break;
                    }
                }
                Ok(Message::People(people)) => {
                    let people = Person::tidied(people);
                    let bulk = self.bulk.lock().clone();
                    if let Some(bulk) = bulk {
                        bulk.only_here(&people);
                    }
                    self.people.lock().clone_from(&people);
                    self.tell_people(people);
                }
                Ok(Message::Presence { peer, presence }) => {
                    let people = {
                        let mut people = self.people.lock();
                        if let Some(person) = people.iter_mut().find(|p| p.id == peer) {
                            person.presence = presence.tidied();
                        }
                        people.clone()
                    };
                    self.tell_people(people);
                }
                Ok(Message::Ping) => {}
                Ok(Message::Holds { peer, items }) => {
                    let here = self.people.lock().iter().any(|p| p.id == peer);
                    let bulk = self.bulk.lock().clone();
                    if let Some(bulk) = bulk.filter(|_| here) {
                        bulk.holds(peer, items);
                    }
                }
                Ok(Message::Note { from, body, .. }) => (self.events)(Event::Note { from, body }),
                Ok(Message::Invite { key, link }) => {
                    let mut invite = self.seat.invite.lock();
                    (invite.key, invite.link) = (key, link);
                }
                Ok(Message::Closed) => return Some(Ending::Closed),
                Ok(Message::Removed) => return Some(Ending::Removed),
                _ => break,
            }
        }
        None
    }
}
