use super::*;

impl Member {
    #[must_use]
    pub fn people(&self) -> Vec<Person> {
        self.inner.people.lock().clone()
    }

    /// Which of [`Self::people`] is this machine. The server gives a new
    /// number each time it is found again.
    #[must_use]
    pub fn me(&self) -> u32 {
        self.inner.me.load(Ordering::Relaxed)
    }

    /// Tell the others what this end is looking at. Latest wins.
    pub fn set_presence(&self, presence: Presence) {
        self.inner.presence.at(presence.tidied());
    }

    /// Say `body` to the person numbered `to`. Let go of when there is no
    /// way to the server, or it is more than one message holds.
    pub fn note(&self, to: u32, body: serde_json::Value) {
        let sealed = self.inner.seal.get().zip(serde_json::to_vec(&body).ok());
        let sealed = sealed.and_then(|(key, body)| seal(key, b"note", &body).ok());
        if let Some(sealed) = sealed.filter(|sealed| sealed.len() + 5 < MESSAGE_LIMIT) {
            self.inner.say(frame(NOTE, &[&to.to_le_bytes(), &sealed]));
        }
    }

    #[must_use]
    pub fn conflicts(&self) -> Vec<Conflict> {
        self.inner.conflicts.lock().clone()
    }

    pub fn resolve(&self, index: usize, mine: bool) -> usize {
        let inner = &self.inner;
        resolve(&inner.store, &inner.conflicts, &inner.kept, index, mine)
    }

    /// Find the project by a new invite from now on, for one the host made
    /// while this machine was away. Anything but an invite to a project
    /// kept online, with its password given, is passed over.
    pub fn reinvite(&self, invite: Invite) {
        if invite.is_online() && !invite.locked {
            self.inner.adopt(invite);
        }
    }

    #[must_use]
    pub fn away(&self) -> bool {
        self.inner.link.lock().is_none()
    }

