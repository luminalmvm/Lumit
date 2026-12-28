use super::*;

impl Inner {
    /// The member's thread: read from the server until it is lost, then
    /// look for it again and merge, for as long as the copy is a member.
    pub(super) fn run(self: Arc<Self>, mut live: Option<Door>) {
        loop {
            if let Some(mut door) = live.take() {
                let people = self.people.lock().clone();
                self.tell_people(people);
                self.in_step();
                let ended = self.listen(&mut door);
                self.hang_up();
                if ended.is_some() || self.stop.load(Ordering::Relaxed) {
                    if !self.stop.load(Ordering::Relaxed) {
                        self.store.unshare();
                    }
                    if let Some(ending) = ended {
                        self.forget();
                        (self.events)(Event::Ended(ending));
                    }
                    return;
                }
            }
            self.adrift();
            self.alone();
            (self.events)(Event::Away);
            self.keep(false);
            // The server's document names an effect's file and not where it
            // is. Where this machine reads each from is noted off its own
            // document, the way sending it would, to be put back on the way
            // in. A copy opened again has sent nothing to have noted them.
            let _ = scrubbed(&*self.store.snapshot(), &self.seat.names);

            let mut wait = 1;
            // Turned away and not cut off, so the first try waits its turn.
            if self.barred.swap(false, Ordering::Relaxed) {
                wait = self.wait(LONGEST_WAIT);
            }
            // The invite the person has been told leads somewhere else, or
            // was replaced while this machine was away.
            let (mut elsewhere, mut replaced) = (None, None);
            live = loop {
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                let ending = match self.connect() {
                    // The copy closed while the server was being asked.
                    // What was kept stays kept, for when it is opened again.
                    Ok(_) if self.stop.load(Ordering::Relaxed) => continue,
                    // Another project altogether. There is nothing here to
                    // merge with, so it is said once and the looking goes on.
                    Ok(None) => {
                        let invite = Some(self.seat.invite.lock().clone());
                        if elsewhere != invite {
                            elsewhere = invite;
                            (self.events)(Event::Elsewhere);
                        }
                        wait = self.wait(wait);
                        continue;
                    }
                    Ok(Some((connected, mut document))) => {
                        *self.apart.lock() = None;
                        // The way out before the merge, which sends by it.
                        let heard = connected.hello.heard;
                        let Some(live) = self.link_up(connected) else {
                            wait = self.wait(wait);
                            continue;
                        };
                        let have = self.store.snapshot();
                        settle(&mut document, Some(&have), self.seat.root.as_deref());
                        // What this machine's own file packs is its own too,
                        // and for the host that file is the project's first.
                        // Without this its next save would leave out footage
                        // the file may hold the only copy of.
                        document.packed.clone_from(&have.packed);
                        self.keep(false);
                        let (held, refused, before) = {
                            // Held across the merge, so that a copy closing
                            // this moment keeps either what was there before
                            // it or all of what came of it.
                            let mut kept = self.kept.lock();
                            let (mut conflicts, mut refused, before) =
                                self.store.rejoin(document, heard, &[]);
                            // Nothing made on a machine that can only look
                            // goes in, so there is nothing to choose between
                            // and nothing lost.
                            if self.seat.look() {
                                conflicts.clear();
                                refused.clear();
                            }
                            let went = !conflicts.is_empty() || !refused.is_empty();
                            let held = {
                                let mut all = self.conflicts.lock();
                                all.extend(conflicts);
                                all.len()
                            };
                            // Not if the copy closed meanwhile: then nothing
                            // of the merge was sent, and what is kept is
                            // what the copy opened again merges from.
                            if self.stop.load(Ordering::Relaxed) {
                                return;
                            }
                            if let Some(kept) = kept.take() {
                                kept.remove();
                            }
                            self.doubt.lock().clear();
                            (held, refused, went.then_some(before))
                        };
                        // The person's way back from a return that held or
                        // dropped something of theirs, kept before they are
                        // told there is anything to come back from.
                        let mut dropped = Vec::new();
                        if let Some(before) = &before {
                            dropped = crate::local::dropped(&refused, before);
                            kept::keep_before(before, refused.len(), &dropped);
                        }
                        let refused = refused.len();
                        (self.events)(Event::Back {
                            held,
                            refused,
                            dropped,
                        });
                        break Some(live);
                    }
                    // Another version of Lumit keeps it. That passes: this
                    // one is updated, or the project is moved forward. So
                    // it is said when it is news, the copy stays a member
                    // with what it has kept, and the looking goes on.
                    Err(ShareError::Versions(apart)) => {
                        let news = Some(apart.clone());
                        let told = std::mem::replace(&mut *self.apart.lock(), news);
                        if told.as_ref() != Some(&apart) {
                            (self.events)(Event::Versions(apart));
                        }
                        wait = self.wait(wait);
                        continue;
                    }
                    Err(ShareError::Refused(refusal)) => Ending::Refused(refusal),
                    Err(ShareError::Unsafe) => Ending::Unsafe,
                    // What became of the project while this machine was
                    // away, by the server's word. None of it passes, so it
                    // ends here as it would have had the machine been there
                    // to be told.
                    Err(ShareError::Server(code)) if code == "closed" => Ending::Closed,
                    Err(ShareError::Server(code)) if code == "removed" || code == "look_off" => {
                        Ending::Removed
                    }
                    // Replaced, and this is the machine that was removed
                    // with it.
                    Err(ShareError::Server(code)) if code == "moved" && self.removed() => {
                        Ending::Removed
                    }
                    // The invite was replaced, and this machine was not
                    // there to be sent the new one. Nothing answers by the
                    // old one again, so it is said once and nothing more is
                    // asked until a new invite is given. The copy stays a
                    // member, with what it has kept.
                    Err(ShareError::Server(code)) if code == "moved" => {
                        let invite = Some(self.seat.invite.lock().clone());
                        if replaced != invite {
                            replaced = invite;
                            (self.events)(Event::Replaced);
                        }
                        while !self.stop.load(Ordering::Relaxed) {
                            if self.wait(LONGEST_WAIT) == 1 {
                                break;
                            }
                        }
                        continue;
                    }
                    Err(_) => {
                        wait = self.wait(wait);
                        continue;
                    }
                };
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                self.store.unshare();
                // Not kept past here. The copy is edited on with nothing
                // writing those edits down, so what was kept would be an
                // older copy by the time it was opened again.
                self.forget();
                (self.events)(Event::Ended(ending));
                return;
            };
        }
    }

