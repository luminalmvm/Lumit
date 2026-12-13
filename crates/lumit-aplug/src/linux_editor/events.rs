use std::ffi::{c_int, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::OnceLock;

type Data = *mut c_void;
type Event = unsafe extern "C" fn(c_int, c_int, Data) -> c_int;
type Timer = unsafe extern "C" fn(Data) -> c_int;
type Destroy = unsafe extern "C" fn(Data);
type Callback = Arc<dyn Fn(i32) + Send + Sync>;

struct Glib {
    capture: unsafe extern "C" fn(c_int, c_int, c_int, Event, Data, Destroy) -> u32,
    timer: unsafe extern "C" fn(c_int, u32, Timer, Data, Destroy) -> u32,
    remove: unsafe extern "C" fn(u32) -> c_int,
    dispatch: unsafe extern "C" fn(Data, c_int) -> c_int,
    _lib: libloading::Library,
}

static REGISTERED: AtomicUsize = AtomicUsize::new(0);
static GLIB: OnceLock<Option<Glib>> = OnceLock::new();

pub(super) fn active() -> bool {
    REGISTERED.load(Ordering::Acquire) != 0
}

impl Glib {
    fn open() -> Option<Self> {
        // SAFETY: The loaded GLib library owns the symbols for the full lifetime of Glib.
        unsafe {
            let lib = libloading::Library::new("libglib-2.0.so.0").ok()?;
            Some(Self {
                capture: *lib.get(b"g_unix_fd_add_full").ok()?,
                timer: *lib.get(b"g_timeout_add_full").ok()?,
                remove: *lib.get(b"g_source_remove").ok()?,
                dispatch: *lib.get(b"g_main_context_iteration").ok()?,
                _lib: lib,
            })
        }
    }
}

unsafe extern "C" fn destroy(data: Data) {
    if !data.is_null() {
        let _ = std::panic::catch_unwind(|| {
            // SAFETY: GLib invokes the source destructor once for the box passed at registration.
            drop(unsafe { Box::from_raw(data.cast::<Callback>()) });
        });
    }
}

fn deliver(data: Data, flags: c_int) -> c_int {
    if data.is_null() {
        return 0;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: GLib keeps the callback until destruction. Clone before calling a handler that may deregister itself.
        let run = unsafe { &*data.cast::<Callback>() }.clone();
        run(flags);
    });
    1
}

unsafe extern "C" fn ready(_: c_int, flags: c_int, data: Data) -> c_int {
    deliver(data, flags)
}

unsafe extern "C" fn tick(data: Data) -> c_int {
    deliver(data, 0)
}

pub(super) fn dispatch(interrupt: impl Fn() -> bool) {
    if super::GTK.get().is_none() && !active() {
        return;
    }
    let Some(glib) = GLIB.get_or_init(Glib::open) else {
        return;
    };
    for _ in 0..64 {
        // SAFETY: A null context selects the default main context. Iteration never blocks.
        if interrupt() || unsafe { (glib.dispatch)(null_mut(), 0) } == 0 {
            break;
        }
    }
}

pub(crate) struct Source(u32);

impl Source {
    pub fn file(
        fd: i32,
        events: i32,
        handle: impl Fn(i32) + Send + Sync + 'static,
    ) -> Option<Self> {
        if fd < 0 {
            return None;
        }
        let glib = GLIB.get_or_init(Glib::open).as_ref()?;
        let data = Box::into_raw(Box::new(Arc::new(handle) as Callback)).cast();
        // SAFETY: The live descriptor remains owned by the plug-in. GLib owns data until destroy.
        let id = unsafe { (glib.capture)(0, fd, events, ready, data, destroy) };
        Self::new(id, data)
    }

    pub fn timer(ms: u32, handle: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let glib = GLIB.get_or_init(Glib::open).as_ref()?;
        let callback: Callback = Arc::new(move |_| handle());
        let data = Box::into_raw(Box::new(callback)).cast();
        // SAFETY: The timer owns one boxed callback until destroy.
        let id = unsafe { (glib.timer)(0, ms.max(1), tick, data, destroy) };
        Self::new(id, data)
    }

    fn new(id: u32, data: Data) -> Option<Self> {
        if id == 0 {
            // SAFETY: no GLib source took ownership of this callback when registration failed.
            unsafe { destroy(data) };
            return None;
        }
        REGISTERED.fetch_add(1, Ordering::Release);
        Some(Self(id))
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(Some(glib)) = GLIB.get() {
            // SAFETY: Each registration keeps its source active until its sole owner drops it.
            unsafe { (glib.remove)(self.0) };
        }
        REGISTERED.fetch_sub(1, Ordering::Release);
    }
}
