use std::collections::{BTreeMap, VecDeque};
use std::num::NonZero;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use super::{describe_deadline, Broker, BrokerError, Fault, InstanceId, InstanceRecord};
use crate::describe::PluginDescriptor;
use crate::gpu::{GpuApi, GPU_ENV};
use crate::ipc::proto::{BrokerMessage, HostMessage};
use crate::ipc::shm::Ring;
use crate::ipc::spawn::{fresh_identifier, ring_path};

#[derive(Clone, Copy, Debug)]
pub struct Sharing {
    pub part: u32,
    pub worth: Duration,
    pub processes: usize,
}

impl Default for Sharing {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, NonZero::get);
        Self {
            part: 16,
            worth: Duration::from_secs(2),
            processes: (cores / 2).clamp(1, 6),
        }
    }
}

#[derive(Default)]
struct Part {
    plugins: Vec<PluginDescriptor>,
    refused: Vec<String>,
    paths: Vec<Option<GpuApi>>,
    left: u32,
}

impl Part {
    fn of(answer: BrokerMessage) -> Result<Self, BrokerError> {
        match answer {
            BrokerMessage::Described {
                plugins,
                refused,
                paths,
                left,
            } => Ok(Self {
                plugins,
                refused,
                paths,
                left,
            }),
            _ => Err(BrokerError::Unexpected(
                "something other than a description",
            )),
        }
    }
}

struct Parts {
    size: u32,
    count: usize,
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    waiting: VecDeque<u32>,
    done: BTreeMap<u32, Part>,
    lost: usize,
}

const PARTS_LOST_AT_MOST: usize = 4;

impl Parts {
    fn after(first: Part, size: u32) -> Self {
        let end = size.saturating_add(first.left);
        let waiting: VecDeque<u32> = (size..end).step_by(size as usize).collect();
        Self {
            size,
            count: waiting.len() + 1,
            state: Mutex::new(State {
                waiting,
                done: BTreeMap::from([(0, first)]),
                lost: 0,
            }),
            changed: Condvar::new(),
        }
    }

    fn take(&self) -> Option<u32> {
        self.state.lock().waiting.pop_front()
    }

    fn keep(&self, from: u32, part: Part) {
        self.state.lock().done.insert(from, part);
        self.changed.notify_all();
    }

    fn lose(&self, from: u32) {
        let mut state = self.state.lock();
        state.lost += 1;
        if state.lost > PARTS_LOST_AT_MOST {
            state.waiting.clear();
        } else {
            state.waiting.push_front(from);
        }
        self.changed.notify_all();
    }

    fn settled(&self, state: &State) -> bool {
        state.done.len() == self.count || state.lost > PARTS_LOST_AT_MOST
    }
}

impl Broker {
    pub fn describe(&mut self) -> Result<&[PluginDescriptor], BrokerError> {
        if self.disabled {
            return Err(BrokerError::Disabled);
        }
        let deadline = describe_deadline(&self.config.quirks);
        let sharing = self.config.sharing;
        let size = sharing.part.max(1);
        let ask = HostMessage::Describe {
            from: 0,
            most: size,
        };
        let mut asked = Instant::now();
        let mut answer = self.exchange(&ask, deadline, None);
        if matches!(answer, Err(Fault::Gone)) && self.begin().is_ok() {
            asked = Instant::now();
            answer = self.exchange(&ask, deadline, None);
        }
        let first = match answer {
            Ok(answer) => Part::of(answer)?,
            Err(fault) => {
                self.strike(true);
                return Err(self.fault_error(&fault));
            }
        };
        self.strikes = 0;
        let left = first.left;
        if left == 0 {
            self.adopt([first]);
            return Ok(&self.descriptors);
        }
        let waits = asked.elapsed().mul_f64(f64::from(left) / f64::from(size));
        let helpers = if self.asked || waits < sharing.worth {
            0
        } else {
            let parts = left.div_ceil(size) as usize;
            sharing.processes.min(parts).saturating_sub(1)
        };
        let parts = Arc::new(Parts::after(first, size));
        for _ in 0..helpers {
            self.help_with(&parts);
        }
        self.finish(&parts);
        let done = std::mem::take(&mut parts.state.lock().done);
        if done.len() == parts.count {
            self.adopt(done.into_values());
        } else {
            self.restart_after_fault()?;
        }
        Ok(&self.descriptors)
    }

    fn help_with(&self, parts: &Arc<Parts>) {
        let config = self.config.clone();
        let probe = self.probe_job.clone();
        let parts = Arc::clone(parts);
        let _ = std::thread::Builder::new()
            .name("ofx-describe-part".to_owned())
            .spawn(move || {
                let Ok(identifier) = fresh_identifier() else {
                    return;
                };
                let Ok(mut helper) = Self::idle(config, &identifier) else {
                    return;
                };
                helper.probe_job = probe;
                if helper.start(&identifier).is_ok() {
                    helper.describe_parts(&parts);
                }
                helper.kill();
            });
    }