    /// Find the project and catch up with it. `None` when the invite leads
    /// to another project. Not while another version of Lumit keeps it, and
    /// not while the server is taking no edits: nothing kept here could go
    /// in, so it is asked again later and nothing is fetched.
    pub(super) fn connect(&self) -> Result<Option<(Connected, Document)>, ShareError> {
        let met = find(&self.seat)?;
        if project_of(&met.seal) != self.project {
            return Ok(None);
        }
        if let Some(apart) = met.apart.clone() {
            // Whose machine this is shows before it is in, since that is
            // what decides who may move the project forward.
            self.host.store(met.host, Ordering::Relaxed);
            return Err(ShareError::Versions(apart));
        }
        if !met.writable {
            self.unwritable();
            return Err(ShareError::Unreachable);
        }
        // Turned away for room, with the project too large to store a
        // snapshot of. Nothing goes in until someone stores one, and
        // whoever does has a batch to send after it. So while the head is
        // where it was there is nothing to come back to, and what was made
        // here stays kept on disk. Once it has moved, a snapshot fitted.
        let moved = {
            let mut walled = self.walled.lock();
            if walled.is_some() && *walled == met.head {
                return Err(ShareError::Unreachable);
            }
            walled.take().is_some()
        };
        if moved {
            self.outgrown(false);
        }
        let had = self.had(met.snapshot);
        let carried = had.is_some();
        let fetched = fetch(met, &self.seat, &self.stop, had);
        // Carrying on from what this machine had did not work, and not for
        // the line: the server no longer has the order from there, or an
        // entry did not apply. The next try fetches everything.
        let line = |e: &ShareError| matches!(e, ShareError::Unreachable | ShareError::Io(_));
        if carried && fetched.as_ref().is_err_and(|e| !line(e)) {
            self.whole.store(true, Ordering::Relaxed);
            return Err(ShareError::Unreachable);
        }
        fetched.map(Some)
    }

    /// What this machine still has of the project, to carry on from when it
    /// comes back: the document as it stood at the last sequence it reached,
    /// with nothing made here since on it, and the lists as they stood. So
    /// a return fetches what came after, and not the project again.
    ///
    /// `None` when everything has to be fetched: this machine has not been
    /// in the project since it was opened, so nothing says where in the
    /// order what it holds stands, or the server's snapshot has passed it
    /// and the entries between are gone, or the last try from here failed.
    pub(super) fn had(&self, snapshot: Option<u64>) -> Option<Had> {
        if self.whole.swap(false, Ordering::Relaxed) {
            return None;
        }
        let line = self.line.lock();
        if line.link == 0 || snapshot? > line.head {
            return None;
        }
        let (base, _) = self.store.apart(0)?;
        let activity = self.activity.lock();
        Some(Had {
            head: line.head,
            document: Document::clone(&base),
            activity: activity.list.clone(),
            notes: activity.notes.clone(),
            snapshot: line.snapshot,
            bytes: line.bytes,
        })
    }

