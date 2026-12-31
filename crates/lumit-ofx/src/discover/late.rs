use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use lumit_core::fx::registry::EffectDef;

use super::{
    cache::{Cache, LATE_CARD_WAIT},
    renote_paths, scan_through_broker, skip_line, KnownEmpty, ScanOptions, ScanOutcome, SCAN_FRAME,
    SET_ASIDE_LINE,
};
use crate::ipc::broker::{launch::Probe, Broker, BrokerConfig, BrokerError};

const TRIES_AT_ONCE: usize = 4;
const STUCK_IN_A_ROW: usize = 4;
pub(super) const HELD_AT_MOST: usize = 8;

type Stamp = Option<(u64, u128)>;
type Described = Option<Result<Broker, BrokerError>>;

pub(super) struct Waiting {
    pub(super) binary: PathBuf,
    pub(super) before: Stamp,
    pub(super) vendor: PathBuf,
    pub(super) probe: Option<Probe>,
    pub(super) slow: bool,
}

#[derive(Default)]
pub struct Late {
    pub(super) waiting: Vec<Waiting>,
    pub(super) cache: Option<Cache>,
    pub(super) known: Option<(KnownEmpty, bool)>,
    pub(super) file: Option<PathBuf>,
    pub(super) options: Option<ScanOptions>,
    pub(super) turn: u64,
}

static TURN: AtomicU64 = AtomicU64::new(0);

pub(super) fn next_turn() -> u64 {
    TURN.fetch_add(1, Ordering::Relaxed) + 1
}

pub(super) fn vendor_of(binary: &Path, roots: &[PathBuf]) -> PathBuf {
    let root = roots
        .iter()
        .filter(|root| binary.starts_with(root))
        .max_by_key(|root| root.components().count());
    root.and_then(|root| {
        let first = binary.strip_prefix(root).ok()?.components().next()?;
        Some(root.join(first))
    })
    .unwrap_or_else(|| binary.to_path_buf())
}

struct Heard {
    at: usize,
    tried: bool,
    connected: bool,
    described: Described,
}

#[derive(Default)]
struct Vendor {
    stuck: usize,
    answers: bool,
}

