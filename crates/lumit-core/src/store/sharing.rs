use super::*;

impl DocumentStore {
    /// Start sharing this project, as the host or as a guest of one. A guest
    /// calls this on a store that holds exactly the host's document.
    pub fn share(&self, guest: bool, tap: Tap) {
        let link = if guest {
            Link::Guest {
                pending: VecDeque::new(),
            }
        } else {
            Link::Host
        };
        self.journal.lock().shared = Some(Shared {
            link,
            tap,
            next_id: 0,
            touched: BTreeMap::new(),
        });
    }

    /// Run `f` on the document with no edit able to land until it returns.
    ///
    /// How a host seats a new guest: the guest is put on the list for every
    /// later edit in the same moment its copy of the document is taken, so it
    /// misses none and gets none twice. `f` runs under the journal lock, so it
    /// has the [`Tap`]'s rules: quick, and no calling back into the store.
    pub fn frozen<R>(&self, f: impl FnOnce(Arc<Document>) -> R) -> R {
        let _journal = self.journal.lock();
        f(self.snapshot())
    }

    /// Carry on as a guest that lost its host before this store was made:
    /// one whose edits since were kept and read back. `base` is the last
    /// document both had, `since` the edits made here after it, and the store
    /// holds `base` with those applied. [`Self::rejoin`] takes it from there.
    pub fn share_apart(&self, tap: Tap, base: Arc<Document>, since: Vec<(Op, Op)>) {
        self.share_apart_sent(tap, base, since, Vec::new());
    }

    /// [`Self::share_apart`] for a copy whose first edits were sent before it
    /// closed and never answered. `sent` numbers them as they were sent, so
    /// [`Self::rejoin`] can tell which of them were taken all the same, and
    /// edits made from now on are numbered after them.
    pub fn share_apart_sent(
        &self,
        tap: Tap,
        base: Arc<Document>,
        since: Vec<(Op, Op)>,
        sent: Vec<u64>,
    ) {
        self.journal.lock().shared = Some(Shared {
            next_id: sent.iter().copied().max().unwrap_or(0),
            link: Link::Adrift { base, since, sent },
            tap,
            touched: BTreeMap::new(),
        });
    }

