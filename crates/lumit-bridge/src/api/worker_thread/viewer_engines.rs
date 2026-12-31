use super::*;
use lumit_render::headless::engines::Engines;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

static DEVICES: Mutex<Pool> = Mutex::new(Pool {
    parked: None,
    out: Vec::new(),
    building: false,
    built_in: std::time::Duration::ZERO,
});
static READY: Condvar = Condvar::new();

#[frb(ignore)]
struct Pool {
    parked: Option<Engines>,
    out: Vec<Uuid>,
    building: bool,
    built_in: std::time::Duration,
}

fn devices() -> MutexGuard<'static, Pool> {
    DEVICES.lock().unwrap_or_else(PoisonError::into_inner)
}

#[frb(ignore)]
pub(super) struct Lease(pub(super) Uuid);

impl Drop for Lease {
    fn drop(&mut self) {
        devices().out.retain(|id| *id != self.0);
        READY.notify_all();
    }
}

#[frb(ignore)]
struct Building;

impl Drop for Building {
    fn drop(&mut self) {
        devices().building = false;
        READY.notify_all();
    }
}

fn build() -> Option<Engines> {
    let began = web_time::Instant::now();
    match Engines::warm() {
        Ok(set) => {
            devices().built_in = began.elapsed();
            Some(set)
        }
        Err(err) => {
            note!("Could not create the renderer, stopping the worker: {err}");
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| crate::faults::record(&format!("No renderer: {err}")));
            None
        }
    }
}

pub(super) fn park(set: Engines) {
    let old = devices().parked.replace(set);
    READY.notify_all();
    drop(old);
}

#[cfg(not(target_arch = "wasm32"))]
const REST_AFTER: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(not(target_arch = "wasm32"))]
fn rest() {
    let mut pool = devices();
    if pool.building {
        return;
    }
    let Some(set) = pool.parked.take() else {
        return;
    };
    pool.building = true;
    drop(pool);
    let _turn = Building;
    set.rest();
    park(set);
}

#[cfg(not(target_arch = "wasm32"))]
#[frb(ignore)]
pub(in crate::api) fn prepare_viewer_engines() -> bool {
    let mut pool = devices();
    if pool.parked.is_some() || !pool.out.is_empty() || pool.building {
        return true;
    }
    pool.building = true;
    drop(pool);
    let _turn = Building;
    let Some(set) = build() else { return false };
    park(set);
    true
}

pub(super) fn acquire(project: &ProjectReference) -> Option<HeadlessRenderer> {
    let mut pool = devices();
    let give_up = web_time::Instant::now() + pool.built_in;
    loop {
        project.state().ok()?;
        if pool.parked.is_some() {
            break;
        }
        if pool.building && !cfg!(target_arch = "wasm32") {
            pool = READY.wait(pool).unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        let remaining = give_up.saturating_duration_since(web_time::Instant::now());
        if cfg!(target_arch = "wasm32")
            || remaining.is_zero()
            || !pool
                .out
                .iter()
                .any(|id| ProjectReference::new(*id).state().is_err())
        {
            break;
        }
        pool = READY
            .wait_timeout(pool, remaining)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    let parked = pool.parked.take();
    if parked.is_none() {
        pool.building = true;
    }
    let turn = parked.is_none().then(|| Building);
    drop(pool);
    let set = parked.or_else(build)?;
    if project.state().is_err() {
        park(set);
        return None;
    }
    let mut pool = devices();
    if !pool.out.contains(&project.id) {
        pool.out.push(project.id)
    }
    drop(pool);
    drop(turn);
    Some(HeadlessRenderer::reusing(set))
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(super) fn prepare_project_pipelines(
    project: &ProjectReference,
    renderer: &mut HeadlessRenderer,
) {
    let Ok(project) = project.state() else { return };
    let Ok(state) = project.read() else { return };
    let snapshot = state.store.snapshot();
    drop(state);
    renderer.prepare_project_pipelines(&snapshot);
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn schedule(
    project: ProjectReference,
    requests: Receiver<WorkerRequest>,
    stream: WorkerResponseStream,
    epochs: std::sync::Arc<WorkerEpochs>,
) {
    use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender, TrySendError};

    struct Session(
        ProjectReference,
        Receiver<WorkerRequest>,
        WorkerResponseStream,
        std::sync::Arc<WorkerEpochs>,
    );
    impl Session {
        fn run(self) {
            worker_loop(self.0, self.1, self.2, self.3)
        }
    }

    static VIEWER: Mutex<Option<(Uuid, SyncSender<Session>)>> = Mutex::new(None);
    let id = project.id;
    let mut session = Session(project, requests, stream, epochs);
    let mut owner = VIEWER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((current, mailbox)) = owner.as_mut() {
        if *current != id && ProjectReference::new(*current).state().is_ok() {
            drop(owner);
            let _ = lumit_render::drawing_thread::start("lumit-viewer", move || {
                session.run();
                std::thread::sleep(REST_AFTER);
                rest();
            });
            return;
        }
        match mailbox.try_send(session) {
            Ok(()) => {
                *current = id;
                return;
            }
            Err(TrySendError::Disconnected(job) | TrySendError::Full(job)) => session = job,
        }
    }
    let (tx, rx) = sync_channel::<Session>(1);
    match lumit_render::drawing_thread::start("lumit-viewer", move || {
        session.run();
        loop {
            let next = rx.recv_timeout(REST_AFTER).or_else(|why| {
                if why == RecvTimeoutError::Timeout {
                    rest();
                }
                rx.recv()
            });
            match next {
                Ok(next) => next.run(),
                Err(_) => break,
            }
        }
    }) {
        Ok(_) => *owner = Some((id, tx)),
        Err(why) => note!("Could not start the Viewer: {why}"),
    }
}
