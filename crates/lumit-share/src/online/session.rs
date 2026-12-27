use super::*;

impl Inner {
    pub(super) fn new(
        store: Arc<DocumentStore>,
        events: Events,
        seat: Seat,
        project: Uuid,
    ) -> Arc<Self> {
        let line = Line {
            link: 0,
            head: 0,
            behind: 0,
            heard: 0,
            flight: None,
            rest: Instant::now(),
            writable: true,
            limit: BATCH_PLAIN,
            piece: BATCH_PLAIN,
            snapshot: 0,
            bytes: 0,
            full: false,
        };
        Arc::new(Inner {
            store,
            events,
            seat,
            project,
            seal: OnceLock::new(),
            stop: AtomicBool::new(false),
            hurry: AtomicBool::new(false),
            me: AtomicU32::new(0),
            host: AtomicBool::new(false),
            link: Mutex::new(None),
            line: Mutex::new(line),
            doubt: Mutex::new(Vec::new()),
            presence: looking::Looking::default(),
            said: Mutex::new(None),
            changing: Mutex::new(Vec::new()),
            people: Mutex::new(Vec::new()),
            conflicts: Mutex::new(Vec::new()),
            kept: Mutex::new(None),
            left: AtomicBool::new(false),
            discard: AtomicBool::new(false),
            packing: AtomicBool::new(false),
            barred: AtomicBool::new(false),
            activity: Mutex::new(Activity::default()),
            apart: Mutex::new(None),
            tried: Mutex::new(None),
            looks: AtomicBool::new(false),
            too_large: AtomicBool::new(false),
            walled: Mutex::new(None),
            whole: AtomicBool::new(false),
        })
    }

    /// The store's tap. Weak, or the store would hold the member that holds
    /// the store. An edit made here is not sent from the tap, which runs
    /// under the store's lock: the writer is woken and reads it from there.
    pub(super) fn tap(self: &Arc<Self>) -> Tap {
        let tapped = Arc::downgrade(self);
        Arc::new(move |moved| {
            if let (Moved::Local { .. }, Some(inner)) = (moved, tapped.upgrade()) {
                inner.wake();
            }
        })
    }

    /// Start the member's thread, with a connection or looking for one. It
    /// is not waited for when the member goes: it ends by itself once it
    /// sees `stop`, which the longest it can take to see is one answer from
    /// the door.
    pub(super) fn begin(self: &Arc<Self>, live: Option<Door>) -> Result<Member, ShareError> {
        let running = self.clone();
        let spawned = thread::Builder::new()
            .name("lumit-online".into())
            .spawn(move || running.run(live));
        if let Err(e) = spawned {
            self.end();
            return Err(e.into());
        }
        Ok(Member {
            inner: self.clone(),
        })
    }

    /// Make the store a guest of the order the server keeps, and answer the
    /// document it held at that moment, which is where everyone starts from.
    /// An edit made in the same moment would be in neither that document nor
    /// the edits waiting to be sent, so it is tried again round it.
    pub(super) fn share_now(self: &Arc<Self>) -> Option<Arc<Document>> {
        for _ in 0..64 {
            self.store.share(true, self.tap());
            // Read before the edits are asked after, so one made in between
            // shows there.
            let document = self.store.snapshot();
            if self.store.pending().is_empty() {
                return Some(document);
            }
            self.store.unshare();
        }
        None
    }

    pub(super) fn wake(&self) {
        if let Some((out, _)) = self.link.lock().as_ref() {
            let _ = out.try_send(Out::Wake);
        }
    }

    /// Say something to the server that is not an edit, if it is there.
    /// What cannot be queued is let go.
    pub(super) fn say(&self, frame: Vec<u8>) {
        if let Some((out, _)) = self.link.lock().as_ref() {
            let _ = out.try_send(Out::Frame(frame));
        }
    }

