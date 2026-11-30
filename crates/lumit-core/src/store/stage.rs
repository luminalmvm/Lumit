use super::DocumentStore;
use crate::model::Document;
use crate::ops::{apply, Op};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::ThreadId;

const SLOTS: usize = 4;

static SEQ: AtomicU64 = AtomicU64::new(0);

pub type Fixup = fn(&mut Document);

#[derive(Default)]
pub(super) struct Staging {
    ended: AtomicBool,
    stage: Mutex<Option<Stage>>,
}

struct Stage {
    owner: ThreadId,
    opened: u64,
    tick: Option<Vec<Op>>,
    ops: Arc<Vec<Op>>,
    seq: u64,
    slots: Vec<Slot>,
}

struct Slot {
    doc: Arc<Document>,
    base: u64,
    seq: u64,
    undo: Vec<Op>,
}

fn replay(doc: &mut Document, ops: &[Op]) -> Vec<Op> {
    ops.iter().filter_map(|op| apply(doc, op).ok()).collect()
}

fn rewind(doc: &mut Document, undo: &[Op]) -> bool {
    undo.iter().rev().all(|op| apply(doc, op).is_ok())
}

impl Staging {
    fn next(&self) -> u64 {
        SEQ.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(super) fn take(&self, op: &Op) -> bool {
        let mut stage = self.stage.lock();
        match stage.as_mut() {
            Some(s) if s.owner == std::thread::current().id() => match s.tick.as_mut() {
                Some(tick) => {
                    tick.push(op.clone());
                    true
                }
                None => {
                    self.ended.store(true, Ordering::Release);
                    false
                }
            },
            _ => false,
        }
    }
}

impl DocumentStore {
    pub fn stage_arm(&self) {
        let owner = std::thread::current().id();
        let mut stage = self.staging.stage.lock();
        let ended = self.staging.ended.swap(false, Ordering::AcqRel);
        match stage.as_mut() {
            Some(s) if s.owner == owner && !ended => s.tick = Some(Vec::new()),
            _ => {
                let seq = self.staging.next();
                *stage = Some(Stage {
                    owner,
                    opened: seq,
                    tick: Some(Vec::new()),
                    ops: Arc::new(Vec::new()),
                    seq,
                    slots: Vec::new(),
                })
            }
        }
    }

    pub fn stage_disarm(&self) -> Option<u64> {
        let mut stage = self.staging.stage.lock();
        let s = stage.as_mut()?;
        let tick = s.tick.take()?;
        if tick == *s.ops {
            return None;
        }
        s.ops = Arc::new(tick);
        s.seq = self.staging.next();
        Some(s.seq)
    }

    pub fn stage_end(&self) -> Option<u64> {
        let mut stage = self.staging.stage.lock();
        self.staging.ended.store(false, Ordering::Release);
        stage.take().map(|_| self.staging.next())
    }

    pub fn staging(&self) -> Option<u64> {
        self.staging.stage.lock().as_ref().map(|s| s.opened)
    }

    pub fn staged(&self, fixup: Fixup, may_copy: bool) -> Option<(Arc<Document>, u64)> {
        let (base, revision) = self.snapshot_and_revision();
        let (ops, seq) = {
            let mut guard = self.staging.stage.lock();
            let stage = guard.as_mut()?;
            let seq = stage.seq;
            if let Some(slot) = stage
                .slots
                .iter()
                .find(|s| s.base == revision && s.seq == seq)
            {
                return Some((Arc::clone(&slot.doc), seq));
            }
            stage.slots.retain(|s| s.base == revision);
            let ops = Arc::clone(&stage.ops);
            let mut spoilt = None;
            for (i, slot) in stage.slots.iter_mut().enumerate() {
                let Some(doc) = Arc::get_mut(&mut slot.doc) else {
                    continue;
                };
                if !rewind(doc, &slot.undo) {
                    spoilt = Some(i);
                    break;
                }
                slot.undo = replay(doc, &ops);
                fixup(doc);
                slot.seq = seq;
                return Some((Arc::clone(&slot.doc), seq));
            }
            if let Some(i) = spoilt {
                stage.slots.remove(i);
            }
            if !may_copy {
                return None;
            }
            (ops, seq)
        };
        let mut doc = Document::clone(&base);
        let undo = replay(&mut doc, &ops);
        fixup(&mut doc);
        let doc = Arc::new(doc);
        let mut guard = self.staging.stage.lock();
        if let Some(stage) = guard.as_mut().filter(|s| Arc::ptr_eq(&s.ops, &ops)) {
            stage.slots.retain(|s| s.base == revision);
            if stage.slots.len() >= SLOTS {
                let oldest = stage
                    .slots
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, s)| s.seq)
                    .map(|(i, _)| i);
                if let Some(i) = oldest {
                    stage.slots.remove(i);
                }
            }
            stage.slots.push(Slot {
                doc: Arc::clone(&doc),
                base: revision,
                seq,
                undo,
            });
        }
        Some((doc, seq))
    }
}
