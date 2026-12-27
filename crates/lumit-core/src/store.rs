//! The document store: immutable snapshots + operation journal
//! (docs/05-ARCHITECTURE.md; docs/impl/playback-scheduler.md §3).
//!
//! The UI thread is the single writer (by convention); readers grab an
//! `Arc<Document>` snapshot at any time, lock-free, and never observe a
//! half-applied edit.

use crate::model::Document;
use crate::ops::{apply, Op, OpError};
use crate::shared::{any_overlap, footprint, land, plan_merge, Conflict, Key};
use arc_swap::{ArcSwap, ArcSwapOption};
use packed::Packed;
use parking_lot::Mutex;
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

struct JournalEntry {
    op: Packed,
    inverse: Packed,
    /// [`Op::name`] of the op as it was committed, pinned at that moment and
    /// carried through every undo and redo of this step.
    ///
    /// **Why it is stored rather than asked for.** Undoing re-derives the
    /// forward op by applying the inverse, and an op whose inverse is a batch —
    /// [`Op::TrimCompToWorkArea`], a solve link — comes back as that batch. The
    /// edit is the same one, so its row must keep saying the same thing: a step
    /// that renamed itself the moment you undid it would be unreadable exactly
    /// when the list is being used. Not serialised: a recovery journal replays
    /// ops, and a name is for the list on screen.
    ///
    /// Usually the op's own name; a script's run carries the script's.
    name: Cow<'static, str>,
    /// The store revision this step was made at. A shared project compares it
    /// with when someone else last changed the same part of the document.
    at: u64,
}

/// Who a remote edit came from, as whoever delivered it names them.
/// The store carries it through to the tap and reads nothing into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteTag {
    pub peer: u32,
    pub id: u64,
}

pub enum Moved<'a> {
    /// An edit made here. `id` is what the host's answer will quote, and
    /// `was` is what the edit replaced, which the host lands it with.
    Local { id: u64, op: &'a Op, was: &'a Op },
    /// An edit from someone else, as it was applied, and what it replaced.
    /// `as_sent` is false when that is not how its author sent it, so they
    /// have to be told as well.
    Remote {
        tag: RemoteTag,
        op: &'a Op,
        was: &'a Op,
        as_sent: bool,
    },
}

