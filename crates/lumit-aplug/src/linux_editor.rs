use crate::instance::HostError;
use crate::ipc::proto::EditorPlacement;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
use std::ptr::null_mut;
use std::sync::OnceLock;

pub(crate) mod events;

type Ptr = *mut c_void;
type Widget = unsafe extern "C" fn(Ptr);
type ReadInt = unsafe extern "C" fn(Ptr) -> c_int;
type Property = unsafe extern "C" fn(Ptr, c_int);
type Size = unsafe extern "C" fn(Ptr, c_int, c_int);
type StringProperty = unsafe extern "C" fn(Ptr, *const c_char);

macro_rules! gtk {
    ($($name:ident: $ty:ty),+ $(,)?) => {
        struct Gtk {
            $($name: $ty,)+
            _library: libloading::Library,
        }

        impl Gtk {
            fn open() -> Option<Self> {
                // SAFETY: GTK is loaded once on the main thread and retained with its symbols.
                let lib = unsafe { libloading::Library::new("libgtk-3.so.0") }.ok()?;
                let gtk = Self {
                    // SAFETY: Each signature below follows GTK 3 or the GObject ABI.
                    $($name: *unsafe { lib.get::<$ty>(stringify!($name).as_bytes()) }.ok()?,)+
                    _library: lib,
                };
                // SAFETY: the back end is chosen before GTK initialisation on the broker thread.
                unsafe {
                    (gtk.gdk_set_allowed_backends)(c"x11".as_ptr());
                    if (gtk.gtk_init_check)(null_mut(), null_mut()) == 0 { return None; }
                }
                Some(gtk)
            }
        }
    };
}

gtk! {
    gdk_set_allowed_backends: unsafe extern "C" fn(*const c_char),
    gtk_init_check: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
    gtk_window_new: unsafe extern "C" fn(c_int) -> Ptr,
    gtk_socket_new: unsafe extern "C" fn() -> Ptr,
    gtk_socket_get_id: unsafe extern "C" fn(Ptr) -> c_ulong,
    gtk_container_add: unsafe extern "C" fn(Ptr, Ptr),
    gtk_bin_get_child: unsafe extern "C" fn(Ptr) -> Ptr,
    gtk_widget_realize: Widget,
    gtk_widget_get_scale_factor: ReadInt,
    gtk_widget_set_size_request: Size,
    gtk_widget_show_all: Widget,
    gtk_widget_hide: Widget,
    gtk_widget_get_visible: ReadInt,
    gtk_window_present: Widget,
    gtk_window_set_title: StringProperty,
    gtk_window_set_resizable: Property,
    gtk_window_resize: Size,
    gtk_window_move: Size,
    gtk_window_get_position: unsafe extern "C" fn(Ptr, *mut c_int, *mut c_int),
    gtk_widget_destroy: Widget,
    gtk_widget_get_window: unsafe extern "C" fn(Ptr) -> Ptr,
    gtk_widget_get_display: unsafe extern "C" fn(Ptr) -> Ptr,
    gdk_x11_window_foreign_new_for_display: unsafe extern "C" fn(Ptr, c_ulong) -> Ptr,
    gdk_window_set_transient_for: unsafe extern "C" fn(Ptr, Ptr),
    g_signal_connect_data: unsafe extern "C" fn(Ptr, *const c_char, *const c_void, Ptr, Ptr, c_int) -> c_ulong,
    g_object_unref: Widget,
}

static GTK: OnceLock<Option<Gtk>> = OnceLock::new();
thread_local! {
    static WINDOWS: RefCell<BTreeSet<isize>> = const { RefCell::new(BTreeSet::new()) };
}

fn hide_window(window: Ptr) -> c_int {
    let _ = std::panic::catch_unwind(|| {
        if let Some(Some(gtk)) = GTK.get().filter(|_| !window.is_null()) {
            // SAFETY: both GTK signals are connected to the owning window before it is shown.
            unsafe { (gtk.gtk_widget_hide)(window) };
        }
    });
    1
}

unsafe extern "C" fn hide(window: Ptr, _: Ptr, _: Ptr) -> c_int {
    hide_window(window)
}

unsafe extern "C" fn unplugged(_: Ptr, window: Ptr) -> c_int {
    hide_window(window)
}

pub struct EditorWindow {
    gtk: &'static Gtk,
    handle: isize,
    content: usize,
    scale: Cell<i32>,
}

