use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lumit_core::fx::registry::Pressed;
use lumit_core::model::{EffectInstance, EffectParam};
use parking_lot::{Condvar, Mutex};
use uuid::Uuid;

use super::OfxEffectDef;
use crate::instance::ParamSnapshot;

const PATIENCE: Duration = Duration::from_millis(100);
const ONE_EDIT: Duration = Duration::from_millis(250);
const LANDING_TRIES: u32 = 50;
const LANDING_STEP: Duration = Duration::from_millis(20);

pub struct Late {
    pub instance: Uuid,
    pub before: Option<Vec<EffectParam>>,
    pub after: Vec<EffectParam>,
    pub answer: Pressed,
}

pub enum Landing {
    Kept,
    NotYet,
    Gone,
}

pub type Land = fn(&Late) -> Landing;

thread_local! {
    static LANDS: Cell<Option<Land>> = const { Cell::new(None) };
}

pub fn in_background<T>(land: Land, edit: impl FnOnce() -> T) -> T {
    let held = LANDS.replace(Some(land));
    let out = edit();
    LANDS.set(held);
    out
}

enum State {
    Waiting,
    Answered(Option<Pressed>),
    Late,
}

struct Reply {
    state: Mutex<State>,
    told: Condvar,
}

impl Reply {
    fn give(&self, answer: Option<Pressed>) -> Option<Pressed> {
        let mut state = self.state.lock();
        match *state {
            State::Waiting => {
                *state = State::Answered(answer);
                self.told.notify_all();
                None
            }
            State::Late => answer,
            State::Answered(_) => None,
        }
    }

    fn wait(&self, patience: Duration) -> Option<Pressed> {
        let until = Instant::now() + patience;
        let mut state = self.state.lock();
        while matches!(*state, State::Waiting) {
            if self.told.wait_until(&mut state, until).timed_out() {
                break;
            }
        }
        match std::mem::replace(&mut *state, State::Late) {
            State::Answered(answer) => answer,
            State::Waiting | State::Late => None,
        }
    }
}

struct Job {
    made_with: ParamSnapshot,
    handed: ParamSnapshot,
    before: Option<Vec<EffectParam>>,
    after: EffectInstance,
    land: Land,
    reply: Arc<Reply>,
}

struct Waited {
    until: Instant,
    spent: Duration,
    on: Vec<Uuid>,
}

static WAITED: Mutex<Option<Waited>> = Mutex::new(None);

fn wait_in_turn(reply: &Reply, effect: Uuid) -> Option<Pressed> {
    let (spent, mut on) = WAITED
        .lock()
        .take()
        .filter(|last| last.until.elapsed() < ONE_EDIT && !last.on.contains(&effect))
        .map_or_else(Default::default, |last| (last.spent, last.on));
    let from = Instant::now();
    let answer = reply.wait(PATIENCE.saturating_sub(spent));
    on.push(effect);
    *WAITED.lock() = Some(Waited {
        until: Instant::now(),
        spent: spent + from.elapsed(),
        on,
    });
    answer
}

static ASKING: Mutex<BTreeMap<Uuid, Option<Job>>> = Mutex::new(BTreeMap::new());

pub(super) fn settle(
    def: &OfxEffectDef,
    made_with: ParamSnapshot,
    handed: ParamSnapshot,
    before: Option<&EffectInstance>,
    after: &EffectInstance,
) -> Option<Pressed> {
    let Some(land) = LANDS.get() else {
        return def.answer(&made_with, &handed, after);
    };
    let reply = Arc::new(Reply {
        state: Mutex::new(State::Waiting),
        told: Condvar::new(),
    });
    let job = Job {
        made_with,
        handed,
        before: before.map(|inst| inst.params.clone()),
        after: after.clone(),
        land,
        reply: Arc::clone(&reply),
    };
    let mut asking = ASKING.lock();
    let busy = match asking.get_mut(&after.id) {
        Some(slot) => {
            if let Some(old) = slot.replace(job) {
                old.reply.give(None);
            }
            true
        }
        None => {
            asking.insert(after.id, Some(job));
            false
        }
    };
    drop(asking);
    if busy {
        return reply.wait(Duration::ZERO);
    }
    let (worker, id) = (def.clone(), after.id);
    let spawned = std::thread::Builder::new()
        .name("plugin settle".to_owned())
        .spawn(move || ask(&worker, id));
    if spawned.is_err() {
        let job = ASKING.lock().remove(&after.id).flatten()?;
        return def.answer(&job.made_with, &job.handed, &job.after);
    }
    wait_in_turn(&reply, after.id)
}

fn ask(def: &OfxEffectDef, id: Uuid) {
    loop {
        let job = {
            let mut asking = ASKING.lock();
            match asking.get_mut(&id).and_then(Option::take) {
                Some(job) => job,
                None => {
                    asking.remove(&id);
                    return;
                }
            }
        };
        let answer = def.answer(&job.made_with, &job.handed, &job.after);
        if let Some(answer) = job.reply.give(answer) {
            land(&job, answer);
        }
    }
}

fn land(job: &Job, answer: Pressed) {
    let late = Late {
        instance: job.after.id,
        before: job.before.clone(),
        after: job.after.params.clone(),
        answer,
    };
    for _ in 0..LANDING_TRIES {
        if !matches!((job.land)(&late), Landing::NotYet) {
            return;
        }
        let newer = ASKING
            .lock()
            .get(&late.instance)
            .is_some_and(Option::is_some);
        if newer {
            return;
        }
        std::thread::sleep(LANDING_STEP);
    }
}