    /// Whether this copy is the machine the server removed when the invite
    /// was replaced. The server knows that machine by its token, and a copy
    /// closed and opened again goes by a new one. So one that has not been
    /// seated since asks once more, by the token it went by before.
    pub(super) fn removed(&self) -> bool {
        let seated = self.me.load(Ordering::Relaxed) != 0;
        let Some(was) = self.seat.was.filter(|_| !seated) else {
            return false;
        };
        let asked = dial_as(&self.seat, was).and_then(|mut door| door.ask(META, &[], META_IS));
        matches!(asked, Err(ShareError::Server(code)) if code == "removed")
    }

    pub(super) fn outgrown(&self, too_large: bool) {
        if self.too_large.swap(too_large, Ordering::Relaxed) != too_large {
            (self.events)(Event::TooLarge(too_large));
        }
    }

    pub(super) fn looked(&self, on: bool) {
        if self.looks.swap(on, Ordering::Relaxed) != on {
            (self.events)(Event::LookInvite(on));
        }
    }

    pub(super) fn unwritable(&self) {
        let told = std::mem::replace(&mut self.line.lock().writable, false);
        if told {
            (self.events)(Event::Writable(false));
        }
    }

    /// Wait `seconds` before looking for the server again, and answer how
    /// long to wait next time. In short steps, as a guest waits, and cut
    /// short when the interface opens a door there was none of.
    pub(super) fn wait(&self, seconds: u64) -> u64 {
        let door = || ONLINE_DOOR.load(Ordering::Relaxed) != 0;
        let shut = !door();
        for _ in 0..seconds * 10 {
            if self.stop.load(Ordering::Relaxed) {
                break;
            }
            self.keep(false);
            if self.hurry.swap(false, Ordering::Relaxed) || (shut && door()) {
                return 1;
            }
            thread::sleep(Duration::from_millis(100));
        }
        (seconds * 2).min(LONGEST_WAIT)
    }

    /// Look for the project by `invite` from now on, and dial again at once
    /// if that is somewhere new. What is kept names the old invite, and is
    /// written again with this.
    pub(super) fn adopt(&self, invite: Invite) {
        let was = self.seat.channel();
        *self.seat.invite.lock() = invite;
        if let Some(kept) = self.kept.lock().as_mut() {
            kept.stale = true;
        }
        self.hurry.store(true, Ordering::Relaxed);
        if was != self.seat.channel() {
            self.hang_up();
        }
    }

    /// Read from the server until the connection goes or this machine is
    /// found to be out of step with it, either of which is put right by
    /// finding it again. An ending when the server said this is over.
    pub(super) fn listen(self: &Arc<Self>, door: &mut Door) -> Option<Ending> {
        let key = self.seal.get()?;
        while !self.stop.load(Ordering::Relaxed) {
            let Ok((kind, bytes)) = door.recv() else {
                break;
            };
            let kept = match kind {
                ENTRY => self.entered(key, &bytes),
                ACK => self.answered(&bytes),
                STALE => self.stale(&bytes),
                REFUSED => self.refused(&bytes),
                // The door could not store a batch too big for the socket,
                // so it was never sent.
                FAILED => self.unsent(&bytes),
                PEOPLE => self.seated(&bytes).map(|people| self.tell_people(people)),
                PRESENT => self.seen(key, &bytes),
                NOTED => {
                    let mut bytes = &bytes[..];
                    let from = number(&mut bytes).map(u32::from_le_bytes);
                    let body = open(key, b"note", bytes);
                    let body = body.and_then(|body| serde_json::from_slice(&body).ok());
                    if let Some((from, body)) = from.zip(body) {
                        (self.events)(Event::Note { from, body });
                    }
                    Some(())
                }
                MOVED => {
                    // The new invite of this machine's own kind. The one
                    // that edits is sealed with what only those who can
                    // edit hold, and the other as everything else is.
                    let look = self.seat.look();
                    let opens = self.seat.keys().told.unwrap_or(*key);
                    let invite = open(&opens, b"invite", &bytes);
                    let invite = invite.and_then(|text| String::from_utf8(text).ok());
                    let invite = invite.and_then(|text| text.parse::<Invite>().ok());
                    // Dialled again at once, which is what ends this
                    // connection. Not if it is where this machine looks
                    // already: the host's own, which keeps the invite it
                    // hands out and not this one that needs no password.
                    let news = |invite: &Invite| {
                        let here = invite.key == self.seat.channel();
                        invite.is_online() && !invite.locked && invite.look == look && !here
                    };
                    if let Some(invite) = invite.filter(news) {
                        self.adopt(invite);
                    }
                    Some(())
                }
                LOOKS => {
                    self.looked(bytes == [1]);
                    Some(())
                }
                CLOSED => return Some(Ending::Closed),
                REMOVED => return Some(Ending::Removed),
                _ => None,
            };
            if kept.is_none() {
                break;
            }
        }
        None
    }

