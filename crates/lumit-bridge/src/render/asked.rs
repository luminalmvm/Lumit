use crate::api::state::lookup;
use lumit_core::model::Document;
use std::cell::RefCell;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

#[derive(Clone)]
pub(crate) struct Asked(Arc<dyn Fn() -> bool + Send + Sync>);

thread_local!(static ASKED: RefCell<Option<Asked>> = const { RefCell::new(None) });

impl Asked {
    pub(crate) fn by(project: Uuid) -> Self {
        Self::until(project, || false)
    }

    pub(crate) fn until(project: Uuid, stop: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(move || {
            stop() || lookup::project(project).is_err()
        }))
    }

    pub(crate) fn now() -> Option<Self> {
        ASKED.with_borrow(Clone::clone)
    }

    pub(crate) fn unwanted(&self) -> bool {
        (self.0)()
    }

    pub(crate) fn during<T>(&self, work: impl FnOnce() -> T) -> T {
        struct Back(Option<Asked>);
        impl Drop for Back {
            fn drop(&mut self) {
                ASKED.set(self.0.take());
            }
        }
        let _back = Back(ASKED.replace(Some(self.clone())));
        work()
    }
}

pub(crate) type Picture = Option<(u32, u32, Vec<u8>)>;

struct Drawing {
    doc: Arc<Document>,
    of: (Uuid, u64, u32),
    state: Mutex<(Vec<u32>, Option<Picture>)>,
    landed: Condvar,
}

struct Now {
    drawing: Vec<Arc<Drawing>>,
    left: Vec<u32>,
}

const MOST_LEFT: usize = 64;

static NOW: Mutex<Now> = Mutex::new(Now {
    drawing: Vec::new(),
    left: Vec::new(),
});

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn once(
    project: Uuid,
    doc: &Arc<Document>,
    of: (Uuid, u64, u32),
    ticket: u32,
    draw: impl FnOnce() -> Picture,
) -> Picture {
    let (drawing, joined) = {
        let mut now = held(&NOW);
        if let Some(at) = now.left.iter().position(|left| *left == ticket) {
            now.left.remove(at);
            return None;
        }
        let same = |d: &&Arc<Drawing>| Arc::ptr_eq(&d.doc, doc) && d.of == of;
        match now.drawing.iter().find(same).map(Arc::clone) {
            Some(drawing) => {
                held(&drawing.state).0.push(ticket);
                (drawing, true)
            }
            None => {
                let drawing = Arc::new(Drawing {
                    doc: Arc::clone(doc),
                    of,
                    state: Mutex::new((vec![ticket], None)),
                    landed: Condvar::new(),
                });
                now.drawing.push(Arc::clone(&drawing));
                (drawing, false)
            }
        }
    };
    if joined {
        return crate::workers::aside(|| {
            let waiting = |state: &mut (Vec<u32>, Option<Picture>)| {
                state.1.is_none() && state.0.contains(&ticket)
            };
            let state = drawing.landed.wait_while(held(&drawing.state), waiting);
            state.unwrap_or_else(PoisonError::into_inner).1.clone()?
        });
    }
    struct Landing(Arc<Drawing>);
    impl Drop for Landing {
        fn drop(&mut self) {
            held(&NOW).drawing.retain(|d| !Arc::ptr_eq(d, &self.0));
            held(&self.0.state).1.get_or_insert(None);
            self.0.landed.notify_all();
        }
    }
    let landing = Landing(Arc::clone(&drawing));
    let made = Asked::until(project, move || held(&drawing.state).0.is_empty()).during(draw);
    held(&landing.0.state).1 = Some(made.clone());
    made
}

