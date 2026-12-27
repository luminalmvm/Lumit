use crate::ipc::proto::{EditorGesture, EditorPoint};
use crate::process::ParamEvent;
use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

pub(crate) const MAX_EVENTS: usize = 1024;
const MAX_COMMITS: usize = 64;

pub(crate) enum Edit {
    Begin(u32),
    Value(u32, f64, Instant),
    End(u32),
    Dirty,
    ReadValues(Instant),
    Interrupted,
    Preset(Vec<(u32, f64)>, Instant),
}

#[derive(Default)]
pub(crate) struct EditorEvents {
    events: Vec<Edit>,
    interrupted: bool,
}

impl EditorEvents {
    pub(crate) fn prepare(&mut self) {
        self.events
            .reserve(MAX_EVENTS.saturating_sub(self.events.len()));
    }

    pub(crate) fn push(&mut self, edit: Edit) -> bool {
        if self.events.len() == MAX_EVENTS {
            let mut keep = false;
            self.events.dedup_by(|next, prev| {
                if matches!((&*next, &*prev), (Edit::Value(a, ..), Edit::Value(b, ..)) if a == b) {
                    keep = !keep;
                    if !keep {
                        std::mem::swap(prev, next);
                        return true;
                    }
                } else {
                    keep = false;
                }
                false
            });
        }
        if self.events.len() == MAX_EVENTS {
            self.interrupted = true;
            return false;
        }
        self.events.push(edit);
        true
    }

    pub(crate) fn interrupted(&self) -> bool {
        self.interrupted
    }

    pub(crate) fn drain(&mut self) -> impl Iterator<Item = Edit> + '_ {
        let interrupted = std::mem::take(&mut self.interrupted);
        self.events
            .drain(..)
            .chain(interrupted.then_some(Edit::Interrupted))
    }
}

#[derive(Default)]
pub(crate) struct Gestures {
    values: BTreeMap<u32, Held>,
    applied: VecDeque<Gesture>,
    serial: u64,
    dirty: bool,
}

#[derive(Default)]
struct Held {
    value: Option<f64>,
    serial: u64,
    active: bool,
    drag: Vec<Point>,
}

pub(crate) struct Point {
    pub param: u32,
    pub value: f64,
    time: Instant,
}

pub(crate) struct Gesture {
    serial: u64,
    pub points: Vec<Point>,
}

impl Gesture {
    pub fn report(self, now: Instant) -> EditorGesture {
        EditorGesture {
            serial: self.serial,
            points: self
                .points
                .into_iter()
                .map(|point| EditorPoint {
                    param: point.param,
                    value: point.value,
                    age_ns: u64::try_from(now.saturating_duration_since(point.time).as_nanos())
                        .unwrap_or(u64::MAX),
                })
                .collect(),
        }
    }
}

impl Gestures {
    pub(crate) fn update(&mut self, edit: Edit) {
        match edit {
            Edit::Begin(id) => {
                if self.values.len() < MAX_EVENTS || self.values.contains_key(&id) {
                    self.values.entry(id).or_default().active = true;
                }
            }
            Edit::Value(id, value, time) if value.is_finite() => {
                if self.values.len() >= MAX_EVENTS && !self.values.contains_key(&id) {
                    return;
                }
                let held = self.values.entry(id).or_default();
                if held.value == Some(value) && (!held.active || !held.drag.is_empty()) {
                    return;
                }
                held.value = Some(value);
                let point = Point {
                    param: id,
                    value,
                    time,
                };
                if held.active {
                    if held.drag.len() >= MAX_EVENTS {
                        let mut keep = false;
                        held.drag.retain(|_| {
                            keep = !keep;
                            keep
                        });
                    }
                    held.drag.push(point);
                } else {
                    self.enqueue(vec![point]);
                }
            }
            Edit::End(id) => {
                let Some(held) = self.values.get_mut(&id).filter(|held| held.active) else {
                    return;
                };
                held.active = false;
                let drag = std::mem::take(&mut held.drag);
                if drag.is_empty() {
                    if held.value.is_none() {
                        self.values.remove(&id);
                    }
                } else {
                    self.enqueue(drag);
                }
            }
            Edit::Interrupted => self.finish_held(),
            Edit::Dirty => self.dirty = true,
            Edit::Preset(params, time) => {
                let mut points = Vec::new();
                for (id, value) in params {
                    if !value.is_finite()
                        || (self.values.len() >= MAX_EVENTS && !self.values.contains_key(&id))
                    {
                        continue;
                    }
                    let held = self.values.entry(id).or_default();
                    if held.active || held.value == Some(value) {
                        continue;
                    }
                    held.value = Some(value);
                    points.push(Point {
                        param: id,
                        value,
                        time,
                    });
                }
                self.dirty = true;
                if !points.is_empty() {
                    self.enqueue(points);
                }
            }
            _ => {}
        }
    }

    fn enqueue(&mut self, points: Vec<Point>) {
        self.serial = self.serial.saturating_add(1);
        for point in &points {
            if let Some(held) = self.values.get_mut(&point.param) {
                held.serial = self.serial;
            }
        }
        if self.applied.len() < MAX_COMMITS {
            self.applied.push_back(Gesture {
                serial: self.serial,
                points,
            });
        } else if let Some(last) = self.applied.back_mut() {
            last.serial = self.serial;
            let latest: BTreeMap<_, _> = last
                .points
                .drain(..)
                .chain(points)
                .map(|p| (p.param, p))
                .collect();
            last.points = latest.into_values().collect();
        }
    }

    pub(crate) fn accept(&mut self, through: u64) {
        self.values.retain(|_, held| {
            if held.serial > through || !held.drag.is_empty() {
                return true;
            }
            held.value = None;
            held.active
        });
    }

    pub(crate) fn with_values(&self, values: &[ParamEvent], buffer: &mut Vec<ParamEvent>) {
        buffer.clear();
        buffer.extend_from_slice(values);
        for (&id, held) in &self.values {
            let Some(value) = held.value else { continue };
            let mut found = false;
            for event in buffer.iter_mut().filter(|event| event.id == id) {
                found = true;
                event.value = value;
            }
            if !found {
                buffer.push(ParamEvent { time: 0, id, value });
            }
        }
    }

    pub(crate) fn pending(&self) -> bool {
        !self.applied.is_empty() || (self.dirty && !self.values.values().any(|value| value.active))
    }

    fn finish_held(&mut self) {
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

    pub(crate) fn take(&mut self, closed: bool) -> (Vec<Gesture>, bool) {
        if closed {
            self.finish_held();
        }
        let dirty =
            !self.values.values().any(|value| value.active) && std::mem::take(&mut self.dirty);
        (self.applied.drain(..).collect(), dirty)
    }
}
