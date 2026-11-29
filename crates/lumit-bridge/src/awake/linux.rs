use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use super::WHY;

const LIBGIO: &str = "libgio-2.0.so.0";
const SESSION_BUS: c_int = 2;
const SUSPEND: u32 = 4;
const WAIT_MS: c_int = 5000;

pub(super) enum Keeper {
    Systemd(Child),
    Portal { bus: usize, request: CString },
}

impl Keeper {
    pub(super) fn begin() -> Option<Keeper> {
        if std::path::Path::new("/.flatpak-info").exists() {
            return portal();
        }
        Command::new("systemd-inhibit")
            .args(["--what=sleep:idle", "--who=Lumit"])
            .arg(format!("--why={WHY}"))
            .args(["--mode=block", "cat"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
            .map(Keeper::Systemd)
            .or_else(portal)
    }

    pub(super) fn end(self) {
        match self {
            Keeper::Systemd(mut child) => {
                drop(child.stdin.take());
                let _ = child.wait();
            }
            Keeper::Portal { bus, request } => {
                let Some(gio) = gio() else {
                    return;
                };
                let bus = bus as Ptr;
                // SAFETY: `bus` is the reference `portal` kept, and it is let
                // go once, here.
                unsafe {
                    let reply = gio.ask(
                        bus,
                        &request,
                        c"org.freedesktop.portal.Request",
                        c"Close",
                        null_mut(),
                        null(),
                    );
                    if !reply.is_null() {
                        (gio.variant_unref)(reply);
                    }
                    (gio.object_unref)(bus);
                }
            }
        }
    }
}

fn portal() -> Option<Keeper> {
    let gio = gio()?;
    let no_window = "''";
    let args = format!("({no_window}, uint32 {SUSPEND}, {{'reason': <'{WHY}'>}})");
    let args = CString::new(args).ok()?;
    // SAFETY: GIO's calls as it documents them. Every error argument may be
    // null, a failure then answers null, and each null is checked before use.
    // The reply's type is asked for, so it holds the one path read from it.
    unsafe {
        let bus = (gio.bus_get)(SESSION_BUS, null_mut(), null_mut());
        if bus.is_null() {
            return None;
        }
        let args = (gio.parse)(null(), args.as_ptr(), null(), null_mut(), null_mut());
        let mut reply = null_mut();
        if !args.is_null() {
            reply = gio.ask(
                bus,
                c"/org/freedesktop/portal/desktop",
                c"org.freedesktop.portal.Inhibit",
                c"Inhibit",
                args,
                c"(o)".as_ptr(),
            );
            (gio.variant_unref)(args);
        }
        if reply.is_null() {
            (gio.object_unref)(bus);
            return None;
        }
        let path = (gio.child)(reply, 0);
        let request = CStr::from_ptr((gio.string)(path, null_mut())).to_owned();
        (gio.variant_unref)(path);
        (gio.variant_unref)(reply);
        Some(Keeper::Portal {
            bus: bus as usize,
            request,
        })
    }
}

type Ptr = *mut c_void;
type Text = *const c_char;
type Call =
    unsafe extern "C" fn(Ptr, Text, Text, Text, Text, Ptr, Text, c_int, c_int, Ptr, Ptr) -> Ptr;

struct Gio {
    bus_get: unsafe extern "C" fn(c_int, Ptr, Ptr) -> Ptr,
    parse: unsafe extern "C" fn(Text, Text, Text, Ptr, Ptr) -> Ptr,
    call: Call,
    child: unsafe extern "C" fn(Ptr, usize) -> Ptr,
    string: unsafe extern "C" fn(Ptr, *mut usize) -> Text,
    variant_unref: unsafe extern "C" fn(Ptr),
    object_unref: unsafe extern "C" fn(Ptr),
    _library: libloading::Library,
}

impl Gio {
    /// # Safety
    /// `bus` is a live connection, `args` a live variant or null, and
    /// `reply_type` a type string or null.
    unsafe fn ask(
        &self,
        bus: Ptr,
        path: &CStr,
        interface: &CStr,
        method: &CStr,
        args: Ptr,
        reply_type: Text,
    ) -> Ptr {
        (self.call)(
            bus,
            c"org.freedesktop.portal.Desktop".as_ptr(),
            path.as_ptr(),
            interface.as_ptr(),
            method.as_ptr(),
            args,
            reply_type,
            0,
            WAIT_MS,
            null_mut(),
            null_mut(),
        )
    }
}

fn gio() -> Option<&'static Gio> {
    static GIO: OnceLock<Option<Gio>> = OnceLock::new();
    GIO.get_or_init(|| {
        // SAFETY: GIO's own symbols, each declared with its own signature. The
        // library sits in a static and is never unloaded, as GIO's D-Bus
        // thread runs on after a call.
        unsafe {
            let library = libloading::Library::new(LIBGIO).ok()?;
            Some(Gio {
                bus_get: *library.get(b"g_bus_get_sync\0").ok()?,
                parse: *library.get(b"g_variant_parse\0").ok()?,
                call: *library.get(b"g_dbus_connection_call_sync\0").ok()?,
                child: *library.get(b"g_variant_get_child_value\0").ok()?,
                string: *library.get(b"g_variant_get_string\0").ok()?,
                variant_unref: *library.get(b"g_variant_unref\0").ok()?,
                object_unref: *library.get(b"g_object_unref\0").ok()?,
                _library: library,
            })
        }
    })
    .as_ref()
}