pub(crate) fn let_go(ticket: u32) {
    let mut now = held(&NOW);
    let Some(at) = (now.drawing.iter()).position(|d| held(&d.state).0.contains(&ticket)) else {
        if now.left.len() >= MOST_LEFT {
            now.left.remove(0);
        }
        now.left.push(ticket);
        return;
    };
    let drawing = Arc::clone(&now.drawing[at]);
    let mut state = held(&drawing.state);
    state.0.retain(|asking| *asking != ticket);
    if state.0.is_empty() {
        now.drawing.remove(at);
    }
    drawing.landed.notify_all();
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::api::state::LumitBridgeState;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    fn open() -> (Uuid, Arc<lookup::State>) {
        let made = LumitBridgeState::new_project(None).unwrap();
        let state = lookup::project(made.id).unwrap();
        let id = Uuid::now_v7();
        lookup::attach(id, &state, false).unwrap();
        (id, state)
    }

    fn soon(what: &str, done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn asking(of: (Uuid, u64, u32)) -> usize {
        let now = held(&NOW);
        let found = now.drawing.iter().find(|d| d.of == of);
        found.map_or(0, |d| held(&d.state).0.len())
    }

    #[test]
    fn a_picture_nobody_wants_any_more_leaves_the_queue() {
        let (project, _state) = open();
        let gone = Arc::new(AtomicBool::new(false));
        let busy = super::super::Acquired::take(None);
        assert!(busy.is_some());
        let wait = |asked: Asked| {
            std::thread::spawn(move || {
                asked.during(|| crate::render::with_ready(|_| panic!("the renderer is busy")))
            })
        };
        let stop = Arc::clone(&gone);
        let left = wait(Asked::until(project, move || stop.load(Ordering::Relaxed)));
        let closed = wait(Asked::by(project));
        std::thread::sleep(Duration::from_millis(150));
        assert!(!left.is_finished() && !closed.is_finished());
        gone.store(true, Ordering::Relaxed);
        soon("its page has gone", || left.is_finished());
        assert!(!closed.is_finished());
        lookup::detach(project);
        soon("its project has gone", || closed.is_finished());
        assert!(left.join().unwrap().is_none() && closed.join().unwrap().is_none());
    }

    #[test]
    fn one_drawing_answers_everyone_who_asks_for_the_same_picture() {
        let (project, _state) = open();
        let doc = Arc::new(Document::new());
        let of = (Uuid::now_v7(), 4, 64);
        let (drawn, go) = (AtomicU32::new(0), AtomicBool::new(false));
        let draw = || {
            drawn.fetch_add(1, Ordering::Relaxed);
            soon("told to land", || go.load(Ordering::Relaxed));
            Some((1, 1, vec![7; 4]))
        };
        std::thread::scope(|scope| {
            let ask = |ticket| {
                let doc = &doc;
                scope.spawn(move || once(project, doc, of, ticket, draw))
            };
            let first = ask(900_001);
            soon("the first asks", || asking(of) == 1);
            let (second, third) = (ask(900_002), ask(900_003));
            soon("all three ask", || asking(of) == 3);
            let_go(900_002);
            soon("the second leaves at once", || second.is_finished());
            assert_eq!(second.join().unwrap(), None);
            go.store(true, Ordering::Relaxed);
            let made = Some((1, 1, vec![7; 4]));
            assert_eq!(first.join().unwrap(), made);
            assert_eq!(third.join().unwrap(), made);
        });
        assert_eq!((drawn.into_inner(), asking(of)), (1, 0));
    }

    #[test]
    fn a_drawing_stops_once_everyone_who_asked_has_left() {
        let (project, _state) = open();
        let doc = Arc::new(Document::new());
        let of = (Uuid::now_v7(), 9, 64);
        let draw = || {
            let asked = Asked::now().unwrap();
            soon("it stops", || asked.unwanted());
            None
        };
        std::thread::scope(|scope| {
            let old = scope.spawn(|| once(project, &doc, of, 900_011, draw));
            soon("it is asked for", || asking(of) == 1);
            let_go(900_011);
            let again = once(project, &doc, of, 900_012, || Some((1, 1, vec![1; 4])));
            assert_eq!(again, Some((1, 1, vec![1; 4])), "asked for afresh");
            assert_eq!(old.join().unwrap(), None);
        });
        let_go(900_013);
        let early = once(project, &doc, of, 900_013, || panic!("already left"));
        assert_eq!(early, None);
        assert!(Asked::now().is_none());
    }
}
