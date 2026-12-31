#[cfg(not(target_family = "wasm"))]
use std::{
    cell::Cell,
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};

#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
struct Line {
    jobs: VecDeque<Box<dyn FnOnce() + Send>>,
    idle: usize,
    places: usize,
}

#[cfg(not(target_family = "wasm"))]
struct Shared {
    line: Mutex<Line>,
    more: Condvar,
    most: usize,
}

#[cfg(not(target_family = "wasm"))]
pub struct Workers(Arc<Shared>);

#[cfg(not(target_family = "wasm"))]
thread_local!(static HERE: Cell<Option<Arc<Shared>>> = const { Cell::new(None) });

#[cfg(not(target_family = "wasm"))]
impl Workers {
    pub(crate) fn new(most: usize) -> Self {
        Self(Arc::new(Shared {
            line: Mutex::default(),
            more: Condvar::new(),
            most: most.max(1),
        }))
    }
}

#[cfg(not(target_family = "wasm"))]
impl Default for Workers {
    fn default() -> Self {
        Self::new(std::thread::available_parallelism().map_or(4, Into::into))
    }
}

#[cfg(not(target_family = "wasm"))]
impl flutter_rust_bridge::for_generated::BaseThreadPool for Workers {
    fn execute<F: FnOnce() + Send + 'static>(&self, job: F) {
        let mut line = self.0.line();
        line.jobs.push_back(Box::new(job));
        self.0.hire(line);
    }
}

#[cfg(not(target_family = "wasm"))]
impl Shared {
    fn line(&self) -> MutexGuard<'_, Line> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hire(self: &Arc<Self>, mut line: MutexGuard<'_, Line>) {
        if line.jobs.len() <= line.idle {
            self.more.notify_one();
        } else if line.places < self.most {
            line.places += 1;
            let shared = Arc::clone(self);
            let thread = std::thread::Builder::new().name("lumit-call".into());
            if thread.spawn(move || shared.work()).is_err() {
                line.places -= 1;
            }
        }
    }

    fn next(&self) -> Option<Box<dyn FnOnce() + Send>> {
        let mut line = self.line();
        loop {
            if line.places > self.most {
                line.places -= 1;
                if !line.jobs.is_empty() {
                    self.more.notify_one();
                }
                return None;
            }
            if let Some(job) = line.jobs.pop_front() {
                return Some(job);
            }
            line.idle += 1;
            line = self.more.wait(line).unwrap_or_else(PoisonError::into_inner);
            line.idle -= 1;
        }
    }

    fn work(self: Arc<Self>) {
        while let Some(job) = self.next() {
            HERE.set(Some(Arc::clone(&self)));
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        }
    }
}

pub(crate) fn aside<T>(work: impl FnOnce() -> T) -> T {
    #[cfg(not(target_family = "wasm"))]
    let _back = {
        struct Back(Option<Arc<Shared>>);
        impl Drop for Back {
            fn drop(&mut self) {
                if let Some(shared) = self.0.take() {
                    shared.line().places += 1;
                    HERE.set(Some(shared));
                }
            }
        }
        let shared = HERE.take();
        if let Some(shared) = &shared {
            let mut line = shared.line();
            line.places -= 1;
            if !line.jobs.is_empty() {
                shared.hire(line);
            }
        }
        Back(shared)
    };
    work()
}

#[cfg(all(feature = "media", not(target_family = "wasm")))]
pub(crate) struct Turns {
    out: Mutex<usize>,
    back: Condvar,
    most: usize,
}

#[cfg(all(feature = "media", not(target_family = "wasm")))]
pub(crate) struct Turn<'a>(&'a Turns);

#[cfg(all(feature = "media", not(target_family = "wasm")))]
impl Turns {
    pub(crate) const fn new(most: usize) -> Self {
        Self {
            out: Mutex::new(0),
            back: Condvar::new(),
            most,
        }
    }

    pub(crate) fn out(&self) -> MutexGuard<'_, usize> {
        self.out.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn take(&self) -> Turn<'_> {
        let mut out = self.out();
        if *out >= self.most {
            drop(out);
            out = aside(|| {
                let full = |out: &mut usize| *out >= self.most;
                let free = self.back.wait_while(self.out(), full);
                free.unwrap_or_else(PoisonError::into_inner)
            });
        }
        *out += 1;
        Turn(self)
    }
}

#[cfg(all(feature = "media", not(target_family = "wasm")))]
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.out() -= 1;
        self.0.back.notify_one();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use flutter_rust_bridge::for_generated::BaseThreadPool;
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    #[test]
    fn a_call_runs_while_every_worker_waits_for_a_picture() {
        let workers = Workers::new(2);
        let (say, said) = channel();
        let mut waiting = Vec::new();
        for n in 0..6 {
            let (go, gone) = channel::<()>();
            let say = say.clone();
            workers.execute(move || {
                aside(|| {
                    say.send(10 + n).unwrap();
                    let _ = gone.recv();
                });
                say.send(n).unwrap();
            });
            waiting.push(go);
        }
        let wait = Duration::from_secs(20);
        for _ in 0..6 {
            assert!(said.recv_timeout(wait).unwrap() >= 10);
        }
        workers.execute({
            let say = say.clone();
            move || say.send(99).unwrap()
        });
        assert_eq!(said.recv_timeout(wait), Ok(99));
        drop(waiting);
        let mut back: Vec<i32> = (0..6).map(|_| said.recv_timeout(wait).unwrap()).collect();
        back.sort_unstable();
        assert_eq!(back, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn only_so_many_calls_run_at_once_and_a_panic_costs_none_of_them() {
        let workers = Workers::new(2);
        for _ in 0..4 {
            workers.execute(|| panic!("a call that ends early"));
        }
        let (say, said) = channel();
        let mut held = Vec::new();
        for n in 0..3 {
            let (go, gone) = channel::<()>();
            let say = say.clone();
            workers.execute(move || {
                say.send(n).unwrap();
                let _ = gone.recv();
            });
            held.push(go);
        }
        let wait = Duration::from_secs(20);
        said.recv_timeout(wait).unwrap();
        said.recv_timeout(wait).unwrap();
        let third = said.recv_timeout(Duration::from_millis(200));
        assert_eq!(third, Err(RecvTimeoutError::Timeout));
        drop(held);
        assert_eq!(said.recv_timeout(wait), Ok(2));
    }
}
