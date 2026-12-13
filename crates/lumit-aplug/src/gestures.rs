use crate::process::ParamEvent;
use std::collections::{BTreeMap, VecDeque};

pub(crate) const MAX_EVENTS: usize = 1024;
const MAX_COMMITS: usize = 64;

pub(crate) enum Edit {
    Begin(u32),
    Value(u32, f64),
    End(u32),
    Dirty,
    ReadValues,
    Preset(Vec<(u32, f64)>),
}

#[derive(Default)]
pub(crate) struct Gestures {
    values: BTreeMap<u32, Held>,
    applied: VecDeque<Vec<(u32, f64)>>,
    dirty: bool,
}

#[derive(Default)]
struct Held {
    value: Option<f64>,
    previous: Option<f64>,
    active: bool,
    changed: bool,
}

impl Gestures {
    pub(crate) fn update(&mut self, edit: Edit) {
        match edit {
            Edit::Begin(id) => {
                if self.values.len() < MAX_EVENTS || self.values.contains_key(&id) {
                    let held = self.values.entry(id).or_default();
                    if !held.active {
                        held.active = true;
                        held.changed = false;
                    }
                }
            }
            Edit::Value(id, value) if value.is_finite() => {
                if self.values.len() >= MAX_EVENTS && !self.values.contains_key(&id) {
                    return;
                }
                let held = self.values.entry(id).or_default();
                if held.value == Some(value) {
                    return;
                }
                held.value = Some(value);
                held.changed = true;
                if !held.active {
                    self.enqueue(vec![(id, value)]);
                }
            }
            Edit::End(id) => {
                let Some(held) = self.values.get_mut(&id).filter(|held| held.active) else {
                    return;
                };
                held.active = false;
                if let Some(value) = held.value.filter(|_| held.changed) {
                    self.enqueue(vec![(id, value)]);
                }
            }
            Edit::Dirty => self.dirty = true,
            Edit::Preset(mut params) => {
                params.retain(|(id, value)| {
                    if !value.is_finite()
                        || (self.values.len() >= MAX_EVENTS && !self.values.contains_key(id))
                    {
                        return false;
                    }
                    let held = self.values.entry(*id).or_default();
                    if held.value == Some(*value) {
                        return false;
                    }
                    *held = Held {
                        value: Some(*value),
                        previous: held.previous,
                        ..Held::default()
                    };
                    true
                });
                self.dirty = true;
                if !params.is_empty() {
                    self.enqueue(params);
                }
            }
            _ => {}
        }
    }

    fn enqueue(&mut self, params: Vec<(u32, f64)>) {
        if self.applied.len() < MAX_COMMITS {
            self.applied.push_back(params);
        } else if let Some(last) = self.applied.back_mut() {
            for (id, value) in params {
                if let Some((_, current)) = last.iter_mut().find(|(row, _)| *row == id) {
                    *current = value;
                } else if last.len() < MAX_EVENTS {
                    last.push((id, value));
                }
            }
        }
    }

    pub(crate) fn with_values(&mut self, values: &[ParamEvent], buffer: &mut Vec<ParamEvent>) {
        buffer.clear();
        buffer.extend_from_slice(values);
        self.values.retain(|&id, held| {
            let mut found = false;
            for event in buffer.iter_mut().filter(|event| event.id == id) {
                found = true;
                let base = event.value;
                if let Some(value) = held.value {
                    if !held.active
                        && (base == value || held.previous.is_some_and(|previous| previous != base))
                    {
                        return false;
                    }
                    event.value = value;
                }
                held.previous = Some(base);
            }
            if !found {
                if let Some(value) = held.value {
                    buffer.push(ParamEvent { time: 0, id, value });
                }
            }
            true
        });
    }

    pub(crate) fn take(&mut self, closed: bool) -> (Vec<Vec<(u32, f64)>>, bool) {
        if closed {
            let unfinished: Vec<_> = self
                .values
                .iter()
                .filter(|(_, held)| held.active)
                .map(|(&id, _)| id)
                .collect();
            for id in unfinished {
                self.update(Edit::End(id));
            }
        }
        let dirty = if self.values.values().any(|value| value.active) {
            false
        } else {
            std::mem::take(&mut self.dirty)
        };
        (self.applied.drain(..).collect(), dirty)
    }
}