/// Where a shared store reports to. Called in the order the document moved, which is
/// the order every peer has to apply the same edits in.
///
/// **Called with the journal lock held**, because that lock is what gives the
/// order. So it must not block and must not call back into the store: push to
/// a bounded queue with `try_send` and return.
pub type Tap = Arc<dyn Fn(Moved<'_>) + Send + Sync>;

/// What a guest without its host has to merge later: the last document both
/// had, and edits made here after it, each with what it replaced.
pub type Apart = (Arc<Document>, Vec<(Op, Op)>);

struct Pending {
    before_loss: Option<Arc<Document>>,
    id: u64,
    op: Op,
    was: Op,
    /// How it sits on the document now: as applied, and the inverse of that.
    /// Both change each time an edit from the host goes in underneath. `None`
    /// while it does not apply at all.
    landed: Option<(Op, Op)>,
}

enum Link {
    /// The host. Every edit is ordered here.
    Host,
    /// A guest in step with its host, apart from `pending`, oldest first.
    Guest { pending: VecDeque<Pending> },
    /// A guest that has lost its host. `base` is the last document both had,
    /// `since` every edit made here after it with what it replaced. `sent`
    /// numbers the first of those: the ones the host had been sent and had
    /// not answered, which it may have taken all the same.
    Adrift {
        base: Arc<Document>,
        since: Vec<(Op, Op)>,
        sent: Vec<u64>,
    },
}

/// Take a guest's unanswered edits off `doc`, newest first, which leaves the
/// host's document as far as this guest has heard it.
fn unwind(pending: &VecDeque<Pending>, doc: &mut Document) -> Result<(), OpError> {
    for p in pending.iter().rev() {
        if let Some((_, inverse)) = &p.landed {
            apply(doc, inverse)?;
        }
    }
    Ok(())
}

/// Put them back on top, oldest first, each cut down to what was changed here
/// ([`land`]). The host lands them the same way on the same document, so both
/// ends arrive at the same one.
fn relay(pending: &mut VecDeque<Pending>, doc: &mut Document, before: &Arc<Document>) {
    for p in pending.iter_mut() {
        let landed = land(doc, &p.op, Some(&p.was)).ok();
        if landed.is_some() {
            p.before_loss = None;
        } else if p.landed.is_some() {
            p.before_loss = Some(before.clone());
        }
        p.landed = landed;
    }
}

/// The state a store holds while its project is shared.
///
/// `touched` is keyed by part of the document, so it is bounded by the
/// document's own size, and it is dropped with the rest when sharing ends.
/// `since` grows by one op per edit while the host is away, as the crash
/// journal does between saves, and is emptied by [`DocumentStore::rejoin`].
struct Shared {
    link: Link,
    tap: Tap,
    next_id: u64,
    /// The revision at which someone else last changed each part.
    touched: BTreeMap<Key, u64>,
}
/// The most undo steps kept in memory (docs/14 §5 compaction story, below).
/// Generous enough that no real editing session reaches it, small enough that
/// the history can never grow without bound. Editing software the owner knows
/// keeps far fewer (After Effects defaults to 32); 500 is a comfortable margin.
pub const MAX_UNDO_DEPTH: usize = 500;

/// The in-memory undo/redo history.
///
/// **Compaction story (docs/14 §5, mandatory for long-lived collections):**
/// `undo` is bounded to [`MAX_UNDO_DEPTH`] entries. Each [`DocumentStore::commit`]
/// that pushes past the cap drops the *oldest* entries — you can no longer undo
/// past that point, but the current document is untouched (dropping history
/// never changes state). `redo` needs no separate bound: it only ever holds
/// entries moved off `undo` by [`DocumentStore::undo`], so it can never exceed
/// the undo depth, and any [`DocumentStore::commit`] clears it outright.
/// Crash recovery does not rely on this history — lumit-project appends every
/// op to an on-disk journal as it is committed, independently of the cap.
#[derive(Default)]
struct Journal {
    undo: Vec<JournalEntry>,
    redo: Vec<JournalEntry>,
    /// The **undo group** in flight, if one is open: the entries committed
    /// since [`DocumentStore::begin_undo_group`], waiting to be folded into a
    /// single step.
    ///
    /// One gesture is one undo step, and some gestures are several ops by
    /// construction — stretching a block of keyframes that spans two layers
    /// writes each layer's curves separately, because a layer is as small as
    /// the ops get. Without this, one drag took two presses of Ctrl-Z to put
    /// back, and how many depended on what happened to be selected.
    ///
    /// **Each op still applies the moment it is committed.** Only the journal
    /// waits: the document, the revision and the change observer all move as
    /// they always did, so a read between two members of a group sees the
    /// world as it actually is. Deferring the *apply* instead would have made
    /// every read-modify-write inside a group read stale.
    group: Option<Vec<JournalEntry>>,
    /// How many [`DocumentStore::begin_undo_group`] calls are outstanding. The
    /// fold happens when this returns to zero, so a grouped gesture that calls
    /// a helper which groups on its own account still ends as one step.
    depth: usize,
    /// The redo list as it stood when the open group's first edit cleared
    /// it, so taking the group back can put it back.
    group_redo: Option<Vec<JournalEntry>>,
    /// What the open group's step is called when it folds, when not after
    /// its first edit.
    group_name: Option<Cow<'static, str>>,
    unrecorded: u64,
    spares: spare::Spares,
    shared: Option<Shared>,
}

/// One row of the **History** list: what the step is called, and
/// whether it has been undone — a step that has been undone is still on the
/// road, greyed, until a fresh commit clears the forward history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub name: Cow<'static, str>,
    pub undone: bool,
}

