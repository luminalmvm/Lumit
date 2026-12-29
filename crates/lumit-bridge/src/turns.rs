//! How the render worker waits and keeps time.
//!
//! On the desktop the worker is a thread of its own, and a wait is a sleep.
//! The browser build has one thread, the page's, which must never be held. So
//! there the worker takes one turn at a time from the page's timer, a wait is
//! how long until its next turn, and a request sent to it brings that turn
//! forward to now.

use std::time::Duration;

/// Let `wait` go by before the worker's next step. The caller ends its turn
/// straight after, as it would after a sleep.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn pause(wait: Duration) {
    std::thread::sleep(wait);
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn pause(wait: Duration) {
    web::NEXT.with(|next| {
        let soonest = next.get().map_or(wait, |had| had.min(wait));
        next.set(Some(soonest));
    });
}

/// Let a `wait` too short to sleep go by: spun on the desktop, where a sleep
/// is only as fine as the system timer, and a pause in the browser build.
pub(crate) fn spin(wait: Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let due = web_time::Instant::now() + wait;
        while web_time::Instant::now() < due {
            std::hint::spin_loop();
        }
    }
    #[cfg(target_arch = "wasm32")]
    pause(wait);
}

/// A moment `ago` before now, or now itself when the clock has not run that
/// long. A page's clock starts when the page loads.
pub(crate) fn long_ago(ago: Duration) -> web_time::Instant {
    let now = web_time::Instant::now();
    now.checked_sub(ago).unwrap_or(now)
}

/// The next request, waiting up to `wait` for one. The browser build never
/// waits in place: it takes what is there and comes back after `wait`.
pub(crate) fn take_request<T>(
    receiver: &std::sync::mpsc::Receiver<T>,
    wait: Duration,
) -> Result<T, std::sync::mpsc::RecvTimeoutError> {
    #[cfg(not(target_arch = "wasm32"))]
    return receiver.recv_timeout(wait);
    #[cfg(target_arch = "wasm32")]
    match receiver.try_recv() {
        Ok(request) => Ok(request),
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            pause(wait);
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        }
    }
}

/// Ask the operating system for 1 ms sleep granularity (Windows; a no-op
/// elsewhere, where sleeps are already fine-grained).
///
/// The worker paces presents with short sleeps, and Windows rounds a sleep UP
/// to the system timer's next tick — by default ~15.6 ms apart. That is twice
/// a 120 fps frame period. The setting is process-wide and lives for the
/// process. A refusal is harmless — pacing then leans on the spin window alone.
#[cfg(windows)]
pub(crate) fn raise_timer_resolution() {
    // SAFETY: `timeBeginPeriod` touches no memory owned by this program; it
    // adjusts a scheduler setting and reports acceptance or refusal in its
    // return value, which is ignored because a refusal leaves nothing to do.
    unsafe {
        let _ = windows::Win32::Media::timeBeginPeriod(1);
    }
}

#[cfg(not(windows))]
pub(crate) fn raise_timer_resolution() {}

/// Keep Windows from throttling this process to save power (Windows; a no-op
/// elsewhere).
///
/// On a laptop, and more so on battery, Windows may run a process it judges
/// to be background work at low clocks ("efficiency mode") and may ignore its
/// timer resolution request, so a 1 ms sleep lasts a whole 15.6 ms tick. Both
/// land on a frame: the worker waits for the graphics card several times a
/// frame (the present, the viewer handoff, a read-back), and each wait that sleeps
/// then sleeps a tick. Lumit is an editor somebody is looking at, so it asks
/// for neither, as a video player does. A refusal is harmless: things stay as
/// they were.
///
/// With Battery saver on, Windows keeps its own say: somebody who asked the
/// machine to save power is not overruled. It is read once, as the editor
/// starts.
#[cfg(windows)]
pub(crate) fn opt_out_of_power_throttling() {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
    };
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: a zeroed, correctly sized struct the call fills; the result is
    // checked before it is read. Flag 1 is Battery saver.
    if unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.SystemStatusFlag == 1 {
        return;
    }
    // The mask names what this process decides; a state of 0 for each says
    // "not throttled".
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
        StateMask: 0,
    };
    // SAFETY: the pseudo-handle of this process and a correctly sized,
    // initialised PROCESS_POWER_THROTTLING_STATE that outlives the call; the
    // result is ignored because a refusal leaves nothing to do.
    unsafe {
        let _ = SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            std::ptr::from_ref(&state).cast(),
            u32::try_from(std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>()).unwrap_or(0),
        );
    }
}

#[cfg(not(windows))]
pub(crate) fn opt_out_of_power_throttling() {}

/// Whether the machine was asked to save power: Battery saver on Windows, the
/// `low-power` profile on Linux, Low Power Mode on macOS. Asked now and then.
pub(crate) fn power_saver() -> bool {
    const ASKED_EVERY: Duration = Duration::from_secs(5);
    thread_local! {
        static SAVER: std::cell::Cell<Option<(web_time::Instant, bool)>> =
            const { std::cell::Cell::new(None) };
    }
    SAVER.with(|kept| match kept.get() {
        Some((at, on)) if at.elapsed() < ASKED_EVERY => on,
        _ => {
            let on = power_saver_now();
            kept.set(Some((web_time::Instant::now(), on)));
            on
        }
    })
}

