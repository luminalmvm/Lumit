use super::{AtomicBool, BridgeError, Ordering, Uuid};
use lumit_budget::{process, Ledger, Tier};
use lumit_ml::speech::timing::Timing;
#[cfg(feature = "media")]
use lumit_ml::store::Installed;
use std::{
    sync::{mpsc, OnceLock},
    time::Duration,
};
use web_time::Instant;

const KEEP: Duration = Duration::from_secs(5 * 60);
type Task = Box<dyn FnOnce(&mut Session) + Send>;
static WORKER: OnceLock<Option<mpsc::SyncSender<Task>>> = OnceLock::new();
static IDLE: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub(crate) struct Session {
    owner: Option<Uuid>,
    model: Option<Box<Timing>>,
    last_use: Option<Instant>,
}

impl Session {
    pub(super) fn clear(&mut self) {
        IDLE.store(false, Ordering::Release);
        *self = Self::default();
    }

    pub(super) fn retain(&mut self, model: Box<Timing>) {
        self.model = Some(model);
        self.last_use = Some(Instant::now());
    }

    #[cfg(feature = "media")]
    pub(super) fn aligner(&mut self, pack: &Installed) -> Option<&mut Timing> {
        if !self
            .model
            .as_ref()
            .is_some_and(|m| m.uses(pack) && m.ready())
        {
            self.clear();
            self.model = Some(Box::new(Timing::from_pack(pack).ok()?));
        }
        self.last_use = Some(Instant::now());
        self.model.as_deref_mut()
    }

    fn expire(&mut self) {
        if let Some(model) = &self.model {
            if !model.ready() || self.last_use.is_none_or(|t| t.elapsed() >= KEEP) || pressure() {
                self.clear();
            }
        }
    }
}

fn pressure() -> bool {
    if process::exporting() {
        return true;
    }
    let Some((gpu, ram)) = process::process_budgets() else {
        return false;
    };
    let ledger = Ledger::with_budgets(gpu, ram);
    ledger.join_process();
    ledger.pressure(Tier::Vram).should_trim() || ledger.pressure(Tier::Ram).should_trim()
}

pub(crate) fn idle() -> bool {
    IDLE.load(Ordering::Acquire)
}

pub(crate) fn unload(project: Option<Uuid>) {
    if let Some(Some(worker)) = WORKER.get() {
        let _ = worker.try_send(Box::new(move |session| {
            if project.is_none() || project == session.owner {
                session.clear();
            }
        }));
    }
}

fn worker(rx: mpsc::Receiver<Task>) {
    let mut session = Session::default();
    loop {
        if session.model.is_some() {
            match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(task) => task(&mut session),
                Err(mpsc::RecvTimeoutError::Timeout) => session.expire(),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else if let Ok(task) = rx.recv() {
            task(&mut session);
        } else {
            break;
        }
    }
}

pub(crate) fn run<T: Send + 'static>(
    project: Uuid,
    operation: impl FnOnce(&mut Session, &AtomicBool) -> Result<T, BridgeError> + Send + 'static,
) -> Result<T, BridgeError> {
    let (release, cancel) = super::begin(project)?;
    let worker = WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel(2);
            std::thread::Builder::new()
                .name("lumit-speech".into())
                .spawn(move || worker(rx))
                .ok()?;
            Some(tx)
        })
        .as_ref()
        .ok_or(BridgeError::TranscriptionBusy)?;
    let (tx, rx) = mpsc::sync_channel(1);
    worker
        .send(Box::new(move |session| {
            IDLE.store(false, Ordering::Release);
            session.expire();
            let result = operation(session, &cancel);
            if cancel.load(Ordering::Relaxed) {
                session.clear();
            } else {
                session.expire();
                if session.model.is_some() {
                    session.owner = Some(project);
                    IDLE.store(true, Ordering::Release);
                }
            }
            drop(release);
            let _ = tx.send(result);
        }))
        .map_err(|_| BridgeError::TranscriptionBusy)?;
    rx.recv().map_err(|_| BridgeError::ReadFailed)?
}