/// What an observer is told after the store publishes a new snapshot: the op
/// that moved the document, and the snapshot. The Flutter bridge turns this
/// into a scoped change so only the affected panels rebuild, not the whole UI.
pub struct DocumentChange {
    pub op: Op,
    pub doc: Arc<Document>,
    /// Made on this machine: a commit, undo or redo here. False for an edit
    /// someone else made in a shared project, and for the host's answer to
    /// one made here, which was counted when it was made.
    pub local: bool,
}

type ChangeCallback = Arc<dyn Fn(DocumentChange) + Send + Sync>;

pub struct DocumentStore {
    current: ArcSwap<Document>,
    journal: Mutex<Journal>,
    /// The change observer. Behind an `ArcSwapOption` rather than owned
    /// outright so it can be attached to a store that is **already shared**: a
    /// `&mut self` setter meant the observer had to be registered before the
    /// store went into its `Arc`, which is an ordering rule no type enforced
    /// and one every caller had to remember. Reading and swapping are
    /// lock-free, so the callback — which crosses into the frontend — can
    /// never run under a lock (docs/14 §3: no locks across FFI).
    on_change: ArcSwapOption<ChangeCallback>,
    /// Bumped once per published snapshot (commit, undo, redo, replace).
    /// A reader that remembers the number it last saw can ask "has anything
    /// changed?" for the cost of one atomic load — the frontend's read model
    /// freshens on this instead of re-reading the world per rebuild.
    revision: std::sync::atomic::AtomicU64,
    staging: stage::Staging,
}

fn changes_nothing(op: &Op, inverse: &Op) -> bool {
    match (op, inverse) {
        (Op::Batch { ops }, Op::Batch { ops: inverses }) => {
            ops.len() == inverses.len()
                && ops
                    .iter()
                    .zip(inverses.iter().rev())
                    .all(|(op, inverse)| changes_nothing(op, inverse))
        }
        _ => op == inverse,
    }
}