#[cfg(windows)]
fn power_saver_now() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: as in `opt_out_of_power_throttling`.
    unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.SystemStatusFlag == 1
}

#[cfg(target_os = "linux")]
fn power_saver_now() -> bool {
    std::fs::read_to_string("/sys/firmware/acpi/platform_profile")
        .is_ok_and(|profile| profile.trim() == "low-power")
}

/// `NSProcessInfo`, macOS 12 and later: asked only where the method is there.
#[cfg(target_os = "macos")]
pub(crate) fn power_saver_now() -> bool {
    use std::ffi::{c_char, c_void};

    type Id = *mut c_void;
    type Get = unsafe extern "C" fn(Id, Id) -> Id;
    type Responds = unsafe extern "C" fn(Id, Id, Id) -> i8;
    type Flag = unsafe extern "C" fn(Id, Id) -> i8;

    #[link(name = "Foundation", kind = "framework")]
    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }
    // SAFETY: as in `claim::bring_forward`: NUL-terminated literal names, and
    // `objc_msgSend` called through the signature of each method it sends — a
    // class method answering the shared object, `respondsToSelector:` taking a
    // selector and answering a BOOL, and the BOOL property itself, sent only
    // after the object said it has it. The pool is opened and drained here.
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let send = objc_msgSend as unsafe extern "C" fn();
        let get = std::mem::transmute::<unsafe extern "C" fn(), Get>(send);
        let responds = std::mem::transmute::<unsafe extern "C" fn(), Responds>(send);
        let flag = std::mem::transmute::<unsafe extern "C" fn(), Flag>(send);
        let info = get(
            objc_getClass(c"NSProcessInfo".as_ptr()),
            sel_registerName(c"processInfo".as_ptr()),
        );
        let low_power = sel_registerName(c"isLowPowerModeEnabled".as_ptr());
        let on = !info.is_null()
            && responds(
                info,
                sel_registerName(c"respondsToSelector:".as_ptr()),
                low_power,
            ) != 0
            && flag(info, low_power) != 0;
        objc_autoreleasePoolPop(pool);
        on
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn power_saver_now() -> bool {
    false
}

/// Whether Lumit's window is the one in front, as the interface last said.
/// In front until told otherwise, which is how Lumit starts.
static IN_FRONT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

static PLAYING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether Windows is now left to throttle this process, as last applied.
/// Not at start: the worker opts out as it starts.
static THROTTLE_ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn in_background() -> bool {
    !IN_FRONT.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn window_in_front(front: bool) {
    IN_FRONT.store(front, std::sync::atomic::Ordering::Relaxed);
    follow_power();
}

pub(crate) fn is_playing() -> bool {
    PLAYING.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn playing(on: bool) {
    PLAYING.store(on, std::sync::atomic::Ordering::Relaxed);
    follow_power();
}

/// **Out of power throttling only while it matters** (Windows; nothing
/// elsewhere). In front, playing, or exporting, Lumit is opted out of
/// throttling, as [`opt_out_of_power_throttling`] says why; behind other
/// windows with none of that going on it hands the choice back to Windows.
/// Asked when the window comes and goes and on each turn of the worker, which
/// is how an export that ends in the background is noticed.
pub(crate) fn follow_power() {
    use std::sync::atomic::Ordering::Relaxed;
    let allow = throttle_allowed(IN_FRONT.load(Relaxed), || {
        PLAYING.load(Relaxed) || crate::export::export_running()
    });
    if THROTTLE_ALLOWED.swap(allow, Relaxed) != allow {
        if allow {
            hand_power_throttling_back();
        } else {
            opt_out_of_power_throttling();
        }
    }
}

/// The rule: Windows may throttle Lumit only behind other windows and with
/// nothing playing or exporting. `busy` is asked only behind other windows.
fn throttle_allowed(in_front: bool, busy: impl FnOnce() -> bool) -> bool {
    !in_front && !busy()
}

#[cfg(windows)]
fn hand_power_throttling_back() {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_STATE,
    };
    // An empty control mask: this process decides nothing, the system does.
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: 0,
        StateMask: 0,
    };
    // SAFETY: as in `opt_out_of_power_throttling`.
    unsafe {
        let _ = SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            std::ptr::from_ref(&state).cast(),
            u32::try_from(std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>()).unwrap_or(0),
        );
    }
}

#[cfg(not(windows))]
fn hand_power_throttling_back() {}

/// Run this thread a step above the rest of the machine while it plays, and
/// back at the ordinary priority when it stops (Windows).
///
/// A picture is due at a moment, and on a machine with every core busy the
/// thread that sends it waited its turn like any other: with sixteen cores
/// loaded the pictures of a cached span went out ten milliseconds late, and
/// on time with this. Only while playing, so that an idle fill or a heavy
/// still frame never takes a core ahead of the interface.
// ponytail: Windows only. macOS and Linux want their own call (a QoS class,
// a nice value) and a machine to measure it on.
#[cfg(windows)]
pub(crate) fn playback_priority(playing: bool) {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    let priority = if playing {
        THREAD_PRIORITY_ABOVE_NORMAL
    } else {
        THREAD_PRIORITY_NORMAL
    };
    // SAFETY: the pseudo-handle of the calling thread and a priority constant.
    // A refusal leaves the thread as it was, which is all there is to do.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), priority);
    }
}

