use lumit_eval::epoch::EpochToken;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use web_time::{Duration, Instant};

const QUIET: Duration = Duration::from_millis(100);
const LONG_FLOOR: Duration = Duration::from_millis(250);
const LONG_TIMES: u32 = 3;
const FIRST: Duration = Duration::from_millis(50);

#[derive(Default)]
pub(crate) struct Lanes(Vec<(u32, Last)>);

#[derive(Clone, Copy)]
struct Last {
    ended: Instant,
    stopped: bool,
    cost: Option<Duration>,
}

pub(crate) struct Turn {
    lane: u32,
    started: Instant,
    stopped: Rc<Cell<bool>>,
    _scope: lumit_render::cancel::Scope,
}

impl Lanes {
    pub(crate) fn begin(
        held: &Mutex<Lanes>,
        lane: u32,
        watch: Vec<EpochToken>,
        at_once: Vec<EpochToken>,
    ) -> Turn {
        let started = Instant::now();
        let grace = held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .grace(lane, started);
        let stopped = Rc::new(Cell::new(false));
        let seen = stopped.clone();
        let scope = lumit_render::cancel::Scope::when(Box::new(move || {
            let due = at_once.iter().any(EpochToken::cancelled)
                || (watch.iter().any(EpochToken::cancelled)
                    && grace.is_some_and(|g| started.elapsed() >= g));
            if due {
                seen.set(true);
            }
            due
        }));
        Turn {
            lane,
            started,
            stopped,
            _scope: scope,
        }
    }

    pub(crate) fn end(held: &Mutex<Lanes>, turn: Turn) {
        let ended = Instant::now();
        let stopped = turn.stopped.get();
        let mut lanes = held.lock().unwrap_or_else(PoisonError::into_inner);
        let cost = (!stopped).then(|| ended.duration_since(turn.started));
        match lanes.0.iter_mut().find(|(l, _)| *l == turn.lane) {
            Some((_, last)) => {
                *last = Last {
                    ended,
                    stopped,
                    cost: cost.or(last.cost),
                }
            }
            None => lanes.0.push((
                turn.lane,
                Last {
                    ended,
                    stopped,
                    cost,
                },
            )),
        }
    }

    fn grace(&self, lane: u32, now: Instant) -> Option<Duration> {
        match self.0.iter().find(|(l, _)| *l == lane) {
            Some((_, last)) if now.duration_since(last.ended) < QUIET => {
                if last.stopped {
                    None
                } else {
                    Some(
                        last.cost
                            .map_or(LONG_FLOOR, |c| (c * LONG_TIMES).max(LONG_FLOOR)),
                    )
                }
            }
            _ => Some(FIRST),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumit_eval::epoch::Epoch;

    #[test]
    fn a_lane_is_never_stopped_twice_running() {
        let lanes = Mutex::new(Lanes::default());
        let epoch = Epoch::new();
        let mut before = false;
        for _ in 0..20 {
            let turn = Lanes::begin(&lanes, 0, vec![epoch.token()], Vec::new());
            epoch.bump();
            let stopped = lumit_render::cancel::requested();
            assert!(!(before && stopped));
            before = stopped;
            Lanes::end(&lanes, turn);
        }
        let turn = Lanes::begin(&lanes, 1, vec![epoch.token()], Vec::new());
        epoch.bump();
        assert!(!lumit_render::cancel::requested());
        std::thread::sleep(FIRST);
        assert!(lumit_render::cancel::requested());
        Lanes::end(&lanes, turn);
    }
}