    /// Someone else's batch: apply its edits as they are, under the ones
    /// made here that the server has not answered. `None` when it does not
    /// follow on or does not apply, which is this machine out of step.
    pub(super) fn entered(&self, key: &Key, bytes: &[u8]) -> Option<()> {
        let head = self.line.lock().head;
        let entered = entry(key, &self.seat, bytes, head).ok()?;
        let Entry {
            last,
            peer,
            ops,
            by,
            notes,
        } = entered;
        let (edits, noted) = (counted(&ops), !notes.is_empty());
        // Said before it is applied, so nothing is sent in between that the
        // server would only call stale.
        {
            let mut line = self.line.lock();
            line.behind = line.behind.max(last);
        }
        let root = self.seat.root.as_deref();
        for (nth, mut op) in ops.into_iter().enumerate() {
            place(&mut op, &self.store.snapshot(), root);
            let id = head.saturating_add(1 + nth as u64);
            let tag = RemoteTag { peer, id };
            self.store.commit_remote(&op, None, tag).ok()?;
        }
        // Into the list before the head moves on, so that whoever finds the
        // head there finds the list there too.
        {
            let mut activity = self.activity.lock();
            if edits > 0 {
                activity.add(by, edits, last);
            }
            activity.noted(notes, last);
        }
        {
            let mut line = self.line.lock();
            line.head = last;
            line.bytes += bytes.len() as u64;
        }
        if edits > 0 || noted {
            (self.events)(Event::Activity);
        }
        self.wake();
        Some(())
    }

    /// The batch on its way went in, as it was sent: nothing can have gone
    /// in under it, or it would have been stale. Its edits are answered, and
    /// if the head has run far enough past the stored snapshot a new one is
    /// stored. `None` when that is not how things stand here.
    pub(super) fn answered(self: &Arc<Self>, mut bytes: &[u8]) -> Option<()> {
        let head = u64::from_le_bytes(number(&mut bytes)?);
        let (told, due) = {
            let mut line = self.line.lock();
            // Left where it is until its edits are answered. If this gives
            // up part of the way, the batch is still what is in doubt.
            {
                let flight = line.flight.as_ref()?;
                if line.head.checked_add(u64::from(flight.count)) != Some(head) {
                    return None;
                }
                // Each is there as it was sent, so answering it only takes
                // it off the list: nothing is told while this lock is held.
                let lands = self.store.pending();
                let same = |((id, op), (had, landed)): (&(u64, Op), &(u64, Option<Op>))| {
                    id == had && landed.as_ref() == Some(op)
                };
                let all = flight.edits.iter().zip(&lands).all(same);
                if lands.len() < flight.edits.len() || !all {
                    return None;
                }
                for (id, op) in &flight.edits {
                    self.store.commit_answer(*id, op).ok()?;
                }
            }
            let flight = line.flight.take()?;
            // Into this machine's own list as the batch said of itself, so
            // that it is the list everyone else comes to. And before the
            // head moves on, so that whoever finds the head there finds the
            // list there too.
            let by = By {
                who: self.store.snapshot().id,
                name: self.seat.name.clone(),
                at: flight.at,
                comps: flight.comps,
            };
            let edits = flight.edits.len();
            if let Some((last, _)) = flight.edits.last() {
                line.heard = *last;
            }
            {
                let mut activity = self.activity.lock();
                if edits > 0 {
                    activity.add(by, edits, head);
                }
                // The notes that went with it are everyone's from here.
                activity.sent(flight.notes, head);
            }
            line.head = head;
            line.behind = line.behind.max(head);
            line.bytes += flight.bytes as u64;
            line.piece = line.piece.saturating_mul(2).min(BATCH_PLAIN);
            line.rest = Instant::now() + BEAT;
            let told = !std::mem::replace(&mut line.writable, true);
            let past = line.head.saturating_sub(line.snapshot);
            (told, past > COMPACT_EDITS || line.bytes > COMPACT_BYTES)
        };
        (self.events)(Event::Activity);
        if told {
            (self.events)(Event::Writable(true));
        }
        if due {
            self.compact(head);
        }
        self.wake();
        Some(())
    }

