//! Where the [`AudioEngine`] lives: a thread of its own on the desktop, since
//! the cpal stream is not `Send`, and turns of its own in the browser, where
//! there is only the page's thread. Either way the engine is touched only
//! here, by the commands sent to it.

use super::{automation, heard, heard_at, lock, reopen, Cmd, Device};
use lumit_audio::meter::Meters;
use lumit_audio::{AudioEngine, ClockHandle};
use std::sync::mpsc::Receiver;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
const QUIET_FOR: std::time::Duration = std::time::Duration::from_secs(15);

type Opened = (ClockHandle, Arc<Meters>, u32);

/// Open the engine on its own thread, which then lives on the commands from
/// `rx` until the sender goes. `None` when there is no device.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn open(wanted: Option<String>, rx: Receiver<Cmd>) -> Option<Opened> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().spawn(move || {
        let engine = match AudioEngine::new_on(wanted.as_deref()) {
            Ok(engine) => {
                let _ = ready_tx.send(Some((
                    engine.clock(),
                    engine.meters(),
                    engine.device_rate(),
                )));
                engine
            }
            Err(_) => {
                let _ = ready_tx.send(None);
                return;
            }
        };
        lumit_audio::hurry_this_thread(true);
        // The engine lives here for the session; each command is a plan swap
        // or an atomic store, or a start waiting a moment for its sound to
        // be ready — nothing that can block the realtime callback.
        let mut quiet = false;
        loop {
            match rx.recv_timeout(QUIET_FOR) {
                Ok(cmd) => {
                    engine.rouse();
                    apply(&engine, cmd);
                    quiet = false;
                }
                Err(RecvTimeoutError::Timeout) => {
                    if quiet {
                        engine.rest();
                    }
                    quiet = !engine.is_playing();
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    started.ok()?;
    ready_rx.recv().ok().flatten()
}

/// How soon the page's sound takes its next turn: often while it plays, so
/// the ring never runs dry, and less often while it is quiet. A command
/// brings the next turn forward.
#[cfg(target_arch = "wasm32")]
const PLAYING_TURN: std::time::Duration = std::time::Duration::from_millis(10);
#[cfg(target_arch = "wasm32")]
const QUIET_TURN: std::time::Duration = std::time::Duration::from_millis(40);

/// The soonest the sound is fed again when nothing was sent to it. Every
/// worker takes a turn whenever any of them does, and playback asks for
/// turns far more often than this.
#[cfg(target_arch = "wasm32")]
const SOONEST_TURN: std::time::Duration = std::time::Duration::from_millis(4);

#[cfg(target_arch = "wasm32")]
pub(super) fn open(wanted: Option<String>, rx: Receiver<Cmd>) -> Option<Opened> {
    let engine = AudioEngine::new_on(wanted.as_deref()).ok()?;
    let opened = (engine.clock(), engine.meters(), engine.device_rate());
    let mut fed = crate::turns::long_ago(SOONEST_TURN);
    crate::turns::start(move || {
        let mut sent = false;
        loop {
            match rx.try_recv() {
                Ok(cmd) => apply(&engine, cmd),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return false,
            }
            sent = true;
        }
        if sent || fed.elapsed() >= SOONEST_TURN {
            engine.turn();
            fed = web_time::Instant::now();
        }
        crate::turns::pause(if engine.is_playing() {
            PLAYING_TURN
        } else {
            QUIET_TURN
        });
        true
    });
    Some(opened)
}

fn apply(engine: &AudioEngine, cmd: Cmd) {
    match cmd {
        Cmd::Load {
            plan,
            start,
            play,
            looping,
        } => engine.load_plan_in(plan, start.unwrap_or(0.0), play, looping),
        Cmd::Swap { plan, preview, seq } => {
            engine.swap_plan(plan);
            if preview.active() {
                preview.landed(seq);
            }
        }
        Cmd::Play => engine.play(),
        Cmd::Pause => engine.pause(),
        Cmd::Mute(m) => engine.set_muted(m),
        Cmd::ListenSidechain(monitor) => engine.listen_sidechain(monitor),
        Cmd::Slow(s) => engine.set_slow(s),
        Cmd::Seek(s) => engine.seek_seconds(s),
        Cmd::Start(s, looping) => engine.start_in(s, looping),
        Cmd::Scrub {
            frame,
            rate,
            dragging,
        } => {
            if let Some(range) = super::scrub::samples(frame, rate, engine.device_rate()) {
                engine.scrub(range, dragging);
            }
        }
        Cmd::EndScrub => engine.end_scrub(),
        Cmd::Shuttle {
            at,
            percent,
            mode,
            requested,
        } => {
            let position = at + requested.elapsed().as_secs_f64() * f64::from(percent) / 100.;
            engine.shuttle(position.max(0.0), percent, mode);
        }
        Cmd::StopShuttle => engine.stop_shuttle(),
        Cmd::Unload => engine.unload(),
    }
}

/// Do `work` away from the caller: on a thread of its own on the desktop,
/// and in a turn of the page's straight after this one in the browser.
pub(super) fn spawn(work: impl FnOnce() + Send + 'static) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(why) = lumit_render::drawing_thread::start("lumit-audio-work", work) {
        note!("Could not prepare the sound: {why}");
    }
    #[cfg(target_arch = "wasm32")]
    {
        let mut work = Some(work);
        crate::turns::start(move || {
            if let Some(work) = work.take() {
                work();
            }
            false
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct Preparer {
    work: std::sync::mpsc::SyncSender<Box<dyn FnOnce() + Send>>,
    #[cfg_attr(not(windows), allow(dead_code))]
    thread: std::thread::JoinHandle<()>,
}

#[cfg(not(target_arch = "wasm32"))]
static PREPARER: std::sync::Mutex<Option<Preparer>> = std::sync::Mutex::new(None);

pub(super) fn prepare(work: impl FnOnce() + Send + 'static) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut work: Box<dyn FnOnce() + Send> = Box::new(work);
        let mut held = PREPARER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(p) = held.as_ref() {
            match p.work.send(work) {
                Ok(()) => return,
                Err(back) => work = back.0,
            }
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<Box<dyn FnOnce() + Send>>(1);
        let started = lumit_render::drawing_thread::start("lumit-audio-prepare", move || {
            lumit_audio::hurry_this_thread(true);
            while let Ok(work) = rx.recv() {
                work();
                lumit_audio::hurry_this_thread(true);
            }
        });
        match started {
            Ok(thread) => {
                let _ = tx.send(work);
                *held = Some(Preparer { work: tx, thread });
            }
            Err(_) => {
                drop(held);
                spawn(work);
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    spawn(work);
}

pub(super) type Prepare = fn(
    uuid::Uuid,
    &std::sync::Arc<lumit_core::model::Document>,
    u64,
    bool,
    &std::sync::atomic::AtomicBool,
) -> bool;

pub(super) fn kept_alive(work: impl FnOnce() -> bool) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or(false)
}

pub(super) fn stop(cancel: &std::sync::atomic::AtomicBool) {
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    #[cfg(windows)]
    if let Ok(held) = PREPARER.lock() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        if let Some(p) = held.as_ref() {
            let handle = windows::Win32::Foundation::HANDLE(p.thread.as_raw_handle());
            // SAFETY: the handle is the prepare thread's own, kept open by its
            // JoinHandle for as long as the lock is held.
            let _ = unsafe { SetThreadPriority(handle, THREAD_PRIORITY_ABOVE_NORMAL) };
        }
    }
}

pub(super) fn clock_for(timeline: bool) -> (f64, bool, bool) {
    let mut st = lock();
    let (answer, starved, lost) = match (&st.device, heard(&st)) {
        (Device::Ready { clock, .. }, Some((seconds, playing))) => (
            (seconds, playing, st.loaded_comp.is_some()),
            clock.starved_frames(),
            clock.device_lost(),
        ),
        _ => return (0.0, false, false),
    };
    if lost {
        st.device_changes = st.device_changes.saturating_add(1);
        reopen(&mut st);
        return (0.0, false, false);
    }
    if answer.1 {
        automation::sample(&mut st, answer.0);
    }
    if starved != st.starved {
        let rate = match &st.device {
            Device::Ready { rate, .. } => f64::from(*rate),
            _ => 48_000.0,
        };
        let ms = (starved.saturating_sub(st.starved)) as f64 * 1000.0 / rate;
        note!(
            "sound: {ms:.0} ms played as silence near {:.2} s, the decode fell behind the playhead",
            answer.0
        );
        st.starved_ms = st.starved_ms.saturating_add(ms.round() as u32);
        st.starved = starved;
    }
    if timeline && st.looping.is_some() {
        if let Some((seconds, _)) = heard_at(&st, true) {
            return (seconds, answer.1, answer.2);
        }
    }
    answer
}