    pub(super) fn hang_up(&self) {
        if let Some((_, socket)) = self.link.lock().take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    /// Stop for good. The store is let go of here and not on the member's
    /// thread, which can be some seconds noticing.
    pub(super) fn end(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.hang_up();
        self.store.unshare();
    }

    /// The person has left, or it is over for them: the copy is a member no
    /// longer, and nothing is kept for it.
    pub(super) fn forget(&self) {
        self.left.store(true, Ordering::Relaxed);
        let mut kept = self.kept.lock();
        if let Some(kept) = kept.take() {
            kept.remove();
        }
        kept::unkeep(self.store.snapshot().id);
    }

    pub(super) fn finding(&self) -> Finding {
        let invite = self.seat.invite.lock().to_string();
        let (name, root) = (self.seat.name.clone(), self.seat.root.clone());
        let mut finding = Finding::new(self.project, invite, name, root);
        self.seat.version.clone_into(&mut finding.version);
        let (seen, notes) = {
            let activity = self.activity.lock();
            (activity.seen, activity.waiting.clone())
        };
        // The token the server knows this copy by: this run's once it has
        // been seated, and until then the one it went by before it was
        // opened again. A copy closed before it found the server still has
        // that one to ask by the next time.
        let seated = self.me.load(Ordering::Relaxed) != 0;
        let known = self.seat.was.filter(|_| !seated);
        finding.online = Some(kept::Online {
            token: known.unwrap_or(self.seat.token),
            sent: self.doubt.lock().clone(),
            step: None,
            lock: self.seat.lock.map(|lock| lock.text()),
            seen,
            schema: SCHEMA_VERSION.to_owned(),
            notes,
        });
        finding
    }

    pub(super) fn keep(&self, discard: bool) {
        let (store, conflicts) = (&self.store, &self.conflicts);
        keep(store, &self.kept, &self.left, conflicts, discard, || {
            self.finding()
        });
    }

    /// Note on disk that this copy is a member in step with the server, so
    /// that it is one when it is opened again, whether Lumit closes or goes
    /// down. Nothing else needs keeping: the server has every edit.
    pub(super) fn in_step(&self) {
        let head = self.line.lock().head;
        let kept = self.kept.lock();
        if kept.is_some() || self.left.load(Ordering::Relaxed) {
            return;
        }
        let mut finding = self.finding();
        if let Some(online) = finding.online.as_mut() {
            online.step = Some(head);
        }
        let _ = kept::note(self.store.snapshot().id, &finding);
    }

    /// The server is lost, or the copy is closing. A batch on its way is in
    /// doubt from here, and the store keeps the edits made from now on.
    /// Under the line's lock, so that an answer being taken in is either
    /// all in or not begun.
    pub(super) fn adrift(&self) {
        let mut line = self.line.lock();
        if let Some(flight) = line.flight.take() {
            // One too big for the socket is stored whole by a call of its
            // own, and has all of it to send again when the line goes under
            // it. So the next is half as much, as after one that missed its
            // place. Once it fits the socket it is not stored that way.
            if flight.slow() {
                line.piece = (flight.bytes / 2).max(SMALL_BATCH);
            }
            *self.doubt.lock() = flight.edits.iter().map(|(id, _)| *id).collect();
        }
        self.store.cast_adrift();
    }

    pub(super) fn tell_people(&self, people: Vec<Person>) {
        let me = self.me.load(Ordering::Relaxed);
        (self.events)(Event::People { me, people });
    }

    /// Without the server nobody else can be seen, so the list is this
    /// person alone until it is back.
    pub(super) fn alone(&self) {
        let me = self.me.load(Ordering::Relaxed);
        let people = {
            let mut people = self.people.lock();
            people.retain(|p| p.id == me);
            if people.is_empty() {
                people.push(Person {
                    id: me,
                    name: self.seat.name.clone(),
                    colour: 1,
                    presence: Presence::default(),
                    host: self.host.load(Ordering::Relaxed),
                    look: self.seat.look(),
                });
            }
            people.clone()
        };
        self.tell_people(people);
    }

    /// Who is here, from the server's list of them. A name that does not
    /// open is left empty and its person kept. The server marks each: 1 for
    /// the host, 2 for someone who can only look, and 3 for both.
    pub(super) fn seated(&self, mut bytes: &[u8]) -> Option<Vec<Person>> {
        let count = u32::from_le_bytes(number(&mut bytes)?);
        let mut people = self.people.lock();
        let mut now = Vec::new();
        for _ in 0..count.min(MAX_PEOPLE as u32) {
            let id = u32::from_le_bytes(number(&mut bytes)?);
            let colour = take(&mut bytes, 1)?.first().copied()?;
            let mark = take(&mut bytes, 1)?.first().copied()?;
            let length = u16::from_le_bytes(number(&mut bytes)?);
            let sealed = take(&mut bytes, usize::from(length))?;
            let named = open(&self.seat.keys().name, b"name", sealed)
                .and_then(|name| String::from_utf8(name).ok());
            let was = people.iter().find(|p| p.id == id);
            now.push(Person {
                id,
                name: named.unwrap_or_default().chars().take(64).collect(),
                colour,
                presence: was.map(|p| p.presence.clone()).unwrap_or_default(),
                host: mark & 1 != 0,
                look: mark & 2 != 0,
            });
        }
        self.presence.seated(&people, &now);
        people.clone_from(&now);
        Some(now)
    }

    /// Make a fresh connection the way out, and start its writer. Answers
    /// the connection to read from, or `None` when the writer would not
    /// start.
    pub(super) fn link_up(self: &Arc<Self>, connected: Connected) -> Option<Door> {
        let Connected {
            door,
            seal,
            host,
            looks,
            hello,
            snapshot,
            bytes,
            people,
            activity,
            notes,
        } = connected;
        let _ = self.seal.set(seal);
        let me = self.store.snapshot().id;
        self.activity
            .lock()
            .replace(activity, notes, me, hello.head);
        self.me.store(hello.me, Ordering::Relaxed);
        self.host.store(host, Ordering::Relaxed);
        // The connection is its own to read from now on, however long it is
        // quiet: the door says when the server has gone. Said to the handle
        // that is read from. On Windows each handle to a socket keeps a
        // timeout of its own, and one that kept the answer's would drop a
        // project every time nobody did anything for that long.
        door.reader.get_ref().set_read_timeout(None).ok()?;
        door.socket.set_write_timeout(Some(patience(0))).ok()?;
        let writing = door.socket.try_clone().ok()?;
        let (link, told) = {
            let mut line = self.line.lock();
            let told = line.writable != hello.writable;
            *line = Line {
                link: line.link + 1,
                head: hello.head,
                behind: hello.head,
                heard: hello.heard,
                flight: None,
                rest: Instant::now(),
                writable: hello.writable,
                limit: BATCH_PLAIN,
                piece: line.piece,
                snapshot,
                bytes,
                full: false,
            };
            (line.link, told)
        };
        let me = Person {
            id: hello.me,
            name: self.seat.name.clone(),
            colour: hello.colour,
            presence: Presence::default(),
            host,
            look: self.seat.look(),
        };
        *self.people.lock() = vec![me];
        if let Some(list) = people {
            self.seated(&list);
        }
        let (out, outbox) = sync_channel(OUTBOX);
        *self.link.lock() = Some((out, door.socket.try_clone().ok()?));
        let inner = self.clone();
        let spawned = thread::Builder::new()
            .name("lumit-online-send".into())
            .spawn(move || inner.write(link, writing, &outbox));
        if spawned.is_err() {
            self.hang_up();
            return None;
        }
        if told {
            (self.events)(Event::Writable(hello.writable));
        }
        self.looked(looks);
        (self.events)(Event::Activity);
        Some(door)
    }

    /// A connection's writer: send what is queued, and on every beat what
    /// this end is looking at, if that has changed, and the edits made here,
    /// if there are any to send. It ends when the connection is let go of.
    pub(super) fn write(&self, link: u64, mut socket: TcpStream, outbox: &Receiver<Out>) {
        let mut send = |frame: Option<Vec<u8>>| match frame {
            Some(frame) => socket.write_all(&frame).is_ok(),
            None => true,
        };
        loop {
            self.let_go();
            let sent = match outbox.recv_timeout(BEAT) {
                Ok(Out::Frame(frame)) => send(Some(frame)),
                Ok(Out::Wake) => send(self.batch(link)),
                Err(RecvTimeoutError::Timeout) => send(self.looking()) && send(self.batch(link)),
                Err(RecvTimeoutError::Disconnected) => false,
            };
            // An append the server never answers is a line that has gone.
            if !sent || self.line.lock().flight.as_ref().is_some_and(Flight::lost) {
                break;
            }
        }
        let _ = socket.shutdown(Shutdown::Both);
    }

    /// What this end is looking at, sealed, if the others have not been
    /// told. Not while a batch too big for the socket is on its way: the
    /// door reads nothing more until it has stored that, and a writer stuck
    /// behind it for long enough would take the line for dead.
    pub(super) fn looking(&self) -> Option<Vec<u8>> {
        let key = self.seal.get()?;
        if self.line.lock().flight.as_ref().is_some_and(Flight::slow) {
            return None;
        }
        let mut said = self.said.lock();
        let presence = match self.presence.untold() {
            Some(presence) => presence,
            None => {
                let (presence, at) = said.as_ref()?;
                (at.elapsed() >= SAID_AGAIN).then(|| presence.clone())?
            }
        };
        let again = !presence.changing.is_empty();
        *said = again.then(|| (presence.clone(), Instant::now()));
        let sealed = seal(key, b"presence", &serde_json::to_vec(&presence).ok()?).ok()?;
        // The server passes it on with the seat it came from in front.
        (sealed.len() + 5 < MESSAGE_LIMIT).then(|| frame(PRESENCE, &[&sealed]))
    }

    /// The next append, if there are edits to send and nothing in the way:
    /// every edit made here that the server has not answered, as each sits
    /// on the document now, for the head this machine has.
    ///
    /// The head is read before the edits. If someone else's edit goes in
    /// between the two, the edits are landed on a later head than the one
    /// named, which the server by then has too, and it answers that this is
    /// stale. It can never be the other way round.
    pub(super) fn batch(&self, link: u64) -> Option<Vec<u8>> {
        // A machine that can only look sends no edit, and the server would
        // take none. What is made on it is taken back here, so what it
        // shows is always the project as everyone has it.
        if self.seat.look() {
            let made = self.store.pending();
            if made.iter().any(|(id, _)| self.store.reject(*id).is_err()) {
                self.hang_up();
            }
            // The person is told, or it looks like a fault. Once for a run
            // of them, which is what dragging something is.
            if !made.is_empty() {
                let last = self.tried.lock().replace(Instant::now());
                if last.is_none_or(|last| last.elapsed() > TRYING) {
                    (self.events)(Event::LookOnly);
                }
            }
            return None;
        }
        let key = self.seal.get()?;
        let (base, limit) = {
            let line = self.line.lock();
            let waiting = line.flight.is_some() || line.head < line.behind || line.full;
            if line.link != link || waiting || Instant::now() < line.rest {
                return None;
            }
            (line.head, line.limit.min(line.piece))
        };
        let mut edits = self.store.pending();
        // An edit that no longer lands, because of what someone else did,
        // is taken back here and never sent.
        let gone: Vec<u64> = edits
            .iter()
            .filter_map(|(id, landed)| landed.is_none().then_some(*id))
            .collect();
        if !gone.is_empty() {
            if crate::local::reject(&self.store, &gone, &self.events).is_err() {
                self.hang_up();
                return None;
            }
            edits = self.store.pending();
        }
        let mut edits: Vec<(u64, Op)> = edits
            .into_iter()
            .map_while(|(id, landed)| Some((id, landed?)))
            .take(u32::MAX as usize)
            .collect();
        // The notes this person has written that the order has not got.
        // They go with the edits, or by themselves when there are none.
        let notes: Vec<Note> = {
            let activity = self.activity.lock();
            let waiting = activity.waiting.iter().take(NOTES_A_BATCH);
            waiting.cloned().collect()
        };
        if edits.is_empty() && notes.is_empty() {
            return None;
        }
        // A batch is its place in the order, and a place is an edit. Notes
        // with no edit to go with take one that changes nothing.
        let nothing = Op::Batch { ops: Vec::new() };
        let (who, at) = (self.store.snapshot().id, activity::now());
        let (packed, comps) = loop {
            let mut ops: Vec<&Op> = edits.iter().map(|(_, op)| op).collect();
            if ops.is_empty() {
                ops.push(&nothing);
            }
            let ops = serde_json::to_value(&ops).ok()?;
            let name = &self.seat.name;
            let (ops, notes) = (&ops, &notes[..]);
            let batch = Batch {
                who,
                name,
                at,
                ops,
                notes,
            };
            let plain = match scrubbed(&batch, &self.seat.names) {
                Err(ShareError::TooLarge { .. }) => None,
                read => Some(read.ok()?),
            };
            let plain = plain.unwrap_or_default();
            // Deflated before it is sealed, as a snapshot is. What it comes
            // to then is what crosses the line, so that is what is held to
            // the limits. What it opens to is held to the most a machine
            // will inflate.
            let alone = edits.len() <= 1;
            let most = weigh::most(if alone { DOCUMENT_LIMIT } else { EDIT_LIMIT });
            let opens =
                (1..=BATCH_PLAIN).contains(&plain.len()) && weigh::within(&plain, most).is_ok();
            let packed = miniz_oxide::deflate::compress_to_vec(&plain, 6);
            // One edit goes by itself however far batches have been cut
            // down, short of what the server never takes. So do notes.
            if opens && (packed.len() <= limit || alone) {
                break (packed, activity::comps(ops));
            }
            if let [(id, _)] = edits[..] {
                // Too large for the server ever to take, so it can never be
                // shared, and every edit made after it would wait behind
                // it. It is taken back.
                let before = self.store.snapshot();
                let dropped = crate::local::dropped(&[edits.remove(0).1], &before);
                let _ = self.store.reject(id);
                kept::keep_before(&before, 1, &dropped);
                (self.events)(Event::Dropped(dropped));
                return None;
            }
            edits.truncate(edits.len() / 2);
        };
        let count = edits.len().max(1) as u32;
        let last = edits.last().map(|(last, _)| *last);
        let sealed = seal(key, &batch_data(base, count), &packed).ok()?;
        let mut line = self.line.lock();
        // Not for a copy that is closing: what is on its way has to be what
        // was noted as on its way.
        if self.stop.load(Ordering::Relaxed) || line.link != link || line.head != base {
            return None;
        }
        // What the server adds the count to for the last edit it has had
        // from this machine. The numbers in between may have gaps. With no
        // edit in it, that is the one it has already.
        let first = last.unwrap_or(line.heard);
        let first = first.wrapping_add(1).wrapping_sub(u64::from(count));
        line.flight = Some(Flight {
            base,
            edits,
            bytes: packed.len(),
            since: Instant::now(),
            at,
            comps,
            count,
            notes: notes.len(),
        });
        let header = [
            &base.to_le_bytes()[..],
            &first.to_le_bytes(),
            &count.to_le_bytes(),
        ];
        Some(frame(APPEND, &[&header.concat(), &sealed]))
    }
}