impl DocumentStore {
    pub fn new(doc: Document) -> Self {
        static OPENED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let opened = OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            current: ArcSwap::from_pointee(doc),
            journal: Mutex::new(Journal::default()),
            on_change: ArcSwapOption::empty(),
            revision: std::sync::atomic::AtomicU64::new(opened << 32),
            staging: stage::Staging::default(),
        }
    }

    /// A number that moves with every snapshot published. Equal numbers mean
    /// the same document, unchanged. No two stores share one. Never decreases.
    pub fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Acquire)
    }

    /// The current snapshot with the [`revision`](Self::revision) it is
    /// filed under, never an older document than that number.
    ///
    /// A snapshot is stored before its number moves on, so reading the
    /// snapshot and then the number could pair the document before an edit
    /// with the number after it: whatever was named from that pair (the
    /// frame names the bridge keeps per revision) then stood for the new
    /// revision, and the Viewer kept an old picture until the next edit.
    /// Read the number first and take the snapshot after it; if the number
    /// moved meanwhile, take both again.
    pub fn snapshot_and_revision(&self) -> (Arc<Document>, u64) {
        loop {
            let before = self.revision();
            let doc = self.snapshot();
            if self.revision() == before {
                return (doc, before);
            }
        }
    }

    fn bump_revision(&self) {
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::Release);
    }

    /// Register the change observer. Optional by construction: a frontend that
    /// reads snapshots directly never sets one, so every commit/undo/redo path
    /// must stay a no-op when it is absent.
    ///
    /// Takes `&self`, so it can be called on a store that is already shared —
    /// the observer usually wants to refer back to the thing that owns the
    /// store, which is impossible if it has to be attached first.
    /// Registering a second observer replaces the first; there is one.
    pub fn set_callback(&self, callback: ChangeCallback) {
        self.on_change.store(Some(Arc::new(callback)));
    }

    /// Tell the observer, if there is one. Callers must drop the journal lock
    /// first: the callback crosses into the frontend (the Flutter bridge pushes
    /// it down a Dart stream over FFI), and docs/14 §3 forbids holding a lock
    /// across FFI. Dropping it also lets the observer re-enter the store —
    /// notifying under the lock would deadlock on its first `commit`.
    fn notify(&self, op: Op, local: bool) {
        // A lock-free read: the callback re-enters the store (the bridge
        // commits from inside it) and crosses FFI, so it must never run under
        // any lock.
        if let Some(callback) = self.on_change.load_full() {
            callback(DocumentChange {
                op,
                doc: self.snapshot(),
                local,
            });
        }
    }

    /// Replace the whole document, keeping the observer and clearing the
    /// history.
    ///
    /// For the one case that is not an edit: crash recovery, which opens a file
    /// and replays a journal over it. Going *through* the store rather than
    /// building a new one is what keeps the change observer attached — a
    /// recovered document installed into a fresh store would leave every panel
    /// listening to a store nothing commits to any more.
    ///
    /// The history is cleared rather than kept, because an undo stack built
    /// against the previous document cannot be applied to this one.
    pub fn replace_document(&self, doc: Document) {
        let mut journal = self.journal.lock();
        journal.undo.clear();
        journal.redo.clear();
        journal.group_redo = None;
        self.current.store(Arc::new(doc));
        self.bump_revision();
    }

    /// Lock-free snapshot for readers (render jobs capture this at schedule time).
    pub fn snapshot(&self) -> Arc<Document> {
        self.current.load_full()
    }

    /// Record how the interface is arranged for this project, to be
    /// written into the `.lum` on the next save.
    ///
    /// **Not an op, on purpose.** Three things follow from that, and each is the
    /// behaviour we want: dragging a panel is not undoable, so Ctrl-Z never
    /// rearranges the window out from under the user; it is not journalled, so
    /// crash recovery replays edits and not furniture; and it does not bump the
    /// revision, so a project does not read as having unsaved changes because a
    /// panel was resized. Nothing in the engine reads this value, so no reader
    /// can be looking at a stale one.
    ///
    /// The frontend calls it immediately before saving, which is when the
    /// arrangement it describes is the one on screen.
    pub fn set_ui_state(&self, ui_state: Option<serde_json::Value>) {
        // The journal lock is what every writer takes before read-modify-write
        // on the document, so taking it here too is what stops an edit landing
        // between the clone and the store and being dropped. Nothing crosses
        // FFI or awaits while it is held (docs/14 §3).
        let _journal = self.journal.lock();
        let mut doc = Document::clone(&self.snapshot());
        doc.ui_state = ui_state;
        self.current.store(Arc::new(doc));
    }

    /// Point footage items at the files this machine reads them from: each
    /// item's id and the path. For a file that has just arrived from someone
    /// else in a shared project, where the item was missing or a stand-in.
    ///
    /// **Not an op**, for [`Self::set_ui_state`]'s reasons and one of its own.
    /// Where a file is on this machine is never saved and never sent, so it
    /// is nobody's edit: nothing to undo, nothing for a guest to be told, and
    /// no reason for the project to read as changed.
    pub fn place_media(&self, placed: &[(uuid::Uuid, String)]) {
        let _journal = self.journal.lock();
        let mut doc = Document::clone(&self.snapshot());
        for (id, path) in placed {
            if let Some(crate::model::ProjectItem::Footage(footage)) = doc.item_mut(*id) {
                footage.media.absolute_path.clone_from(path);
            }
        }
        self.current.store(Arc::new(doc));
    }

    /// Record what a save packed into the `.lum`, or what an unpack wrote back
    /// out: the new packed map, and the references of the items an unpack
    /// moved to the files it wrote.
    ///
    /// **Not an op**, for [`Self::set_ui_state`]'s reasons and one of its own.
    /// The map says what the file on disk holds, and the save that wrote the
    /// file has already happened. An undo that took an item back out of the
    /// map would have the next save leave its bytes out of the archive, and
    /// for footage whose original is gone those are the only copy.
    pub fn set_packed(
        &self,
        packed: std::collections::BTreeMap<uuid::Uuid, crate::model::PackedMedia>,
        moved: Vec<(uuid::Uuid, crate::model::MediaRef)>,
    ) {
        let _journal = self.journal.lock();
        let mut doc = Document::clone(&self.snapshot());
        doc.packed = packed;
        for (id, media) in moved {
            if let Some(slot) = doc.packed_ref_mut(id) {
                *slot = media;
            } else if let Some(path) = doc.packed_path_mut(id) {
                *path = media.absolute_path;
            }
        }
        self.current.store(Arc::new(doc));
    }

    /// Begin an **undo group**: every [`Self::commit`] until the matching
    /// [`Self::end_undo_group`] becomes one step in the history.
    ///
    /// For a gesture the model cannot express as a single op. Stretching a
    /// selected block of keyframes writes one curve per property and one op
    /// per layer, because that is how coarse the ops are (`Op::SetTransform
    /// Property` and friends replace a whole animation); the user made one
    /// drag and expects one Ctrl-Z. Reversing a selection, staggering it and
    /// pasting a multi-layer clipboard are the same shape of thing.
    ///
    /// **Balanced calls, always.** A group left open records nothing on the
    /// undo stack, so callers pair the two — the Flutter side wraps them in a
    /// `try`/`finally` — and the depth count means a helper that groups on its
    /// own account nests harmlessly inside a caller that already has.
    pub fn begin_undo_group(&self) {
        let mut journal = self.journal.lock();
        journal.depth += 1;
        journal.group.get_or_insert_with(Vec::new);
    }

    /// [`Self::begin_undo_group`], but only when no group is open, so the
    /// caller owns the whole group and can take it back with
    /// [`Self::abandon_undo_group`]. False when one was already open.
    pub fn begin_own_undo_group(&self) -> bool {
        let mut journal = self.journal.lock();
        if journal.depth > 0 {
            return false;
        }
        journal.depth = 1;
        journal.group = Some(Vec::new());
        journal.group_name = None;
        true
    }

    /// Close the group [`Self::begin_undo_group`] opened, folding everything
    /// committed inside it into one undo step.
    ///
    /// An empty group leaves the history alone; a group of one is pushed as
    /// itself, because a `Batch` of one op undoes identically and reads worse
    /// in the journal. Two or more become an [`Op::Batch`] whose inverse is
    /// the reversed inverses — exactly what `apply` builds for a batch, so a
    /// folded group and a hand-built one are the same entry.
    ///
    /// Unbalanced calls are a no-op rather than a panic: this is reached from
    /// the frontend across FFI, where docs/14 §2 forbids panicking, and the
    /// worst an extra call can do is close a group that was never open.
    pub fn end_undo_group(&self) {
        let mut journal = self.journal.lock();
        if journal.depth == 0 {
            return;
        }
        journal.depth -= 1;
        if journal.depth > 0 {
            return;
        }
        Self::fold_group(&mut journal);
    }

    fn fold_group(journal: &mut Journal) {
        journal.group_redo = None;
        let named = journal.group_name.take();
        let Some(held) = journal.take_group() else {
            return;
        };
        let mut held = held;
        let mut entry = match held.len() {
            0 => return,
            1 => held.remove(0),
            _ => {
                // The gesture is named after the first thing it did, which is
                // what `Op::name` says of any batch.
                let name = held
                    .first()
                    .map_or(Cow::Borrowed("Several changes"), |e| e.name.clone());
                let at = held.first().map_or(0, |e| e.at);
                let (ops, inverses): (Vec<_>, Vec<_>) =
                    held.into_iter().map(|e| (e.op, e.inverse)).unzip();
                JournalEntry {
                    op: Packed::batch(ops),
                    inverse: Packed::batch(inverses.into_iter().rev()),
                    name,
                    at,
                }
            }
        };
        if let Some(name) = named {
            entry.name = name;
        }
        journal.push_step(entry);
    }

    /// Close the open group by taking back everything committed inside it,
    /// newest first, so the document is as it was before the group began.
    /// Nothing goes onto the history, what could be redone before can be
    /// redone again, and the observer hears each op that moved the document,
    /// as it does for a commit.
    ///
    /// For a run of edits that failed or was stopped part way. It closes the
    /// group whatever its depth. In a shared project each edit is taken back
    /// the way undo takes it back: only what was changed here, and one that
    /// would write over someone else's later change is left. Remote edits
    /// never join a group, so none of theirs is taken back.
    ///
    /// If an edit will not come off a project that is not shared, nothing is
    /// taken back and the group goes onto the history as one step instead, so
    /// it can still be undone by hand.
    pub fn abandon_undo_group(&self) -> Result<(), OpError> {
        let mut journal = self.journal.lock();
        journal.depth = 0;
        let Some(held) = journal.take_group() else {
            return Ok(());
        };
        let shared = journal.shared.is_some();
        let mut doc = Document::clone(&self.snapshot());
        let mut moved: Vec<(Op, Op)> = Vec::new();
        let mut failed = None;
        for entry in held.iter().rev() {
            let inverse = entry.inverse.unpack();
            if !shared {
                match apply(&mut doc, &inverse) {
                    Ok(op) => moved.push((inverse, op)),
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                }
                continue;
            }
            let mut next = doc.clone();
            match land(&mut next, &inverse, Some(&entry.op.unpack())) {
                Ok(step) if !journal.overwrites_others(&doc, &next, entry.at) => {
                    moved.push(step);
                    doc = next;
                }
                _ => {}
            }
        }
        if let Some(e) = failed {
            journal.group = Some(held);
            Self::fold_group(&mut journal);
            return Err(e);
        }
        for (applied, inverse) in &moved {
            journal.moved_locally(applied, inverse);
        }
        // Back where it was before the group, so what could be redone then
        // can be again.
        journal.group_name = None;
        let redo = journal.group_redo.take();
        if let Some(redo) = redo.filter(|_| moved.len() == held.len()) {
            journal.redo = redo;
        }
        if !moved.is_empty() {
            self.current.store(Arc::new(doc));
            self.bump_revision();
        }
        drop(journal);
        for (applied, _) in moved {
            self.notify(applied, true);
        }
        Ok(())
    }

    pub fn commit(&self, op: Op) -> Result<Arc<Document>, OpError> {
        self.commit_as(op, None, false)
    }

    pub fn commit_apart(&self, op: Op) -> Result<Arc<Document>, OpError> {
        self.commit_as(op, None, true)
    }

    /// [`Self::commit`] for an edit made against an older document, such as
    /// one a merge held back. Only what its author changed from `was` is
    /// written ([`land`]).
    pub fn commit_over(&self, op: Op, was: &Op) -> Result<Arc<Document>, OpError> {
        self.commit_as(op, Some(was), false)
    }

    fn commit_as(&self, op: Op, was: Option<&Op>, apart: bool) -> Result<Arc<Document>, OpError> {
        if self.staging.take(&op) {
            return Ok(self.snapshot());
        }
        let op = crate::finite::finite(op)?;
        let mut journal = self.journal.lock();
        let mut arc = journal.spares.take(self.snapshot());
        let doc = Arc::make_mut(&mut arc);
        let (mut op, inverse) = match was {
            Some(_) => land(doc, &op, was)?,
            None => {
                let inverse = apply(doc, &op)?;
                (op, inverse)
            }
        };

        let name = op.name().into();
        journal.moved_locally(&op, &inverse);
        let at = self.revision() + 1;
        // Inside a group the entry waits to be folded; outside one it is the
        // step. Redo is cleared either way — the document has moved, so the
        // forward history is gone whether or not a gesture is still running.
        // A group keeps it aside until it folds, in case it is taken back.
        if changes_nothing(&op, &inverse) {
            journal.unrecorded = at;
        } else {
            let inverse = Packed::new(inverse, journal.latest());
            let entry = JournalEntry {
                op: Packed::copy(&mut op, [&inverse]),
                inverse,
                name,
                at,
            };
            match journal.group {
                Some(ref mut held) if !apart => held.push(entry),
                _ => journal.push_step(entry),
            }
            if apart {
                journal.group_redo = None;
            } else if journal.group.is_some() && journal.group_redo.is_none() {
                journal.group_redo = Some(std::mem::take(&mut journal.redo));
            }
            journal.redo.clear();
        }
        if was.is_none() && journal.group.is_some() {
            journal.spares.keep(&arc, &op);
        }
        self.current.store(arc.clone());
        self.bump_revision();
        drop(journal);
        self.notify(op, true);

        Ok(arc)
    }

    pub fn undo(&self) -> Result<Option<Arc<Document>>, OpError> {
        let mut journal = self.journal.lock();
        let shared = journal.shared.is_some();
        let before = self.snapshot();
        let (entry, doc, mut applied, op) = loop {
            let Some(entry) = journal.undo.pop() else {
                return Ok(None);
            };
            let mut doc = Document::clone(&before);
            // Applying the inverse yields the original op again — symmetry by construction.
            // In a shared project the step is landed, so it takes back what
            // this person changed and leaves what anyone else has changed
            // around it since.
            let inverse = entry.inverse.unpack();
            let undone = if shared {
                land(&mut doc, &inverse, Some(&entry.op.unpack()))
            } else {
                apply(&mut doc, &inverse).map(|op| (inverse, op))
            };
            match undone {
                // In a shared project a step can stop applying because someone
                // else removed what it changed, or would write over what they
                // changed since. Either is dropped and the step before it tried.
                Err(_) if shared => {}
                Err(e) => return Err(e),
                Ok(_) if journal.overwrites_others(&before, &doc, entry.at) => {}
                Ok((applied, op)) => break (entry, doc, applied, op),
            }
        };
        journal.moved_locally(&applied, &op);
        journal.redo.push(JournalEntry {
            op: Packed::new(op, [&entry.op, &entry.inverse]),
            inverse: Packed::copy(&mut applied, [&entry.inverse, &entry.op]),
            name: entry.name,
            at: self.revision() + 1,
        });
        let arc = Arc::new(doc);
        self.current.store(arc.clone());
        self.bump_revision();
        drop(journal);
        // The observer sees the *inverse* — the op that actually moved the
        // document — not the op being undone.
        self.notify(applied, true);

        Ok(Some(arc))
    }

    pub fn redo(&self) -> Result<Option<Arc<Document>>, OpError> {
        let mut journal = self.journal.lock();
        let shared = journal.shared.is_some();
        let before = self.snapshot();
        let (entry, doc, mut applied, inverse) = loop {
            let Some(entry) = journal.redo.pop() else {
                return Ok(None);
            };
            let mut doc = Document::clone(&before);
            let op = entry.op.unpack();
            let redone = if shared {
                land(&mut doc, &op, Some(&entry.inverse.unpack()))
            } else {
                apply(&mut doc, &op).map(|inverse| (op, inverse))
            };
            match redone {
                Err(_) if shared => {}
                Err(e) => return Err(e),
                Ok(_) if journal.overwrites_others(&before, &doc, entry.at) => {}
                Ok((applied, inverse)) => break (entry, doc, applied, inverse),
            }
        };
        journal.moved_locally(&applied, &inverse);
        journal.undo.push(JournalEntry {
            op: Packed::copy(&mut applied, [&entry.op, &entry.inverse]),
            inverse: Packed::new(inverse, [&entry.inverse, &entry.op]),
            name: entry.name,
            at: self.revision() + 1,
        });
        let arc = Arc::new(doc);
        self.current.store(arc.clone());
        self.bump_revision();
        drop(journal);
        self.notify(applied, true);

        Ok(Some(arc))
    }
}

mod history;
mod journal;
mod packed;
mod sharing;
mod spare;
mod stage;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