#[cfg(not(windows))]
pub(crate) fn playback_priority(_playing: bool) {}

/// Start a worker: `turn` runs again and again from the page's timer until it
/// answers false.
#[cfg(target_arch = "wasm32")]
pub(crate) fn start(turn: impl FnMut() -> bool + 'static) {
    web::TURNS.with(|turns| turns.borrow_mut().push(Box::new(turn)));
    web::schedule(0.0);
}

/// A render worker's turn has run, so its renderer is built and the page can
/// stop showing that it is loading (`lumitEngineReady` in
/// flutter_ui/web/flutter_bootstrap.js). Said once.
#[cfg(target_arch = "wasm32")]
pub(crate) fn engine_ready() {
    thread_local!(static SAID: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if SAID.with(|said| said.replace(true)) {
        return;
    }
    let global = js_sys::global();
    if let Ok(ready) = js_sys::Reflect::get(&global, &"lumitEngineReady".into()) {
        if let Some(ready) = wasm_bindgen::JsCast::dyn_ref::<js_sys::Function>(&ready) {
            let _ = ready.call0(&global);
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn wake() {
    web::schedule(0.0);
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;

    type Turn = Box<dyn FnMut() -> bool>;

    thread_local! {
        pub(super) static TURNS: RefCell<Vec<Turn>> = const { RefCell::new(Vec::new()) };
        pub(super) static NEXT: Cell<Option<Duration>> = const { Cell::new(None) };
        /// When the next round is due, on the page's clock, and the handle
        /// of its timer when it has one. Only ever one, or each wake would
        /// start another.
        static DUE: Cell<Option<(f64, Option<i32>)>> = const { Cell::new(None) };
        static TICK: Closure<dyn FnMut()> = Closure::new(round);
        /// Where a round wanted now is posted. Browsers hold a timer back at
        /// least 4 ms once they nest, which is a quarter of a frame at 60.
        static NOW: Option<web_sys::MessageChannel> = {
            let channel = web_sys::MessageChannel::new().ok();
            if let Some(channel) = &channel {
                let tick = TICK.with(|tick| tick.as_ref().clone());
                channel.port1().set_onmessage(Some(tick.unchecked_ref()));
            }
            channel
        };
    }

    pub(super) fn schedule(after_ms: f64) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let now = window.performance().map_or(0.0, |p| p.now());
        if let Some((due, timer)) = DUE.with(Cell::get) {
            if due <= now + after_ms {
                return;
            }
            if let Some(timer) = timer {
                window.clear_timeout_with_handle(timer);
            }
        }
        let posted = after_ms < 1.0
            && NOW.with(|channel| {
                channel.as_ref().is_some_and(|channel| {
                    channel
                        .port2()
                        .post_message(&wasm_bindgen::JsValue::NULL)
                        .is_ok()
                })
            });
        if posted {
            DUE.with(|due| due.set(Some((now, None))));
            return;
        }
        let set = TICK.with(|tick| {
            window.set_timeout_with_callback_and_timeout_and_arguments_0(
                tick.as_ref().unchecked_ref(),
                after_ms.max(0.0) as i32,
            )
        });
        if let Ok(timer) = set {
            DUE.with(|due| due.set(Some((now + after_ms, Some(timer)))));
        }
    }

    fn round() {
        DUE.with(|due| due.set(None));
        // Taken out while they run, so a turn that starts another worker or
        // wakes this one finds the list free.
        let mut turns = TURNS.with(|turns| std::mem::take(&mut *turns.borrow_mut()));
        let mut soonest = None::<Duration>;
        turns.retain_mut(|turn| {
            NEXT.with(|next| next.set(None));
            let going = turn();
            // A worker that asked for no wait wants its next turn now, however
            // long another is content to wait.
            let wait = NEXT.with(|next| next.get()).unwrap_or_default();
            if going {
                soonest = Some(soonest.map_or(wait, |had| had.min(wait)));
            }
            going
        });
        TURNS.with(|now| {
            let mut now = now.borrow_mut();
            turns.append(&mut now);
            *now = turns;
        });
        if TURNS.with(|turns| turns.borrow().is_empty()) {
            return;
        }
        schedule(soonest.unwrap_or_default().as_secs_f64() * 1000.0);
    }
}

#[cfg(test)]
mod power_tests {
    use super::throttle_allowed;

    #[test]
    fn power_throttling_is_allowed_only_behind_other_windows_and_idle() {
        assert!(!throttle_allowed(true, || unreachable!(
            "not asked in front"
        )));
        assert!(throttle_allowed(false, || false), "behind and idle");
        assert!(
            !throttle_allowed(false, || true),
            "behind, playing or exporting"
        );
    }
}