    fn finish(&mut self, parts: &Parts) {
        loop {
            self.describe_parts(parts);
            let mut state = parts.state.lock();
            if self.link.is_none() {
                state.waiting.clear();
                return;
            }
            while !parts.settled(&state) && state.waiting.is_empty() {
                parts.changed.wait(&mut state);
            }
            if parts.settled(&state) {
                return;
            }
        }
    }

    fn describe_parts(&mut self, parts: &Parts) {
        let deadline = describe_deadline(&self.config.quirks);
        while let Some(from) = parts.take() {
            let ask = HostMessage::Describe {
                from,
                most: parts.size,
            };
            let part = self.exchange(&ask, deadline, None).ok().map(Part::of);
            if let Some(Ok(part)) = part {
                parts.keep(from, part);
            } else {
                parts.lose(from);
                if self.begin().is_err() {
                    return;
                }
            }
        }
    }

    fn begin(&mut self) -> Result<(), BrokerError> {
        self.kill();
        let (width, height) = self.ring_frame;
        self.ring = Ring::create(&ring_path(&fresh_identifier()?), width, height)?;
        self.next_slot = 0;
        self.start(&fresh_identifier()?).map(|_| ())
    }

    fn adopt(&mut self, parts: impl IntoIterator<Item = Part>) {
        let mut whole = Part::default();
        for part in parts {
            whole.plugins.extend(part.plugins);
            whole.refused.extend(part.refused);
            whole.paths.extend(part.paths);
        }
        self.descriptors = whole.plugins.into();
        self.refused = whole.refused;
        self.described_with.clone_from(&self.config.env);
        self.described_paths.clone_from(&whole.paths);
        self.note_paths(whole.paths);
    }

    fn on_the_cpu(&self) -> bool {
        let gpu = self.config.env.iter().rev().find(|(key, _)| key == GPU_ENV);
        gpu.is_some_and(|(_, value)| value == "0")
    }

    pub(super) fn respawn(&mut self) -> Result<(), BrokerError> {
        self.warm.clear();
        self.begin()?;

        let known = !self.descriptors.is_empty()
            && (self.on_the_cpu() || self.described_with == self.config.env);
        let same = if known {
            self.recall()
        } else {
            self.describe_again()
        };
        let Ok(same) = same else {
            self.kill();
            return Err(BrokerError::Unexpected("no description on restart"));
        };
        if !same {
            self.kill();
            self.disabled = true;
            crate::discover::forget(&self.config.bundle);
            return Err(BrokerError::Unexpected("a changed plugin list"));
        }
        self.make_again()
    }

    fn recall(&mut self) -> Result<bool, Fault> {
        let plugins = self
            .descriptors
            .iter()
            .map(|plugin| (plugin.identifier.clone(), plugin.version))
            .collect();
        let deadline = describe_deadline(&self.config.quirks);
        let answer = self.exchange(&HostMessage::Recall { plugins }, deadline, None)?;
        let BrokerMessage::Recalled { all } = answer else {
            return Err(Fault::Gone);
        };
        if all {
            let paths = if self.on_the_cpu() {
                vec![None; self.descriptors.len()]
            } else {
                self.described_paths.clone()
            };
            self.note_paths(paths);
        }
        Ok(all)
    }

    fn describe_again(&mut self) -> Result<bool, Fault> {
        let deadline = describe_deadline(&self.config.quirks);
        let ask = HostMessage::Describe {
            from: 0,
            most: u32::MAX,
        };
        let answer = self.exchange(&ask, deadline, None)?;
        let part = Part::of(answer).map_err(|_| Fault::Gone)?;
        let same = self.descriptors.is_empty()
            || (part.plugins.len() == self.descriptors.len()
                && part
                    .plugins
                    .iter()
                    .zip(self.descriptors.iter())
                    .all(|(a, b)| a.identifier == b.identifier && a.version == b.version));
        if same {
            self.adopt([part]);
        }
        Ok(same)
    }

    fn make_again(&mut self) -> Result<(), BrokerError> {
        let warm_up = self.warm_up_deadline();
        let records: Vec<(InstanceId, InstanceRecord)> = self
            .instances
            .iter()
            .map(|(id, record)| (*id, record.clone()))
            .collect();
        for (instance, record) in records {
            let answer = self.exchange(
                &HostMessage::CreateInstance {
                    instance,
                    plugin: record.plugin,
                    context: record.context,
                    params: record.params,
                },
                warm_up,
                None,
            );
            match answer {
                Ok(BrokerMessage::Created { path }) => self.note_path(instance, path),
                Ok(_) => {}
                Err(_) => {
                    self.kill();
                    return Err(BrokerError::Unexpected("no instance on restart"));
                }
            }
        }
        Ok(())
    }
}
