//! "Let other programs drive Lumit": Lumit's end of the live endpoint.
//!
//! `lumit_script::live` listens and checks the secret. This is the thread it
//! runs on and what each line does there. A tool call works on the project
//! that is open, through the same [`AppHost`] File > Run script uses, and
//! commits through its store, so every edit reaches the interface and the
//! History as usual. Each call takes the script's place while it works
//! ([`crate::script::hold`]), so it never lands inside a script's undo step,
//! and Stop on the busy card reaches a `script_run`.

#![cfg_attr(target_arch = "wasm32", allow(unused))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};

use lumit_script::Host;
use serde_json::Value;
use web_time::{Duration, Instant};

use crate::api::{
    project::ProjectReference,
    script::{BridgeLiveEvent, BridgeScriptEvent},
    state::PROJECTS,
};
use crate::script::AppHost;

const NO_PROJECT: &str = "No project is open in Lumit.";
pub(crate) const SCRIPT_RUNNING: &str =
    "Lumit is running a script. Try again when it has finished.";
pub(crate) const BUSY: &str = "Lumit is busy with another change. Try again in a moment.";
const NOT_SHOWN: &str = "Lumit did not answer in time. Try again.";

const DRAG_WAIT: Duration = Duration::from_secs(2);
const CARD_WAIT: Duration = Duration::from_secs(5);

static SHOWN: Mutex<Option<SyncSender<()>>> = Mutex::new(None);

struct Capture {
    id: u32,
    reply: SyncSender<Option<Vec<u8>>>,
}

static CAPTURE: Mutex<Option<Capture>> = Mutex::new(None);

pub(crate) fn captured(request: u32, png: Option<Vec<u8>>) {
    let pending = CAPTURE
        .lock()
        .ok()
        .and_then(|mut slot| slot.take_if(|c| c.id == request));
    if let Some(capture) = pending {
        let _ = capture.reply.try_send(png);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn capture(tell: &dyn Fn(BridgeLiveEvent) -> bool, stop: &AtomicBool) -> Result<Vec<u8>, String> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let request = NEXT.fetch_add(1, Ordering::Relaxed);
    let (reply, response) = mpsc::sync_channel(1);
    *CAPTURE.lock().map_err(|_| NOT_SHOWN)? = Some(Capture { id: request, reply });
    let sent = tell(BridgeLiveEvent::Capture { request });
    let started = Instant::now();
    while sent && !stop.load(Ordering::Relaxed) && started.elapsed() < CARD_WAIT {
        match response.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(png)) => return Ok(png),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            _ => break,
        }
    }
    captured(request, None);
    Err("The Lumit window could not be captured.".into())
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct Live {
    stop: Arc<AtomicBool>,
    leave: Arc<AtomicBool>,
    run: Arc<AtomicBool>,
    file: PathBuf,
    secret: lumit_peer::Secret,
}

impl Live {
    fn end(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.run.store(true, Ordering::Relaxed);
        // Gone at once, so no program finds a name nobody answers.
        #[cfg(not(target_arch = "wasm32"))]
        lumit_script::live::remove(&self.file, &self.secret);
    }
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

#[cfg(target_arch = "wasm32")]
pub(crate) fn start(_tell: impl Fn(BridgeLiveEvent) -> bool + Send + 'static) -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn start(tell: impl Fn(BridgeLiveEvent) -> bool + Send + 'static) -> bool {
    stop();
    let Some(file) = lumit_project::live_endpoint_file() else {
        return false;
    };
    let Ok((listener, secret)) = lumit_script::live::open(&file) else {
        return false;
    };
    let live = Live {
        stop: Arc::default(),
        leave: Arc::default(),
        run: Arc::default(),
        file,
        secret: secret.clone(),
    };
    let (stop, leave, run) = (live.stop.clone(), live.leave.clone(), live.run.clone());
    let spawned = std::thread::Builder::new()
        .name("live".into())
        .spawn(move || {
            // The listener goes with this thread, and with it the name.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                serve(&listener, &secret, &stop, &leave, &run, &tell);
            }));
        });
    let Ok(mut on) = LIVE.lock() else {
        live.end();
        return false;
    };
    if spawned.is_err() {
        live.end();
        return false;
    }
    *on = Some(live);
    true
}

pub(crate) fn stop() {
    let live = LIVE.lock().ok().and_then(|mut on| on.take());
    if let Some(live) = live {
        live.end();
    }
}

pub(crate) fn shown() {
    if let Some(shown) = SHOWN.lock().ok().and_then(|mut s| s.take()) {
        let _ = shown.try_send(());
    }
}