    /// The batch on its way did not go in: the server's head had moved on
    /// to the one it names. The entries this machine had not heard are on
    /// their way or here, and once they are in the edits are sent again as
    /// they sit then.
    pub(super) fn stale(&self, mut bytes: &[u8]) -> Option<()> {
        let head = u64::from_le_bytes(number(&mut bytes)?);
        {
            let mut line = self.line.lock();
            // A batch that takes long to cross this machine's line misses
            // its place for as long as anyone else is at work: by the time
            // it is there the head has moved on, and all of it goes up
            // again. So the next is half as much, which is there sooner.
            // Each that goes in lets the one after be twice as much.
            let flight = line.flight.take();
            // Stale on the head it was made on: nothing was missed, and it
            // is another machine's turn. The batch is not cut down for
            // that. It goes again after a short rest.
            let waiting = flight.as_ref().is_some_and(|flight| flight.base == head);
            let big = |flight: &Flight| !waiting && flight.bytes > SMALL_BATCH;
            if let Some(flight) = flight.filter(big) {
                line.piece = (flight.bytes / 2).max(SMALL_BATCH);
            }
            line.behind = line.behind.max(head);
            line.rest = Instant::now();
            if waiting {
                line.rest += TURN_REST;
            }
        }
        self.wake();
        Some(())
    }

    /// The server would not take the batch on its way. Its edits stay where
    /// they are, unanswered.
    pub(super) fn refused(self: &Arc<Self>, bytes: &[u8]) -> Option<()> {
        let mut line = self.line.lock();
        match bytes {
            // The host's account no longer has Lumit Pro, which can last. So
            // the line is given up, as if the server had gone: from there
            // the edits made meanwhile are kept on disk, and the server is
            // asked every so often whether it takes them again.
            [2] => {
                line.flight = None;
                drop(line);
                self.unwritable();
                self.barred.store(true, Ordering::Relaxed);
                return None;
            }
            // Too large. Sent again in smaller batches, down to one edit.
            // One the server will not take even by itself can never be
            // shared, and is taken back.
            [3] => {
                let flight = line.flight.take()?;
                line.limit = (flight.bytes / 2).max(1);
                drop(line);
                if let [(id, _)] = flight.edits[..] {
                    crate::local::reject(&self.store, &[id], &self.events).ok()?;
                }
                self.wake();
            }
            // The server keeps no more of the order past its snapshot until
            // a newer one is stored. It says so only to a machine at the
            // head, so this one stores it, of the project as the order has
            // it, and the batch is sent again once it is in. The edits wait
            // where they are meanwhile, as they do for any answer, and no
            // other machine is waited on. If none can be stored the line is
            // given up, as when the server takes no edits, so that the
            // edits are kept on disk while they wait.
            [5] => {
                line.flight = None;
                line.full = true;
                let head = line.head;
                drop(line);
                if !self.compact(head) {
                    self.barred.store(true, Ordering::Relaxed);
                    return None;
                }
            }
            _ => return None,
        }
        Some(())
    }

    /// The batch on its way never left the door, which could not store it.
    /// The line is given up, so that the edits are kept on disk while they
    /// wait to be sent again, and the next batch is half as much. When it
    /// was the server that would not have it there is no hurry back, as
    /// when the server takes no edits. When the line went under it, this
    /// machine comes back as it does from any drop.
    pub(super) fn unsent(&self, why: &[u8]) -> Option<()> {
        let mut line = self.line.lock();
        if let Some(flight) = line.flight.take() {
            line.piece = (flight.bytes / 2).max(SMALL_BATCH);
        }
        if !matches!(failed(why), ShareError::Unreachable) {
            self.barred.store(true, Ordering::Relaxed);
        }
        None
    }

