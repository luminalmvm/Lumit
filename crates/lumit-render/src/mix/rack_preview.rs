use lumit_core::fx::params::ParamId;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

const MAX_ACTIVE_EFFECTS: usize = 32;
const MAX_VALUES: usize = 128;

#[derive(Default)]
pub struct RackPreview {
    active: AtomicBool,
    edits: Mutex<BTreeMap<Uuid, Edit>>,
}

#[derive(Default)]
struct Edit {
    values: Vec<(ParamId, f64)>,
    release: Option<u64>,
}

impl RackPreview {
    pub fn hold(&self, effect: Uuid, param: ParamId, value: f64) {
        if !value.is_finite() {
            return;
        }
        let mut edits = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        if edits.len() >= MAX_ACTIVE_EFFECTS && !edits.contains_key(&effect) {
            return;
        }
        let edit = edits.entry(effect).or_default();
        if edit.release.take().is_some() {
            edit.values.clear();
        }
        if let Some((_, held)) = edit.values.iter_mut().find(|row| row.0 == param) {
            *held = value;
        } else if edit.values.len() < MAX_VALUES {
            edit.values.push((param, value));
        }
        self.active.store(true, Ordering::Release);
    }

    pub fn finish(&self, effect: Uuid, next: Option<u64>) -> bool {
        let mut edits = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(edit) = edits.get_mut(&effect) else {
            return false;
        };
        if let Some(next) = next {
            edit.release = Some(next);
        } else {
            edits.remove(&effect);
            self.active.store(!edits.is_empty(), Ordering::Release);
        }
        true
    }

    pub fn landed(&self, seq: u64) {
        let mut edits = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        edits.retain(|_, edit| edit.release.is_none_or(|next| next > seq));
        self.active.store(!edits.is_empty(), Ordering::Release);
    }

    pub fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub(super) fn values(&self, effect: Uuid, into: &mut Vec<(ParamId, f64)>) {
        into.clear();
        if self.active() {
            let edits = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(edit) = edits.get(&effect) {
                into.extend_from_slice(&edit.values);
            }
        }
    }
}