pub(crate) fn disconnect() {
    if let Ok(on) = LIVE.lock() {
        if let Some(live) = on.as_ref() {
            live.leave.store(true, Ordering::Relaxed);
            live.run.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn serve(
    listener: &interprocess::local_socket::Listener,
    secret: &lumit_peer::Secret,
    stop: &AtomicBool,
    leave: &AtomicBool,
    run: &Arc<AtomicBool>,
    tell: &dyn Fn(BridgeLiveEvent) -> bool,
) {
    // What a script says, for the interface. Nobody can be asked for a file.
    let said = |event: BridgeScriptEvent| match event {
        BridgeScriptEvent::OpenComp { comp } => tell(BridgeLiveEvent::OpenComp { comp }),
        BridgeScriptEvent::Alert { message } => tell(BridgeLiveEvent::Alert { message }),
        _ => false,
    };
    let mut host: Option<AppHost> = None;
    lumit_script::live::serve(
        listener,
        secret,
        stop,
        leave,
        &mut |on| {
            tell(if on {
                BridgeLiveEvent::Attached {
                    name: String::new(),
                }
            } else {
                BridgeLiveEvent::Detached
            });
        },
        &mut |line| {
            // A Stop from before this line is not meant for it.
            run.store(
                stop.load(Ordering::Relaxed) || leave.load(Ordering::Relaxed),
                Ordering::Relaxed,
            );
            answer(line, &mut host, run, &said, tell)
        },
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn answer<'a>(
    line: &str,
    host: &mut Option<AppHost<'a>>,
    run: &Arc<AtomicBool>,
    said: &'a dyn Fn(BridgeScriptEvent) -> bool,
    tell: &dyn Fn(BridgeLiveEvent) -> bool,
) -> Option<String> {
    let asked: Value = serde_json::from_str(line).unwrap_or_default();
    let method = asked.get("method").and_then(Value::as_str);
    let name = |at: &str| asked.pointer(at).and_then(Value::as_str);
    if method == Some("initialize") {
        if let Some(name) = name("/params/clientInfo/name") {
            tell(BridgeLiveEvent::Attached { name: name.into() });
        }
    }
    let picture = || capture(tell, run);
    if method != Some("tools/call") {
        return lumit_script::mcp::answer_live(line, Err(NO_PROJECT), &picture);
    }
    let Some(project) = open_project() else {
        return lumit_script::mcp::answer_without(line, NO_PROJECT);
    };
    if host.as_ref().is_none_or(|h| h.project.id != project.id) {
        let store = project
            .state()
            .ok()
            .and_then(|state| Some(state.read().ok()?.store.clone()));
        let Some(store) = store else {
            return lumit_script::mcp::answer_without(line, NO_PROJECT);
        };
        *host = Some(AppHost::new(project, store, run.clone(), said));
    }
    let host = host.as_ref()?;
    let Some(_held) = crate::script::hold(run.clone()) else {
        return lumit_script::mcp::answer_without(line, SCRIPT_RUNNING);
    };
    let script = name("/params/name") == Some("script_run");
    if script {
        // The card goes up before the run's undo step opens, or a click
        // meanwhile would land inside it.
        let (shown, heard) = mpsc::sync_channel(1);
        if let Ok(mut waiting) = SHOWN.lock() {
            *waiting = Some(shown);
        }
        let name = name("/params/arguments/name").unwrap_or_default().into();
        let told = tell(BridgeLiveEvent::ScriptStarted { name });
        if told && heard.recv_timeout(CARD_WAIT).is_err() {
            tell(BridgeLiveEvent::ScriptEnded);
            return lumit_script::mcp::answer_without(line, NOT_SHOWN);
        }
    } else if !drag_over(host) {
        return lumit_script::mcp::answer_without(line, BUSY);
    }
    let reply = lumit_script::mcp::answer_live(line, Ok(host), &picture);
    if script {
        tell(BridgeLiveEvent::ScriptEnded);
    }
    reply
}

/// Wait for a change being made in the window, such as a drag, to finish,
/// so an edit from here does not join its undo step. False when it goes on
/// past [`DRAG_WAIT`].
pub(crate) fn drag_over(host: &AppHost) -> bool {
    let store = host.store();
    let started = Instant::now();
    // Opening a group of our own works only when none is open, and an empty
    // one closes leaving the History as it was.
    while !store.begin_own_undo_group() {
        if started.elapsed() > DRAG_WAIT {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    store.end_undo_group();
    true
}

/// The project open in the window: the newest, since opening one closes
/// the one before.
fn open_project() -> Option<ProjectReference> {
    let projects = PROJECTS.read().ok()?;
    projects
        .keys()
        .next_back()
        .map(|id| ProjectReference::new(*id))
}