    pub(super) fn seen(&self, key: &Key, mut bytes: &[u8]) -> Option<()> {
        let peer = u32::from_le_bytes(number(&mut bytes)?);
        let presence = open(key, b"presence", bytes);
        let presence = presence.and_then(|p| serde_json::from_slice::<Presence>(&p).ok());
        // One that does not read is passed over. Nothing depends on it.
        let Some(presence) = presence else {
            return Some(());
        };
        let people = {
            let mut people = self.people.lock();
            if let Some(person) = people.iter_mut().find(|p| p.id == peer) {
                person.presence = presence.tidied();
                let mut changing = self.changing.lock();
                changing.retain(|(who, _)| *who != peer);
                if !person.presence.changing.is_empty() {
                    changing.push((peer, Instant::now()));
                }
            }
            people.clone()
        };
        self.tell_people(people);
        Some(())
    }

    /// Let go of what anyone is changing who has not said so for [`HELD`]:
    /// their machine may have vanished, and then nothing is held for it.
    pub(super) fn let_go(&self) {
        let gone: Vec<u32> = {
            let mut changing = self.changing.lock();
            let gone = changing.iter().filter(|(_, at)| at.elapsed() >= HELD);
            let gone: Vec<u32> = gone.map(|(who, _)| *who).collect();
            changing.retain(|(who, _)| !gone.contains(who));
            gone
        };
        if gone.is_empty() {
            return;
        }
        let people = {
            let mut people = self.people.lock();
            for person in people.iter_mut().filter(|p| gone.contains(&p.id)) {
                person.presence.changing.clear();
            }
            people.clone()
        };
        self.tell_people(people);
    }

    /// Store a new snapshot, of the document at the head `seq`, from a
    /// thread of its own. That is the document here without the edits made
    /// here that the order has not got, so one is stored whatever this
    /// machine is in the middle of. Called from the thread that takes
    /// batches in, which is what makes that document the one at `seq`. Not
    /// for a copy that is closing, whose store may be nobody's guest by
    /// now. Whatever the server makes of it, the count starts again from
    /// here: a snapshot it will not take is one somebody else has stored a
    /// newer of. Once it is stored, or the server has one as new, a batch
    /// that was waiting for it is sent. One too large to store is said
    /// ([`Event::TooLarge`]), and a batch that was waiting for it has
    /// nowhere to go: the line is given up, so that what was made here is
    /// kept on disk. False when none is on its way.
    pub(super) fn compact(self: &Arc<Self>, seq: u64) -> bool {
        if self.packing.swap(true, Ordering::Relaxed) {
            return true;
        }
        // Read before `stop`, which is set ahead of the store being let go
        // of.
        let document = self.store.heard();
        let document = document.filter(|_| !self.stop.load(Ordering::Relaxed));
        // Who changed what up to here goes with it. This is the thread that
        // takes batches in, so the list is the one for this sequence.
        let (list, notes) = {
            let activity = self.activity.lock();
            (activity.list.clone(), activity.notes.clone())
        };
        let spawned = document.map(|document| {
            let inner = self.clone();
            thread::Builder::new()
                .name("lumit-online-pack".into())
                .spawn(move || {
                    let stored = inner.seal.get().map(|key| {
                        let lists = (&list[..], &notes[..]);
                        let sealed = sealed_snapshot(key, &inner.seat, &document, lists, seq)?;
                        let door = &mut dial(&inner.seat)?;
                        put_snapshot(door, seq, &sealed, None, &inner.stop)
                    });
                    let (room, large) = match &stored {
                        Some(Ok(())) => (true, false),
                        Some(Err(ShareError::TooLarge { .. })) => (false, true),
                        Some(Err(ShareError::Server(code))) => {
                            (code == "stale", code == "too_large")
                        }
                        _ => (false, false),
                    };
                    // In this order. A batch turned away after this finds
                    // nothing on its way and starts a snapshot of its own,
                    // and one turned away before it is seen to here.
                    inner.packing.store(false, Ordering::Relaxed);
                    let full = std::mem::take(&mut inner.line.lock().full);
                    if room || large {
                        inner.outgrown(large);
                    }
                    if room {
                        inner.wake();
                    } else if full {
                        if large {
                            *inner.walled.lock() = Some(seq);
                            inner.unwritable();
                        }
                        inner.barred.store(true, Ordering::Relaxed);
                        inner.hang_up();
                    }
                })
        });
        let spawned = matches!(spawned, Some(Ok(_)));
        if spawned {
            let mut line = self.line.lock();
            (line.snapshot, line.bytes) = (seq, 0);
        } else {
            self.packing.store(false, Ordering::Relaxed);
        }
        spawned
    }
}