impl EditorWindow {
    pub fn new(title: &str, placement: EditorPlacement) -> Result<Self, HostError> {
        let title = CString::new(title).map_err(|_| HostError::EditorUnavailable)?;
        let gtk = GTK
            .get_or_init(Gtk::open)
            .as_ref()
            .ok_or(HostError::EditorUnavailable)?;
        // SAFETY: All widget creation runs on the GTK thread. The window owns the socket and its signal connections.
        let (window, xid) = unsafe {
            let window = (gtk.gtk_window_new)(0);
            if window.is_null() {
                return Err(HostError::EditorUnavailable);
            }
            let socket = (gtk.gtk_socket_new)();
            if socket.is_null() {
                (gtk.gtk_widget_destroy)(window);
                return Err(HostError::EditorUnavailable);
            }
            (gtk.gtk_window_set_title)(window, title.as_ptr());
            (gtk.gtk_window_set_resizable)(window, 0);
            (gtk.gtk_container_add)(window, socket);
            (gtk.g_signal_connect_data)(
                window,
                c"delete-event".as_ptr(),
                hide as *const c_void,
                null_mut(),
                null_mut(),
                0,
            );
            (gtk.g_signal_connect_data)(
                socket,
                c"plug-removed".as_ptr(),
                unplugged as *const c_void,
                window,
                null_mut(),
                0,
            );
            (gtk.gtk_widget_realize)(window);
            (gtk.gtk_widget_realize)(socket);
            let xid = (gtk.gtk_socket_get_id)(socket);
            if xid == 0 {
                (gtk.gtk_widget_destroy)(window);
                return Err(HostError::EditorUnavailable);
            }
            if placement.owner != 0 {
                let parent = (gtk.gdk_x11_window_foreign_new_for_display)(
                    (gtk.gtk_widget_get_display)(window),
                    placement.owner as c_ulong,
                );
                if !parent.is_null() {
                    (gtk.gdk_window_set_transient_for)((gtk.gtk_widget_get_window)(window), parent);
                    (gtk.g_object_unref)(parent);
                }
            }
            (window, xid)
        };
        let handle = window as isize;
        WINDOWS.with(|all| all.borrow_mut().insert(handle));
        Ok(Self {
            gtk,
            handle,
            content: xid as usize,
            scale: Cell::new(0),
        })
    }

    pub fn handle(&self) -> Ptr {
        self.handle as Ptr
    }

    pub(crate) fn content_handle(&self) -> Ptr {
        self.content as Ptr
    }

    pub fn resize(&self, width: i32, height: i32) -> bool {
        resize(self.handle, width, height)
    }

    pub(crate) fn sync_scale(&self, apply: impl FnOnce(f64)) {
        // SAFETY: The GTK thread owns the live widget.
        let scale = unsafe { (self.gtk.gtk_widget_get_scale_factor)(self.handle()) }.max(1);
        if self.scale.replace(scale) != scale {
            apply(f64::from(scale));
        }
    }

    pub fn show(&self) {
        // SAFETY: the window and its embedded socket belong to this thread.
        unsafe {
            (self.gtk.gtk_widget_show_all)(self.handle());
            (self.gtk.gtk_window_present)(self.handle());
        }
    }

    pub(crate) fn sync_stacking(&self) {}

    pub fn visible(&self) -> bool {
        // SAFETY: The top-level widget is hidden on close and remains valid until Drop.
        unsafe { (self.gtk.gtk_widget_get_visible)(self.handle()) != 0 }
    }

    pub fn origin(&self) -> Option<[i32; 2]> {
        let (mut x, mut y) = (0, 0);
        // SAFETY: GTK writes two integers into these locals.
        unsafe { (self.gtk.gtk_window_get_position)(self.handle(), &mut x, &mut y) }
        Some([x, y])
    }

    pub fn place(&self, origin: Option<[i32; 2]>) {
        if let Some([x, y]) = origin {
            // SAFETY: The GTK thread owns the window until Drop.
            unsafe { (self.gtk.gtk_window_move)(self.handle(), x, y) };
        }
    }
}

pub(crate) fn resize(handle: isize, width: i32, height: i32) -> bool {
    if !(1..=32768).contains(&width)
        || !(1..=32768).contains(&height)
        || !WINDOWS.with(|all| all.borrow().contains(&handle))
    {
        return false;
    }
    let Some(Some(gtk)) = GTK.get() else {
        return false;
    };
    let window = handle as Ptr;
    // SAFETY: the thread-local window set excludes stale or foreign handles.
    unsafe {
        let child = (gtk.gtk_bin_get_child)(window);
        if child.is_null() {
            return false;
        }
        let scale = (gtk.gtk_widget_get_scale_factor)(window).clamp(1, 16);
        let width = (width + scale - 1) / scale;
        let height = (height + scale - 1) / scale;
        (gtk.gtk_widget_set_size_request)(child, width, height);
        (gtk.gtk_window_resize)(window, width, height);
    }
    true
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        WINDOWS.with(|all| all.borrow_mut().remove(&self.handle));
        // SAFETY: The sole owning window destroys the socket after the plug-in has detached.
        unsafe { (self.gtk.gtk_widget_destroy)(self.handle()) };
    }
}

pub fn dispatch_until(interrupt: impl Fn() -> bool) {
    events::dispatch(interrupt);
}

pub fn has_sources() -> bool {
    events::active()
}
