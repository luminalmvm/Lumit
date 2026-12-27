use lumit_core::fx::params::ParamId;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

const MAX_ACTIVE_EFFECTS: usize = 32;
const MAX_VALUES: usize = 1024;

#[derive(Default)]
pub struct RackPreview {
    active: AtomicBool,
    edits: Mutex<BTreeMap<Uuid, Vec<Value>>>,
}

struct Value {
    param: ParamId,
    value: f64,
    release: Option<u64>,
}

impl RackPreview {
    pub fn hold(&self, effect: Uuid, param: ParamId, value: f64) {
        self.write(effect, &[(param, value)], None);
    }

    pub fn hand_off(&self, effect: Uuid, values: &[(ParamId, f64)], through: u64) {
        self.write(effect, values, Some(through));
    }

    fn write(&self, effect: Uuid, values: &[(ParamId, f64)], release: Option<u64>) {
        if values.is_empty() {
            return;
        }
        let mut edits = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        if edits.len() >= MAX_ACTIVE_EFFECTS && !edits.contains_key(&effect) {
            return;
        }
        let held = edits.entry(effect).or_default();
        for &(param, value) in values {
            if !value.is_finite() {
                continue;
            }
            let next = Value {
                param,
                value,
                release,
            };
            if let Some(row) = held.iter_mut().find(|row| row.param == param) {
                *row = next;
            } else if held.len() < MAX_VALUES {
                held.push(next);
            }
        }
        self.active.store(true, Ordering::Release);
    }

    pub fn finish(&self, effect: Uuid, next: Option<u64>) -> bool {
        let mut edits = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(held) = edits.get_mut(&effect) else {
            return false;
        };
        if let Some(next) = next {
            for row in held.iter_mut().filter(|row| row.release.is_none()) {
                row.release = Some(next);
            }
        } else {
            held.retain(|row| row.release.is_some());
            if held.is_empty() {
                edits.remove(&effect);
            }
            self.active.store(!edits.is_empty(), Ordering::Release);
        }
        true
    }

    pub fn landed(&self, seq: u64) {
        let mut edits = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        edits.retain(|_, held| {
            held.retain(|row| row.release.is_none_or(|next| next > seq));
            !held.is_empty()
        });
        self.active.store(!edits.is_empty(), Ordering::Release);
    }

    pub fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub(super) fn values(&self, effect: Uuid, into: &mut Vec<(ParamId, f64)>) {
        into.clear();
        if self.active() {
            let edits = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(held) = edits.get(&effect) {
                into.extend(held.iter().map(|row| (row.param, row.value)));
            }
        }
    }
}

#[test]
fn landing_an_older_mix_keeps_later_knobs_audible() {
    let preview = RackPreview::default();
    let mut values = Vec::new();
    let effect = Uuid::nil();
    let pitch = ParamId::new("pitch");
    let mix = ParamId::new("mix");
    preview.hand_off(effect, &[(pitch, 2.0)], 7);
    preview.hold(effect, mix, 0.3);
    preview.values(effect, &mut values);
    assert_eq!(values, [(pitch, 2.0), (mix, 0.3)]);
    preview.finish(effect, Some(8));
    preview.landed(7);
    preview.values(effect, &mut values);
    assert_eq!(values, [(mix, 0.3)]);
    preview.hold(effect, mix, 0.5);
    preview.landed(8);
    preview.values(effect, &mut values);
    assert_eq!(values, [(mix, 0.5)]);
    preview.finish(effect, None);
    assert!(!preview.active());
}