impl Late {
    #[must_use]
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub fn finish(
        mut self,
        register: &mut dyn FnMut(&'static dyn EffectDef) -> bool,
        bundle: &mut dyn FnMut(&Path, usize, usize),
    ) -> ScanOutcome {
        let mut outcome = ScanOutcome::default();
        let Some(options) = self.options.take() else {
            return outcome;
        };
        if self
            .cache
            .as_mut()
            .is_some_and(|cache| !cache.settle(LATE_CARD_WAIT))
        {
            super::follow_gpu_setting();
        }
        let (tx, rx) = mpsc::channel();
        let mut vendors: BTreeMap<PathBuf, Vendor> = BTreeMap::new();
        let mut queue: VecDeque<usize> = VecDeque::new();
        let mut silent: BTreeSet<usize> = BTreeSet::new();
        let (mut trying, mut held, mut done) = (0, 0, 0);
        for (at, waiting) in self.waiting.iter_mut().enumerate() {
            if let Some(probe) = waiting.probe.take() {
                let deadline = options.deadline;
                let hear = move || (probe.wait(deadline, None), probe.connected());
                listen(&tx, at, false, hear);
                held += 1;
            } else {
                queue.push_back(at);
            }
        }
        queue
            .make_contiguous()
            .sort_by_key(|at| self.waiting[*at].slow);
        loop {
            while trying < TRIES_AT_ONCE {
                let next = queue.iter().position(|at| {
                    let vendor = vendors.get(&self.waiting[*at].vendor);
                    vendor.is_none_or(|vendor| vendor.stuck < STUCK_IN_A_ROW)
                });
                let Some(at) = next.and_then(|next| queue.remove(next)) else {
                    break;
                };
                let waiting = &self.waiting[at];
                let answers = vendors.get(&waiting.vendor).is_some_and(|v| v.answers);
                let idle = (!answers).then_some(options.idle);
                let (config, deadline) = (
                    BrokerConfig::new(&waiting.binary, SCAN_FRAME),
                    options.deadline,
                );
                listen(&tx, at, true, move || match Probe::start(config) {
                    Ok(probe) => (probe.wait(deadline, idle), probe.connected()),
                    Err(error) => (Some(Err(error)), false),
                });
                trying += 1;
            }
            if trying == 0 {
                self.keep();
            }
            if trying + held == 0 {
                break;
            }
            let heard: Heard = match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(heard) => heard,
                Err(_) if TURN.load(Ordering::Relaxed) != self.turn => break,
                Err(_) => continue,
            };
            if heard.tried {
                trying -= 1;
            } else {
                held -= 1;
            }
            let Waiting {
                binary,
                before,
                vendor,
                ..
            } = &self.waiting[heard.at];
            let vendor = vendors.entry(vendor.clone()).or_default();
            if let Some((list, changed)) = &mut self.known {
                *changed |= heard.connected && list.connected(binary);
            }
            match heard.described {
                Some(Ok(broker)) => {
                    if !vendor.answers {
                        vendor.answers = true;
                        let same =
                            |at: &usize| self.waiting[*at].vendor == self.waiting[heard.at].vendor;
                        queue.extend(silent.iter().filter(|at| same(at)));
                        silent.retain(|at| !same(at));
                    }
                    vendor.stuck = 0;
                    bundle(binary, done, self.waiting.len());
                    done += 1;
                    if let Some(cache) = &mut self.cache {
                        cache.record(binary, &broker, *before);
                    }
                    if let Some((list, changed)) = &mut self.known {
                        *changed |= list.answered(binary);
                    }
                    let known = &mut self.known;
                    scan_through_broker(binary, broker, &options, register, &mut outcome, known);
                }
                failed => {
                    if let Some(Err(error)) = &failed {
                        let line = skip_line(binary, &error.to_string());
                        outcome.skipped.push(line);
                    } else {
                        silent.insert(heard.at);
                    }
                    if matches!(failed, None | Some(Err(BrokerError::NoHandshake))) {
                        vendor.stuck += 1;
                        if let Some((list, changed)) = &mut self.known {
                            *changed |= (heard.connected || !options.again)
                                && list.set_aside(binary, *before, heard.connected);
                        }
                    }
                }
            }
        }
        for at in queue.into_iter().chain(silent) {
            let line = skip_line(&self.waiting[at].binary, SET_ASIDE_LINE);
            outcome.skipped.push(line);
            outcome.late += 1;
            outcome.newly_silent |= vendor_is_new(&self.waiting, at);
        }
        self.keep();
        renote_paths();
        outcome
    }

    pub(super) fn keep(&mut self) {
        if let Some(cache) = &mut self.cache {
            cache.save();
        }
        if let (Some(file), Some((list, changed))) = (&self.file, &mut self.known) {
            if std::mem::take(changed) {
                list.save(file);
            }
        }
    }
}

fn vendor_is_new(waiting: &[Waiting], at: usize) -> bool {
    let vendor = &waiting[at].vendor;
    !waiting.iter().any(|w| w.slow && w.vendor == *vendor)
}

fn listen(
    tx: &mpsc::Sender<Heard>,
    at: usize,
    tried: bool,
    hear: impl FnOnce() -> (Described, bool) + Send + 'static,
) {
    let answer = tx.clone();
    let spawned = std::thread::Builder::new()
        .name("ofx-late".to_owned())
        .spawn(move || {
            let (described, connected) = hear();
            let _ = answer.send(Heard {
                at,
                tried,
                connected,
                described,
            });
        });
    if let Err(error) = spawned {
        let _ = tx.send(Heard {
            at,
            tried,
            connected: false,
            described: Some(Err(BrokerError::Spawn(error))),
        });
    }
}