    /// A guest's unanswered edits as they sit on the document now, oldest
    /// first: each one's number, and the op it lands as on the host's
    /// document as far as this guest has heard it. `None` for one that no
    /// longer lands. Empty for anyone else.
    #[must_use]
    pub fn pending(&self) -> Vec<(u64, Option<Op>)> {
        let journal = self.journal.lock();
        match journal.shared.as_ref().map(|shared| &shared.link) {
            Some(Link::Guest { pending }) => {
                let landed = |p: &Pending| p.landed.as_ref().map(|(op, _)| op.clone());
                pending.iter().map(|p| (p.id, landed(p))).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The host's document as far as this guest has heard it: the one here
    /// with this guest's unanswered edits taken off. `None` for anyone else,
    /// and when they do not come off, which means the two have drifted
    /// apart.
    #[must_use]
    pub fn heard(&self) -> Option<Document> {
        let journal = self.journal.lock();
        let Link::Guest { pending } = &journal.shared.as_ref()?.link else {
            return None;
        };
        let mut doc = Document::clone(&self.snapshot());
        unwind(pending, &mut doc).ok()?;
        Some(doc)
    }

    /// What a guest without its host has to keep to merge later, with the
    /// edits from number `from` on. `None` for anyone else.
    #[must_use]
    pub fn apart(&self, from: usize) -> Option<Apart> {
        let journal = self.journal.lock();
        match &journal.shared.as_ref()?.link {
            Link::Adrift { base, since, .. } => {
                Some((base.clone(), since.get(from..).unwrap_or_default().to_vec()))
            }
            _ => None,
        }
    }

    /// What a save writes for a guest without its host: the document, the
    /// revision at it, and how many of the edits [`Self::apart`] gives are in
    /// it, taken in one moment. `None` for anyone else.
    #[must_use]
    pub fn saving_apart(&self) -> Option<(Arc<Document>, u64, usize)> {
        let journal = self.journal.lock();
        match &journal.shared.as_ref()?.link {
            Link::Adrift { since, .. } => Some((self.snapshot(), self.revision(), since.len())),
            _ => None,
        }
    }

    /// How many of the edits [`Self::apart`] gives, its first ones, were made
    /// with the host still there and were on their way to it when it was lost.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        let journal = self.journal.lock();
        match journal.shared.as_ref().map(|shared| &shared.link) {
            Some(Link::Adrift { sent, .. }) => sent.len(),
            _ => 0,
        }
    }

    /// How many edits made here the host has not taken: a guest's unanswered
    /// ones, or every one made since it lost its host.
    #[must_use]
    pub fn unanswered(&self) -> usize {
        let journal = self.journal.lock();
        match journal.shared.as_ref().map(|shared| &shared.link) {
            Some(Link::Guest { pending }) => pending.len(),
            Some(Link::Adrift { since, .. }) => since.len(),
            _ => 0,
        }
    }

    #[must_use]
    pub fn is_shared(&self) -> bool {
        self.journal.lock().shared.is_some()
    }

    /// Stop sharing. The document stays as it is, unanswered edits included.
    pub fn unshare(&self) {
        self.journal.lock().shared = None;
    }

    /// Apply an edit someone else made, without it becoming an undo step here.
    ///
    /// The host is handed a guest's edit with what it replaced there, and
    /// lands it on the document as it stands ([`land`]). A guest is handed
    /// the host's edits as the host applied them, with no `was`. Its document
    /// is the host's plus its own unanswered edits, and the host ordered this
    /// edit before those, so they are taken off, the edit applied, and they
    /// are landed back on top.
    ///
    /// An error on the host means the edit is refused. On a guest it means the
    /// two documents have drifted apart and the guest has to ask for the
    /// host's again.
    pub fn commit_remote(&self, op: &Op, was: Option<&Op>, tag: RemoteTag) -> Result<(), OpError> {
        let mut journal = self.journal.lock();
        let Some(shared) = journal.shared.as_mut() else {
            return Ok(());
        };
        match &shared.link {
            Link::Adrift { .. } => return Ok(()),
            Link::Guest { .. } => {
                drop(journal);
                return self.commit_heard(std::slice::from_ref(op), tag);
            }
            Link::Host => {}
        }
        let snapshot = self.snapshot();
        let mut doc = Document::clone(&snapshot);
        let (applied, replaced) = land(&mut doc, op, was)?;
        let keys = footprint(&snapshot, &doc);
        let revision = self.revision() + 1;
        shared
            .touched
            .extend(keys.into_iter().map(|k| (k, revision)));
        (shared.tap)(Moved::Remote {
            tag,
            op: &applied,
            was: &replaced,
            as_sent: applied == *op,
        });
        self.current.store(Arc::new(doc));
        self.bump_revision();
        drop(journal);
        self.notify(applied, false);
        Ok(())
    }

    pub fn commit_heard(&self, ops: &[Op], first: RemoteTag) -> Result<(), OpError> {
        let mut journal = self.journal.lock();
        let Some(shared) = journal.shared.as_mut() else {
            return Ok(());
        };
        let Link::Guest { pending } = &mut shared.link else {
            return Ok(());
        };
        if ops.is_empty() {
            return Ok(());
        }
        let snapshot = self.snapshot();
        let mut doc = Document::clone(&snapshot);
        unwind(pending, &mut doc)?;
        let theirs = (!pending.is_empty()).then(|| doc.clone());
        let replaced = ops.iter().map(|op| apply(&mut doc, op));
        let replaced = replaced.collect::<Result<Vec<_>, _>>()?;
        let keys = footprint(theirs.as_ref().unwrap_or(&snapshot), &doc);
        relay(pending, &mut doc, &snapshot);
        let revision = self.revision() + 1;
        shared
            .touched
            .extend(keys.into_iter().map(|k| (k, revision)));
        for (nth, (op, was)) in ops.iter().zip(&replaced).enumerate() {
            let id = first.id.saturating_add(nth as u64);
            (shared.tap)(Moved::Remote {
                tag: RemoteTag { id, ..first },
                op,
                was,
                as_sent: true,
            });
        }
        self.current.store(Arc::new(doc));
        self.bump_revision();
        drop(journal);
        for op in ops {
            self.notify(op.clone(), false);
        }
        Ok(())
    }

    /// The host applied this guest's oldest unanswered edit just as it was
    /// sent. False when that is not how the edit sits here, which means the
    /// two documents have drifted apart.
    pub fn acknowledge(&self, id: u64) -> bool {
        let mut journal = self.journal.lock();
        let Some(Shared {
            link: Link::Guest { pending },
            ..
        }) = journal.shared.as_mut()
        else {
            return false;
        };
        let as_sent = pending.front().is_some_and(|p| {
            p.id == id
                && p.landed
                    .as_ref()
                    .is_some_and(|(applied, _)| *applied == p.op)
        });
        if as_sent {
            pending.pop_front();
        }
        as_sent
    }

    /// The host applied this guest's edit `id` as `op`, which is not how it
    /// was sent: an insert moved to the end, or a value cut down to what this
    /// guest changed. The host's version goes in underneath the edits made
    /// here since. An error means the documents have drifted apart.
    pub fn commit_answer(&self, id: u64, op: &Op) -> Result<(), OpError> {
        let mut journal = self.journal.lock();
        let Some(Shared {
            link: Link::Guest { pending },
            ..
        }) = journal.shared.as_mut()
        else {
            return Ok(());
        };
        let same = pending.front().is_some_and(|p| {
            p.id == id && p.landed.as_ref().is_some_and(|(applied, _)| applied == op)
        });
        if same {
            pending.pop_front();
            return Ok(());
        }
        let snapshot = self.snapshot();
        let mut doc = Document::clone(&snapshot);
        unwind(pending, &mut doc)?;
        apply(&mut doc, op)?;
        pending.retain(|p| p.id != id);
        relay(pending, &mut doc, &snapshot);
        self.current.store(Arc::new(doc));
        self.bump_revision();
        drop(journal);
        self.notify(op.clone(), false);
        Ok(())
    }

    /// The host refused one of this guest's edits, so it is taken back out
    /// from under the unanswered edits made after it. An error means the
    /// documents have drifted apart.
    pub fn reject(&self, id: u64) -> Result<(), OpError> {
        self.reject_with_copy(id).map(|_| ())
    }

    pub fn reject_with_copy(&self, id: u64) -> Result<Option<(Op, Arc<Document>)>, OpError> {
        let mut journal = self.journal.lock();
        let Some(Shared {
            link: Link::Guest { pending },
            ..
        }) = journal.shared.as_mut()
        else {
            return Ok(None);
        };
        let Some(index) = pending.iter().position(|p| p.id == id) else {
            return Ok(None);
        };
        let snapshot = self.snapshot();
        let mut doc = Document::clone(&snapshot);
        unwind(pending, &mut doc)?;
        let refused = pending.remove(index).ok_or(OpError::BadIndex)?;
        relay(pending, &mut doc, &snapshot);
        self.current.store(Arc::new(doc));
        self.bump_revision();
        drop(journal);
        if let Some((_, inverse)) = refused.landed {
            self.notify(inverse, false);
        }
        Ok(Some((refused.op, refused.before_loss.unwrap_or(snapshot))))
    }

    /// This guest has lost its host. Edits go on being made and are kept, so
    /// [`Self::rejoin`] can bring them onto the host's document later. Answers
    /// the last document to have each one that no longer lands.
    pub fn cast_adrift(&self) -> Vec<Arc<Document>> {
        let mut journal = self.journal.lock();
        let Some(shared) = journal.shared.as_mut() else {
            return Vec::new();
        };
        let Link::Guest { pending } = &shared.link else {
            return Vec::new();
        };
        let mut lost: Vec<_> = pending
            .iter()
            .filter_map(|p| p.before_loss.clone())
            .collect();
        lost.dedup_by(|a, b| Arc::ptr_eq(a, b));
        let mut base = Document::clone(&self.snapshot());
        let _ = unwind(pending, &mut base);
        let since = pending.iter().map(|p| (p.op.clone(), p.was.clone()));
        shared.link = Link::Adrift {
            since: since.collect(),
            sent: pending.iter().map(|p| p.id).collect(),
            base: Arc::new(base),
        };
        lost
    }

    /// This guest has its host back, and `theirs` is the host's document now.
    ///
    /// Every edit made here since the host was lost is brought onto it
    /// ([`plan_merge`]). The ones that touch nothing the host's side changed
    /// are applied and sent like any other edit. The rest come back as
    /// conflicts for the person to choose between, with the edits that no
    /// longer apply at all, and the document as it stood here just before,
    /// which has all of them on it. The undo history is cleared, because its
    /// steps were made against a document that is no longer this one.
    ///
    /// `heard` is the last of this guest's edits the host took before it was
    /// lost, or 0 for none. They are in `theirs` already, so they are left
    /// out here. Those in `refused` it did not take, so they are not.
    pub fn rejoin(
        &self,
        theirs: Document,
        heard: u64,
        refused: &[u64],
    ) -> (Vec<Conflict>, Vec<Op>, Arc<Document>) {
        let mut journal = self.journal.lock();
        let before = self.snapshot();
        let open = journal.group.is_some();
        let Some(shared) = journal.shared.as_mut() else {
            return (Vec::new(), Vec::new(), before);
        };
        let Link::Adrift { base, since, sent } = &shared.link else {
            return (Vec::new(), Vec::new(), before);
        };
        let taken = |at: usize| {
            let id = sent.get(at);
            id.is_some_and(|id| *id <= heard && !refused.contains(id))
        };
        // What the host took of this guest's own before it was lost is this
        // guest's doing, not the host's. It goes onto the base, so that only
        // what someone else changed is held against the edits made here
        // since. Left off, the guest's next edit to the same thing would be
        // held back as if another person had been at it.
        let mut own = Document::clone(base);
        let mut mine = Vec::new();
        for (at, (op, was)) in since.iter().enumerate() {
            if taken(at) {
                let _ = land(&mut own, op, Some(was));
            } else {
                mine.push((op.clone(), was.clone()));
            }
        }
        let changed = open.then(|| footprint(&own, &theirs));
        let merge = plan_merge(&own, theirs, &mine);
        let mut pending = VecDeque::with_capacity(merge.clean.len());
        for (op, was) in merge.clean {
            shared.next_id += 1;
            let id = shared.next_id;
            (shared.tap)(Moved::Local {
                id,
                op: &op,
                was: &was,
            });
            pending.push_back(Pending {
                id,
                op: op.clone(),
                was: was.clone(),
                before_loss: None,
                landed: Some((op, was)),
            });
        }
        shared.link = Link::Guest { pending };
        let at = self.revision() + 1;
        let changed = changed.into_iter().flatten().map(|key| (key, at));
        shared.touched = changed.collect();
        journal.undo.clear();
        journal.redo.clear();
        journal.group_redo = None;
        self.current.store(Arc::new(merge.merged));
        self.bump_revision();
        (merge.conflicts, merge.refused, before)
    }
}
