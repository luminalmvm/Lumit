use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub(super) struct Baker<D> {
    pub(super) jobs: Sender<BakeJob<D>>,
    pub(super) done: Mutex<Receiver<(u64, Option<D>)>>,
}

pub(super) struct BakeJob<D> {
    pub(super) key: u64,
    pub(super) bake: Arc<dyn Fn() -> D + Send + Sync>,
}

impl<D: Send + 'static> Baker<D> {
    /// Start the bake thread, or answer `None` on a machine that will not give
    /// us one — where every miss then bakes inside the frame, which is what it
    /// did before this existed.
    pub(super) fn start(name: &str) -> Option<Baker<D>> {
        let (jobs, queue) = channel::<BakeJob<D>>();
        let (finished, done) = channel::<(u64, Option<D>)>();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || Self::run(&queue, &finished))
            .ok()
            .map(|_| Baker {
                jobs,
                done: Mutex::new(done),
            })
    }

    /// The bake loop. Ends when the sender is dropped — the engine going away.
    ///
    /// **Cancellation is by supersession, and it is exact** (docs/14 §6): a
    /// bake is named by a hash of the parameters that produced it, so a job
    /// whose key is not among those still queued behind it is a lens the user
    /// has already moved past. Dragging the f-stop slider queues a key a tick,
    /// and only the last of them is worth half a second of optics; the rest
    /// are dropped before they start.
    fn run(queue: &Receiver<BakeJob<D>>, finished: &Sender<(u64, Option<D>)>) {
        while let Ok(job) = queue.recv() {
            // Everything else already waiting, so the newest is known before
            // anything is baked.
            let mut pending: Vec<BakeJob<D>> = vec![job];
            while let Ok(next) = queue.try_recv() {
                pending.push(next);
            }
            // Only the last survives, and only if nothing else asked for it
            // in the meantime — the ones before it are keys nobody is looking
            // at any more.
            let Some(wanted) = pending.pop() else {
                continue;
            };
            for dropped in pending {
                // Answered with nothing: the engine takes the key off its
                // in-flight list, so a lens abandoned mid-drag does not leave
                // the frame permanently unnameable. If it turns out to be
                // wanted after all, the next frame that asks re-queues it.
                if finished.send((dropped.key, None)).is_err() {
                    return;
                }
            }
            let data = (wanted.bake)();
            if finished.send((wanted.key, Some(data))).is_err() {
                return;
            }
        }
    }
}