    /// Whether this is the machine of the person whose account keeps the
    /// project online, by the server's account when it was last found.
    #[must_use]
    pub fn host(&self) -> bool {
        self.inner.host.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn writable(&self) -> bool {
        self.inner.line.lock().writable
    }

    /// Whether this machine can only look: it joined by the invite that
    /// changes nothing. What is made here is then taken back at once, so
    /// what it shows is always the project as everyone has it.
    #[must_use]
    pub fn look(&self) -> bool {
        self.inner.seat.look()
    }

    /// The invite that can only look, to hand out beside [`Self::invite`].
    /// It opens by itself, whatever password that one needs: the password
    /// guards editing, and nobody who only looks is ever given it. On a
    /// machine that can only look it is the invite it holds. It opens
    /// nothing while [`Self::looks`] is false.
    #[must_use]
    pub fn look_invite(&self) -> Invite {
        Invite::looking(self.inner.seat.keys().read)
    }

    /// Whether the invite that can only look is on, as the server last
    /// said. A project starts with it off. See [`Event::LookInvite`].
    #[must_use]
    pub fn looks(&self) -> bool {
        self.inner.looks.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn too_large(&self) -> bool {
        self.inner.too_large.load(Ordering::Relaxed)
    }

    /// For the host: what to say to Lumit's server to turn the invite that
    /// can only look on or off. That is the body of the call that does it,
    /// which the interface makes, as it makes the one [`Self::move_to`] is
    /// for. Nothing changes here until the server says it has: every
    /// machine in the project is told, this one too.
    ///
    /// On gives the server what that invite shows and the key everything is
    /// sealed with, wrapped for it. Off has the server forget both and put
    /// out everyone who is here by it. The invite that edits is the same
    /// either way, and so is the link of the one that looks: turned on
    /// again, it opens the project again.
    ///
    /// `Unreachable` for a copy opened again that has not found the server
    /// yet, and on a machine that can only look.
    pub fn look_body(&self, on: bool) -> Result<String, ShareError> {
        let keys = self.inner.seat.keys();
        keys.told.ok_or(ShareError::Unreachable)?;
        let seal_key = self.inner.seal.get().ok_or(ShareError::Unreachable)?;
        let body = match on {
            true => serde_json::json!({
                "look": keys.look,
                "wrap": hex::encode(seal(&keys.look_wrap, b"wrap", seal_key)?),
            }),
            false => serde_json::json!({ "look": null }),
        };
        Ok(body.to_string())
    }

    #[must_use]
    pub fn invite(&self) -> Invite {
        self.inner.seat.invite.lock().clone()
    }

    /// What the interface needs to move this project's footage to and from
    /// Lumit's server by itself: the project's name there, and what it
    /// shows the server on every call.
    #[must_use]
    pub fn access(&self) -> (String, String) {
        let keys = self.inner.seat.keys();
        (keys.id, keys.access)
    }

    /// What seals this project's footage. `None` for a copy opened again
    /// that has not found the server yet.
    #[must_use]
    pub fn seal(&self) -> Option<Seal> {
        self.inner.seal.get().map(|key| Seal { key: *key })
    }

    #[must_use]
    pub fn saving(&self) -> Option<(Arc<Document>, u64, usize)> {
        self.inner.store.saving_apart()
    }

    /// The copy was saved with the first `mark` edits made while away in it.
    pub fn saved(&self, mark: usize) {
        self.inner.keep(false);
        if let Some(kept) = self.inner.kept.lock().as_mut() {
            kept.saved = mark;
        }
    }

    pub fn discard(&self) {
        self.inner.discard.store(true, Ordering::Relaxed);
    }

    /// For the host: a new invite to replace the one handed out before, and
    /// what to say to Lumit's server to move the project to it, taking the
    /// person numbered `person` out first if there is one. That is the body
    /// of the call that moves it, which the interface makes: it has the
    /// account the server knows the host by. Nothing changes here until
    /// [`Self::moved`] says the server took it.
    ///
    /// Everyone else here is then sent the new invite by the server. Someone
    /// away just then is not, and needs it given. What is stored is not
    /// sealed again: the removed person keeps what they had fetched and can
    /// fetch no more. `Unreachable` for a copy opened again that has not
    /// found the server yet, and on a machine that can only look.
    ///
    /// The invite that can only look is replaced with it. Whoever is here
    /// by that one is sent the new one of its kind, and whoever can edit
    /// the new one that edits, sealed with what only they hold.
    pub fn move_to(&self, person: Option<u32>) -> Result<(Invite, String), ShareError> {
        let inner = &self.inner;
        let seal_key = inner.seal.get().ok_or(ShareError::Unreachable)?;
        let editors = inner.seat.keys().told.ok_or(ShareError::Unreachable)?;
        let invite = Invite::online(random()?, inner.seat.lock.as_ref());
        let channel = match inner.seat.lock {
            Some(lock) => locked_key(&invite.link, &lock),
            None => invite.key,
        };
        let new = keys(&channel, &invite.link, false);
        // What the others are sent opens the project by itself. They have
        // given the password already.
        let told = Invite {
            key: channel,
            ..Invite::online(invite.link, None)
        }
        .to_string();
        let mut body = serde_json::json!({
            "seat": person,
            "id": new.id,
            "access": new.access,
            "wrap": hex::encode(seal(&new.wrap, b"wrap", seal_key)?),
            "moved": hex::encode(seal(&editors, b"invite", told.as_bytes())?),
        });
        // The invite that can only look stays as it was: on, with its new
        // link, or off, with nothing of it given to the server.
        if self.looks() {
            let lookers = Invite::looking(new.read).to_string();
            body["look"] = new.look.into();
            body["look_wrap"] = hex::encode(seal(&new.look_wrap, b"wrap", seal_key)?).into();
            body["moved_look"] = hex::encode(seal(seal_key, b"invite", lookers.as_bytes())?).into();
        }
        Ok((invite, body.to_string()))
    }

    /// For the host: the server moved the project to the invite
    /// [`Self::move_to`] made. It is the one handed out from now on, and the
    /// project is found by it.
    pub fn moved(&self, invite: Invite) {
        if invite.is_online() {
            self.inner.adopt(invite);
        }
    }

    /// How this machine stands to the project while another version of
    /// Lumit keeps it, as [`Event::Versions`] last said. `None` once it is
    /// back, and for a copy that has not found the server yet.
    #[must_use]
    pub fn versions(&self) -> Option<Versions> {
        self.inner.apart.lock().clone()
    }

    /// For the host's machine, when [`Self::versions`] is
    /// [`Versions::Movable`] and the person has agreed: move the project
    /// forward to this Lumit. This machine then joins by itself, and so
    /// does every other that runs this Lumit. One on the older Lumit is cut
    /// off and told to update, with the edits it had not had answered kept
    /// for when it has.
    ///
    /// `Unsafe` when this Lumit could not read what the older one stored,
    /// which leaves the project as it was. [`ShareError::Versions`] or
    /// `Server("forbidden")` when it is not this machine's to move.
    ///
    /// Answers the work, for the caller to do: it blocks while the project
    /// is fetched and stored, so it is not for the UI thread, nor for
    /// under whatever lock the member is kept behind.
    pub fn forward(&self) -> impl FnOnce() -> Result<(), ShareError> + Send + 'static {
        let inner = self.inner.clone();
        move || {
            carry_forward(&inner.seat, &inner.stop)?;
            inner.hurry.store(true, Ordering::Relaxed);
            Ok(())
        }
    }

    /// Who changed what, oldest sitting first: everyone's edits as the
    /// server's order has them, and this machine's own as they were
    /// answered. Empty for a copy opened again that has not found the
    /// server yet.
    #[must_use]
    pub fn activity(&self) -> Vec<Sitting> {
        self.inner.activity.lock().list.clone()
    }

    /// The notes people have left in the project, oldest first, as the
    /// order has them, and after them the ones written here that it has
    /// not got yet, which stand at 0. Two hundred are kept.
    #[must_use]
    pub fn notes(&self) -> Vec<Note> {
        let activity = self.inner.activity.lock();
        let all = || activity.notes.iter().chain(&activity.waiting);
        // What takes a note down is not one to read, and one being taken
        // down here is gone from this list before the order has heard.
        let down: Vec<Uuid> = all().filter_map(|note| note.takes_down).collect();
        let read = |note: &&Note| note.takes_down.is_none() && !down.contains(&note.id);
        all().filter(read).cloned().collect()
    }

    /// Take a note down. Its writer may, and the host may take down
    /// anyone's. It goes into the order as the note did, so everyone loses
    /// it together, whoever is away loses it on the way back, and no
    /// snapshot brings it back. Asked while this machine is away it waits
    /// as a note does, and the note is gone from the list here at once.
    ///
    /// Who may is decided here, on the machine that asks, as who may edit
    /// is. The others take the order's word for it. False when there is no
    /// such note to read, it is someone else's and this is not the host's
    /// machine, two hundred things already wait to be sent, or this machine
    /// can only look.
    pub fn take_note_down(&self, id: Uuid) -> bool {
        let inner = &self.inner;
        if inner.seat.look() {
            return false;
        }
        let me = inner.store.snapshot().id;
        let host = inner.host.load(Ordering::Relaxed);
        let mine = self.notes().into_iter().find(|note| note.id == id);
        if !mine.is_some_and(|note| host || note.who == me) {
            return false;
        }
        // One still waiting to be sent is taken down the same way, after
        // it: it may be on its way already.
        let down = Note {
            id: Uuid::now_v7(),
            who: me,
            name: inner.seat.name.clone(),
            at: activity::now(),
            text: String::new(),
            comp: None,
            time: None,
            layer: None,
            last: 0,
            new: false,
            takes_down: Some(id),
        };
        if !inner.activity.lock().write(down) {
            return false;
        }
        if let Some(kept) = inner.kept.lock().as_mut() {
            kept.stale = true;
        }
        inner.wake();
        (inner.events)(Event::Activity);
        true
    }

    /// Leave a note in the project: some words, with the composition this
    /// person has open, where their playhead is in it, and the layer they
    /// have chosen, for each that there is. It takes its place in the order
    /// as an edit does, so everyone has it, whoever was away gets it when
    /// they are back, and it is kept through every new snapshot. Written
    /// while this machine is away, it waits and is sent on the way back,
    /// and is kept with the copy if that closes first.
    ///
    /// It is no part of the document. The words are cut to
    /// [`NOTE_LENGTH`] characters. False for no words, when two hundred
    /// already wait to be sent, and on a machine that can only look, from
    /// which the server would not take it.
    pub fn write_note(
        &self,
        text: &str,
        comp: Option<Uuid>,
        time: Option<CompTime>,
        layer: Option<Uuid>,
    ) -> bool {
        let inner = &self.inner;
        let text: String = text.trim().chars().take(NOTE_LENGTH).collect();
        if text.is_empty() || inner.seat.look() {
            return false;
        }
        let note = Note {
            id: Uuid::now_v7(),
            who: inner.store.snapshot().id,
            name: inner.seat.name.clone(),
            at: activity::now(),
            text,
            comp,
            time,
            layer,
            last: 0,
            new: false,
            takes_down: None,
        };
        if !inner.activity.lock().write(note) {
            return false;
        }
        if let Some(kept) = inner.kept.lock().as_mut() {
            kept.stale = true;
        }
        inner.wake();
        (inner.events)(Event::Activity);
        true
    }

    /// What this machine's own sittings go by in [`Self::activity`].
    #[must_use]
    pub fn who(&self) -> Uuid {
        self.inner.store.snapshot().id
    }

    /// The person has been shown who changed what, so none of it is new to
    /// them any more. The copy remembers how far that was.
    pub fn seen(&self) {
        let head = self.inner.line.lock().head;
        self.inner.activity.lock().see(head);
        // Written again with what else is kept, or by itself for a copy
        // that is in step.
        if let Some(kept) = self.inner.kept.lock().as_mut() {
            kept.stale = true;
        }
        if !self.away() {
            self.inner.in_step();
        }
    }

    /// Leave. The document stays as it is, the copy is a member no longer,
    /// and the project stays online for everyone else.
    pub fn leave(&self) {
        self.inner.forget();
        self.inner.end();
    }
}

/// A drop is the project closing, not the person leaving. A copy in step
/// with the server notes only that it is a member. One that is away, or has
/// edits the server had not answered or a conflict the person had not, keeps
/// them as a guest's copy does.
impl Drop for Member {
    fn drop(&mut self) {
        let inner = &self.inner;
        // Said first, so a merge finishing this moment leaves what is kept.
        inner.stop.store(true, Ordering::Relaxed);
        let away = self.away();
        inner.adrift();
        let held = !inner.conflicts.lock().is_empty();
        if away || held || inner.store.unanswered() > 0 {
            inner.keep(away && inner.discard.load(Ordering::Relaxed));
        } else {
            inner.in_step();
        }
        // The last of it. The member's thread can be some seconds noticing,
        // and what it kept after this would land on the copy opened again.
        {
            let _kept = inner.kept.lock();
            inner.left.store(true, Ordering::Relaxed);
        }
        inner.end();
    }
}
