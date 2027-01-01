use super::DocumentStore;
use crate::model::{Document, LayerKind};
use crate::ops::{apply, Op};
use crate::sequence::Clip;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::ThreadId;
use uuid::Uuid;

const SLOTS: usize = 4;

static SEQ: AtomicU64 = AtomicU64::new(0);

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
    holds_sound: bool,
    slots: Vec<Slot>,
}

struct Slot {
    doc: Arc<Document>,
    base: u64,
    seq: u64,
    undo: Vec<Op>,
}

fn same_timing(a: &Clip, b: &Clip) -> bool {
    a.source == b.source
        && a.angle == b.angle
        && a.source_in == b.source_in
        && a.source_out == b.source_out
        && a.place_start == b.place_start
        && a.place_duration == b.place_duration
        && a.retime == b.retime
}

fn moves_time(base: &Document, op: &Op) -> bool {
    match op {
        Op::Batch { ops } => ops.iter().any(|op| moves_time(base, op)),
        Op::SetLayerSpan { .. } | Op::SetRetimeProperty { .. } => true,
        Op::SetSequenceClips { comp, layer, clips } => {
            let was = base
                .comp(*comp)
                .and_then(|c| c.layers.iter().find(|l| l.id == *layer));
            let Some(LayerKind::Sequence { clips: old }) = was.map(|l| &l.kind) else {
                return true;
            };
            if clips.len() != old.len() {
                return true;
            }
            let mut held: HashMap<Uuid, &Clip> = HashMap::with_capacity(old.len());
            for o in old {
                held.entry(o.id).or_insert(o);
            }
            let same = |c: &Clip| held.get(&c.id).is_some_and(|o| same_timing(o, c));
            !clips.iter().all(same)
        }
        _ => false,
    }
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
                    holds_sound: false,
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
        let base = self.snapshot();
        s.holds_sound = tick.iter().any(|op| moves_time(&base, op));
        s.ops = Arc::new(tick);
        s.seq = self.staging.next();
        Some(s.seq)
    }

    pub fn stage_view(&self) -> Arc<Document> {
        let base = self.snapshot();
        let ops = self
            .staging
            .stage
            .lock()
            .as_ref()
            .map(|s| s.tick.clone().unwrap_or_else(|| s.ops.to_vec()));
        let Some(ops) = ops.filter(|ops| !ops.is_empty()) else {
            return base;
        };
        let mut doc = Document::clone(&base);
        replay(&mut doc, &ops);
        Arc::new(doc)
    }

    pub fn stage_end(&self) -> Option<u64> {
        let mut stage = self.staging.stage.lock();
        self.staging.ended.store(false, Ordering::Release);
        stage.take().map(|_| self.staging.next())
    }

    pub fn stage_holds_sound(&self) -> bool {
        self.staging
            .stage
            .lock()
            .as_ref()
            .is_some_and(|s| s.holds_sound)
    }

    pub fn staging(&self) -> Option<u64> {
        self.staging.stage.lock().as_ref().map(|s| s.opened)
    }

    pub fn staged(&self, may_copy: bool) -> Option<(Arc<Document>, u64)> {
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
